using System;
using System.Collections.Generic;
using System.Globalization;
using Fungus;
using HarmonyLib;

namespace MortalModHost
{
    [HarmonyPatch(typeof(Writer), "ProcessTokens")]
    internal static class DialogueWritingPatch
    {
        private static SayDialog _target;
        private static int _speed;
        private static bool _continueAfterText;
        private static double _waitSeconds;

        internal static void Queue(int speed, bool continueAfterText = false, double waitSeconds = 0d)
        {
            if (double.IsNaN(waitSeconds) || waitSeconds < 0d || waitSeconds > 60d)
                throw new ArgumentOutOfRangeException(nameof(waitSeconds), "对白停留时间必须在 0～60 秒之间");
            if (speed < (continueAfterText || waitSeconds > 0d ? 0 : 1) || speed > 200)
                throw new ArgumentOutOfRangeException(nameof(speed), "对白文字速度超出范围");
            var dialog = SayDialog.GetSayDialog();
            if (dialog == null)
                throw new InvalidOperationException("没有可以设置播放方式的对白框");
            _target = dialog;
            _speed = speed;
            _continueAfterText = continueAfterText;
            _waitSeconds = waitSeconds;
        }

        internal static void Clear() { _target = null; DialogueCues.Clear(); }

        private static void Prefix(Writer __instance, List<TextTagToken> tokens)
        {
            DialogueCues.Attach(__instance, tokens);
            VideoRenderRuntime.LineStarted(__instance);
            bool continueAfterText = false;
            if (_target != null && _target.gameObject == __instance.gameObject)
            {
                continueAfterText = _continueAfterText;
                // Released Lua disables fade for automatic lines. Let the active panel
                // fade once its writer is idle, including after an authored hold.
                if (continueAfterText) _target.FadeWhenDone = true;
                _target = null;
                if (_speed > 0)
                {
                    // The native panel already measured the authored dialogue.
                    tokens.Insert(0, new TextTagToken
                    {
                        type = TokenType.SpeedStart,
                        paramList = new List<string> { _speed.ToString(CultureInfo.InvariantCulture) },
                    });
                }
                if (_waitSeconds > 0d)
                {
                    if (continueAfterText)
                        tokens.Add(new TextTagToken
                        {
                            type = TokenType.Wait,
                            paramList = new List<string> { _waitSeconds.ToString("R", CultureInfo.InvariantCulture) },
                        });
                    else
                        AutoDialogueRuntime.SetLineWait(__instance, _waitSeconds);
                }
            }
            if (!continueAfterText && !string.IsNullOrEmpty(CustomAudioPlayer.CurrentVoice))
                DialogueVoiceWaitRuntime.ProtectCompletion(tokens);
        }
    }
}
