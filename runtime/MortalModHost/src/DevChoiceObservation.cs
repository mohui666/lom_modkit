using System;
using System.Collections.Generic;
using System.Reflection;
using Fungus;
using HarmonyLib;
using MoonSharp.Interpreter;
using Mortal.Core;

namespace MortalModHost
{
    // Confirmed on the installed Fungus and Mortal.Core menu classes. Observe
    // callback identity instead of guessing the option from the successor ID.
    [HarmonyPatch]
    internal static class DevMenuOptionsPatch
    {
        private static IEnumerable<MethodBase> TargetMethods()
        {
            var types = new[] { typeof(string),typeof(bool),typeof(LuaEnvironment),typeof(Closure) };
            yield return AccessTools.Method(typeof(MenuDialog),"AddOption",types);
            yield return AccessTools.Method(typeof(CustomMenuDialog),"AddOption",types);
        }
        private static void Prefix(Closure __3) { PlaytestReview.RegisterOption(__3); }
    }

    [HarmonyPatch(typeof(MenuDialog),"CallLuaClosure",new[] { typeof(LuaEnvironment),typeof(Closure) })]
    internal static class DevMenuSelectionPatch
    {
        private static void Prefix(Closure __1) { PlaytestReview.SelectOption(__1); }
    }
}
