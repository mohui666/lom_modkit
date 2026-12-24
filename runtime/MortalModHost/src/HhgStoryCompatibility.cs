using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text;
using BepInEx;
using BepInEx.Logging;

namespace MortalModHost
{
    // HRS matches unqualified Lua names. LOM owns MOD_ names, so compose the
    // reviewed intersection once, without exposing unrelated scripts to HRS.
    internal static class HhgStoryCompatibility
    {
        private const string Digest = "2874FAD2E3121A4F788060F246F1702481FEDAD5A3CF553122DBD680A6928635";
        private static ModPackage _applied;

        // Zero-based HRS directive index and one-based occurrence in 4.17.
        // The two fixed inputs are authenticated before these offsets are used.
        private static readonly Dictionary<string,int[]> Rebased = new Dictionary<string,int[]>
        {
            { "S8500_01_02", new[] { 2, 14 } },
            // The woodcutting menu still uses the first two variable blocks.
            // Only Init moved because 4.17 added a preceding early exit.
            { "back_001", new[] { 7, 2 } },
            { "ch6_3_5_break_start_01", new[] { 2, 2 } },
            { "ch6_5_2_break_start_01", new[] { 7, 14, 30, 45 } },
            { "ch6_6_2_break_start_01", new[] { 15, 25, 23, 38, 32, 60, 34, 67, 49, 85 } },
            { "ch6_7_1", new[] { 5, 13, 18, 37 } },
            { "ch6_8_3", new[] { 37, 34, 38, 35, 39, 36, 41, 37, 43, 38 } },
            { "ch7_3_2_break_start_01", new[] { 1, 2 } },
            { "ch8_2_6_4_break_start_01", new[] { 2, 2 } },
            { "kitchen_001", new[] { 1, 9 } },
        };

        private static string Rebase(string key, string patch)
        {
            if (!Rebased.TryGetValue(key, out var offsets)) return patch;
            int index = -1;
            return System.Text.RegularExpressions.Regex.Replace(patch, @"(?m)^(--@@ \w+ )\d+ ", m =>
            {
                index++;
                for (int i = 0; i < offsets.Length; i += 2)
                    if (offsets[i] == index) return m.Groups[1].Value + offsets[i + 1] + " ";
                return m.Value;
            });
        }

        internal static void Apply(List<ModPackage> packages, ManualLogSource log)
        {
            if (packages == null) return;
            var mod = packages.FirstOrDefault(p => p.Id == "hahuran_gongdong_417");
            if (mod == null || mod == _applied || !packages.Any(p => p.Id == "hrs_ha_ryeong_seo")) return;
            try
            {
                var type = Type.GetType("HRS.StoryPatch.PatchApplier, HRS.StoryPatch", true);
                var parse = type.GetMethod("Parse", new[] { typeof(string) });
                var apply = type.GetMethod("Apply", new[] { typeof(string), parse.ReturnType });
                string folder = Path.Combine(Paths.GameRootPath, "Mods", "HaRyeongSeoEnhanced", "story_patch");
                var patches = new SortedDictionary<string,string>(StringComparer.Ordinal);
                var data = new StringBuilder();
                foreach (string name in mod.VanillaOverrides.Keys.OrderBy(k => k, StringComparer.Ordinal))
                {
                    string path = Path.Combine(folder, name + ".lua");
                    if (!File.Exists(path)) continue;
                    string text = File.ReadAllText(path);
                    patches.Add(name, text);
                    data.Append(name).Append((char)0).Append(text).Append((char)0);
                }
                using (var input = new MemoryStream(Encoding.UTF8.GetBytes(data.ToString())))
                    if (patches.Count != 47 || BitConverter.ToString(NativeSha256.Hash(input)).Replace("-", "") != Digest)
                        throw new InvalidDataException("与已核对的 47 章补丁不一致，请检查 HRS 1.3.2 安装");
                var merged = new Dictionary<string,string>();
                foreach (var pair in patches)
                {
                    string patch = Rebase(pair.Key, pair.Value);
                    // 4.17 uses result 99 when its lover route is active. Both
                    // anchors changed. Preserve that route if both flags are set.
                    if (pair.Key == "ch8_3_4_1")
                        patch = patch.Replace("_result = checkpointmanager.Switch(", "_result = HH_BSTL and 99 or checkpointmanager.Switch(")
                                     .Replace("HRSP.on = ext.GetFlag(", "HRSP.on = not HH_BSTL and ext.GetFlag(");
                    var ops = parse.Invoke(null, new object[] { patch });
                    merged.Add(pair.Key, (string)apply.Invoke(null, new object[] { mod.LuaScripts[pair.Key], ops }));
                }
                foreach (var pair in merged) mod.LuaScripts[pair.Key] = pair.Value;
                _applied = mod;
                log.LogInfo("4.17 与 HRS 已合并剧情补丁 " + merged.Count + " 章");
            }
            catch (Exception ex)
            {
                log.LogWarning("4.17 与 HRS 剧情补丁未合并，保留 4.17 原文：" + ex.GetBaseException().Message);
            }
        }
    }
}
