using System;
using System.Reflection;
using System.Runtime.Serialization;
using System.Runtime.CompilerServices;
using HarmonyLib;
using BepInEx.Logging;
// Exercise the actual Harmony postfix against a local stand-in for Coffee.
namespace LOMAssistant
{
    public static class ConflictDetector
    {
        [MethodImpl(MethodImplOptions.NoInlining)]
        public static bool Intrudes(Patches info, string owner, string ours) => owner != "clean";
    }
}
namespace MortalModHost
{
    static class CoffeeCompanionCompatibility { public const string Guid = "LOMAssistant"; }
    class Program
    {
        static void Main()
        {
            var asm = Assembly.GetExecutingAssembly();
            var h = new Harmony("test");
            var log = new ManualLogSource("test");
            // Only identity is needed. Adapter-specific callbacks are tested in the game copy.
            var info = (Patches)FormatterServices.GetUninitializedObject(typeof(Patches));
            int calls = 0;
            Func<Patches, string, string> first = (p, o) => { calls++; return o == "first" ? "ok" : null; };
            void Add(Version v, Func<Patches, string, string> r) => CoffeeConflictReview.Register(asm, v, h, log, r);
            void Check(string name, bool expected, string ours = "LOMAssistant")
            {
                if (LOMAssistant.ConflictDetector.Intrudes(info, name, ours) != expected) throw new Exception(name);
                Console.WriteLine("PASS " + name + " " + ours + " " + expected);
            }
            Add(new Version(99, 0, 0, 0), first);
            Check("first", true);
            var version = asm.GetName().Version;
            Add(version, first);
            Add(version, first);
            Add(version, (p, o) => o == "error" ? throw new Exception("test") : o == "second" ? "ok" : null);
            Check("first", false);
            Check("second", false);
            Check("unknown", true);
            Check("error", true);
            Check("clean", false);
            Check("first", true, "other");
            if (calls != 4) throw new Exception("calls: " + calls);
            Console.WriteLine("PASS duplicate registration and untouched negatives");
        }
    }
}
