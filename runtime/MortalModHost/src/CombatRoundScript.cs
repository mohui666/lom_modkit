using System;
using System.Collections.Generic;
using System.Text;

namespace MortalModHost
{
    internal sealed class CombatRoundScript
    {
        internal const string ConfigKey = "combat_round_script";
        private readonly int _limit;
        private readonly Dictionary<int, List<Line>> _dialogues = new Dictionary<int, List<Line>>();

        internal sealed class Line
        {
            internal readonly string Speaker;
            internal readonly string Text;
            internal readonly string Character;

            internal Line(string speaker, string text, string character)
            {
                Speaker = speaker;
                Text = text;
                Character = character;
            }
        }

        private CombatRoundScript(int limit, string drawTarget)
        {
            _limit = limit;
            DrawTarget = drawTarget;
        }

        internal string DrawTarget { get; }
        internal bool EndsAfter(int round) { return _limit > 0 && round >= _limit; }

        internal IReadOnlyList<Line> DialogueAfter(int round)
        {
            List<Line> lines;
            return _dialogues.TryGetValue(round, out lines)
                ? (IReadOnlyList<Line>)lines : Array.Empty<Line>();
        }

        internal static CombatRoundScript Parse(string json)
        {
            if (Encoding.UTF8.GetByteCount(json) > 64 * 1024)
                throw new FormatException("回合对白合计超过 64 KiB");
            var config = MiniJson.Parse(json) as Dictionary<string, object>;
            if (config == null || !(config.TryGetValue("dialogues", out object raw)
                && raw is List<object> dialogue))
                throw new FormatException("决斗回合配置需要对白列表");
            int limit = ReadRound(config, "limit", 0);
            string drawTarget = null;
            if (config.TryGetValue("draw", out object rawDraw))
            {
                drawTarget = rawDraw as string;
                if (limit == 0 || string.IsNullOrWhiteSpace(drawTarget))
                    throw new FormatException("决斗僵持分支需要结束回合和有效的目标节点");
            }
            var result = new CombatRoundScript(limit, drawTarget);
            foreach (object entry in dialogue)
            {
                var row = entry as Dictionary<string, object>;
                int number = ReadRound(row, "round", 1);
                if (result._limit > 0 && number > result._limit)
                    throw new FormatException("回合对白晚于决斗结束回合");
                if (!row.TryGetValue("speaker", out object rawSpeaker) || !(rawSpeaker is string speaker)
                    || !row.TryGetValue("text", out object body) || !(body is string text)
                    || string.IsNullOrWhiteSpace(text))
                    throw new FormatException("回合对白需要发言方和台词");
                bool guest = speaker == "player_guest" || speaker == "enemy_guest";
                row.TryGetValue("character", out object character);
                if (guest ? string.IsNullOrWhiteSpace(character as string)
                          : (speaker != "player" && speaker != "enemy") || row.ContainsKey("character"))
                    throw new FormatException("回合对白发言方无效，第三人需要指定人物");
                if (!result._dialogues.TryGetValue(number, out List<Line> lines))
                {
                    lines = new List<Line>();
                    result._dialogues.Add(number, lines);
                }
                lines.Add(new Line(speaker, text, character as string));
            }
            return result;
        }

        private static int ReadRound(Dictionary<string, object> row, string key, int minimum)
        {
            if (row == null || !row.TryGetValue(key, out object raw) || !(raw is double value)
                || value < minimum || value > int.MaxValue || value != Math.Truncate(value))
                throw new FormatException("无效的决斗回合整数：" + key);
            return (int)value;
        }
    }
}
