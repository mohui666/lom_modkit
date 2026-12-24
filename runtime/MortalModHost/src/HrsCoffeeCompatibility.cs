using System;
using System.Linq;
using System.Collections.Generic;
using System.Reflection;
using BepInEx.Logging;
using HarmonyLib;
using Mortal.Core;

namespace MortalModHost
{
    // Run after BepInEx Awake registrations. Keep the original patch owners,
    // Coffee's gallery save barrier (800), and every non-HRS branch intact.
    internal static class HrsCoffeeCompatibility
    {
        private const string Coffee = CoffeeCompanionCompatibility.Guid;
        private static readonly Version ReviewedVersion = new Version(3, 10, 0, 0);
        private static bool _installed;
        private static readonly Dictionary<MethodInfo, MethodBase> Coordinated = new Dictionary<MethodInfo, MethodBase>();
        private static MethodInfo _partner;
        private static readonly Dictionary<string, string[]> Reviewed = new Dictionary<string, string[]>
        {
            { "HRS.DefinitionSkill.GhostHealthImmunity", new[] { "Extras.DuelCheatPatch.ModifyHealth_Prefix" } },
            { "HRS.DefinitionSkill.GhostHealthDisplay", new[] { "Extras.DuelCheatPatch.DisplayHealth_Prefix" } },
            { "HRS.GroupBattle.Plugin+Impact", new[] { "Combat.BattleFeelPatch.NoteThrow", "Combat.BattleFeelPatch.EndThrow" } },
            { "HRS.GroupBattle.TestBattle+AutoSave", new[] { "Extras.GalleryDuelPractice+SaveBarrier.Allow" } },
            { "HRS.GroupBattle.TestBattle+Entry", new[] { "AnytimeSave.AnytimeSavePatches.ChangeScene_Prefix" } },
            { "HRS.TitlePartner.Plugin+DisplayPartnerPatch", new[] { "Extras.TitlePartnerPatch.DisplayPartner_Postfix" } }
        };

        // Only downgrade a positive result after confirming the actual
        // callbacks, registration order, version and live adapter are intact.
        private static string ExplainCoordinated(Patches info, string owner)
        {
            if (owner != "hrs.definition" && owner != "hrs.groupbattle" && owner != "hrs.titlepartner") return null;
            var all = info.Prefixes.Concat(info.Postfixes).Concat(info.Transpilers).Concat(info.Finalizers).ToArray();
            var own = all.Where(p => p.owner == owner).ToArray();
            if (own.Length != 1 || !info.Prefixes.Contains(own[0])) return null;
            MethodInfo handler = own[0].PatchMethod;
            if (handler == null || !Coordinated.TryGetValue(handler, out var original) ||
                !Reviewed.TryGetValue(handler.DeclaringType.FullName, out var expected)) return null;
            var coffee = all.Where(p => p.owner == Coffee).ToArray();
            if (coffee.Length != expected.Length || coffee.Any(p => p.PatchMethod == null ||
                p.PatchMethod.DeclaringType.Assembly != CoffeeCompanionCompatibility.CompanionAssembly) ||
                !expected.All(name => coffee.Any(p => p.PatchMethod.DeclaringType.FullName + "." +
                    p.PatchMethod.Name == "LOMAssistant.Features." + name))) return null;
            if (owner == "hrs.titlepartner")
            {
                if (_partner == null || !coffee.Any(p => p.PatchMethod == _partner) ||
                    Harmony.GetPatchInfo(_partner)?.Prefixes.Any(p => p.owner == Plugin.GUID &&
                        p.PatchMethod.DeclaringType == typeof(HrsCoffeeCompatibility) &&
                        p.PatchMethod.Name == nameof(AllowCoffeePartner)) != true) return null;
            }
            else if (own[0].priority != Priority.High ||
                coffee.Any(p => p.priority != (p.PatchMethod.Name == "Allow" ? Priority.First : Priority.Normal))) return null;
            return "HRS 和咖啡伴侣已协调：" + original.DeclaringType.Name + "." + original.Name;
        }
        internal static void Install(ManualLogSource log)
        {
            if (_installed || !CoffeeCompanionCompatibility.IsLoaded ||
                !AppDomain.CurrentDomain.GetAssemblies().Any(a => a.GetName().Name == "LoM.HrsCompatibility")) return;
            _installed = true;
            int ordered = 0;
            bool title = false;
            foreach (MethodBase method in Harmony.GetAllPatchedMethods().ToArray())
            {
                string target = method.DeclaringType?.FullName + "." + method.Name;
                string handler;
                switch (target)
                {
                    case "Mortal.Combat.CombatActionController.ModifyHealth": handler = "HRS.DefinitionSkill.GhostHealthImmunity"; break;
                    case "Mortal.Combat.CombatManager.DisplayHealth": handler = "HRS.DefinitionSkill.GhostHealthDisplay"; break;
                    case "Mortal.Battle.BallWeapon.OnAttack": handler = "HRS.GroupBattle.Plugin+Impact"; break;
                    case "Mortal.Core.SaveSystem.AutoSaveBattleData": handler = "HRS.GroupBattle.TestBattle+AutoSave"; break;
                    case "Mortal.Story.LuaManager.ChangeScene": handler = "HRS.GroupBattle.TestBattle+Entry"; break;
                    case "Mortal.Core.TitleManager.DisplayPartner": handler = "HRS.TitlePartner.Plugin+DisplayPartnerPatch"; break;
                    default: continue;
                }
                string expectedOwner = handler.StartsWith("HRS.GroupBattle.", StringComparison.Ordinal)
                    ? "hrs.groupbattle" : handler.StartsWith("HRS.TitlePartner.", StringComparison.Ordinal)
                    ? "hrs.titlepartner" : "hrs.definition";
                var info = Harmony.GetPatchInfo(method);
                var hrs = info.Prefixes.FirstOrDefault(x => x.PatchMethod.DeclaringType?.FullName == handler
                    && x.PatchMethod.Name == "Prefix" && x.PatchMethod.ReturnType == typeof(bool)
                    && x.owner == expectedOwner);
                if (hrs == null) continue;
                if (target == "Mortal.Core.TitleManager.DisplayPartner")
                {
                    var partner = info.Postfixes.FirstOrDefault(x => x.owner == Coffee &&
                        x.PatchMethod.DeclaringType?.FullName == "LOMAssistant.Features.Extras.TitlePartnerPatch" &&
                        x.PatchMethod.Name == "DisplayPartner_Postfix");
                    if (partner != null)
                    {
                        new Harmony(Plugin.GUID).Patch(partner.PatchMethod,
                            prefix: new HarmonyMethod(typeof(HrsCoffeeCompatibility), nameof(AllowCoffeePartner)));
                        _partner = partner.PatchMethod;
                        Coordinated[hrs.PatchMethod] = method;
                        title = true;
                    }
                    continue;
                }
                if (!info.Prefixes.Any(x => x.owner == Coffee) || hrs.priority != Priority.Normal ||
                    hrs.before.Length != 0 || hrs.after.Length != 0) continue;
                // HRS itself checks the lesson, projectile or test battle. It
                // must see unmodified damage and get first refusal on saving.
                var owner = new Harmony(hrs.owner);
                owner.Unpatch(method, hrs.PatchMethod);
                try
                {
                    owner.Patch(method, prefix: new HarmonyMethod(hrs.PatchMethod) {priority = Priority.High});
                    Coordinated[hrs.PatchMethod] = method;
                    ordered++;
                }
                catch
                {
                    if (!Harmony.GetPatchInfo(method).Prefixes.Any(x => x.PatchMethod == hrs.PatchMethod))
                        owner.Patch(method, prefix: new HarmonyMethod(hrs.PatchMethod) {priority = hrs.priority});
                    throw;
                }
            }
            if (Coordinated.Count > 0)
                CoffeeConflictReview.Register(CoffeeCompanionCompatibility.CompanionAssembly, ReviewedVersion,
                    new Harmony(Plugin.GUID), log, ExplainCoordinated);
            log.LogInfo("HRS 与咖啡伴侣协作：优先处理 " + ordered + " 个专属判定，标题角色保护 " + title);
        }

        // HRS.TitlePartner claims only partner 825. Don't let Coffee's
        // 'show all' layout overwrite the custom title portrait in that case.
        private static bool AllowCoffeePartner()
        {
            var save = SaveSystem.Instance;
            return save == null || save.TitlePartner != 825;
        }
    }
}