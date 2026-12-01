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

        internal static void Queue(int speed, bool continueAfterText = false)
        {
            if (speed < (continueAfterText ? 0 : 1) || speed > 200)
                throw new ArgumentOutOfRangeException(nameof(speed), "对白文字速度超出范围");
            var dialog = SayDialog.GetSayDialog();
            if (dialog == null)
                throw new InvalidOperationException("没有可以设置播放方式的对白框");
            _target = dialog;
            _speed = speed;
            _continueAfterText = continueAfterText;
        }

        internal static void Clear() { _target = null; }

        private static void Prefix(Writer __instance, List<TextTagToken> tokens)
        {
            bool continueAfterText = false;
            if (_target != null && _target.gameObject == __instance.gameObject)
            {
                Clear();
                continueAfterText = _continueAfterText;
                if (_speed > 0)
                {
                    // The native panel already measured the authored dialogue.
                    tokens.Insert(0, new TextTagToken
                    {
                        type = TokenType.SpeedStart,
                        paramList = new List<string> { _speed.ToString(CultureInfo.InvariantCulture) },
                    });
                }
            }
            if (!continueAfterText && !string.IsNullOrEmpty(CustomAudioPlayer.CurrentVoice))
                DialogueVoiceWaitRuntime.ProtectCompletion(tokens);
        }
    }
}
