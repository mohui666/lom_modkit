using System;
using System.Collections.Generic;

namespace MortalModHost
{
    // Offer public entry points only. Intermediate scripts may require a
    // continuation, and selecting an event here does not dispatch its rewards.
    internal sealed class AddonQuickStart
    {
        internal readonly ModPackage Package;
        internal readonly string Script, Label, StartScript;

        private AddonQuickStart(ModPackage package, string script, string label, string start)
        {
            Package = package;
            Script = script;
            Label = label;
            StartScript = start;
        }

        internal static IEnumerable<AddonQuickStart> Entries(ModPackage package)
        {
            if (package == null || package.PlayMode != "addon" || ModPlayModeSession.Selected != ModPlayModeKind.Addon
                || ModDisclosurePolicy.IsDevelopmentPreviewPackage(package)
                || !ModRegistry.IsPackageFullyRegistered(package)) yield break;

            var seen = new HashSet<string>(StringComparer.Ordinal);
            foreach (var patch in package.VanillaOverrides)
            {
                seen.Add(patch.Value);
                string winner;
                if (package.LuaScripts.ContainsKey(patch.Value)
                    && ModRegistry.TryGetVanillaOverride(patch.Key, ModPlayModeSession.Allows, out winner)
                    && winner == package.GetRegisteredScriptName(patch.Value))
                    yield return new AddonQuickStart(package, patch.Value, "原版章节 · " + patch.Key, patch.Key);
            }
            if (package.Scenario != null)
            {
                foreach (var item in package.Scenario.Events)
                {
                    if (!item.Enabled || !package.LuaScripts.ContainsKey(item.Script) || !seen.Add(item.Script)) continue;
                    object name;
                    string title = item.Raw != null && item.Raw.TryGetValue("name", out name)
                        ? ModDisclosurePolicy.SanitizeDisplayText(name as string, 18) : "";
                    yield return new AddonQuickStart(package, item.Script,
                        "附加事件 · " + (string.IsNullOrEmpty(title) ? item.Id : title),
                        package.GetRegisteredScriptName(item.Script));
                }
                if (package.Scenario.Events.Exists(e => e.Script == package.Entry)) yield break;
            }
            if (!string.IsNullOrEmpty(package.Entry) && package.LuaScripts.ContainsKey(package.Entry)
                && seen.Add(package.Entry))
                yield return new AddonQuickStart(package, package.Entry, "作品入口",
                    package.GetRegisteredScriptName(package.Entry));
        }

        internal bool IsAvailable()
        {
            foreach (var entry in Entries(Package))
                if (entry.Script == Script && entry.StartScript == StartScript) return true;
            return false;
        }
    }
}
