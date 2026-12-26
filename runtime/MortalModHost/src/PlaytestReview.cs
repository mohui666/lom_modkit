using System;
using System.Collections.Generic;
using System.IO;
using System.Text;
using System.Text.RegularExpressions;
using BepInEx;
using Mortal.Story;
using UnityEngine;

namespace MortalModHost
{
    /// <summary>F5 observations. A debug plan may opt in to named scalar watches. Player reports stay separate.</summary>
    internal static partial class PlaytestReview
    {
        private static readonly Encoding Utf8 = new UTF8Encoding(false);
        private static readonly StringBuilder Pending = new StringBuilder();
        private static readonly string Session = Guid.NewGuid().ToString("N");
        private static string _request, _route, _report, _description, _notice;
        private static int _sequence;
        private static DevRoute _visits;
        private static float _flushAt, _nextHeartbeat, _until;
        private static StoryManager _paused;
        private static Vector2 _scroll;
        private static string Root { get { return Path.Combine(Paths.PluginPath, "MortalModHost"); } }

        internal static void Start(PreviewRequest request)
        {
            End("replaced");
            if (request.RequestId == null || !Regex.IsMatch(request.RequestId, @"\A[a-f0-9]{32}\z")) return;
            _request = request.RequestId;
            _route = Path.Combine(Root, "playtest-status", _request + ".route");
            _sequence = 0;
            _visits = new DevRoute();
            DevDebugSession.Start(_route,_request);
            _flushAt = 0f;
            _livePath = Path.ChangeExtension(_route, ".live.json");
            _nextLive = _busyUntil = 0f;
        }

        internal static void End(string reason)
        {
            DevDebugSession.End(reason);
            ClearLive();
            if (_request != null)
            {
                Record(reason);
                Flush();
                _request = _route = null;
            }
            _visits = null;
            _report = _description = _notice = null;
            _until = 0f;
            Resume();
        }

        internal static void Node(MoonSharp.Interpreter.Script script,string type)
        {
            ClearLive();
            if (_request == null || !RuntimeTrace.Active) return;
            if (_sequence < 50000 || DevDebugSession.Recording)
                _visits.Enter(RuntimeTrace.CurrentStory,RuntimeTrace.CurrentNode,type);
            var watch = DevDebugSession.Node(script,type,_visits.Occurrence);
            Record("enter",watch);
        }

        internal static void RegisterOption(object closure)
        {
            if (_request != null && (_sequence < 50000 || DevDebugSession.Recording) && RuntimeTrace.Active)
                _visits?.Register(closure);
        }

        internal static void SelectOption(object closure)
        {
            if (_request == null || (_sequence >= 50000 && !DevDebugSession.Recording) ||
                !RuntimeTrace.Active || _visits == null) return;
            int selected = _visits.Select(closure);
            if (selected < 0) return;
            DevDebugSession.Choice(selected);
            Record("choice",null,selected);
        }

        private static void Record(string kind,Dictionary<string,string> watch = null,int option = -1)
        {
            if (_request == null || _route == null) return;
            if (_sequence >= 50000)
            {
                if (_sequence > 50000) return;
                kind = "limit";
            }
            _visits.Append(Pending,_request,++_sequence,kind,RuntimeTrace.CurrentStory,RuntimeTrace.CurrentNode,
                DateTimeOffset.UtcNow.ToUnixTimeMilliseconds(),option,watch);
            if (Pending.Length > 32768 || kind != "enter") Flush();
        }

        private static void Flush()
        {
            if (Pending.Length == 0) return;
            try
            {
                File.AppendAllText(_route, Pending.ToString(), Utf8);
            }
            catch (Exception error)
            {
                Debug.LogWarning("MortalModHost 试玩路径记录已暂停 " + error.Message);
                _route = null;
                // A failed route write must not orphan a paused debugger.
                if (!DevDebugSession.Recording) _request = null;
            }
            finally { Pending.Length = 0; }
        }

        internal static void Tick()
        {
            float now = Time.realtimeSinceStartup;
            if (_request != null || _live != null) TickLive(now);
            if (now >= _flushAt)
            {
                _flushAt = now + 0.2f;
                Flush();
            }
            if (now >= _nextHeartbeat)
            {
                _nextHeartbeat = now + 10f;
                Publish(true);
            }
            if (_request != null && _sequence != 0 && !RuntimeTrace.Active) End("stopped");
            if (_request != null && _notice != null)
            {
                var manager = StoryManager.Instance;
                if (manager == null || !manager.IsStoryPause)
                {
                    _notice = null;
                    _paused = null;
                }
            }
        }

        // A stale disk copy must never be treated as a live acknowledgement.
        internal static void Publish(bool ready)
        {
            try
            {
                string path = Path.Combine(Root, "runtime-session.json");
                var data = new Dictionary<string, object>
                {
                    {"format",1}, {"session",Session}, {"host",Plugin.VERSION}, {"game",Application.version},
                    {"time_ms", DateTimeOffset.UtcNow.ToUnixTimeMilliseconds()}, {"ready",ready}
                };
                string temp = path + "." + Session + ".tmp";
                File.WriteAllText(temp, ScenarioState.ToJson(data), Utf8);
                if (File.Exists(path)) File.Replace(temp, path, null);
                else File.Move(temp, path);
            }
            catch (Exception) { /* Read-only installations can still play. */ }
        }

        private static bool Pause()
        {
            var manager = StoryManager.Instance;
            if (manager == null) return false;
            if (!manager.IsStoryPause)
            {
                manager.Menu(true);
                if (manager.IsStoryPause) _paused = manager;
            }
            return manager.IsStoryPause;
        }

        private static void Resume()
        {
            var manager = _paused;
            _paused = null;
            if (manager != null && manager == StoryManager.Instance && manager.IsStoryPause) manager.Menu(false);
        }

        private static string SafeText(string raw)
        {
            string text = (raw ?? "").Replace('\n', ' ').Replace('\r', ' ');
            if (text.Length > 300) text = text.Substring(0,300);
            text = Regex.Replace(text, @"(?i)(?:[a-z]:[\\/]|\\\\|/)\S*", "[…]");
            string name = Environment.UserName;
            return string.IsNullOrEmpty(name) ? text : Regex.Replace(text, Regex.Escape(name), "[…]", RegexOptions.IgnoreCase);
        }

        internal static string Feedback(string description)
        {
            var route = new List<object>();
            string mod = RuntimeTrace.CurrentMod;
            foreach (RuntimeTrace.Entry entry in RuntimeTrace.DiagnosticSnapshot(32))
            {
                if (entry.ModId != mod || entry.EventType != "node_enter") continue;
                route.Add(new Dictionary<string,object> { {"script",SafeText(entry.StoryId)}, {"node",SafeText(entry.NodeId)} });
            }
            return ScenarioState.ToJson(new Dictionary<string,object>
            {
                {"format","lom-feedback-1"}, {"mod",SafeText(mod)}, {"version",SafeText(RuntimeTrace.CurrentVersion)},
                {"host",Plugin.VERSION}, {"game",Application.version}, {"script",SafeText(RuntimeTrace.CurrentStory)},
                {"node",SafeText(RuntimeTrace.CurrentNode)}, {"description",SafeText(description)}, {"route",route}
            });
        }

        private static int _chordFrame = -1;
        internal static bool HandleChord(KeyCode key)
        {
            if ((key != KeyCode.F6 && key != KeyCode.F10) || _report != null
                || string.IsNullOrEmpty(RuntimeTrace.CurrentNode) || string.IsNullOrEmpty(RuntimeTrace.CurrentMod)) return false;
            if (_chordFrame == Time.frameCount) return true;
            if (key == KeyCode.F6 && _live != null) return true;
            if (key == KeyCode.F6 && _request != null && RuntimeTrace.Active && Pause())
            {
                Record("mark");
                Notify(I18n.MenuT(_request != null ? "review.marked" : "review.failed"));
            }
            else if (key == KeyCode.F10 && !RuntimeTrace.Active && Pause())
            {
                _description = "";
                _report = Feedback("");
                _scroll = Vector2.zero;
            }
            else return false;
            _chordFrame = Time.frameCount;
            return true;
        }

        internal static void Draw(Event input)
        {
            if (input == null) return;
            if (input.type == EventType.KeyDown && input.shift && !input.control && !input.alt && HandleChord(input.keyCode))
                input.Use();
            bool notice = !string.IsNullOrEmpty(_notice) && Time.realtimeSinceStartup < _until;
            if (_report == null && !notice) return;

            var skin = GUI.skin;
            var matrix = GUI.matrix;
            try
            {
                GUI.skin = ModMenuTheme.Skin;
                float scale = Mathf.Clamp(Mathf.Min(Screen.width / 1280f, Screen.height / 720f), .65f, 3f);
                GUIUtility.ScaleAroundPivot(new Vector2(scale, scale), Vector2.zero);
                float width = Screen.width / scale, height = Screen.height / scale;
                if (_report != null)
                {
                    float w = Mathf.Min(width - 32f, 720f), h = Mathf.Min(height - 32f, 440f);
                    var window = new Rect((width - w) / 2, (height - h) / 2, w, h);
                    ModMenuTheme.Fill(new Rect(0, 0, width, height), ModMenuTheme.Backdrop);
                    ModMenuTheme.Shadow(window);
                    GUI.ModalWindow(17492360, window, DrawReport, "", GUI.skin.window);
                }
                if (notice)
                {
                    var area = new Rect(14f, 14f, Mathf.Min(760f, width - 28f), 60f);
                    GUI.Box(area, "", ModMenuTheme.Card);
                    GUI.Label(new Rect(area.x + 14f, area.y + 14f, area.width - 28f, 44f), _notice, ModMenuTheme.Heading);
                }
            }
            finally { GUI.skin = skin; GUI.matrix = matrix; }
        }

        private static void Notify(string text)
        {
            _notice = text;
            _until = Time.realtimeSinceStartup + 5f;
        }

        private static void DrawReport(int id)
        {
            GUILayout.BeginVertical(ModMenuTheme.Card, GUILayout.ExpandHeight(true));
            GUILayout.Label(I18n.MenuT("review.title"), ModMenuTheme.Title);
            GUILayout.Space(8f);
            GUILayout.Label(I18n.MenuT("review.explain"), ModMenuTheme.Body);
            GUILayout.Space(12f);
            _description = GUILayout.TextField(_description, 300, GUILayout.Height(40f));
            _report = Feedback(_description);
            GUILayout.Space(14f);
            _scroll = GUILayout.BeginScrollView(_scroll, GUILayout.ExpandHeight(true));
            GUILayout.Label(_report, ModMenuTheme.Body);
            GUILayout.EndScrollView();
            GUILayout.Space(10f);
            GUILayout.BeginHorizontal();
            bool cancel = GUILayout.Button(I18n.MenuT("review.cancel"), GUILayout.Width(145f), GUILayout.Height(42f));
            bool enabled = GUI.enabled;
            GUI.enabled = enabled && !string.IsNullOrWhiteSpace(_description);
            bool save = GUILayout.Button(I18n.MenuT("review.save"), ModMenuTheme.Primary, GUILayout.Height(42f));
            GUI.enabled = enabled;
            GUILayout.EndHorizontal();
            GUILayout.EndVertical();
            if (save)
            {
                try
                {
                    SaveReport(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "lom_modkit", "feedback"));
                    Notify(I18n.MenuT("review.saved") + "  %APPDATA%\\lom_modkit\\feedback");
                }
                catch (Exception) { Notify(I18n.MenuT("review.failed")); return; }
            }
            if (save || cancel) CloseReport();
        }

        private static void SaveReport(string directory)
        {
            Directory.CreateDirectory(directory);
            string path = Path.Combine(directory, "feedback_" + DateTime.Now.ToString("yyyy-MM-dd_HH-mm-ss") + ".json");
            using (var stream = new FileStream(path, FileMode.CreateNew, FileAccess.Write))
            using (var writer = new StreamWriter(stream, Utf8)) writer.Write(_report);
        }

        private static void CloseReport()
        {
            _report = _description = null;
            Resume();
        }
    }
}
