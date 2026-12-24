using System;
using System.IO;
using System.Linq;
using BepInEx;
using BepInEx.Unity.Mono;
using HarmonyLib;
using Mortal;
using Mortal.Story;

// The upstream MIT hook interfaces use PluginBinarizer as their owner type.
// HRS.VanillaSprite requires the upstream BepInEx ID even when the assembly changes.
[BepInPlugin("binarizer.plugin.mortal", "LoM HRS Compatibility", "1.0.0")]
public sealed class PluginBinarizer : BaseUnityPlugin
{
    private const string Id = "lom.hrs.compatibility";
    private const string Work = "HaRyeongSeoEnhanced";
    public Action onUpdate, onGui, onStart;
    private static readonly Harmony Hooks = new Harmony(Id);

    private void Awake()
    {
        string folder = Path.Combine(Paths.GameRootPath, "Mods", Work);
        if (!Directory.Exists(Path.Combine(folder, "story")) ||
            !File.Exists(Path.Combine(folder, "StringTable.csv")) ||
            !string.Equals(Path.GetFullPath(Environment.CurrentDirectory), Path.GetFullPath(Paths.GameRootPath), StringComparison.OrdinalIgnoreCase))
        {
            Logger.LogError("HRS 目录无效，未注册兼容接口");
            return;
        }
        if (Config.Bind("Mod Support", "Mod Name", Work, "Only HRS is supported").Value != Work)
        {
            Logger.LogError("此组件仅支持 HaRyeongSeoEnhanced");
            return;
        }
        var addressables = typeof(UnityEngine.AddressableAssets.Addressables);
        if (addressables.GetField("ModPaths") == null || addressables.GetField("LoadSprite") == null)
        {
            Logger.LogError("缺少 HRS 配套的 Unity.Addressables 图片接口。请检查独立游戏副本的 BepInEx/core。");
            return;
        }
        new HookMods().OnRegister(this);
        new HookExporter().OnRegister(this);
        new HookCustomStory().OnRegister(this);
        var scripts = HookCustomStory.mapStory;
        if (scripts.Count == 0 || !scripts.Keys.All(Owns) || Owns("MOD_lom_modkit_preview_main"))
            throw new InvalidDataException("HRS 脚本缺失或使用了保留的 MOD_ 前缀");
        // No legacy GUI, console, custom save slots or exporter hotkeys.
        onGui = onUpdate = onStart = null;
        Hooks.CreateClassProcessor(typeof(HookMods)).Patch();
        Hooks.CreateClassProcessor(typeof(HookDataTable)).Patch();
        new HookDataTable().OnRegister(this);
        // Verified Mortal.Story.LuaManager.ExecuteLuaScript() and ScriptName:
        // research/gameplay_api.md, LuaManager section of gameplay_api_contract.json.
        var target = AccessTools.DeclaredMethod(typeof(LuaManager), "ExecuteLuaScript", Type.EmptyTypes);
        Hooks.Patch(target, prefix: new HarmonyMethod(typeof(PluginBinarizer), nameof(Route)) { priority = Priority.Last });
        Logger.LogInfo($"HRS compatibility ready: {HookCustomStory.mapStory.Count} scripts");
    }

    internal static bool Owns(string key)
    {
        return !string.IsNullOrEmpty(key) && !key.StartsWith("MOD_", StringComparison.OrdinalIgnoreCase)
            && HookCustomStory.mapStory.TryGetValue(key, out var file) && File.Exists(file);
    }

    private static bool Route(LuaManager __instance, bool __runOriginal)
    {
        if (!__runOriginal || !Owns(__instance.ScriptName)) return __runOriginal;
        return HookCustomStory.LuaScriptRedirect(ref __instance);
    }
}
