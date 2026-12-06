using System;
using System.Collections.Generic;

namespace MortalModHost
{
    internal static class LegendTextTests
    {
        internal static void Run()
        {
            var keys = new List<string> { "original-story" };
            const string body = "雨落驿站。\n再见，江湖。";
            LegendText.Record(keys, "first-mod", "chapter", "step", body);
            LegendText.Record(keys, "first-mod", "chapter", "step", "更新后的句子");
            LegendText.Record(keys, "second-mod", "chapter", "step", "独立记录");
            if (keys.Count != 3 || keys[0] != "original-story" || !LegendText.HasEntries(keys))
                throw new Exception("Legend text changed original keys or duplicated the same step");
            if (!LegendText.TryLocalizedText("LegendInfo/" + keys[1], out string restored) || restored != body)
                throw new Exception("Legend text did not restore the first snapshot");
            if (!LegendText.TryLocalizedText("LegendInfo/" + keys[2], out restored) || restored != "独立记录")
                throw new Exception("Legend text shares step identities across packages");
            if (LegendText.TryLocalizedText("LegendInfo/" + keys[0], out _)
                || LegendText.TryLocalizedText("Story/" + keys[1], out _)
                || LegendText.TryLocalizedText("LegendInfo/__lom_legend_text_v1|mod|chapter|step|invalid", out _))
                throw new Exception("Legend text consumed an unrelated or invalid localization key");
            if (LegendText.TryEndingTitle("20047", out _)
                || !LegendText.TryEndingTitle(LegendText.EndingKey("驿路"), out string title) || title != "驿路")
                throw new Exception("Custom ending keys cannot be distinguished from official ending keys");
            Console.WriteLine("PASS custom legend snapshots, identity and native lookup keys");
        }
    }
}
