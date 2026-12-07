using System;
using System.Collections.Generic;
using System.Reflection;
using BepInEx.Logging;
using HarmonyLib;
using Mortal.Core;
using UnityEngine;
using UnityEngine.UI;

namespace MortalModHost
{
    internal static class LegendTextRuntime
    {
        internal static ManualLogSource Log;
        // Restore the original interactable state when this ending closes.
        private static readonly Dictionary<Button, bool> ProtectedSlots = new Dictionary<Button, bool>();
        internal static bool SavingCustomEnding { get; set; }

        internal static void Record(ModPackage package, string chapter, string step, string body)
        {
            if (package == null) throw new InvalidOperationException("当前没有演出中的 MOD");
            LegendText.Record(PlayerStatManagerData.Instance?.StoryKeyList, package.Id, chapter, step, body);
        }

        internal static bool HasRecordedText => LegendText.HasEntries(PlayerStatManagerData.Instance?.StoryKeyList);

        internal static bool IsOfficialSlot(LegendSave archive)
        {
            return archive != null && !LegendText.TryEndingTitle(archive.EndKey, out _);
        }

        internal static void ProtectSlot(Button button)
        {
            if (button == null || ProtectedSlots.ContainsKey(button)) return;
            ProtectedSlots.Add(button, button.interactable);
            button.interactable = false;
        }

        internal static void RestoreSlot(Button button)
        {
            if (button == null || !ProtectedSlots.TryGetValue(button, out bool interactable)) return;
            button.interactable = interactable;
            ProtectedSlots.Remove(button);
        }

        internal static void EndSavePanel()
        {
            SavingCustomEnding = false;
            foreach (var entry in ProtectedSlots)
                if (entry.Key != null) entry.Key.interactable = entry.Value;
            ProtectedSlots.Clear();
        }

        internal static void ShowCustomSlot(int slot, GameObject details, Image picture, Text name, Text time)
        {
            if (slot <= 0 || details == null || details.activeSelf) return;
            LegendSave archive = SaveSystem.Instance.GetLegendSaveData(slot);
            string title;
            if (archive == null || !LegendText.TryEndingTitle(archive.EndKey, out title)) return;
            picture.sprite = LibrarySystem.Instance.EndGame.Get(EndGamePanelOverlayPatch.PlaceholderEndingKey)?.Picture;
            name.text = title;
            time.text = new DateTime(archive.TimeTick).ToString("yyyy/MM/dd HH:mm");
            details.SetActive(true);
        }
    }

    // The live record, saved record and native export all request the same key.
    [HarmonyPatch(typeof(LeanLocalizationResolver), nameof(LeanLocalizationResolver.GetString))]
    internal static class CustomLegendTextPatch
    {
        private static bool Prefix(string key, ref string __result)
        {
            string value;
            if (!LegendText.TryLocalizedText(key, out value)) return true;
            __result = value;
            return false;
        }
    }

    [HarmonyPatch(typeof(EndGamePanel), nameof(EndGamePanel.OnSaveLegendPanelOpen))]
    internal static class CustomLegendSavePanelPatch
    {
        private static readonly FieldInfo LegacySlots = typeof(EndGamePanel).GetField(
            "_saveSlots", BindingFlags.Instance | BindingFlags.NonPublic);

        private static void Prefix(EndGamePanel __instance)
        {
            // Newer builds refresh each page through LegendSlotPager.SetPage.
            if (!LegendTextRuntime.SavingCustomEnding ||
                !(LegacySlots?.GetValue(__instance) is SaveLegendSlotPanel[] slots)) return;
            foreach (SaveLegendSlotPanel slot in slots)
                slot?.Setup();
        }
    }

    [HarmonyPatch(typeof(SaveLegendSlotPanel), nameof(SaveLegendSlotPanel.Setup))]
    internal static class ProtectOfficialLegendSlotPatch
    {
        // The pager can reuse the same button for a different absolute slot.
        private static void Prefix(Button ____button) => LegendTextRuntime.RestoreSlot(____button);

        private static void Postfix(LegendSave ____currentData, Button ____button)
        {
            if (LegendTextRuntime.SavingCustomEnding && LegendTextRuntime.IsOfficialSlot(____currentData))
                LegendTextRuntime.ProtectSlot(____button);
        }
    }

    [HarmonyPatch(typeof(SaveSystem), nameof(SaveSystem.SaveLegendData))]
    internal static class ProtectOfficialLegendFilePatch
    {
        private static bool Prefix(SaveSystem __instance, int slot, string endKey)
        {
            if (!LegendText.TryEndingTitle(endKey, out _)) return true;
            if (!LegendTextRuntime.IsOfficialSlot(__instance.GetLegendSaveData(slot))) return true;
            LegendTextRuntime.Log?.LogWarning("MOD 传奇未写入原版档位 " + slot);
            return false;
        }
    }

    [HarmonyPatch(typeof(LibraryPanel), nameof(LibraryPanel.OnLegendSlotClickHandler))]
    internal static class CustomLegendDetailsPatch
    {
        private static void Postfix(int slot, GameObject ____legendDetailObj, Image ____legendDetailPicture,
            Text ____legendDetaillName, Text ____legendDetailTime)
        {
            LegendTextRuntime.ShowCustomSlot(slot, ____legendDetailObj, ____legendDetailPicture,
                ____legendDetaillName, ____legendDetailTime);
        }
    }

    [HarmonyPatch(typeof(EndGamePanel), nameof(EndGamePanel.OnHoverHandler))]
    internal static class CustomLegendSaveDetailsPatch
    {
        private static void Postfix(int slot, GameObject ____detailObj, Image ____detailImage,
            Text ____detailNameText, Text ____detailTimeText)
        {
            if (LegendTextRuntime.SavingCustomEnding)
                LegendTextRuntime.ShowCustomSlot(slot, ____detailObj, ____detailImage, ____detailNameText, ____detailTimeText);
        }
    }
}
