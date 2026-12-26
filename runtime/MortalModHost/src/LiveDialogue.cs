using System;
using System.Collections.Generic;
using System.IO;
using System.Text.RegularExpressions;
using Fungus;
using HarmonyLib;
using Mortal.Story;
using UnityEngine;
using UnityEngine.UI;

namespace MortalModHost
{
    // This channel is scoped to one observed F5 request and one visit (not
    // just a node name). It replaces UI values, never re-executes a step.
    internal static partial class PlaytestReview
    {
        private sealed class LiveFrame
        {
            internal StoryManager Manager;
            internal DialogInput Input;
            internal bool InputEnabled, Actions;
            internal float Scale;
            internal System.Reflection.MethodInfo PauseState;
            internal Text Caption;
            internal string Text;
            internal RectTransform Holder;
            internal Vector2 Origin;
            internal Image Image;
            internal Sprite Override;
            internal float Deadline;
            internal int Visit;
        }

        private static LiveFrame _live;
        private static Writer _line;
        private static SayDialog _dialog;
        private static float _nextLive, _busyUntil;
        private static string _livePath;
        private static string _lastNonce;

        internal static void BindLine(Writer line, SayDialog dialog)
        {
            if (_request == null || !RuntimeTrace.Active) return;
            ClearLive();
            _line = line;
            _dialog = dialog;
            if (dialog.StoryTextObject != null)
                DevDebugSession.Track(dialog.StoryTextObject.gameObject,"say");
            _nextLive = 0f;
        }

        private static void RestoreLive()
        {
            LiveFrame frame = _live;
            if (frame == null) return;
            _live = null;
            try
            {
                if (frame.Caption != null) frame.Caption.text = frame.Text;
                if (frame.Holder != null) frame.Holder.anchoredPosition = frame.Origin;
                if (frame.Image != null) frame.Image.overrideSprite = frame.Override;
            }
            finally
            {
                if (frame.Input != null) frame.Input.enabled = frame.InputEnabled;
                if (frame.Manager != null && frame.Manager == StoryManager.Instance)
                {
                    frame.Manager.SetEnableActions(frame.Actions);
                    if (Time.timeScale == 0f) Time.timeScale = frame.Scale;
                    frame.PauseState.Invoke(frame.Manager, new object[] { false });
                }
            }
        }

        private static void ClearLive()
        {
            RestoreLive();
            _line = null;
            _dialog = null;
            _busyUntil = 0f;
        }

        private static void TickLive(float now)
        {
            try
            {
                if (_live != null && (now > _live.Deadline || _request == null || _line == null
                    || !_line.IsWaitingForInput || _live.Visit != _sequence || _live.Manager == null
                    || !_live.Manager.IsStoryPause || !RuntimeTrace.Active || _dialog == null || !_dialog.isActiveAndEnabled))
                    RestoreLive();
                if (_request == null || _sequence == 0 || now < _nextLive || VideoRenderRuntime.Busy) return;
                // Only poll at interactive rates during a burst of live edits.
                // Slow down on a held line and keep the old rate outside live mode.
                _nextLive = now + (_live == null ? .08f : now < _busyUntil ? .012f : .04f);
                string path = _livePath;
                if (!File.Exists(path)) return;
                // Claim first so a concurrent editor change cannot be deleted by this read.
                string reading = path + "." + Session;
                File.Move(path, reading);
                Dictionary<string, object> command;
                try
                {
                    var info = new FileInfo(reading);
                    if (info.Length > 32768 || (info.Attributes & FileAttributes.ReparsePoint) != 0) return;
                    command = MiniJson.Parse(File.ReadAllText(reading, Utf8)) as Dictionary<string, object>;
                }
                finally { File.Delete(reading); }
                if (command == null || !(command["nonce"] is string nonce)
                    || !Regex.IsMatch(nonce, @"\A[a-f0-9]{32}\z") || nonce == _lastNonce) return;
                _lastNonce = nonce;
                string result;
                try
                {
                    result = ApplyLive(command, now);
                    if (result == "applied")
                    {
                        _busyUntil = now + .5f;
                        _nextLive = now + .012f;
                    }
                }
                catch (Exception)
                {
                    RestoreLive();
                    result = "invalid";
                }
                string answer = Path.ChangeExtension(_route, ".live-result.json");
                string temp = answer + "." + Session + ".tmp";
                var response = new Dictionary<string, object>
                {
                    {"request_id", _request}, {"seq", _sequence}, {"nonce", nonce},
                    {"result", result}, {"paused", _live != null}, {"time_ms", DateTimeOffset.UtcNow.ToUnixTimeMilliseconds()}
                };
                File.WriteAllText(temp, ScenarioState.ToJson(response), Utf8);
                if (File.Exists(answer)) File.Replace(temp, answer, null);
                else File.Move(temp, answer);
            }
            catch (Exception) { /* A failed write or lost editor releases the pause on expiry. */ }
        }

        private static string ApplyLive(Dictionary<string, object> cmd, float now)
        {
            if (!RuntimeTrace.Active || cmd["request_id"] as string != _request || (double)cmd["seq"] != _sequence
                || cmd["node"] as string != RuntimeTrace.CurrentNode || cmd["script"] as string != RuntimeTrace.CurrentStory
                || !(Math.Abs(DateTimeOffset.UtcNow.ToUnixTimeMilliseconds() - (double)cmd["time_ms"]) < 15000))
                return "stale";
            var action = cmd["action"] as string;
            if (action == "restore")
            {
                RestoreLive();
                return "restored";
            }
            if (action != "update") return "invalid";
            if (_line == null || !_line.IsWaitingForInput || _line.HasWordsRemaining || _dialog == null
                || !_dialog.isActiveAndEnabled || _dialog.StoryTextObject == null
                || !_dialog.StoryTextObject.isActiveAndEnabled) return "waiting";

            string text = (string)cmd["text"], face = (string)cmd["portrait"];
            string id = (string)cmd["actor"], sound = (string)cmd["sound"];
            float x = (float)(double)cmd["dx"], y = (float)(double)cmd["dy"];
            float hold = (float)(double)cmd["hold"];
            if (text.Length > 8192 || text.IndexOf('\0') >= 0 || face.Length > 128 || id.Length > 200
                || sound.Length > 200 || !(Math.Abs(x) <= 3840 && Math.Abs(y) <= 2160 && hold >= 0 && hold <= 60))
                return "invalid";
            RectTransform holder = null;
            Image image = null;
            Sprite sprite = null;
            if (x != 0 || y != 0 || face.Length > 0)
            {
                if (ContentRef.IsUserRef(id))
                {
                    if (!CustomCharacterRuntime.LiveView(id, face, out holder, out image, out sprite))
                        return "actor";
                }
                else
                {
                    var actors = CharacterPlaceholder.Instance;
                    var character = actors != null ? actors.Get(id) as StoryCharacterController : null;
                    if (character == null || character.State == null || !character.State.onScreen) return "actor";
                    holder = character.State.holder;
                    image = character.State.portraitImage;
                    if (face.Length > 0)
                    {
                        actors.LoadCharacterPortrait(id, face);
                        sprite = character.GetPortrait(actors.GetPortrait(id, face));
                    }
                }
                if (image == null || holder == null) return "actor";
                if (face.Length > 0 && sprite == null) return "face";
                if (_live != null && _live.Holder != null && _live.Holder != holder) return "actor";
            }
            if (_live == null)
            {
                var manager = StoryManager.Instance;
                if (manager == null || (manager.IsStoryPause && manager != _paused)) return "menu";
                // Menu(true) raises a fullscreen blur even when the panel is hidden.
                // Close only our own F6 mark, then freeze this dialogue directly.
                var setter = AccessTools.PropertySetter(typeof(StoryManager), "IsStoryPause");
                var input = _line.GetComponent<DialogInput>();
                if (setter == null || input == null) return "menu";
                if (_paused == manager) Resume();
                if (manager.IsStoryPause || Time.timeScale <= 0f) return "menu";
                _live = new LiveFrame {
                    Manager = manager, PauseState = setter, Actions = manager.EnableAction, Scale = Time.timeScale,
                    Input = input, InputEnabled = input.enabled,
                    Caption = _dialog.StoryTextObject, Text = _dialog.StoryTextObject.text, Visit = _sequence
                };
                manager.SetEnableActions(false);
                input.enabled = false;
                setter.Invoke(manager, new object[] { true });
                Time.timeScale = 0f;
                _notice = null;
            }
            _live.Deadline = now + (hold > 0f ? hold : 20f);
            if (_live.Holder == null && holder != null)
            {
                _live.Holder = holder;
                _live.Origin = holder.anchoredPosition;
                _live.Image = image;
                _live.Override = image.overrideSprite == image.sprite ? null : image.overrideSprite;
            }
            if (_live.Holder != null) _live.Holder.anchoredPosition = _live.Origin + new Vector2(x, y);
            if (_live.Image != null) _live.Image.overrideSprite = sprite != null ? sprite : _live.Override;
            _live.Caption.text = text;
            if (sound.Length > 0 && LuaManager.Instance != null) LuaManager.Instance.PlaySound(sound);
            return "applied";
        }
    }
}
