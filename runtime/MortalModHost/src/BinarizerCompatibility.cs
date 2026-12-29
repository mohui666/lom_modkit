using System;
using System.Reflection;
using BepInEx;
using BepInEx.Logging;
using BepInEx.Unity.Mono.Bootstrap;
using HarmonyLib;
using Mortal.Story;

namespace MortalModHost
{
    internal static class BinarizerCompatibility
    {
        internal const string Guid = "binarizer.plugin.mortal";

        internal static void Install(Harmony harmony, ManualLogSource log)
        {
            if (UnityChainloader.Instance == null
                || !UnityChainloader.Instance.Plugins.TryGetValue(Guid, out PluginInfo plugin)
                || plugin.Instance == null) return;

            // HarmonyX still runs other prefixes after one has skipped ExecuteLuaScript.
            // Binarizer starts its own coroutine inside its prefix, so changing the
            // priority or stopping it afterwards cannot undo the first Lua side effects.
            var type = plugin.Instance.GetType().Assembly.GetType("Mortal.HookCustomStory");
            var redirect = type?.GetMethod("LuaScriptRedirect", BindingFlags.Public | BindingFlags.Static,
                null, new[] { typeof(LuaManager).MakeByRefType() }, null);
            if (redirect == null || redirect.ReturnType != typeof(bool))
            {
                log.LogWarning("Binarizer 剧情重定向接口与预期不符，未启用整章覆盖兼容");
                return;
            }
            try
            {
                harmony.Patch(redirect, prefix: new HarmonyMethod(typeof(BinarizerCompatibility), nameof(BeforeRedirect)));
            }
            catch (Exception error)
            {
                log.LogWarning("Binarizer 整章覆盖兼容挂载失败，联用时可能重复执行章节：" + error);
            }
        }

        private static bool BeforeRedirect(LuaManager __0, ref bool __result)
        {
            if (__0 == null || !ModRegistry.TryGetActiveVanillaOverride(__0.ScriptName, out _))
                return true;

            // Let LuaManagerPatch own this chapter. Keep the real chapter name
            // for checkpoints, dialogue keys and in-chapter transitions.
            __result = true;
            return false;
        }
    }
}
