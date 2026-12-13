using System;
using System.Collections.Generic;
using System.Globalization;
using System.Text;
using Fungus;
using Mortal.Story;

namespace MortalModHost
{
    /// <summary>Bind cues to the exact native word tokens for one writer invocation.</summary>
    internal static class DialogueCues
    {
        private sealed class Cue
        {
            internal int At;
            internal string Word, Kind, Actor, Value;
            internal float Seconds;
        }
        private static SayDialog _dialog;
        private static Writer _writer;
        private static readonly List<Cue> Pending = new List<Cue>();
        private static readonly Dictionary<TextTagToken, List<Cue>> Actions = new Dictionary<TextTagToken, List<Cue>>();

        internal static void Clear()
        {
            _dialog = null;
            _writer = null;
            Pending.Clear();
            Actions.Clear();
            WriterSignals.OnTextTagToken -= AtToken;
        }

        private static int Utf16Offset(string source, int scalar)
        {
            int offset = 0;
            while (offset < source.Length && scalar-- > 0)
                offset += char.IsSurrogatePair(source, offset) ? 2 : 1;
            return offset;
        }

        private static string Plain(List<TextTagToken> tokens)
        {
            var text = new StringBuilder();
            foreach (var token in tokens)
                if (token.type == TokenType.Words && token.paramList.Count == 1)
                    text.Append(token.paramList[0]);
            return text.ToString();
        }

        internal static string Prepare(string source, string json, string address)
        {
            Clear();
            var rows = MiniJson.Parse(json) as List<object>;
            if (rows == null || rows.Count > 32) throw new FormatException("台词演出列表无效");
            _dialog = SayDialog.GetSayDialog();
            foreach (var item in rows)
            {
                var row = ScenarioJson.Object(item);
                string word = ScenarioJson.Text(row, "word");
                int at = Utf16Offset(source, ScenarioJson.Int(row, "at", 0, source.Length));
                if (word.Length == 0 || word.Length > 160 || at > source.Length - word.Length
                    || string.CompareOrdinal(source, at, word, 0, word.Length) != 0)
                    throw new FormatException("台词演出触发词已变化，请重新选取：" + word);
                string prefix = source.Substring(0, at);
                if (address != null) prefix = prefix.Replace("【当前称呼】", address);
                // Writer parses markup before it starts emitting glyphs. Reuse its
                // tag parser so that style tokens never count as displayed words.
                var cue = new Cue
                {
                    At = Plain(TextTagParser.Tokenize(prefix)).Length,
                    Word = word,
                    Kind = ScenarioJson.Text(row, "type"),
                    Actor = ScenarioJson.Text(row, "character", false),
                    Seconds = (float)ScenarioJson.Number(row, "duration", 0.01, 60, 0.3)
                };
                switch (cue.Kind)
                {
                    case "pause": case "shock": break;
                    case "sound": cue.Value = ScenarioJson.Text(row, "name"); break;
                    case "portrait": cue.Value = ScenarioJson.Text(row, "portrait"); break;
                    default: throw new FormatException("未知的台词演出类型：" + cue.Kind);
                }
                Pending.Add(cue);
            }
            return address == null ? source : source.Replace("【当前称呼】", address);
        }

        private static TextTagToken Token(TokenType kind, string value)
        {
            return new TextTagToken { type = kind, paramList = new List<string> { value } };
        }

        internal static void Attach(Writer writer, List<TextTagToken> tokens)
        {
            if (Pending.Count == 0 || _dialog == null || _dialog.gameObject != writer.gameObject) return;
            _dialog = null;
            _writer = writer;
            var groups = new SortedDictionary<int, List<Cue>>();
            string text = Plain(tokens);
            foreach (var cue in Pending)
            {
                if (cue.At > text.Length - cue.Word.Length
                    || string.CompareOrdinal(text, cue.At, cue.Word, 0, cue.Word.Length) != 0)
                {
                    LuaManagerPatch.Log?.LogWarning("游戏调整了对白，跳过不匹配的演出点：" + cue.Word);
                    continue;
                }
                List<Cue> actions;
                if (!groups.TryGetValue(cue.At, out actions)) groups[cue.At] = actions = new List<Cue>();
                actions.Add(cue);
            }
            Pending.Clear();
            var edited = new List<TextTagToken>(tokens.Count + groups.Count * 2);
            int offset = 0;
            foreach (var token in tokens)
            {
                if (token.type != TokenType.Words || token.paramList.Count != 1) { edited.Add(token); continue; }
                string run = token.paramList[0];
                int start = 0;
                List<Cue> commands = null;
                foreach (var pair in groups)
                {
                    int pos = pair.Key - offset;
                    if (pos < 0 || pos >= run.Length) continue;
                    if (pos > start) Append(edited, run.Substring(start, pos - start), commands);
                    start = pos;
                    commands = new List<Cue>();
                    foreach (var action in pair.Value)
                    {
                        if (action.Kind == "pause")
                            edited.Add(Token(TokenType.Wait, action.Seconds.ToString("R", CultureInfo.InvariantCulture)));
                        else commands.Add(action);
                    }
                }
                if (commands == null) edited.Add(token);
                else Append(edited, run.Substring(start), commands);
                offset += run.Length;
            }
            tokens.Clear();
            tokens.AddRange(edited);
            if (Actions.Count > 0) WriterSignals.OnTextTagToken += AtToken;
        }

        private static void Append(List<TextTagToken> list, string body, List<Cue> actions)
        {
            var token = Token(TokenType.Words, body);
            if (actions != null && actions.Count > 0) Actions.Add(token, actions);
            list.Add(token);
        }

        private static void AtToken(Writer writer, TextTagToken token, int index, int total)
        {
            List<Cue> actions;
            if (writer != _writer || !Actions.TryGetValue(token, out actions)) return;
            Actions.Remove(token);
            if (Actions.Count == 0) WriterSignals.OnTextTagToken -= AtToken;
            foreach (var cue in actions)
            {
                try
                {
                    switch (cue.Kind)
                    {
                        case "sound": LuaManager.Instance.PlaySound(cue.Value); break;
                        case "portrait": CharacterPresentation.PortraitTransition(cue.Actor, cue.Value, 0f, true); break;
                        case "shock":
                            if (!CustomCharacterRuntime.Shock(cue.Actor, cue.Seconds))
                                throw new InvalidOperationException("震动人物尚未登场：" + cue.Actor);
                            break;
                    }
                }
                catch (Exception error)
                {
                    LuaManagerPatch.Log?.LogWarning("台词演出「" + cue.Word + "」失败：" + error.Message);
                }
            }
        }
    }
}
