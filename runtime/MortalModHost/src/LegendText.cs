using System;
using System.Collections.Generic;
using System.Text;

namespace MortalModHost
{
    // StorySave stores only a string key. A namespaced snapshot keeps the
    // recorded prose with the run, including after the package is updated.
    internal static class LegendText
    {
        private const string StoryPrefix = "__lom_legend_text_v1|";
        private const string EndingPrefix = "__lom_legend_end_v1|";
        private const string LocalePrefix = "LegendInfo/";
        private const int MaxBodyLength = 5000;
        private static readonly UTF8Encoding Utf8 = new UTF8Encoding(false, true);

        internal static void Record(List<string> keys, string package, string chapter, string step, string body)
        {
            if (keys == null) throw new InvalidOperationException("传奇存档尚未就绪");
            if (!IsKeyPart(package) || !IsKeyPart(chapter) || !IsKeyPart(step))
                throw new ArgumentException("传奇条目的作品、章节或步骤 ID 无效");
            if (string.IsNullOrWhiteSpace(body) || body.Length > MaxBodyLength || body.IndexOf('\0') >= 0)
                throw new ArgumentException("传奇正文无效或超过 5000 个 UTF-16 字符单位");
            string identity = StoryPrefix + package + "|" + chapter + "|" + step + "|";
            if (!keys.Exists(key => key != null && key.StartsWith(identity, StringComparison.Ordinal)))
                keys.Add(identity + Encode(body));
        }

        internal static bool HasEntries(List<string> keys)
        {
            return keys != null && keys.Exists(key => TryStoryText(key, out _));
        }

        internal static bool TryLocalizedText(string localeKey, out string text)
        {
            text = null;
            return localeKey != null && localeKey.StartsWith(LocalePrefix + StoryPrefix, StringComparison.Ordinal)
                && TryStoryText(localeKey.Substring(LocalePrefix.Length), out text);
        }

        internal static string EndingKey(string title)
        {
            return EndingPrefix + Encode(title);
        }

        internal static bool TryEndingTitle(string key, out string title)
        {
            title = null;
            return key != null && key.StartsWith(EndingPrefix, StringComparison.Ordinal)
                && TryDecode(key, EndingPrefix.Length, out title);
        }

        private static bool TryStoryText(string key, out string text)
        {
            text = null;
            if (key == null || !key.StartsWith(StoryPrefix, StringComparison.Ordinal)) return false;
            int end = StoryPrefix.Length - 1;
            for (int i = 0; i < 3; i++)
            {
                int start = end + 1;
                end = key.IndexOf('|', start);
                if (end <= start || !IsKeyPart(key.Substring(start, end - start))) return false;
            }
            return key.Length - end <= ((MaxBodyLength * 3 + 2) / 3) * 4 + 1
                && TryDecode(key, end + 1, out text) && text.Length <= MaxBodyLength;
        }

        private static bool IsKeyPart(string value)
        {
            if (string.IsNullOrEmpty(value)) return false;
            foreach (char c in value)
                if (!(c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z'
                    || c >= '0' && c <= '9' || c == '_' || c == '-')) return false;
            return true;
        }

        private static string Encode(string text)
        {
            return Convert.ToBase64String(Utf8.GetBytes(text));
        }

        private static bool TryDecode(string key, int start, out string text)
        {
            text = null;
            try
            {
                string value = Utf8.GetString(Convert.FromBase64String(key.Substring(start)));
                if (string.IsNullOrWhiteSpace(value) || value.IndexOf('\0') >= 0) return false;
                text = value;
                return true;
            }
            catch (FormatException) { return false; }
            catch (DecoderFallbackException) { return false; }
        }
    }
}
