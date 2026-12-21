using System;
using System.Collections.Generic;
using System.Reflection;
using BepInEx.Logging;
using HarmonyLib;
using Mortal.Core;
using Mortal.Story;
using UnityEngine;
using UnityEngine.UI;

namespace MortalModHost
{
    /// <summary>
    /// One author-configured roll rendered by the original DiceMenuDialog. The
    /// sentinel key never reaches the original checkpoint collection.
    /// </summary>
    internal static class CustomDiceSession
    {
        [ThreadStatic] internal static bool RenderingText;
        internal const string CheckName = "__lom_mod_custom";
        private static readonly List<int> UpperBounds = new List<int>();
        private static int _maximum;
        private static readonly List<DiceCheckAddition> Details = new List<DiceCheckAddition>();
        private static string _header = "";
        internal static bool HasDetails { get; private set; }
        internal static bool Active { get; private set; }

        internal static int MeasureColumn(int sign, out int longest)
        {
            int count = 0;
            longest = 0;
            foreach (var item in Details)
            {
                if (item.Sign != sign) continue;
                count++;
                longest = Math.Max(longest, Math.Max(item.Name.Length, item.Status.Length));
            }
            return count;
        }

        internal static bool IsLiteral(string key)
        {
            if (!Active || !RenderingText) return false;
            if (key == _header) return true;
            foreach (var item in Details)
                if (key == item.Name || key == item.Status) return true;
            return false;
        }

        internal static DiceCheckAddition Addition(int bonus, string name, string status)
        {
            if (bonus < -9999 || bonus > 9999)
                throw new ArgumentOutOfRangeException("bonus");
            return new DiceCheckAddition
            {
                Name = string.IsNullOrEmpty(name) ? "加值" : name,
                Status = status ?? "",
                Value = bonus,
                Sign = bonus > 0 ? 1 : -1
            };
        }

        internal static void Prepare(
            VanillaImportSource source, int maximum, string header, string encodedBounds, int bonus,
            string bonusName, string bonusStatus)
        {
            Prepare(source, maximum, header, encodedBounds, new[] { Addition(bonus, bonusName, bonusStatus) }, false);
        }

        internal static void Prepare(VanillaImportSource source, int maximum, string header, string encodedBounds,
            IList<DiceCheckAddition> details, bool dynamic)
        {
            Clear();
            // LuaManager.SetCurrentStoryScript restores the original chapter name
            // during an import. Only the verified source bound to this Lua closure
            // may open a custom roll under that name.
            if (!DiceModSupport.IsModStoryActive() && !ModPlayModeSession.AllowsImportedDice(
                ModOverlay.CurrentPackage, source, PlayerStatManagerData.Instance?.CurrentStoryScript,
                ModDisclosure.Active && !ModDisclosure.OriginalContent ? ModDisclosure.ModId : null))
                throw new InvalidOperationException("自定义骰子只能在 MOD 剧情会话中使用");
            if (maximum < 1 || maximum > 9999)
                throw new ArgumentOutOfRangeException("maximum");
            if (string.IsNullOrWhiteSpace(header) || header.Length > 80)
                throw new ArgumentException("骰子标题必须是 1~80 字符");
            if (details.Count == 0 || details.Count > 8)
                throw new ArgumentException("骰子需要 1~8 项加减值");
            int bonus = details[0].Value;
            var parsed = new List<int>();
            string[] pieces = (encodedBounds ?? "").Split(',');
            if (pieces.Length < 1 || pieces.Length > 3)
                throw new ArgumentException("骰子必须有 2~4 个结果分段");
            int previous = int.MinValue;
            foreach (string piece in pieces)
            {
                int value;
                if (!int.TryParse(piece, out value) || value <= previous)
                    throw new ArgumentException("骰子结果上限必须是严格递增的整数");
                // Conditional entries can make a band impossible for *this* player.
                // Keep the author's thresholds, even when no condition matched.
                if (!dynamic && (value < bonus || value >= maximum + bonus))
                    throw new ArgumentException("骰子结果上限超出可投出的总点数，或使后一档不可到达");
                parsed.Add(value);
                previous = value;
            }
            UpperBounds.Clear();
            UpperBounds.AddRange(parsed);
            _maximum = maximum;
            _header = header;
            HasDetails = dynamic;
            foreach (var item in details)
                if (item.Value != 0) Details.Add(item);
            Active = true;
        }

        internal static bool TryEvaluate(string checkName, int random, out DiceCheckResult result)
        {
            result = null;
            if (!Active || !string.Equals(checkName, CheckName, StringComparison.Ordinal))
                return false;
            if (random < -50 || random > Math.Max(150, _maximum))
                throw new InvalidOperationException("原版骰子返回了越界点数");
            result = new DiceCheckResult(random) { Header = _header };
            result.Additions.AddRange(Details);
            int total = result.ResultCount;
            int selection = UpperBounds.Count + 1;
            for (int index = 0; index < UpperBounds.Count; index++)
            {
                if (total <= UpperBounds[index])
                {
                    selection = index + 1;
                    break;
                }
            }
            result.Result = selection;
            return true;
        }

        internal static void Clear()
        {
            Active = false;
            _maximum = 0;
            _header = "";
            HasDetails = false;
            Details.Clear();
            UpperBounds.Clear();
        }
    }

    [HarmonyPatch]
    internal static class CustomDiceTextScopePatch
    {
        private static IEnumerable<MethodBase> TargetMethods()
        {
            yield return AccessTools.Method(typeof(DiceHeader), "Setup", new[] { typeof(string) });
            yield return AccessTools.Method(typeof(DiceMenuDialog), "UpdateAddition");
        }

        private static void Prefix(out bool __state)
        {
            __state = CustomDiceSession.RenderingText;
            CustomDiceSession.RenderingText = true;
        }

        private static Exception Finalizer(Exception __exception, bool __state)
        {
            CustomDiceSession.RenderingText = __state;
            return __exception;
        }
    }

    // UpdateAddition instantiates one RollStatAddition per detail under the
    // appropriate column. Only adjust newly created rows, never the prefab or
    // the shared groups. Old rows may still await destruction this frame.
    [HarmonyPatch(typeof(DiceMenuDialog), "UpdateAddition")]
    internal static class DiceDetailRowPatch
    {
        private static void Postfix(Transform ____plusGroup, Transform ____minusGroup)
        {
            if (!CustomDiceSession.HasDetails || !CustomDiceSession.RenderingText) return;
            LayoutColumn(____plusGroup as RectTransform, 1);
            LayoutColumn(____minusGroup as RectTransform, -1);
        }

        private static void LayoutColumn(RectTransform column, int sign)
        {
            int longest;
            int count = CustomDiceSession.MeasureColumn(sign, out longest);
            if (count == 0 || column == null || column.childCount < count) return;
            int start = column.childCount - count;
            var layout = column.GetComponent<VerticalLayoutGroup>();
            float height = layout == null ? 0f : layout.spacing * (count - 1) + layout.padding.vertical;
            for (int i = start; i < column.childCount; i++)
            {
                var row = column.GetChild(i) as RectTransform;
                if (row == null) return;
                var addition = row.GetComponent<RollStatAddition>();
                if (addition == null) return;
                LayoutRow(addition, sign, longest);
                height += row.rect.height;
            }
            // VerticalLayoutGroup centers a short column, but pins overflow
            // to the top edge of the group. Leave more space above the rows
            // than below, so a full column clears the animated dice header.
            float shift = (height - column.rect.height) * .42f;
            if (shift <= 0f) return;
            for (int i = start; i < column.childCount; i++)
                foreach (Transform part in column.GetChild(i))
                    if (part is RectTransform rect) rect.anchoredPosition += new Vector2(0f, shift);
        }

        private static void LayoutRow(RollStatAddition addition, int sign, int longest)
        {
            Color tint = sign > 0 ? new Color32(255, 121, 112, 255) : new Color32(110, 190, 255, 255);
            var fields = Traverse.Create(addition);
            var title = fields.Field("_nameText").GetValue<Text>();
            var status = fields.Field("_statusText").GetValue<Text>();
            var value = fields.Field("_valueText").GetValue<Text>();
            var icon = fields.Field("_signImage").GetValue<Image>();
            if (title == null || status == null || value == null || icon == null) return;

            // The game's two labels start at the same x. Give each its own
            // line and expand away from the wheel, leaving the value animation
            // attached to the native Text. Only the freshly cloned row moves.
            var symbol = icon.rectTransform;
            var points = value.rectTransform;
            float left = symbol.anchoredPosition.x + symbol.rect.width + 8f;
            float right = points.anchoredPosition.x + points.rect.width;
            float numberWidth = Mathf.Max(points.rect.width, 56f);
            float normal = Mathf.Max(100f, right - left - numberWidth - 8f);
            var canvas = title.canvas == null ? null : title.canvas.rootCanvas.transform as RectTransform;
            float half = (canvas == null ? Screen.width : canvas.rect.width) * .5f;
            // Reserve the outer margin and the animated number on the right.
            float limit = Mathf.Clamp(half - 540f, normal, 460f);
            float width = Mathf.Clamp(longest * title.fontSize + 10f, normal, limit);
            if (sign > 0)
            {
                symbol.anchoredPosition -= new Vector2(width - normal, 0f);
                left -= width - normal;
            }
            // At a narrow aspect ratio, fitting 32 characters on a single
            // line makes them unreadable. Let the row grow before shrinking.
            float nameHeight = LabelHeight(title, width);
            float statusHeight = LabelHeight(status, width);
            var row = addition.transform as RectTransform;
            if (row != null)
            {
                float extra = Mathf.Max(0f, nameHeight + statusHeight - 52f);
                row.sizeDelta += new Vector2(0f, extra);
                symbol.anchoredPosition -= new Vector2(0f, extra * .5f);
            }
            SetLabel(title, left, statusHeight * .5f, width, nameHeight, tint);
            SetLabel(status, left, -nameHeight * .5f, width, statusHeight, tint);
            SetLabel(value, left + width + 8f, 0f, numberWidth, 34f, tint);
            value.alignment = TextAnchor.MiddleRight;
        }

        private static float LabelHeight(Text label, float width)
        {
            if (string.IsNullOrWhiteSpace(label.text)) return 0f;
            // Unity's best-fit mode shrinks unbroken CJK to a single line,
            // even if the Text rect has room for another. Split only the UI
            // copy and keep combined characters on the same line.
            if (label.text.Contains("\n")) return 52f;
            if (label.preferredWidth * .75f <= width) return 26f;
            int[] starts = System.Globalization.StringInfo.ParseCombiningCharacters(label.text);
            if (starts.Length < 2) return 26f;
            int middle = starts.Length / 2;
            int at = starts[middle];
            for (int i = 1; i <= starts.Length / 6; i++)
            {
                if (char.IsWhiteSpace(label.text, starts[middle - i])) { at = starts[middle - i]; break; }
                if (char.IsWhiteSpace(label.text, starts[middle + i])) { at = starts[middle + i]; break; }
            }
            label.text = label.text.Substring(0, at).TrimEnd() + "\n" + label.text.Substring(at).TrimStart();
            return 52f;
        }

        private static void SetLabel(Text label, float x, float y, float width, float height, Color color)
        {
            var rect = label.rectTransform;
            rect.anchoredPosition = new Vector2(x, y);
            rect.sizeDelta = new Vector2(width, height);
            label.alignment = TextAnchor.MiddleLeft;
            label.color = color;
            label.resizeTextForBestFit = true;
            label.resizeTextMinSize = Math.Min(9, label.fontSize);
            label.resizeTextMaxSize = label.fontSize;
        }
    }

    [HarmonyPatch(typeof(LeanLocalizationResolver), "GetString", new[] { typeof(string) })]
    internal static class CustomDiceLiteralTextPatch
    {
        private static bool Prefix(string key, ref string __result)
        {
            if (!CustomDiceSession.IsLiteral(key)) return true;
            __result = key;
            return false;
        }
    }

    [HarmonyPatch(typeof(CheckPointManager), "Dice",
        new Type[] { typeof(string), typeof(int) })]
    internal static class CustomDiceResultPatch
    {
        private static bool Prefix(string name, int random, ref DiceCheckResult __result)
        {
            DiceCheckResult result;
            if (!CustomDiceSession.TryEvaluate(name, random, out result)) return true;
            __result = result;
            return false;
        }
    }

    /// <summary>
    /// 契约 §6.16：mod 剧情中放开骰子范围修改（官方剧情完全不受影响）。
    /// 根因（ilspycmd 反编译核实）：
    /// <list type="number">
    /// <item>逆天：DiceMenuDialog.CheckRevolution()（private bool）需要
    ///   PlayerStatManagerData.AlphaTest 或 _useFatePoint 或
    ///   Stats.Get(GameStatType.命運).FinalValue &gt; 0。mod 新战役命运=0 → 没有逆天流程。
    ///   修法：NewGameDataPatch.Postfix 给 mod 新战役发 2 点命运。</item>
    /// <item>修改范围：ChangeDiceRange() 门是 NewGamePlus &amp;&amp; _rangeButton.gameObject.activeSelf；
    ///   _rangeButton 显示条件（CheckRevolution 为 true 后的循环里）是 NewGamePlus &amp;&amp;
    ///   LibrarySystem.Achievement.Get("30016").Count &gt; 0——二周目 + 成就 30016，mod 新战役都不满足。
    ///   修法：get_NewGamePlus prefix 在 mod 剧情中返 true；CheckRevolution postfix 在原返回 true 且
    ///   mod 剧情中时直接 _rangeButton.gameObject.SetActive(true)，绕开成就门槛（绝不在 mod 里
    ///   解锁官方成就 30016，避免污染官方存档宇宙）。</item>
    /// </list>
    /// </summary>
    internal static class DiceModSupport
    {
        /// <summary>
        /// 只在自定义轮盘存续期间扩展原有的 MOD 脚本判断，保留同章原版检定的规则。
        /// Instance 拿不到/异常一律按 false（不影响官方）。
        /// </summary>
        internal static bool IsModStoryActive()
        {
            try
            {
                if (CustomDiceSession.Active) return true;
                PlayerStatManagerData stat = PlayerStatManagerData.Instance;
                if (stat == null) return false;
                string script = stat.CurrentStoryScript;
                return script != null && script.StartsWith("MOD_", StringComparison.Ordinal);
            }
            catch
            {
                return false;
            }
        }
    }

    /// <summary>
    /// 只在 DiceMenuDialog.ChangeDiceRange 期间把 NewGamePlus 读成 true。
    /// 官方 ChangeDiceRange 用该 getter 决定能否换骰面；不改 _newGamePlus 字段，
    /// 也不影响存档和其它系统。
    /// </summary>
    [HarmonyPatch(typeof(PlayerStatManagerData), "get_NewGamePlus")]
    internal static class NewGamePlusPatch
    {
        internal static ManualLogSource Log;
        private static bool _spoofForDiceRange;

        internal static void AllowDiceRange(bool on)
        {
            _spoofForDiceRange = on;
        }

        private static bool Prefix(ref bool __result)
        {
            if (!_spoofForDiceRange) return true;
            __result = true;
            return false;
        }
    }

    [HarmonyPatch(typeof(DiceMenuDialog), "ChangeDiceRange")]
    internal static class DiceRangeNewGamePlusPatch
    {
        private static void Prefix()
        {
            if (DiceModSupport.IsModStoryActive())
                NewGamePlusPatch.AllowDiceRange(true);
        }

        private static void Postfix()
        {
            NewGamePlusPatch.AllowDiceRange(false);
        }
    }

    /// <summary>
    /// Harmony postfix：DiceMenuDialog.CheckRevolution()（private bool）。
    /// 原返回 true（命运>0 等，mod 新战役有 NewGameDataPatch 发的 2 点命运）且 mod 剧情中时，
    /// 把 _rangeButton（MenuToggleButton）gameObject.SetActive(true)——补上官方要求
    /// "二周目 + 成就 30016"才显示的按钮（mod 里不解锁官方成就，直接激活按钮）。
    /// 按钮激活发生在官方 CheckRevolution 调用点的 SetActive 判定之前，效果等同官方显示分支。
    /// </summary>
    [HarmonyPatch(typeof(DiceMenuDialog), "CheckRevolution")]
    internal static class DiceRevolutionPatch
    {
        /// <summary>日志通道，由 Plugin.Awake 注入。</summary>
        internal static ManualLogSource Log;

        private static void Postfix(DiceMenuDialog __instance, bool __result)
        {
            if (!__result || !DiceModSupport.IsModStoryActive()) return;
            try
            {
                MenuToggleButton button = Traverse.Create(__instance).Field("_rangeButton").GetValue<MenuToggleButton>();
                if (button != null)
                    button.gameObject.SetActive(true);
            }
            catch (Exception ex)
            {
                Log?.LogWarning("mod 剧情骰子范围按钮激活失败：" + ex.Message);
            }
        }
    }
}
