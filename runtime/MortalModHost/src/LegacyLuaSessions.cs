using System;
using System.Collections.Generic;

namespace MortalModHost
{
    // The active scene and the mod loader own these objects. On the game's
    // Mono runtime a static ConditionalWeakTable retained every prior Script
    // (and its UI callbacks) after the corresponding Story scene was destroyed.
    internal sealed class LegacyLuaSessions<T> where T : class
    {
        private sealed class Entry
        {
            internal WeakReference<T> Script;
            internal WeakReference<ModPackage> Package;
        }

        private readonly List<Entry> _entries = new List<Entry>();

        internal void Register(T script, ModPackage package)
        {
            if (script == null) throw new ArgumentNullException("script");
            if (package == null) throw new ArgumentNullException("package");
            lock (_entries)
            {
                Lookup(script, true);
                // ext.* still gets installed on every interpreter. Only
                // LuaEquivalent needs a reverse lookup from CheckPointManager.
                if (package.LegacyExtensions == null || package.LegacyExtensions.Equivalents.Count == 0)
                    return;
                _entries.Add(new Entry
                {
                    Script = new WeakReference<T>(script),
                    Package = new WeakReference<ModPackage>(package)
                });
            }
        }

        internal ModPackage Find(T script)
        {
            lock (_entries) return Lookup(script, false);
        }

        // A very small set of live Lua environments. Prune even when the
        // next package has no equivalents, and match by interpreter identity.
        private ModPackage Lookup(T script, bool remove)
        {
            ModPackage result = null;
            for (int i = _entries.Count - 1; i >= 0; --i)
            {
                T key;
                ModPackage package;
                if (!_entries[i].Script.TryGetTarget(out key) || !_entries[i].Package.TryGetTarget(out package))
                    _entries.RemoveAt(i);
                else if (ReferenceEquals(key, script))
                {
                    if (remove) _entries.RemoveAt(i);
                    else result = package;
                }
            }
            return result;
        }
    }
}
