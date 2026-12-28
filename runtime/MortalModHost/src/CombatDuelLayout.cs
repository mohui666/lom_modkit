using System;
using System.Collections;
using System.Collections.Generic;
using System.Reflection;
using HarmonyLib;
using Mortal.Combat;
using UnityEngine;

namespace MortalModHost
{
    // Keep the scene's action controllers, targeting, input and victory rules.
    // The NPC artwork is authored for the right slot. A parent transform turns
    // the artwork without changing the animated transforms or mirroring the HUD.
    internal static class CombatDuelLayout
    {
        private static readonly FieldInfo Origin =
            AccessTools.Field(typeof(CombatActionController), "_originPosition");
        private static readonly FieldInfo RightPosition =
            AccessTools.Field(typeof(CombatCharacterController), "_rightPosition");

        internal static bool IsPlayer(CombatCharacterController character)
        {
            if (!GameplaySession.HasSelectedCombatPlayer || character == null) return false;
            CombatManager manager = CombatManager.Instance;
            CombatActionController action = manager != null ? manager.PlayerAction : null;
            return action != null && action.Character == character && action.Stat != null
                && CombatRuntimeLevelPatch.OwnsPlayer(action.Stat.Data);
        }

        internal static void Attach(CombatManager manager)
        {
            if (!IsPlayer(manager.PlayerAction.Character)) return;
            Place(manager.PlayerAction, true);
            Place(manager.EnemyAction, false);
        }

        private static bool FacesRight(string id)
        {
            ContentRef parsed;
            string error;
            UserContent content;
            ModPackage package = ModOverlay.CurrentPackage;
            return CombatCharacterPolicy.IsUserCharacter(id)
                && ContentRef.TryParse(id, out parsed, out error) && package != null
                && package.TryGetUserContent(parsed.ContentId, out content) && content != null
                && string.Equals(content.ArtFacing, "right", StringComparison.OrdinalIgnoreCase);
        }

        private static void Place(CombatActionController action, bool player)
        {
            CombatCharacterController character = action.Character;
            if (character == null || Origin == null || RightPosition == null) return;
            Transform model = character.transform;
            var frame = new GameObject("LOM_DuelFacing").transform;
            frame.SetParent(model.parent, false);
            model.SetParent(frame, true);

            Vector3 entryOffset = action.transform.position - (Vector3)Origin.GetValue(action);
            Vector3 anchor = player ? new Vector3(35f, 10f, 116f) : new Vector3(100f, 10f, 160f);
            Origin.SetValue(action, anchor);
            RightPosition.SetValue(character, !player);
            action.transform.position = anchor + entryOffset;

            string id = GameplaySession.ConfigString(player ? "player_character" : "character").Trim();
            bool flip = FacesRight(id) != player;
            // Enemy_Base uses 100 pixels/unit with a 9x stage parent. The hero
            // slot normally holds a model at 1x. Leave authored sprite fits alone.
            float unit = 9f / Mathf.Max(0.001f, Mathf.Abs(frame.lossyScale.y));
            frame.localScale = new Vector3(flip ? -unit : unit, unit, 1f);
            if (player)
                foreach (SpriteRenderer sprite in frame.GetComponentsInChildren<SpriteRenderer>(true))
                    sprite.sortingOrder += 10;
        }
    }

    [HarmonyPatch(typeof(CombatCharacterController), "get_RightDirection")]
    internal static class CombatDuelFacingPatch
    {
        private static void Postfix(CombatCharacterController __instance, ref bool __result)
        {
            if (CombatDuelLayout.IsPlayer(__instance)) __result = true;
        }
    }

    // CreateIndexWeaponVFX always plays the NPC particle towards the left.
    // Draw the weapon's own flash between the actual sockets, without loading
    // a player model or changing the original hit timing or damage calculation.
    [HarmonyPatch(typeof(CombatCharacterController), "CreateIndexWeaponVFX")]
    internal static class CombatDuelProjectilePatch
    {
        private static bool Prefix(CombatCharacterController __instance, int __0,
            List<CombatVFXItem> ____weaponEffectItem)
        {
            if (!CombatDuelLayout.IsPlayer(__instance)) return true;
            CombatManager manager = CombatManager.Instance;
            CombatCharacterController target = manager.EnemyAction.Character;
            if (!target || !target.HitPoint || !__instance.WeaponPoint) return true;
            if (____weaponEffectItem == null || __0 < 0 || __0 >= ____weaponEffectItem.Count) return true;
            GameObject prefab = ____weaponEffectItem[__0].Prefab;
            var source = prefab ? prefab.GetComponent<ParticleSystemRenderer>() : null;
            if (!source || !source.sharedMaterial) return true;
            manager.StartCoroutine(Fly(source.sharedMaterial,
                __instance.WeaponPoint.position, target.HitPoint.position));
            return false;
        }

        private static IEnumerator Fly(Material flash, Vector3 start, Vector3 hit)
        {
            var dart = new GameObject("LOM_DuelProjectile");
            dart.transform.position = start;
            var streak = dart.AddComponent<LineRenderer>();
            streak.sharedMaterial = flash;
            streak.sortingOrder = 120;
            streak.useWorldSpace = true;
            streak.positionCount = 2;
            streak.startWidth = 0.15f;
            streak.endWidth = 1.3f;
            const float flight = 0.10f;
            const float tail = 0.065f;
            float launch = Time.time;
            UnityEngine.Object.Destroy(dart, flight + tail);
            while (dart)
            {
                float elapsed = Time.time - launch;
                dart.transform.position = Vector3.Lerp(start, hit, elapsed / flight);
                streak.SetPosition(0, Vector3.Lerp(start, hit, (elapsed - tail) / flight));
                streak.SetPosition(1, dart.transform.position);
                yield return null;
            }
        }
    }
}
