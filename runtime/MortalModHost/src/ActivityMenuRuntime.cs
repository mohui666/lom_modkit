using System;
using System.Collections.Generic;
using System.Globalization;
using Fungus;
using HarmonyLib;
using Lean.Localization;
using MoonSharp.Interpreter;
using Mortal.Core;
using Mortal.Story;

namespace MortalModHost
{
    internal static class ActivityMenuRuntime
    {
        private static readonly Dictionary<CustomMenuDialog, (LeanLocalizedBehaviour Label, string Key)> Headings =
            new Dictionary<CustomMenuDialog, (LeanLocalizedBehaviour, string)>();

        internal static void Bind(Script script)
        {
            script.Globals["mod_activity_menu"] = new CallbackFunction((ctx, args) =>
                Prepare(script, args[0].ToObject<MenuDialog>() as CustomMenuDialog,
                    args[1].String, args[2].Table, args[3].String, args[4].Table, args[5].Table),
                "mod_activity_menu");
            script.Globals["mod_activity_select"] = new CallbackFunction(
                (ctx, args) => Select(args[0].Table), "mod_activity_select");
            script.Globals["mod_activity_appearance"] = new CallbackFunction((ctx, args) =>
                DynValue.FromObject(script, ActivityMenuAppearance.Show(
                    args[0].ToObject<MenuDialog>() as CustomMenuDialog, args[1].String, args[2].String, args[3].String)),
                "mod_activity_appearance");
        }

        private static DynValue Prepare(
            Script script, CustomMenuDialog dialog, string skin, Table original,
            string title, Table changes, Table additions)
        {
            bool editingOriginal = original != null;
            if (dialog == null || MenuDialog.ActiveMenuDialog != dialog)
                return Unavailable(editingOriginal, skin, "当前没有对应的原版议题画面");

            var slots = dialog.GetComponentsInChildren<BreakOptionButton>(true);
            int capacity = Math.Min(slots.Length, dialog.CachedButtons?.Length ?? slots.Length);
            if (capacity == 0)
                return Unavailable(editingOriginal, skin, "画面没有议题按钮");

            var options = new Table(script);
            var results = new Table(script);
            var stats = PlayerStatManagerData.Instance.Stats;
            int availableActions = stats.Get(GameStatType.行動次數).FinalValue;
            int availableContribution = stats.Get(GameStatType.個人貢獻度).FinalValue;
            bool canChoose = false;
            int count = 0;

            if (editingOriginal)
            {
                for (int index = 1; index <= original.Length; index++)
                {
                    DynValue option = original.Get(index);
                    if (option.IsNil()) break; // Fungus traverses the table with ipairs.
                    string value = option.String;
                    if (string.IsNullOrEmpty(value))
                        return Unavailable(true, skin, "原版议题格式已改变");
                    // BreakOptionButton discards all disabled entries. Compact these
                    // positions while retaining the branch numbers in the result table.
                    if (value[0] == '~') continue;
                    string[] fields = value.Split('+');
                    int action, contribution;
                    if (fields.Length != 4 || !int.TryParse(fields[2], NumberStyles.Integer, CultureInfo.InvariantCulture, out action)
                        || !int.TryParse(fields[3], NumberStyles.Integer, CultureInfo.InvariantCulture, out contribution))
                        return Unavailable(true, skin, "原版议题格式已改变");

                    Table change = changes.Get(index).Table;
                    if (change != null)
                    {
                        if (value != change.Get(1).String)
                            return Unavailable(true, skin, "原版议题已改变，请重新读取章节");
                        if (change.Get(2).Boolean) continue;
                        string key = change.Get(3).String;
                        if (!string.IsNullOrEmpty(key)) fields[1] = key;
                    }
                    var row = new Table(script);
                    row.Set("index", DynValue.NewNumber(index));
                    count++;
                    options.Set(count, DynValue.NewString(string.Join("+", fields)));
                    results.Set(count, DynValue.NewTable(row));
                    canChoose |= CanAfford(action, contribution, availableActions, availableContribution);
                }
            }

            for (int index = 1; index <= additions.Length; index++)
            {
                Table row = additions.Get(index).Table;
                int action = Cost(row, "action");
                int contribution = Cost(row, "contribution");
                string kind = row.Get("kind").String;
                string key = row.Get("key").String;
                if (string.IsNullOrEmpty(kind) || kind.IndexOf('+') >= 0
                    || string.IsNullOrEmpty(key) || key.IndexOf('+') >= 0)
                    throw new InvalidOperationException("新增议题类型或文本键无效");
                count++;
                options.Set(count, DynValue.NewString(kind + "+" + key + "+"
                    + action.ToString(CultureInfo.InvariantCulture) + "+"
                    + contribution.ToString(CultureInfo.InvariantCulture)));
                results.Set(count, DynValue.NewTable(row));
                canChoose |= CanAfford(action, contribution, availableActions, availableContribution);
            }

            if (count > capacity)
                return Unavailable(editingOriginal, skin, "需要 " + count + " 个位置，画面只有 " + capacity + " 个");
            if (!canChoose)
                return Unavailable(editingOriginal, skin, "当前没有可选议题");

            if (!string.IsNullOrEmpty(title))
                SetHeading(dialog, skin, title);
            var panel = new Table(script);
            panel.Set("options", DynValue.NewTable(options));
            panel.Set("rows", DynValue.NewTable(results));
            return DynValue.NewTable(panel);
        }

        private static DynValue Select(Table row)
        {
            if (row == null) throw new InvalidOperationException("没有选中的自定义议题");
            int action = Cost(row, "action");
            int contribution = Cost(row, "contribution");
            string registered = null;
            string chapter = row.Get("chapter").String;
            if (!string.IsNullOrEmpty(chapter))
            {
                ModPackage package = ModOverlay.CurrentPackage;
                if (package == null || string.IsNullOrEmpty(package.GetLuaScript(chapter, I18n.StoryLocale)))
                    throw new InvalidOperationException("议题指向的作品章节不可用：" + chapter);
                registered = package.GetRegisteredScriptName(chapter);
            }

            var stats = PlayerStatManagerData.Instance.Stats;
            var actions = GameStatType.行動次數;
            var contributions = GameStatType.個人貢獻度;
            if (!CanAfford(action, contribution, stats.Get(actions).FinalValue, stats.Get(contributions).FinalValue))
                throw new InvalidOperationException("行动或贡献不足，无法选择此议题");
            // A vanilla menu can enable saving at its own entry checkpoint.
            // The newly selected chapter starts a new sequence after this spend.
            if (registered != null) StoryManager.Instance.ToggleSaveButton(false);
            if (action > 0) stats.Add(actions, -action);
            if (contribution > 0) stats.Add(contributions, -contribution);
            return registered == null ? DynValue.Nil : DynValue.NewString(registered);
        }

        private static int Cost(Table row, string key)
        {
            DynValue value = row.Get(key);
            if (value.Type != DataType.Number || !(value.Number >= 0 && value.Number <= int.MaxValue)
                || value.Number != Math.Floor(value.Number))
                throw new InvalidOperationException("议题消耗必须是非负整数");
            return (int)value.Number;
        }

        private static bool CanAfford(int action, int contribution, int actions, int contributions)
        {
            return (action == 0 || action > 0 && actions >= action)
                && (contribution == 0 || contribution > 0 && contributions >= contribution);
        }

        private static DynValue Unavailable(bool editingOriginal, string skin, string reason)
        {
            string message = "议题面板 " + skin + " 无法应用：" + reason;
            if (!editingOriginal) throw new InvalidOperationException(message);
            LuaManagerPatch.Log?.LogWarning(message + "，使用原版议题");
            return DynValue.Nil;
        }

        private static string HeadingKey(string skin)
        {
            return "MiddleMenu/" + (skin == "Door" ? "GoOut" : skin);
        }

        private static void SetHeading(CustomMenuDialog dialog, string skin, string title)
        {
            RestoreHeading(dialog);
            string key = HeadingKey(skin);
            foreach (var heading in dialog.GetComponentsInChildren<LeanLocalizedBehaviour>(true))
            {
                if (heading.TranslationName != key) continue;
                Headings.Add(dialog, (heading, key));
                heading.TranslationName = "Story/" + title;
                return;
            }
            LuaManagerPatch.Log?.LogWarning("找不到议题面板标题：" + key);
        }

        private static void RestoreHeading(CustomMenuDialog dialog)
        {
            if (!Headings.TryGetValue(dialog, out var heading)) return;
            Headings.Remove(dialog);
            if (heading.Label != null)
                heading.Label.TranslationName = heading.Key;
        }

        [HarmonyPatch(typeof(CustomMenuDialog), "OnDisable")]
        private static class RestoreHeadingPatch
        {
            private static void Postfix(CustomMenuDialog __instance)
            {
                RestoreHeading(__instance);
                ActivityMenuAppearance.Clear(__instance);
            }
        }
    }
}
