using System;
using System.Collections;
using System.Collections.Generic;
using System.Linq;
using System.Reflection;
using Fungus;

namespace MortalModHost
{
    internal static class Program
    {
        private static int _checks;

        private static void Require(bool condition, string message)
        {
            _checks++;
            if (!condition) throw new Exception(message);
        }

        private static TextTagToken Token(TokenType type)
        {
            return new TextTagToken { type = type, paramList = new List<string> { "正文" } };
        }

        private static void Completion(string name, TokenType[] before, params TokenType[] after)
        {
            var tokens = before.Select(Token).ToList();
            DialogueVoiceWaitRuntime.ProtectCompletion(tokens);
            Require(tokens.Select(token => token.type).SequenceEqual(after), name);
        }

        private static IEnumerator Original(Action completed)
        {
            yield return null;
            completed();
        }

        private static IEnumerator StartWait(Writer writer)
        {
            bool completed = false;
            var wait = DialogueVoiceWaitRuntime.WaitForVoice(writer, Original(() => completed = true));
            Require(wait.MoveNext() && wait.Current is IEnumerator, "original voice wait retained");
            var original = (IEnumerator)wait.Current;
            while (original.MoveNext()) { }
            Require(completed, "original wait completed first");
            return wait;
        }

        private static void Main()
        {
            Completion("exit before generated input wait", new[] { TokenType.Words, TokenType.Exit, TokenType.WaitForInputNoClear },
                TokenType.Words, TokenType.WaitForVoiceOver, TokenType.Exit, TokenType.WaitForInputNoClear);
            Completion("waitforinput false natural end", new[] { TokenType.Words }, TokenType.Words, TokenType.WaitForVoiceOver);
            Completion("normal manual line unchanged", new[] { TokenType.Words, TokenType.WaitForInputNoClear },
                TokenType.Words, TokenType.WaitForInputNoClear);
            Completion("manual input before exit stays skippable", new[] { TokenType.Words, TokenType.WaitForInputNoClear, TokenType.SizeEnd, TokenType.Exit },
                TokenType.Words, TokenType.WaitForInputNoClear, TokenType.SizeEnd, TokenType.Exit);
            Completion("manual clear stays skippable", new[] { TokenType.Words, TokenType.WaitForInputAndClear },
                TokenType.Words, TokenType.WaitForInputAndClear);
            Completion("later text after page input waits", new[] { TokenType.Words, TokenType.WaitForInputNoClear, TokenType.Words, TokenType.Exit },
                TokenType.Words, TokenType.WaitForInputNoClear, TokenType.Words, TokenType.WaitForVoiceOver, TokenType.Exit);
            Completion("explicit voice token not duplicated", new[] { TokenType.Words, TokenType.WaitForVoiceOver, TokenType.Exit },
                TokenType.Words, TokenType.WaitForVoiceOver, TokenType.Exit);

            var patch = typeof(DialogueWritingPatch).GetMethod("Prefix", BindingFlags.Static | BindingFlags.NonPublic);
            var writer = new Writer();
            var unvoiced = new List<TextTagToken> { Token(TokenType.Words), Token(TokenType.Exit) };
            CustomAudioPlayer.CurrentVoice = "";
            patch.Invoke(null, new object[] { writer, unvoiced });
            Require(unvoiced.Count == 2, "no custom voice leaves native tokens untouched");
            Require(DialogueCues.Target == writer && DialogueCues.Tokens == unvoiced
                && VideoRenderRuntime.Target == writer, "cues and recording reference the active writer");
            DialogueWritingPatch.Clear();
            Require(DialogueCues.Target == null && DialogueCues.Tokens == null, "cancel clears pending cues");
            CustomAudioPlayer.CurrentVoice = "user:line";
            patch.Invoke(null, new object[] { writer, unvoiced });
            Require(unvoiced.Count == 3 && unvoiced[1].type == TokenType.WaitForVoiceOver, "active custom voice guards exit");

            SayDialog.Active = new SayDialog { gameObject = writer.gameObject };
            DialogueWritingPatch.Queue(30, continueAfterText: true);
            patch.Invoke(null, new object[] { new Writer(), new List<TextTagToken> { Token(TokenType.Words) } });
            Require(!SayDialog.Active.FadeWhenDone, "a different writer cannot change the target panel's fade");
            var continued = new List<TextTagToken> { Token(TokenType.Words) };
            patch.Invoke(null, new object[] { writer, continued });
            Require(continued.Select(token => token.type).SequenceEqual(new[] { TokenType.SpeedStart, TokenType.Words }),
                "explicit continuation keeps speed and skips automatic voice wait");
            Require(SayDialog.Active.FadeWhenDone, "automatic line restores the panel's native fade after writing");
            SayDialog.Active.FadeWhenDone = false;
            var next = new List<TextTagToken> { Token(TokenType.Words) };
            patch.Invoke(null, new object[] { writer, next });
            Require(next.Count == 2 && next[1].type == TokenType.WaitForVoiceOver, "next line keeps ordinary voice protection");
            Require(!SayDialog.Active.FadeWhenDone, "the one-shot fade does not carry into an ordinary line");

            DialogueWritingPatch.Queue(0, continueAfterText: true, waitSeconds: 2.5d);
            var held = new List<TextTagToken> { Token(TokenType.Words), Token(TokenType.SizeEnd) };
            patch.Invoke(null, new object[] { writer, held });
            Require(held.Count == 3 && held[2].type == TokenType.Wait && held[2].paramList.Single() == "2.5",
                "automatic continuation waits after the original text tokens");
            Require(SayDialog.Active.FadeWhenDone, "native fade is enabled while the writer runs the authored hold");
            DialogueWritingPatch.Queue(0, waitSeconds: 3d);
            var smart = new List<TextTagToken> { Token(TokenType.Words), Token(TokenType.WaitForInputNoClear) };
            patch.Invoke(null, new object[] { writer, smart });
            Require(smart.Count == 2 && smart[1].type == TokenType.WaitForInputNoClear,
                "smart playback delay preserves the native click wait");
            Require(AutoDialogueRuntime.WaitWriter == writer && AutoDialogueRuntime.WaitSeconds == 3d,
                "smart playback delay is passed to the current writer's timer");

            var natural = StartWait(writer);
            Require(natural.MoveNext(), "natural completion waits for actual playback");
            Require(natural.MoveNext(), "voice wait is not a fixed frame count");
            CustomAudioPlayer.CurrentVoice = "";
            Require(!natural.MoveNext(), "natural completion releases when voice finishes");

            CustomAudioPlayer.CurrentVoice = "user:line";
            var clicked = StartWait(writer);
            Require(clicked.MoveNext(), "click case initially waits");
            writer.Input = true;
            Require(!clicked.MoveNext(), "explicit next line/skip releases voice wait");

            writer.Instant = false;
            var noInstant = StartWait(writer);
            Require(noInstant.MoveNext(), "instantComplete false preserves native input behavior");
            writer.Exit = true;
            Require(!noInstant.MoveNext(), "writer stop always releases voice wait");

            writer = new Writer { Paused = true };
            CustomAudioPlayer.CurrentVoice = "";
            var paused = StartWait(writer);
            Require(paused.MoveNext(), "paused writer does not naturally complete");
            writer.Paused = false;
            Require(!paused.MoveNext(), "unpaused completed voice releases immediately");
            Console.WriteLine("PASS " + _checks + " dialogue voice completion/input checks (offline stubs; live Writer requires game test)");
        }
    }

    internal static class DialogueCues
    {
        internal static Writer Target;
        internal static List<TextTagToken> Tokens;
        internal static void Attach(Writer writer, List<TextTagToken> tokens)
        {
            Target = writer;
            Tokens = tokens;
        }
        internal static void Clear() { Target = null; Tokens = null; }
    }

    internal static class VideoRenderRuntime
    {
        internal static Writer Target;
        internal static void LineStarted(Writer writer) { Target = writer; }
    }

    internal static class CustomAudioPlayer
    {
        internal static string CurrentVoice = "";
    }

    internal static class AutoDialogueRuntime
    {
        internal static Writer WaitWriter;
        internal static double WaitSeconds;

        internal static void SetLineWait(Writer writer, double seconds)
        {
            WaitWriter = writer;
            WaitSeconds = seconds;
        }
    }
}

namespace Fungus
{
    public enum TokenType { Words, Exit, Wait, WaitForInputNoClear, WaitForInputAndClear, WaitForVoiceOver, SizeEnd, SpeedStart }
    public class SayDialog
    {
        public static SayDialog Active;
        public object gameObject;
        public bool FadeWhenDone { get; set; }
        public static SayDialog GetSayDialog() { return Active; }
    }
    public class TextTagToken
    {
        public TokenType type;
        public List<string> paramList;
    }
    public class Writer
    {
        public readonly object gameObject = new object();
        protected bool inputFlag;
        protected bool exitFlag;
        protected bool instantComplete = true;
        public bool Paused { get; set; }
        public bool Input { set { inputFlag = value; } }
        public bool Exit { set { exitFlag = value; } }
        public bool Instant { set { instantComplete = value; } }
    }
}

namespace HarmonyLib
{
    [AttributeUsage(AttributeTargets.Class)]
    internal class HarmonyPatch : Attribute
    {
        internal HarmonyPatch(Type type, string method) { }
    }
    internal static class AccessTools
    {
        internal static FieldInfo Field(Type type, string field)
        {
            return type.GetField(field, BindingFlags.Instance | BindingFlags.NonPublic);
        }
    }
}
