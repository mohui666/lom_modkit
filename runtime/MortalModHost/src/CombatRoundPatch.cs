using System;
using System.Collections;
using System.Collections.Generic;
using System.Reflection;
using System.Reflection.Emit;
using System.Runtime.CompilerServices;
using HarmonyLib;
using Mortal.Combat;
using UnityEngine;
using UnityEngine.UI;

namespace MortalModHost
{
    [HarmonyPatch]
    internal static class CombatRoundPatch
    {
        private static readonly FieldInfo RoundField = AccessTools.Field(typeof(CombatManager), "_round");
        private static readonly MethodInfo NextRound = AccessTools.Method(typeof(CombatRound), nameof(CombatRound.NextRound));
        private static readonly MethodInfo StartRound = AccessTools.Method(typeof(CombatManager), "StartRound");

        private static MethodBase TargetMethod()
        {
            const BindingFlags flags = BindingFlags.Instance | BindingFlags.NonPublic;
            Type manager = typeof(CombatManager);
            // Newer builds send both actions and idle rounds through ResolveRoundEnd.
            // Select one state machine only, even when both entry methods exist.
            var candidates = new[]
            {
                manager.GetMethod("ResolveRoundEnd", flags, null, new[] { typeof(int), typeof(float) }, null),
                manager.GetMethod("StartAction", flags, null, new[] { typeof(CombatActionResult) }, null),
            };
            foreach (var candidate in candidates)
            {
                var iterator = candidate?.GetCustomAttribute<IteratorStateMachineAttribute>();
                if (iterator == null) continue;
                var target = AccessTools.DeclaredMethod(iterator.StateMachineType, nameof(IEnumerator.MoveNext), Type.EmptyTypes);
                if (target != null && FindRoundAdvance(PatchProcessor.GetOriginalInstructions(target)) >= 0)
                    return target;
            }
            throw new InvalidOperationException("无法定位决斗的回合结算入口（ResolveRoundEnd 或 StartAction → NextRound → StartRound）");
        }

        private static int FindRoundAdvance(IReadOnlyList<CodeInstruction> code)
        {
            int matched = -1;
            for (int start = 5; start < code.Count; start++)
            {
                if (!code[start].Calls(StartRound) || !code[start - 3].Calls(NextRound)
                    || !Equals(code[start - 4].operand, RoundField) || code[start - 4].opcode != OpCodes.Ldfld
                    || code[start - 2].opcode != OpCodes.Ldarg_0
                    || code[start - 5].opcode != code[start - 1].opcode
                    || !Equals(code[start - 5].operand, code[start - 1].operand))
                    continue;
                if (matched >= 0) return -1;
                matched = start;
            }
            return matched;
        }

        private static IEnumerable<CodeInstruction> Transpiler(IEnumerable<CodeInstruction> instructions)
        {
            var code = new List<CodeInstruction>(instructions);
            int start = FindRoundAdvance(code);
            if (start < 0)
                throw new InvalidOperationException("决斗回合结算的 NextRound → StartRound 指令序列缺失或不唯一");

            // Move the increment into the replacement so the dialogue still shows the completed round.
            for (int i = start - 5; i <= start - 3; i++)
            {
                code[i].opcode = OpCodes.Nop;
                code[i].operand = null;
            }
            code[start].opcode = OpCodes.Call;
            code[start].operand = AccessTools.Method(typeof(CombatRoundPatch), nameof(CompleteRound));
            return code;
        }

        private static IEnumerator CompleteRound(CombatManager manager)
        {
            CombatRoundScript script = GameplaySession.CombatRounds;
            if (!GameplaySession.PendingCombat || script == null)
                return Advance(manager);

            int round = manager.CurrentRounds;
            var lines = script.DialogueAfter(round);
            bool ends = script.EndsAfter(round);
            if (lines.Count == 0 && !ends)
                return Advance(manager);

            var player = manager.GetActionController(CombatCharacterType.我方);
            var enemy = manager.GetActionController(CombatCharacterType.敵方);
            if (player.IsDead || enemy.IsDead)
                return Advance(manager);
            return Play(manager, player, enemy, script, lines, ends);
        }

        private static IEnumerator Play(CombatManager manager,
            CombatActionController player, CombatActionController enemy,
            CombatRoundScript script, IReadOnlyList<CombatRoundScript.Line> lines, bool ends)
        {
            foreach (CombatRoundScript.Line line in lines)
            {
                switch (line.Speaker)
                {
                    case "player":
                        yield return GameplaySession.HasSelectedCombatPlayer
                            ? SayAsFighter(player, line.Text, true) : player.Say(line.Text);
                        break;
                    case "enemy":
                        yield return SayAsFighter(enemy, line.Text, false);
                        break;
                    default:
                        yield return CombatGuestDialogue.Say(manager, line);
                        break;
                }
            }
            if (GameplaySession.CombatRounds != script || GameplaySession.HasRecordedResult)
                yield break;
            if (!ends || player.IsDead || enemy.IsDead)
                yield return Advance(manager);
            else if (script.DrawTarget == null)
                yield return manager.GameOver(true);
            else if (GameplaySession.RecordResult("combat", "draw"))
            {
                CombatPlayerStatSession.Restore();
                Time.timeScale = 1f;
                LuaManagerPatch.Log?.LogInfo("Combat 僵持结算，已打满 " + manager.CurrentRounds + " 回合");
                yield return manager.LoadNextScene();
            }
        }

        private static IEnumerator SayAsFighter(CombatActionController actor, string text, bool player)
        {
            IEnumerator dialogue = actor.Say(text);
            if (!dialogue.MoveNext()) yield break;
            var panel = Traverse.Create(actor).Field("_dialog").GetValue<CombatDialogUI>();
            // The native panel otherwise looks up the cloned template's name and head image.
            Traverse fields = Traverse.Create(panel);
            fields.Field("_nameText").GetValue<Text>().text = actor.CharacterName;
            if (player || CombatCharacterPolicy.IsUserCharacter(GameplaySession.ConfigString("character")))
            {
                Image icon = fields.Field("_iconImage").GetValue<Image>();
                icon.sprite = player ? CombatCustomAvatarPatch.PlayerIdleSprite
                    : CombatCustomAvatarPatch.LastIdleSprite;
                icon.preserveAspect = true;
            }
            do { yield return dialogue.Current; } while (dialogue.MoveNext());
        }

        private static IEnumerator Advance(CombatManager manager)
        {
            ((CombatRound)RoundField.GetValue(manager)).NextRound();
            return (IEnumerator)StartRound.Invoke(manager, null);
        }
    }
}
