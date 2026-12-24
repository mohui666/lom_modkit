using System;
using System.Collections.Generic;
using System.Reflection;
using BepInEx.Logging;
using HarmonyLib;

namespace MortalModHost
{
    // Adapters register only after applying their compatibility work. A rule
    // must verify the live patches for this owner and return null on mismatch.
    internal static class CoffeeConflictReview
    {
        private static readonly List<Func<Patches, string, string>> Rules =
            new List<Func<Patches, string, string>>();
        private static ManualLogSource _log;

        internal static void Register(Assembly coffee, Version reviewed, Harmony harmony,
            ManualLogSource log, Func<Patches, string, string> rule)
        {
            if (coffee == null || coffee.GetName().Version != reviewed || Rules.Contains(rule)) return;
            if (Rules.Count == 0)
            {
                var detector = coffee.GetType("LOMAssistant.ConflictDetector");
                if (detector == null) return;
                var check = AccessTools.DeclaredMethod(detector, "Intrudes",
                    new[] { typeof(Patches), typeof(string), typeof(string) });
                if (check == null || check.ReturnType != typeof(bool)) return;
                harmony.Patch(check, postfix: new HarmonyMethod(typeof(CoffeeConflictReview), nameof(Review)));
                _log = log;
            }
            Rules.Add(rule);
        }

        private static void Review(Patches info, string owner, string ours, ref bool __result)
        {
            if (!__result || info == null || ours != CoffeeCompanionCompatibility.Guid ||
                string.IsNullOrEmpty(owner)) return;
            try
            {
                foreach (var rule in Rules)
                {
                    string message = rule(info, owner);
                    if (string.IsNullOrEmpty(message)) continue;
                    _log.LogInfo(message);
                    __result = false;
                    return;
                }
            }
            catch (Exception error)
            {
                _log.LogWarning("无法确认补丁兼容性，保留冲突提示 " + owner + " " + error.Message);
            }
        }
    }
}
