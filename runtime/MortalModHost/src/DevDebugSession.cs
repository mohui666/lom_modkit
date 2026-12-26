using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Diagnostics;
using System.Text.RegularExpressions;
using System.Threading;
using BepInEx.Logging;
using MoonSharp.Interpreter;
using Mortal.Core;
using Mortal.Story;
using UnityEngine;
using Debug = UnityEngine.Debug;
using Row = System.Collections.Generic.Dictionary<string,object>;

namespace MortalModHost
{
    // One in-memory capability per accepted F5 request. A normal game or a
    // renderer has no request ID, no plan and no route into this controller.
    internal sealed partial class DevDebugSession
    {
        private static DevDebugSession _active;
        private readonly DevDebugLog _log;
        private readonly string _request;
        private readonly DevDebugPlan _plan;
        private readonly Dictionary<string,string> _readings = new Dictionary<string,string>(StringComparer.Ordinal);
        private readonly Dictionary<string,string> _unknown = new Dictionary<string,string>(StringComparer.Ordinal);
        private readonly ConcurrentQueue<(string Kind,string Message)> _workerLog =
            new ConcurrentQueue<(string,string)>();
        private ManualLogSource _hostSource;
        private int _mainThread;
        private DevDebugValues _values;
        private string _story = "", _node = "", _type = "", _reason = "", _nonce = "", _reply = "";
        private bool _dirty = true, _paused, _recording = true, _rate, _accelerated;
        private int _visit, _occurrence, _logCount, _selectedOption = -1;
        private long _start, _pauseAt, _pauseTicks;
        private float _pollAt, _flushAt, _publishAt, _nextPulse;
        private static readonly Regex Paths = new Regex(@"(?i)(?:[a-z]:[\\/]|\\\\|/)\S*");
        private static string Clean(string message)
        {
            string s = (message ?? "").Replace('\n',' ').Replace('\r',' ');
            if (s.Length > 512) s = s.Substring(0,512);
            string name = Environment.UserName;
            if (!string.IsNullOrEmpty(name)) s = s.Replace(name,"[…]");
            return Paths.Replace(s,"[…]");
        }

        private DevDebugSession(string request, DevDebugPlan plan, DevDebugLog log)
        {
            _request = request;
            _plan = plan;
            _log = log;
        }

        internal static void Start(string route,string request)
        {
            End("replaced");
            try
            {
                if (!DevDebugPlan.ValidToken(request) || VideoRenderRuntime.Busy) return;
                var log = new DevDebugLog(route,request);
                var plan = log.ReadPlan();
                if (plan == null) return;
                _active = new DevDebugSession(request,plan,log);
            }
            catch (Exception e) { Debug.LogWarning("F5 调试配置未启用：" + e.Message); }
        }

        // A return to Free may still execute a development callback on the
        // isolated slot. Drop the interpreter immediately; retain only this
        // slot's callback observer until a new request, exit or change of slot.
        internal static void End(string reason)
        {
            var self = _active;
            if (self == null) return;
            try
            {
                bool keep = reason == "stopped" && self._values != null && self._values.OwnsSlot();
                self.ReleaseRate();
                if (self._recording)
                {
                    self.FinishInterval();
                    self._recording = false;
                    self._paused = false;
                    self._plan.Until = default;
                    self._reason = reason;
                    self._values?.Detach();
                    self._visuals.Clear();
                    self.DetachLogs();
                    self.DrainLogs();
                    self.Event("end",new Row { {"message",reason} });
                }
                if (!keep) _active = null;
                self._log.Flush();
                self.Publish(keep ? "callbacks" : "closed");
            }
            catch (Exception e) { self.Fault(e); }
        }

        private void Fault(Exception e)
        {
            if (ReferenceEquals(_active,this)) _active = null;
            DetachLogs();
            ReleaseRate();
            if (_paused && RuntimeDebugControl.Paused) RuntimeDebugControl.Continue();
            Debug.LogWarning("F5 调试连接已关闭：" + e.Message);
        }

        private void Event(string kind,Row fields) => _log.Append(kind,_story,_node,_visit,fields);
        internal static bool Recording => _active != null && _active._recording;

        internal static Dictionary<string,string> Node(Script script,string type,int occurrence)
        {
            var self = _active;
            if (self == null || !self._recording || !RuntimeTrace.Active || VideoRenderRuntime.Busy) return null;
            try
            {
                self.OnNode(script,type,occurrence);
                return self._readings;
            }
            catch (Exception e) { self.Fault(e); return null; }
        }

        private void OnNode(Script script,string type,int occurrence)
        {
            var package = ModOverlay.CurrentPackage;
            if (!ModPlayModeSession.OwnsPreviewSlot(package,SaveSystem.Instance?.CurrentSlot))
            {
                // Some event setup callbacks can arrive before the preview slot.
                if (_values != null) End("slot_changed");
                return;
            }
            if (_values == null)
            {
                _values = new DevDebugValues(package,script);
                _mainThread = Environment.CurrentManagedThreadId;
                _hostSource = LuaManagerPatch.Log;
                if (_hostSource != null) _hostSource.LogEvent += HostMessage;
                Application.logMessageReceived += LogMessage;
            }
            else _values.Bind(script);
            FinishInterval();
            bool first = _visit == 0;
            if (!first) Sample("observed");
            _selectedOption = -1;
            ++_visit;
            _occurrence = occurrence;
            _story = RuntimeTrace.CurrentStory;
            _node = RuntimeTrace.CurrentNode;
            _type = type;
            _reason = "";
            _start = Stopwatch.GetTimestamp();
            _accelerated = false;
            _pauseAt = _pauseTicks = 0;
            _paused = false;
            _dirty = true;
            if (first)
            {
                Sample("initial");
                if (_plan.Initial.Count > 0)
                {
                    try
                    {
                        // Resolve every field before making any changes. If a
                        // game setter fails, disclose applied edits and pause.
                        foreach (var pair in _plan.Initial) _values.Read(pair.Key);
                        foreach (var pair in _plan.Initial)
                            Edit(pair.Key,pair.Value,false,"preset");
                    }
                    catch (Exception ex)
                    {
                        Event("error",new Row { {"message","测试预设未全部应用：" + Clean(ex.Message)} });
                        Sample("preset");
                        _reason = "preset_error";
                    }
                }
            }
            if (_reason.Length == 0 && _plan.IsTarget(_story,_node))
            {
                _reason = "target";
                _plan.Until = default;
            }
            else if (_reason.Length == 0 && _plan.Stops.TryGetValue((_story,_node),out var stop)
                && (stop.Hit == 0 || stop.Hit == _occurrence))
            {
                if (stop.Matches(_occurrence,_readings)) _reason = "breakpoint";
                else if (!string.IsNullOrEmpty(stop.Watch) && !_readings.ContainsKey(stop.Watch))
                    _reason = "unknown";
            }
            if (_reason.Length > 0) RuntimeDebugControl.PauseBeforeNextNode();
            if (RuntimeDebugControl.PausePending)
            {
                ReleaseRate();
                if (_reason.Length == 0) _reason = "step";
                _pauseAt = Stopwatch.GetTimestamp();
                Event("pause",new Row { {"reason",_reason},{"occurrence",_occurrence} });
            }
            else if (!CanAccelerate) ReleaseRate();
            if (type == "background" || type == "scene") RememberBackground();
        }

        private void Sample(string origin)
        {
            foreach (string key in _plan.Watches)
            {
                try
                {
                    string result = _values.Read(key);
                    _unknown.Remove(key);
                    Change(key,result,origin);
                }
                catch (Exception e)
                {
                    _readings.Remove(key);
                    string message = Clean(e.Message);
                    if (!_unknown.TryGetValue(key,out var prior) || prior != message)
                        Event("warning",new Row { {"message",key + " · " + message} });
                    _unknown[key] = message;
                }
            }
        }

        internal static void Choice(int selected)
        {
            var self = _active;
            if (self != null && self._recording && self._type == "choice")
                self._selectedOption = selected;
        }

        private void Change(string key,string current,string origin)
        {
            if (_readings.TryGetValue(key,out var before) && before == current) return;
            _readings[key] = current;
            var fields = new Row {
                {"key",key},{"before",before},{"after",current},{"origin",origin}
            };
            if (_selectedOption >= 0 && origin == "observed") fields["option"] = _selectedOption;
            Event("change",fields);
        }

        private void Edit(string key,string value,bool restore,string origin)
        {
            if (!_plan.Watches.Contains(key)) throw new InvalidOperationException("请先将该项加入监视并重启本轮 F5");
            string actual = _values.Edit(key,value,restore);
            _unknown.Remove(key);
            Change(key,actual,origin);
            Event("edit",new Row { {"key",key},{"input",value},{"after",actual},{"origin",origin} });
        }

        private void FinishInterval()
        {
            if (_visit == 0 || _start == 0) return;
            long now = Stopwatch.GetTimestamp();
            long paused = _pauseTicks + (_pauseAt == 0 ? 0 : now - _pauseAt);
            long ticks = Math.Max(0,now-_start-paused);
            Event("duration",new Row {
                {"type",_type},{"occurrence",_occurrence},{"us",Micros(ticks)},
                {"paused_us",Micros(paused)},{"fast",_accelerated}
            });
            _start = 0;
        }

        private static long Micros(long ticks) => (long)(ticks * (1000000d / Stopwatch.Frequency));

        private void SyncPause()
        {
            bool current = RuntimeDebugControl.Paused;
            if (_paused == current) return;
            _paused = current;
            _dirty = true;
            if (current)
            {
                ReleaseRate();
                if (_pauseAt == 0) _pauseAt = Stopwatch.GetTimestamp();
            }
            else
            {
                if (_pauseAt != 0) _pauseTicks += Stopwatch.GetTimestamp()-_pauseAt;
                _pauseAt = 0;
                _reason = "";
            }
        }

        private void Command(Row command)
        {
            _nonce = ScenarioJson.Text(command,"nonce");
            _dirty = true;
            try
            {
                string action = DevDebugPlan.ValidateCommand(command,_request,_visit,RuntimeDebugControl.Paused);
                switch (action)
                {
                    case "pause": RuntimeDebugControl.PauseBeforeNextNode(); break;
                    case "step": _plan.Until = default; RuntimeDebugControl.Step(); break;
                    case "continue": RuntimeDebugControl.Continue(); break;
                    case "cancel": _plan.Until = default; ReleaseRate(); break;
                    case "set": Edit((string)command["key"],(string)command["value"],false,"manual"); break;
                    case "restore":
                        var failures = new List<string>();
                        foreach (string watch in _values.Originals)
                        {
                            try { Edit(watch,null,true,"restore"); }
                            catch (Exception ex) { failures.Add(watch + " · " + ex.Message); }
                        }
                        if (failures.Count > 0)
                            throw new InvalidOperationException("以下项目未还原：" + string.Join("，",failures));
                        break;
                }
                _reply = "ok";
            }
            catch (Exception e)
            {
                _reply = Clean(e.Message);
                Event("error",new Row { {"message",_reply} });
            }
        }

        internal static void Tick()
        {
            var self = _active;
            if (self == null || self._values == null) return;
            try { self.Update(); }
            catch (Exception e) { self.Fault(e); }
        }

        private void Update()
        {
            if (!_values.OwnsSlot() || VideoRenderRuntime.Busy) { End("slot_changed"); return; }
            float now = Time.realtimeSinceStartup;
            if (_recording)
            {
                if (!RuntimeTrace.Active || RuntimeTrace.CurrentMod != "lom_modkit_preview")
                {
                    End("stopped"); return;
                }
                SyncPause();
                if (now >= _pollAt)
                {
                    _pollAt = now + (_paused ? .045f : .12f);
                    try
                    {
                        Row command = _log.ReadCommand();
                        if (command != null) Command(command);
                    }
                    catch (Exception e) { Event("error",new Row { {"message",Clean(e.Message)} }); }
                    SyncPause();
                }
                UpdateRate();
                CheckPointer();
            }
            if (now >= _flushAt || _paused && _dirty)
            {
                _flushAt = now + .16f;
                DrainLogs();
                _log.Flush();
                if (_dirty || now >= _publishAt)
                {
                    // After playback only callback events remain. Keep a slow
                    // heartbeat so that idle test slots cause little disk I/O.
                    _publishAt = now + (_recording ? 1f : 2.5f);
                    Publish(_recording ? "running" : "callbacks");
                }
            }
        }

        private void Publish(string state)
        {
            long now = Stopwatch.GetTimestamp();
            long elapsed = (_start == 0 ? 0 : Math.Max(0,(_pauseAt == 0 ? now : _pauseAt) - _start - _pauseTicks));
            _log.Publish(new Row {
                {"state",state},{"script",_story},{"node",_node},{"type",_type},{"visit",_visit},
                {"occurrence",_occurrence},{"paused",_paused},{"pending",_recording && RuntimeDebugControl.PausePending},
                {"reason",_reason},{"watch",_readings},{"unknown",_unknown},{"until",_plan.RunningToTarget},
                {"elapsed_us",Micros(elapsed)},{"fast",_accelerated},
                {"nonce",_nonce},{"reply",_reply},{"host",Plugin.VERSION},{"extensions",DevelopmentApi.Registered()}
            });
            _dirty = false;
        }

        private bool CanAccelerate
        {
            get
            {
                if (!_plan.RunningToTarget || !_recording || _paused || RuntimeDebugControl.PausePending) return false;
                switch (_type)
                {
                    case "say": case "wait": case "show": case "hide": case "move": case "offset":
                    case "expression": case "background": case "scene": case "shake": case "transition":
                    case "mood": case "parallel": case "picture": case "mask": case "overlay": case "effect":
                        return true;
                    default: return false;
                }
            }
        }
        private void UpdateRate()
        {
            var menu = Fungus.MenuDialog.ActiveMenuDialog;
            var story = StoryManager.Instance;
            if (!CanAccelerate || story == null || story.IsStoryPause ||
                menu != null && menu.IsActive() && menu.DisplayedOptionsCount > 0)
            {
                ReleaseRate(); return;
            }
            // Only own the exact change 1 -> 4. Never overwrite a pause,
            // another mod's speed setting or a later native speed change.
            if (!_rate && Time.timeScale == 1f) { Time.timeScale = 4f; _rate = true; }
            if (_rate && Time.timeScale == 4f) _accelerated = true;
        }
        private void ReleaseRate()
        {
            if (_rate && Time.timeScale == 4f) Time.timeScale = 1f;
            _rate = false;
        }
        internal static bool FastDialogue => _active != null && _active._type == "say" && _active.CanAccelerate;
        internal static bool AdvanceDialogue()
        {
            var self = _active;
            if (self == null || self._type != "say" || !self.CanAccelerate || self._values == null ||
                !self._values.OwnsSlot() || !RuntimeTrace.Active || Time.realtimeSinceStartup < self._nextPulse)
                return false;
            self._nextPulse = Time.realtimeSinceStartup + .06f;
            self._accelerated = true;
            return true;
        }

        private void DetachLogs()
        {
            Application.logMessageReceived -= LogMessage;
            if (_hostSource == null) return;
            _hostSource.LogEvent -= HostMessage;
            _hostSource = null;
        }

        // Subscribe only to the Host's own BepInEx source, never the global
        // logger or the user's existing log files. Worker messages have no
        // reliable step identity and are copied to disk by the Unity thread.
        private void HostMessage(object sender,LogEventArgs args)
        {
            if (!_recording || !ReferenceEquals(_active,this) || !ReferenceEquals(args.Source,_hostSource) ||
                !(args.Data is string text) || string.IsNullOrEmpty(text) ||
                Interlocked.Increment(ref _logCount) > 3000) return;
            string kind = (args.Level & (LogLevel.Fatal | LogLevel.Error)) != 0 ? "error"
                : (args.Level & LogLevel.Warning) != 0 ? "warning" : "info";
            if (Environment.CurrentManagedThreadId != _mainThread)
                _workerLog.Enqueue((kind,Clean(text)));
            else if (RuntimeTrace.Active)
                SafeEvent(kind,new Row { {"message",Clean(text)} });
        }

        private void DrainLogs()
        {
            while (_workerLog.TryDequeue(out var item))
                _log.Append(item.Kind,"","",0,new Row { {"message",item.Message} });
        }

        private void LogMessage(string text,string stack,LogType severity)
        {
            if (!_recording || _values == null || !RuntimeTrace.Active || _logCount >= 3000 ||
                string.IsNullOrEmpty(text) || !ReferenceEquals(_active,this)) return;
            if (text.IndexOf("MortalModHost",StringComparison.OrdinalIgnoreCase) < 0 &&
                text.IndexOf("找不到特效",StringComparison.Ordinal) < 0 &&
                text.IndexOf("MoonSharp",StringComparison.OrdinalIgnoreCase) < 0 &&
                text.IndexOf("LuaManager",StringComparison.Ordinal) < 0) return;
            if (Interlocked.Increment(ref _logCount)>3000) return;
            string kind = severity == LogType.Warning ? "warning" : severity == LogType.Log ? "info" : "error";
            SafeEvent(kind,new Row { {"message",Clean(text)} });
        }

        private static void SafeEvent(string kind,Row row)
        {
            var self = _active;
            if (self == null) return;
            try { self.Event(kind,row); }
            catch (Exception e) { self.Fault(e); }
        }

        internal static void Aborted(string category,string reason,Exception error)
        {
            if (_active == null || !_active._recording || _active._values == null || !RuntimeTrace.Active) return;
            _active.ReleaseRate();
            SafeEvent("error",new Row {
                {"message",Clean(category + " · " + reason + (error == null ? "" : " · " + error.Message))}
            });
        }

        internal static long Timer()
        {
            var self = _active;
            return self != null && self._recording && self._values != null && RuntimeTrace.Active
                ? Stopwatch.GetTimestamp() : 0;
        }

        internal static void Asset(string name,int bytes,long start,bool success)
        {
            if (start <= 0 || _active == null) return;
            SafeEvent("asset",new Row {
                {"name",Clean(name)},{"bytes",bytes},{"us",Micros(Stopwatch.GetTimestamp()-start)},{"ok",success}
            });
        }

        internal static void Extension(DevelopmentContext context,string extension,string callback,
            string input,string output,Exception error,long elapsed)
        {
            var self = _active;
            if (self == null || self._values == null || context.ModId != "lom_modkit_preview" || !self._values.OwnsSlot())
                return;
            SafeEvent("extension",new Row {
                {"project",context.ProjectId},{"extension",extension},{"callback",callback},{"input",Clean(input)},
                {"output",Clean(output)},{"message",error == null ? "" : Clean(error.Message)},{"us",Micros(elapsed)}
            });
        }

        internal static bool WatchingExtensions => _active != null && _active._values != null;
    }
}
