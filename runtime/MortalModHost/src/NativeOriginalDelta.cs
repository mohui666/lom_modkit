using System;
using System.Collections.Generic;
using System.IO.Compression;
using System.Runtime.InteropServices;
using System.Text;

namespace MortalModHost
{
    internal sealed unsafe class NativeOriginalDelta
    {
        internal const string ReferenceHeader = "-- LoM original delta v1\n";

        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        private delegate IntPtr Materialize(byte* request, int length, out int outputLength);
        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        private delegate void Free(IntPtr buffer, int length);
        private readonly Dictionary<string, object> _stories, _scripts, _texts;
        private readonly bool _orderedTexts;

        private NativeOriginalDelta(Dictionary<string, object> root, bool orderedTexts)
        {
            if (root.TryGetValue("error", out object error))
                throw new FormatException((string)error);
            _stories = (Dictionary<string, object>)root["stories"];
            _scripts = (Dictionary<string, object>)root["scripts"];
            _texts = (Dictionary<string, object>)root["texts"];
            _orderedTexts = orderedTexts;
        }

        internal static NativeOriginalDelta Open(ZipArchive zip, string manifestText, string gameDirectory,
            Func<ZipArchiveEntry, string> readText)
        {
            var manifest = (Dictionary<string, object>)MiniJson.Parse(manifestText);
            bool orderedTexts = manifest.TryGetValue("vanilla_delta_text_order", out object textOrder);
            if (orderedTexts && !Equals(textOrder, 1d))
                throw new FormatException("不支持的原版差量台词顺序版本");
            if (!manifest.TryGetValue("vanilla_deltas", out object value))
            {
                if (orderedTexts) throw new FormatException("没有声明原版差量章节，无法使用差量台词顺序");
                return null;
            }
            var ids = value as List<object>;
            if (ids == null || ids.Count == 0)
                throw new FormatException("原版差量章节声明无效");
            if (string.IsNullOrEmpty(gameDirectory))
                throw new FormatException("原版差量包需要对应版本的《活侠传》");
            var materialize = NativeHostKernel.Bind<Materialize>("lom_original_delta_v1");
            var free = NativeHostKernel.Bind<Free>("lom_original_delta_free_v1");
            if (materialize == null || free == null)
                throw new FormatException("Host 缺少原版差量组件");

            var request = new StringBuilder("{\"game\":");
            char[] scratch = null;
            NativeJsonWrite.Append(request, gameDirectory, ref scratch);
            request.Append(",\"manifest\":").Append(manifestText).Append(",\"stories\":{");
            bool localized = zip.GetEntry("localization.json") != null;
            var seen = new HashSet<string>(StringComparer.Ordinal);
            foreach (object item in ids)
            {
                string id = item as string;
                if (string.IsNullOrEmpty(id) || !seen.Add(id))
                    throw new FormatException("原版差量章节编号无效或重复");
                if (seen.Count > 1) request.Append(',');
                var source = zip.GetEntry("story/" + id + ".json");
                if (source == null) throw new FormatException("缺少原版差量章节 " + id);
                string reference = ReferenceHeader + "-- Source: story/" + id
                    + ".json\nerror(\"此章节需要支持原版差量的 Host\")\n";
                VerifyReference(zip, "lua/" + id + ".lua", reference, readText);
                if (localized)
                    foreach (string locale in new[] { "chs", "cht", "ja", "ko" })
                        VerifyReference(zip, "lua/" + locale + "/" + id + ".lua", reference, readText);
                NativeJsonWrite.Append(request, id, ref scratch);
                request.Append(':').Append(readText(source));
            }
            request.Append("},\"localized\":").Append(localized ? "true" : "false")
                .Append(",\"metadata\":{");
            bool first = true;
            foreach (var entry in zip.Entries)
            {
                if (!entry.FullName.StartsWith("assets/", StringComparison.Ordinal)
                    || !entry.FullName.EndsWith("/content.json", StringComparison.Ordinal)) continue;
                if (!first) request.Append(',');
                first = false;
                NativeJsonWrite.Append(request, entry.FullName, ref scratch);
                request.Append(':');
                NativeJsonWrite.Append(request, readText(entry), ref scratch);
            }
            request.Append("}}");
            byte[] input = Encoding.UTF8.GetBytes(request.ToString());
            fixed (byte* bytes = input)
            {
                int length;
                IntPtr result = materialize(bytes, input.Length, out length);
                if (result == IntPtr.Zero) throw new FormatException("原版差量重建失败");
                try
                {
                    var output = new byte[length];
                    Marshal.Copy(result, output, 0, length);
                    return new NativeOriginalDelta((Dictionary<string, object>)MiniJson.Parse(
                        new UTF8Encoding(false, true).GetString(output)), orderedTexts);
                }
                finally { free(result, length); }
            }
        }

        private static void VerifyReference(ZipArchive zip, string path, string expected,
            Func<ZipArchiveEntry, string> readText)
        {
            var entry = zip.GetEntry(path);
            if (entry == null || readText(entry) != expected)
                throw new FormatException(path + " 的原版差量引用无效");
        }

        internal string Story(string id) =>
            _stories.TryGetValue(id, out object story) ? (string)story : null;
        internal string Script(string path) =>
            _scripts.TryGetValue(path, out object script) ? (string)script : null;

        internal void AppendTexts(string locale, Dictionary<string, string> target)
        {
            foreach (var pair in (Dictionary<string, object>)_texts[locale])
                if (!_orderedTexts || !target.ContainsKey(pair.Key))
                    target[pair.Key] = (string)pair.Value;
        }
    }
}
