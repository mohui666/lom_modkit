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
            internal string Name, Description;
        }
        private static readonly Dictionary<string,Entry> Items = new Dictionary<string,Entry>();
        private static string Prefix(ModPackage p) => "LOMDEV_" + p.Id.Length + "_" + p.Id + "_";

        internal static void Clear()
        {
            foreach (var entry in Items.Values) if (entry.Item != null) UObject.Destroy(entry.Item);
            Items.Clear();
        }

        internal static void Unlock(ModPackage mod, string id)
        {
            if (mod == null || mod.DevelopmentProjects == null ||
                !mod.DevelopmentProjects.TryGetValue(id, out var raw) || !(raw is Dictionary<string,object> row))
                throw new ArgumentException("未找到开发项目，请重新导出作品：" + id);
            string key = Prefix(mod) + id;
            if (Items.ContainsKey(key)) return;
            var template = (string)row["template"];
            var source = PlayerStatManagerData.Instance.GetUpgradeItemByKey(template);
            if (source == null || template.StartsWith("LOMDEV_", StringComparison.Ordinal))
                throw new ArgumentException("找不到原版开发项目：" + template);
            int points = Convert.ToInt32(row["points"]), money = Convert.ToInt32(row["money"]),
                sect = Convert.ToInt32(row["sect"]);
            if (points < 1 || money < 0 || sect < 1) throw new ArgumentException("开发项目参数错误：" + id);
            var copy = UObject.Instantiate(source);
            try
            {
                copy.name = key;
                Traverse.Create(copy).Field("_key").SetValue(key);
                Traverse.Create(copy).Field("_costMoney").SetValue(money);
                Traverse.Create(copy).Field("_requiredSectlevel").SetValue(sect);
                foreach (var level in copy.UpgradeLevels)
                    Traverse.Create(level).Field("_levelPoints").SetValue(points);
                copy.Reset();
                copy.SetAlreadyDevelop(true);
                Items.Add(key, new Entry { Item = copy, Source = source,
                    Alchemy = template.StartsWith("Medi_", StringComparison.Ordinal) || template.StartsWith("Poison_", StringComparison.Ordinal),
                    Name = (string)row["name"], Description = row["description"] as string ?? "" });
            }
            catch { UObject.Destroy(copy); throw; }
        }

        internal static void Restore(string key)
        {
            if (key == null || !key.StartsWith("LOMDEV_", StringComparison.Ordinal) ||
                Items.ContainsKey(key) || Plugin.LoadedMods == null) return;
            foreach (var p in Plugin.LoadedMods)
            {
                if (!ModPlayModeSession.Allows(p) || !key.StartsWith(Prefix(p), StringComparison.Ordinal)) continue;
                Unlock(p, key.Substring(Prefix(p).Length));
                return;
            }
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
                var next = e.Item == current ? e.Source : e.Item;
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
        private static void Prefix(string key) => DevelopmentProjects.Restore(key);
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
}
