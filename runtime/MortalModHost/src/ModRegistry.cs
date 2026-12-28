using System;
using System.Collections.Generic;

namespace MortalModHost
{
    /// <summary>
    /// 注册名（MOD_&lt;modid&gt;_&lt;scriptid&gt;）→ Lua 源码 的查找表（纯静态、无 BepInEx/Unity 依赖，可离线单测）。
    /// 扫描完成后由 Plugin 重建一次，Harmony patch 按名命中，契约见 docs/chs/mod_format.md §6.2。
    /// </summary>
    internal sealed class ModRegistry
    {
        private readonly Dictionary<string, string> _luaByRegisteredName = new Dictionary<string, string>();

        private readonly Dictionary<string, ModPackage> _packageByRegisteredName = new Dictionary<string, ModPackage>();
        private readonly Dictionary<string, string> _scriptIdByRegisteredName = new Dictionary<string, string>();
        private readonly Dictionary<string, List<string>> _vanillaOverrides = new Dictionary<string, List<string>>(StringComparer.OrdinalIgnoreCase);

        private static ModRegistry _current = new ModRegistry();
        internal readonly List<ModPackage> Packages = new List<ModPackage>();

        /// <summary>已注册脚本总数（日志/自检用）。</summary>
        public static int Count
        {
            get { return _current._luaByRegisteredName.Count; }
        }

        /// <summary>
        /// 用兼容的 mod 包重建查找表。campaign_id、mod id 或注册名冲突时按整包拒绝后加载者，
        /// 避免一个包只注册一半，或菜单选择 B 却实际执行 A 的脚本。
        /// 只有完整注册的包才能占用任一身份，返回可供菜单使用的包列表。
        /// </summary>
        public static List<ModPackage> Rebuild(IEnumerable<ModPackage> mods, Action<string> logWarn = null)
        {
            return Prepare(mods, logWarn).Install();
        }

        // Build a complete candidate without touching the running script registry.
        internal static ModRegistry Prepare(IEnumerable<ModPackage> mods, Action<string> logWarn = null)
        {
            var candidate = new ModRegistry();
            candidate.Register(mods, logWarn);
            return candidate;
        }

        internal List<ModPackage> Install()
        {
            _current = this;
            return Packages;
        }

        private void Register(IEnumerable<ModPackage> mods, Action<string> logWarn)
        {
            var registeredIds = new HashSet<string>(StringComparer.Ordinal);
            var campaignOwners = new Dictionary<string, string>(StringComparer.Ordinal);
            foreach (var mod in mods)
            {
                if (mod == null || string.IsNullOrEmpty(mod.Id) || mod.LuaScripts.Count == 0) continue;
                string conflict = null;
                string owner;
                if (!string.IsNullOrEmpty(mod.CampaignId)
                    && campaignOwners.TryGetValue(mod.CampaignId, out owner))
                {
                    conflict = "campaign_id 冲突：" + mod.CampaignId + "（已加载 MOD " + owner + "）";
                }
                else if (registeredIds.Contains(mod.Id))
                {
                    conflict = "重复 mod id：" + mod.Id;
                }
                else
                {
                    foreach (var pair in mod.LuaScripts)
                    {
                        string registeredName = mod.GetRegisteredScriptName(pair.Key);
                        if (_luaByRegisteredName.ContainsKey(registeredName))
                        {
                            conflict = "注册名冲突：" + registeredName;
                            break;
                        }
                    }
                }
                if (conflict != null)
                {
                    if (logWarn != null)
                        logWarn(conflict + "，已保留先加载的包，整包忽略 " + mod.Id);
                    continue;
                }

                foreach (var pair in mod.LuaScripts)
                {
                    string registeredName = mod.GetRegisteredScriptName(pair.Key);
                    _luaByRegisteredName[registeredName] = pair.Value;
                    _packageByRegisteredName[registeredName] = mod;
                    _scriptIdByRegisteredName[registeredName] = pair.Key;
                }
                registeredIds.Add(mod.Id);
                foreach (var patch in mod.VanillaOverrides)
                {
                    List<string> candidates;
                    if (!_vanillaOverrides.TryGetValue(patch.Key, out candidates))
                    {
                        candidates = new List<string>();
                        _vanillaOverrides.Add(patch.Key, candidates);
                    }
                    else if (logWarn != null)
                        logWarn("原版章节 " + patch.Key + " 存在多个补丁，同时启用时先加载者优先");
                    candidates.Add(mod.GetRegisteredScriptName(patch.Value));
                }
                if (!string.IsNullOrEmpty(mod.CampaignId)) campaignOwners.Add(mod.CampaignId, mod.Id);
                Packages.Add(mod);
            }
        }

        // Both the Host and external loader guards must agree on who owns this
        // exact chapter. Re-evaluate after a mode change or a registry rebuild.
        internal static bool TryGetActiveVanillaOverride(string original, out string registered)
        {
            return TryGetVanillaOverride(original, ModPlayModeSession.Allows, out registered);
        }

        internal static bool TryGetVanillaOverride(string original, Func<ModPackage, bool> allows, out string registered)
        {
            registered = null;
            List<string> candidates;
            if (original == null || !_current._vanillaOverrides.TryGetValue(original, out candidates)) return false;
            foreach (string candidate in candidates)
            {
                ModPackage package;
                if (_current._packageByRegisteredName.TryGetValue(candidate, out package) && allows(package))
                {
                    registered = candidate;
                    return true;
                }
            }
            return false;
        }

        public static bool IsPackageFullyRegistered(ModPackage package)
        {
            if (package == null || package.LuaScripts.Count == 0) return false;
            foreach (var pair in package.LuaScripts)
            {
                ModPackage owner;
                if (!_current._packageByRegisteredName.TryGetValue(package.GetRegisteredScriptName(pair.Key), out owner)
                    || !object.ReferenceEquals(owner, package))
                    return false;
            }
            return true;
        }

        /// <summary>按注册名查 Lua 源码；未命中返回 false。</summary>
        public static bool TryGetLuaByRegisteredName(string registeredName, out string lua)
        {
            if (string.IsNullOrEmpty(registeredName))
            {
                lua = null;
                return false;
            }
            ModPackage package;
            string scriptId;
            if (_current._packageByRegisteredName.TryGetValue(registeredName, out package) &&
                _current._scriptIdByRegisteredName.TryGetValue(registeredName, out scriptId))
            {
                lua = package.GetLuaScript(scriptId, I18n.StoryLocale);
                return lua != null;
            }
            return _current._luaByRegisteredName.TryGetValue(registeredName, out lua);
        }

        /// <summary>
        /// 按注册名查所属 mod 包（契约 §3.1 结局卡背景图：mod_set_ending_text 的 image
        /// 参数按"当前演出 mod"的包内 assets 解析）。未命中返回 false。
        /// </summary>
        public static bool TryGetPackageByRegisteredName(string registeredName, out ModPackage package)
        {
            if (string.IsNullOrEmpty(registeredName))
            {
                package = null;
                return false;
            }
            return _current._packageByRegisteredName.TryGetValue(registeredName, out package);
        }
    }
}
