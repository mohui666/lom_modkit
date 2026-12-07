using System;
using System.Collections;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Reflection.Emit;
using System.Runtime.CompilerServices;
using HarmonyLib;

internal static class Program
{
    private static void Main(string[] args)
    {
        if (args.Length is < 3 or > 4)
            throw new ArgumentException("Usage: <game directory> <host DLL> <ResolveRoundEnd|StartAction|released-failure> [combat fixture DLL]");

        string game = Path.GetFullPath(args[0]);
        AppDomain.CurrentDomain.AssemblyResolve += (_, request) =>
        {
            string name = new AssemblyName(request.Name).Name;
            foreach (string directory in new[] { Path.Combine(game, "BepInEx", "core"), Path.Combine(game, "Mortal_Data", "Managed") })
            {
                string path = Path.Combine(directory, name + ".dll");
                if (File.Exists(path)) return Assembly.LoadFrom(path);
            }
            return null;
        };
        if (args.Length == 4)
            Assembly.LoadFrom(Path.GetFullPath(args[3]));
        var host = Assembly.LoadFrom(Path.GetFullPath(args[1]));
        Check(host.GetType("MortalModHost.CombatRoundPatch", throwOnError: true), args[2]);
    }

    private static void Check(Type patch, string expected)
    {
        MethodInfo target = (MethodInfo)AccessTools.DeclaredMethod(patch, "TargetMethod").Invoke(null, null);
        MethodInfo transpiler = AccessTools.DeclaredMethod(patch, "Transpiler");
        var manager = target.DeclaringType.DeclaringType;
        var action = AccessTools.DeclaredMethod(manager, "StartAction");
        var original = PatchProcessor.GetOriginalInstructions(target);
        if (expected == "released-failure")
        {
            Require(target == MoveNext(action), "Released target is not StartAction.MoveNext");
            try
            {
                Rewrite(transpiler, original);
            }
            catch (TargetInvocationException error) when (error.InnerException is InvalidOperationException cause
                && cause.Message.IndexOf("StartAction → NextRound → StartRound", StringComparison.Ordinal) >= 0)
            {
                Console.WriteLine("PASS released Host reproduced the missing StartAction anchor: " + cause.Message);
                return;
            }
            throw new InvalidOperationException("Released Host did not reject the moved anchor");
        }

        var roundEnd = AccessTools.DeclaredMethod(manager, expected);
        Require(target == MoveNext(roundEnd), "Unexpected round-end hook: " + target.DeclaringType);
        var changed = Rewrite(transpiler, original);
        var replacement = AccessTools.DeclaredMethod(patch, "CompleteRound");
        var startRound = AccessTools.DeclaredMethod(manager, "StartRound");
        int advance = original.FindIndex(instruction => instruction.Calls(startRound));
        Require(advance >= 5 && changed.Count == original.Count, "The original round advance is missing");
        Require(changed[advance].Calls(replacement) && changed.Count(instruction => instruction.Calls(replacement)) == 1,
            "Expected exactly one round-dialogue coroutine");
        for (int i = 0; i < original.Count; i++)
        {
            Require(changed[i].labels.SequenceEqual(original[i].labels)
                && changed[i].blocks.SequenceEqual(original[i].blocks), "An IL label or exception block moved");
            if (i >= advance - 5 && i <= advance - 3)
                Require(changed[i].opcode == OpCodes.Nop && changed[i].operand == null, "Native increment survived");
            else if (i != advance)
                Require(changed[i].opcode == original[i].opcode && Equals(changed[i].operand, original[i].operand),
                    "Changed IL outside the round advance");
        }
        var gameOver = AccessTools.DeclaredMethod(manager, "GameOver", new[] { typeof(bool) });
        Require(original.Take(advance - 5).Count(instruction => instruction.Calls(gameOver)) == 2,
            "Expected native win and loss branches before the hook");

        const string harmonyId = "lom_modkit.offline.combat-round-hook";
        var harmony = new Harmony(harmonyId);
        harmony.CreateClassProcessor(patch).Patch();
        Require(Harmony.GetPatchInfo(target)?.Transpilers.Count(item => item.owner == harmonyId) == 1,
            "Harmony did not mount exactly one transpiler");
        if (expected == "ResolveRoundEnd")
        {
            foreach (var caller in new[] { action, AccessTools.DeclaredMethod(manager, "IdleRound") })
            {
                var moveNext = MoveNext(caller);
                Require(PatchProcessor.GetOriginalInstructions(moveNext).Count(instruction => instruction.Calls(roundEnd)) == 1,
                    caller.Name + " does not yield the shared round-end coroutine once");
                Require(Harmony.GetPatchInfo(moveNext)?.Owners.Contains(harmonyId) != true,
                    caller.Name + " was patched separately and could play the dialogue twice");
            }
        }
        Console.WriteLine("PASS Harmony mounted " + target.DeclaringType.Name + ".MoveNext once. Native win/loss IL preserved."
            + (expected == "ResolveRoundEnd" ? " StartAction and IdleRound each call the shared coroutine once." : ""));
    }

    private static List<CodeInstruction> Rewrite(MethodInfo transpiler, IEnumerable<CodeInstruction> original) =>
        ((IEnumerable<CodeInstruction>)transpiler.Invoke(null, new object[] { original.Select(instruction => new CodeInstruction(instruction)) })).ToList();

    private static MethodInfo MoveNext(MethodInfo iterator) =>
        AccessTools.DeclaredMethod(iterator.GetCustomAttribute<IteratorStateMachineAttribute>().StateMachineType, nameof(IEnumerator.MoveNext));

    private static void Require(bool valid, string message)
    {
        if (!valid) throw new InvalidOperationException(message);
    }
}
