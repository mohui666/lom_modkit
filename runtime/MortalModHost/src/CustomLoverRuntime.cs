using System.Runtime.CompilerServices;
using HarmonyLib;
using Mortal.Core;
using UnityEngine;
using UnityEngine.UI;

namespace MortalModHost
{
    // PropertyStatPanel.UpdateData calls LoverInfoPanel.UpdateStatus. Its
    // SpriteCollectionData lookup returns null for unmapped values. A Unity
    // Image with no sprite still paints a white rectangle when enabled.
    [HarmonyPatch(typeof(LoverInfoPanel), nameof(LoverInfoPanel.UpdateStatus))]
    internal static class CustomLoverRuntime
    {
        private sealed class IconStyle
        {
            internal Color Color;
            internal bool Enabled;
            internal bool Aspect;
        }

        private static readonly ConditionalWeakTable<Image, IconStyle> Overrides =
            new ConditionalWeakTable<Image, IconStyle>();

        private static void Postfix(GameStat ____statData, Image ____icon, Text ____text)
        {
            var icon = ____icon;
            var label = ____text;
            if (icon == null || label == null || ____statData == null) return;
            // The original method has reloaded both the native sprite and text.
            if (Overrides.TryGetValue(icon, out var previous))
            {
                icon.color = previous.Color;
                icon.enabled = previous.Enabled;
                icon.preserveAspect = previous.Aspect;
                Overrides.Remove(icon);
                NameGlyphFallback.Apply(label);
            }
            if (icon.sprite != null || ModPlayModeSession.Selected == ModPlayModeKind.Original) return;
            int id = ____statData.FinalValue;
            if (id < 9 || id > 98 || SaveSystem.Instance == null
                || !ModSaveSlotPolicy.IsModSlot(SaveSystem.Instance.CurrentSlot)) return;

            ModPackage owner = null;
            UserContent actor = null;
            foreach (ModPackage package in CustomSocialRuntime.AllowedPackages())
            foreach (UserContent content in package.UserContents.Values)
            {
                if (content.LoverId != id) continue;
                if (actor != null)
                {
                    // A numeric game stat cannot disambiguate two active addons.
                    Show(icon, label, null, I18n.T("social.conflict"), false);
                    return;
                }
                owner = package;
                actor = content;
            }
            if (actor == null)
            {
                Show(icon, label, null, I18n.T("social.unbound"), false);
                return;
            }
            bool known = CustomProfileRuntime.Known(owner, actor);
            string name = "？？？";
            if (known && !PersistentModState.TryGetCharacterName(owner, CustomProfileRuntime.Reference(actor), out name))
                name = actor.Name;
            Show(icon, label, CustomAffinityRuntime.Avatar(actor), name, known);
        }

        private static void Show(Image icon, Text label, Sprite sprite, string name, bool known)
        {
            Overrides.Add(icon, new IconStyle
            {
                Color = icon.color, Enabled = icon.enabled, Aspect = icon.preserveAspect
            });
            icon.sprite = sprite;
            icon.enabled = sprite != null;
            icon.preserveAspect = true;
            icon.color = known ? Color.white : Color.black;
            label.text = name;
            NameGlyphFallback.Apply(label);
        }
    }
}
