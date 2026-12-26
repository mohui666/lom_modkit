using System;
using System.Collections.Generic;
using System.Linq;
using HarmonyLib;
using Mortal.Core;
using Mortal.Story;
using UnityEngine;
using UObject = UnityEngine.Object;

namespace MortalModHost
{
    // Only unlocked clones live here. The two original upgrade collections and
    // their progression graphs never acquire a reference to a MOD asset.
    internal static class DevelopmentProjects
    {
        private sealed class Entry
        {
            internal UpgradeItemData Item, Source;
            internal bool Alchemy;
            internal bool Visible = true;
            internal string Name, Description, From, ExtensionId;
            internal int RequiredLevel;
            internal int? Refund;
            internal DevelopmentContext Context;
            internal List<KeyValuePair<GameStatType, int>>[] Effects;
            internal Texture2D Texture;
            internal Sprite Icon;

            internal void Dispose()
            {
                if (Item != null) UObject.Destroy(Item);
                if (Icon != null) UObject.Destroy(Icon);
                if (Texture != null) UObject.Destroy(Texture);
            }

            internal void Invoke(string callback,Action<DevelopmentExtension> call,
                object input = null,Func<string> output = null)
            {
                var ext = DevelopmentApi.Find(ExtensionId);
                if (ext == null) return;
                long start = DevDebugSession.WatchingExtensions ? System.Diagnostics.Stopwatch.GetTimestamp() : 0;
                Exception failure = null;
                try { call(ext); }
                catch (Exception ex)
                {
                    failure = ex;
                    Debug.LogError("开发扩展 " + ExtensionId + " 执行失败：" + ex);
                }
                finally
                {
                    if (start != 0)
                        DevDebugSession.Extension(Context,ExtensionId,callback,
                            input?.ToString(),failure == null ? output?.Invoke() : null,failure,
                            System.Diagnostics.Stopwatch.GetTimestamp()-start);
                }
            }
        }
        private static readonly Dictionary<string,Entry> Items = new Dictionary<string,Entry>();
        private static string Prefix(ModPackage p) => "LOMDEV_" + p.Id.Length + "_" + p.Id + "_";
        private static string Field(Dictionary<string,object> row, string name)
            => row.TryGetValue(name, out var value) ? value as string ?? "" : "";

        internal static void Clear()
        {
            foreach (var entry in Items.Values) entry.Dispose();
            Items.Clear();
        }

        private static void BuildLevels(Entry e, List<object> levels, int points)
        {
            int count = levels != null && levels.Count > 0 ? levels.Count : 1;
            var data = new UpgradeItemLevel[count];
            e.Effects = new List<KeyValuePair<GameStatType,int>>[count];
            for (int i = 0; i < count; i++)
            {
                var row = levels == null || levels.Count == 0 ? null : (Dictionary<string,object>)levels[i];
                var cost = row == null ? points : Convert.ToInt32(row["points"]);
                if (cost <= 0) throw new ArgumentException("开发等级点数必须为正数");
                var level = data[i] = new UpgradeItemLevel();
                var t = Traverse.Create(level);
                t.Field("_levelPoints").SetValue(cost);
                t.Field("_flagModify").SetValue(new FlagModifyStat[0]);
                t.Field("_talents").SetValue(new PlayerTalentData[0]);
                var effects = e.Effects[i] = new List<KeyValuePair<GameStatType,int>>();
                if (row == null || !row.TryGetValue("stats", out var values)) continue;
                foreach (Dictionary<string,object> stat in (List<object>)values)
                {
                    GameStatType type;
                    if (!OBB.Framework.Utils.EnumUtils.TryParseByStringValue(Field(stat,"key"), out type)
                        || PlayerStatManagerData.Instance.Stats.Get(type) == null)
                        throw new ArgumentException("找不到开发属性：" + Field(stat, "key"));
                    effects.Add(new KeyValuePair<GameStatType,int>(type, Convert.ToInt32(stat["delta"])));
                }
            }
            Traverse.Create(e.Item).Field("_upgradeLevels").SetValue(data);
        }

        private static void SetIcon(Entry e, ModPackage mod, string raw)
        {
            if (raw.Length == 0) return;
            if (!ContentRef.TryParse(raw, out var reference, out var error)
                || !mod.TryGetUserContent(reference.ContentId, out var content)
                || content.Type != "image" || content.Bytes == null)
                throw new ArgumentException("找不到开发项目图标：" + raw);
            e.Texture = new Texture2D(2, 2, TextureFormat.RGBA32, false);
            if (!GifImageRuntime.Load(e.Texture, content.Bytes, resource: content.Id)) throw new ArgumentException("开发项目图标解码失败：" + raw);
            e.Icon = Sprite.Create(e.Texture, new Rect(0, 0, e.Texture.width, e.Texture.height), new Vector2(.5f,.5f), 100);
            Traverse.Create(e.Item).Field("_icon").SetValue(e.Icon);
        }

        internal static void Unlock(ModPackage mod, string id) => Create(mod, id, false);

        private static void Create(ModPackage mod, string id, bool restoring)
        {
            if (mod == null || mod.DevelopmentProjects == null ||
                !mod.DevelopmentProjects.TryGetValue(id, out var raw) || !(raw is Dictionary<string,object> row))
                throw new ArgumentException("未找到开发项目，请重新导出作品：" + id);
            string key = Prefix(mod) + id;
            if (Items.ContainsKey(key)) return;
            var template = (string)row["template"];
            bool fresh = template.StartsWith("new_", StringComparison.Ordinal);
            string sourceKey = fresh ? template.Substring(4) + "_01" : template;
            var source = PlayerStatManagerData.Instance.GetUpgradeItemByKey(sourceKey);
            if (source == null || sourceKey.StartsWith("LOMDEV_", StringComparison.Ordinal))
                throw new ArgumentException("找不到开发类别或原型：" + template);
            int points = Convert.ToInt32(row["points"]), money = Convert.ToInt32(row["money"]),
                sect = Convert.ToInt32(row["sect"]);
            var from = Field(row,"from_project");
            var entry = new Entry {
                Source = source, Name = (string)row["name"], Description = Field(row,"description"),
                Alchemy = source.ItemType == UpgradeItemType.煉丹 || source.ItemType == UpgradeItemType.毒術,
                ExtensionId = Field(row,"extension"),
                Visible = !row.TryGetValue("enabled", out var visible) || !(visible is bool show) || show,
                From = mod.DevelopmentProjects.ContainsKey(from) ? Prefix(mod) + from : from,
                RequiredLevel = row.TryGetValue("required_level", out var levelValue) ? Convert.ToInt32(levelValue) : 0,
                Refund = row.TryGetValue("refund_percent", out var ratio) ? Convert.ToInt32(ratio) : (int?)null
            };
            if (points < 1 || money < 0 || sect < 1 || entry.RequiredLevel < 0 || entry.Refund < 0 || entry.Refund > 100)
                throw new ArgumentException("开发项目参数错误：" + id);
            var copy = entry.Item = fresh ? ScriptableObject.CreateInstance<UpgradeItemData>() : UObject.Instantiate(source);
            try
            {
                copy.name = key;
                var t = Traverse.Create(copy);
                t.Field("_key").SetValue(key);
                t.Field("_costMoney").SetValue(money);
                t.Field("_requiredSectlevel").SetValue(sect);
                if (fresh)
                {
                    t.Field("_itemType").SetValue(source.ItemType);
                    t.Field("_icon").SetValue(source.Icon);
                    t.Field("_combatRelationItem").SetValue(new UpgradeRelationItem[0]);
                    t.Field("_battleRelationItem").SetValue(new UpgradeRelationItem[0]);
                    t.Field("_evolutionItems").SetValue(new UpgradeDevelopItem[0]);
                    t.Field("_itemModify").SetValue(new UpgradeItemModify[0]);
                }
                if (row.TryGetValue("reset_max", out var reset)) t.Field("_resetWhenMaxLevel").SetValue((bool)reset);
                var levels = row.TryGetValue("levels", out var rows) ? rows as List<object> : null;
                if (fresh || levels != null && levels.Count > 0) BuildLevels(entry, levels, points);
                else foreach (var level in copy.UpgradeLevels) Traverse.Create(level).Field("_levelPoints").SetValue(points);
                SetIcon(entry, mod, Field(row,"icon"));
                copy.Reset();
                copy.SetAlreadyDevelop(true);
                entry.Context = new DevelopmentContext { ModId = mod.Id, ProjectId = id, Item = copy, Arguments = Field(row,"args") };
                Items.Add(key, entry);
            }
            catch { entry.Dispose(); throw; }
            entry.Invoke("OnCreated",ext => ext.OnCreated(entry.Context, restoring),restoring);
            var missing = entry.ExtensionId.Length > 0 && DevelopmentApi.Find(entry.ExtensionId) == null;
            if (missing) Debug.LogWarning("开发项目缺少 C# 插件：" + entry.ExtensionId);
            if (restoring) return;
            entry.Invoke("OnUnlocked",ext => ext.OnUnlocked(entry.Context));
            if (missing || row.TryGetValue("notify", out var notify) && notify is bool enabled && enabled)
            {
                var text = Field(row,"unlock_text");
                if (string.IsNullOrWhiteSpace(text)) text = "解锁开发项目：" + entry.Name;
                if (missing) text = entry.Name + " 需要安装开发扩展：" + entry.ExtensionId;
                if (StoryMainUI.Instance != null) StoryMainUI.Instance.DisplayMessageText(text);
                else Debug.Log("[MortalModHost] " + text);
            }
        }

        private static bool Find(UpgradeItemData item, out Entry e)
        {
            e = null;
            return item != null && item.Key != null && Items.TryGetValue(item.Key, out e) && ReferenceEquals(item,e.Item);
        }

        internal static void Adjust(UpgradeItemData item, ref int points)
        {
            if (!Find(item, out var e) || e.ExtensionId.Length == 0) return;
            int original = points, adjusted = points;
            e.Invoke("AdjustPoints",ext => adjusted = ext.AdjustPoints(e.Context,original),original,() => adjusted.ToString());
            adjusted = Math.Max(0,adjusted);
            points = Math.Min(adjusted, int.MaxValue - Math.Max(item.CurrentPoints,0));
        }

        internal static void Upgraded(UpgradeItemData item)
        {
            if (!Find(item, out var e)) return;
            int level = item.CurrentLevel;
            if (e.Effects != null && level > 0 && level <= e.Effects.Length)
                foreach (var effect in e.Effects[level-1])
                    PlayerStatManagerData.Instance.Stats.Add(effect.Key,effect.Value);
            e.Invoke("OnLevelUp",ext => ext.OnLevelUp(e.Context,level),level);
        }

        internal static void Selected(string key)
        {
            if (key != null && Items.TryGetValue(key, out var e)) e.Invoke("OnSelected",ext => ext.OnSelected(e.Context));
        }

        internal static void Loaded()
        {
            foreach (var e in Items.Values.ToArray()) e.Invoke("OnRestored",ext => ext.OnRestored(e.Context));
        }

        internal static int RefundPoints(UpgradeItemData item, int original)
        {
            if (!Find(item, out var e) || !e.Refund.HasValue) return original;
            long points = item.CurrentPoints;
            for (int i = 0; i < item.CurrentLevel; i++) points += item.GetLevelPoints(i);
            return (int)Math.Min(int.MaxValue, Math.Round(points * (e.Refund.Value / 100.0)));
        }

        internal static int Required(UpgradeItemData item, int original)
            => Find(item,out var e) ? e.RequiredLevel : original;

        internal static bool Allowed(UpgradeItemData item)
        {
            if (!Find(item, out var e) || e.ExtensionId.Length == 0) return true;
            bool allowed = false;
            e.Invoke("CanDevelop",ext => allowed = ext.CanDevelop(e.Context),null,() => allowed.ToString());
            return allowed;
        }

        internal static void Restore(string key)
        {
            if (key == null || !key.StartsWith("LOMDEV_", StringComparison.Ordinal) ||
                Items.ContainsKey(key) || Plugin.LoadedMods == null) return;
            foreach (var p in Plugin.LoadedMods)
            {
                if (!ModPlayModeSession.Allows(p) || !key.StartsWith(Prefix(p), StringComparison.Ordinal)) continue;
                Create(p, key.Substring(Prefix(p).Length), true);
                return;
            }
        }

        internal static void ClampProgress(string key, ref int level, ref int point)
        {
            if (key == null || !Items.TryGetValue(key, out var e)) return;
            level = Math.Max(-1, Math.Min(level, e.Item.LevelCounts));
            point = level < 0 || level == e.Item.LevelCounts ? 0 :
                Math.Max(0, Math.Min(point, e.Item.GetLevelPoints(level) - 1));
        }

        internal static UpgradeItemData Lookup(string key, UpgradeItemCollectionData collection)
        {
            if (key == null || !Items.TryGetValue(key, out var e)) return null;
            var expected = Traverse.Create(PlayerStatManagerData.Instance)
                .Field(e.Alchemy ? "_poisonUpgradeItems" : "_weaponUpgradeItems").GetValue<UpgradeItemCollectionData>();
            return expected == collection ? e.Item : null;
        }

        private static UpgradeDevelopItem Option(UpgradeItemData target)
        {
            var option = new UpgradeDevelopItem();
            var t = Traverse.Create(option);
            t.Field("_nextItem").SetValue(target);
            var conditions = AccessTools.Field(typeof(UpgradeDevelopItem), "_conditions");
            conditions.SetValue(option, Array.CreateInstance(conditions.FieldType.GetElementType(), 0));
            return option;
        }

        internal static void Append(UpgradeItemData current, ref List<UpgradeDevelopItem> options)
        {
            if (Items.Count == 0 || options == null) return;
            var list = new List<UpgradeDevelopItem>(options);
            foreach (var e in Items.Values)
            {
                if (e.Item.ItemType != current.ItemType) continue;
                // Visibility affects only new choices. Preserve the return option for
                // a currently equipped project that was hidden since the last save.
                bool selected = e.Item == current;
                if (!selected && (!e.Visible || (e.From.Length > 0 && e.From != current.Key))) continue;
                var next = selected ? e.Source : e.Item;
                if (!list.Any(o => o.NextItem == next)) list.Add(Option(next));
            }
            options = list;
        }

        internal static bool Text(string key, out string text)
        {
            text = null;
            if (key == null || !key.StartsWith("Equip/", StringComparison.Ordinal)) return false;
            if (!Items.TryGetValue(key.Substring(key.LastIndexOf('/') + 1), out var e)) return false;
            if (key == e.Item.GetDescKey()) text = e.Description;
            else if (key == e.Item.GetNameKey() || key == e.Item.GetTitleKey()) text = e.Name;
            return text != null;
        }

        internal static void Save(GameSave data)
        {
            foreach (var e in Items.Values)
            {
                var list = e.Alchemy ? data.PoisonUpgradeItem : data.WeaponUpgradeItem;
                list.RemoveAll(x => x.Key == e.Item.Key);
                list.Add(new UpgradeItemSave { Key = e.Item.Key, CurrentLevel = e.Item.CurrentLevel,
                    CurrentPoints = e.Item.CurrentPoints, AlreadyDevelop = e.Item.AlreadyDevelop });
            }
        }
    }

    [HarmonyPatch(typeof(PlayerStatManagerData), "ResetData")]
    internal static class DevelopmentResetPatch { private static void Prefix() => DevelopmentProjects.Clear(); }

    [HarmonyPatch(typeof(PlayerStatManagerData), "Save")]
    internal static class DevelopmentSavePatch
    {
        private static void Postfix(GameSave gameSave) => DevelopmentProjects.Save(gameSave);
    }

    [HarmonyPatch(typeof(UpgradeItemCollectionData), "Set")]
    internal static class DevelopmentLoadPatch
    {
        private static void Prefix(string key, ref int level, ref int point)
        {
            DevelopmentProjects.Restore(key);
            DevelopmentProjects.ClampProgress(key,ref level,ref point);
        }
    }

    [HarmonyPatch(typeof(UpgradeItemCollectionData), "Get")]
    internal static class DevelopmentGetPatch
    {
        private static void Postfix(UpgradeItemCollectionData __instance, string key, ref UpgradeItemData __result)
        {
            if (__result == null) __result = DevelopmentProjects.Lookup(key, __instance);
        }
    }

    [HarmonyPatch(typeof(UpgradeItemData), "GetCurrentEvolutionItems")]
    internal static class DevelopmentOptionsPatch
    {
        private static void Postfix(UpgradeItemData __instance, ref List<UpgradeDevelopItem> __result)
            => DevelopmentProjects.Append(__instance, ref __result);
    }

    [HarmonyPatch(typeof(UpgradeItemData), "GetTotalReturnCostPoints")]
    internal static class DevelopmentRefundPatch
    {
        private static void Postfix(UpgradeItemData __instance, ref int __result)
            => __result = DevelopmentProjects.RefundPoints(__instance, __result);
    }

    [HarmonyPatch(typeof(UpgradeItemData), "Upgrade")]
    internal static class DevelopmentUpgradePatch
    {
        private static void Prefix(UpgradeItemData __instance, ref int points)
            => DevelopmentProjects.Adjust(__instance, ref points);
        private static void Postfix(UpgradeItemData __instance, bool __result)
        {
            if (__result) DevelopmentProjects.Upgraded(__instance);
        }
    }

    [HarmonyPatch(typeof(UpgradeDevelopItem), "RequiredLevel", MethodType.Getter)]
    internal static class DevelopmentRequirementPatch
    {
        private static void Postfix(UpgradeDevelopItem __instance, ref int __result)
            => __result = DevelopmentProjects.Required(__instance.NextItem, __result);
    }

    [HarmonyPatch(typeof(UpgradeDevelopItem), "CheckConditions")]
    internal static class DevelopmentConditionPatch
    {
        private static void Postfix(UpgradeDevelopItem __instance, ref bool __result)
        {
            if (__result) __result = DevelopmentProjects.Allowed(__instance.NextItem);
        }
    }

    [HarmonyPatch(typeof(PlayerStatManagerData), "SetCurrentUpgradeItem")]
    internal static class DevelopmentSelectedPatch
    {
        private static void Postfix(string key) => DevelopmentProjects.Selected(key);
    }

    [HarmonyPatch(typeof(PlayerStatManagerData), "Load")]
    internal static class DevelopmentRestoredPatch
    {
        private static void Postfix() => DevelopmentProjects.Loaded();
    }
}
