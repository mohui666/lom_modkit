using System;
using System.Collections.Generic;

namespace MortalModHost
{
    /// <summary>
    /// Tracks ownership of a reusable runtime environment. The state is detached before
    /// reset callbacks run, so a throwing cleanup cannot leave a stale environment active.
    /// </summary>
    internal sealed class RuntimeEnvironmentLease<T> where T : class
    {
        private T _active;
        private string _ownerId;
        private GameplayReturn _gameplayReturn;

        // Story -> Battle/Combat -> Story destroys the Unity component. Only
        // detached integer values may cross that boundary, never a Lua table.
        private sealed class GameplayReturn
        {
            internal string Fingerprint, Slot, Script;
            internal Dictionary<string, int> Flags;
        }

        internal T Active { get { return _active; } }
        internal string OwnerId { get { return _ownerId; } }

        internal void SuspendFlags(T environment, ModPackage package, string slot, string script,
            Dictionary<string, int> flags)
        {
            _gameplayReturn = null;
            if (_active == null || !ReferenceEquals(_active, environment)
                || package == null || package.Id != _ownerId
                || string.IsNullOrEmpty(package.PackageFingerprint)
                || string.IsNullOrEmpty(slot) || string.IsNullOrEmpty(script) || flags.Count == 0)
                return;
            _gameplayReturn = new GameplayReturn {
                Fingerprint = package.PackageFingerprint, Slot = slot, Script = script, Flags = flags
            };
        }

        internal void DiscardSuspendedFlags() { _gameplayReturn = null; }

        // Consume on the first entry even if its identity or destination differs.
        // A reused environment already has the live values and must not be rewound.
        internal Dictionary<string, int> PrepareStory(T environment, ModPackage package,
            string slot, string script, Action<T> reset)
        {
            var pending = _gameplayReturn;
            _gameplayReturn = null;
            bool matches = pending != null && package.Id == _ownerId
                && pending.Fingerprint == package.PackageFingerprint
                && pending.Slot == slot && pending.Script == script;
            return Prepare(environment, package.Id, reset) && matches ? pending.Flags : null;
        }

        /// <summary>
        /// Same environment and owner preserve session globals. Any other transition resets
        /// the old environment, resets the incoming environment, then establishes ownership.
        /// </summary>
        internal bool Prepare(T environment, string ownerId, Action<T> reset)
        {
            if (environment == null) throw new ArgumentNullException("environment");
            if (reset == null) throw new ArgumentNullException("reset");
            if (ReferenceEquals(_active, environment)
                && string.Equals(_ownerId, ownerId, StringComparison.Ordinal))
                return false;

            T previous = Detach();
            if (previous != null)
                reset(previous);
            if (!ReferenceEquals(previous, environment))
                reset(environment);
            _active = environment;
            _ownerId = ownerId;
            return true;
        }

        // A deferred story return must never reset a replacement session. A target
        // handled by a MOD still goes through Prepare, which can preserve its globals.
        internal bool TryPrepareStoryReturn(T environment, string ownerId, bool modTarget, Action<T> reset)
        {
            if (_active == null || !ReferenceEquals(_active, environment)
                || !string.Equals(_ownerId, ownerId, StringComparison.Ordinal))
                return false;

            if (!modTarget) Release(reset);
            return true;
        }

        /// <summary>Detach first, then reset. Repeated release is intentionally a no-op.</summary>
        internal void Release(Action<T> reset)
        {
            if (reset == null) throw new ArgumentNullException("reset");
            T environment = Detach();
            if (environment != null) reset(environment);
        }

        /// <summary>Forget ownership without invoking cleanup; used by callers doing staged cleanup.</summary>
        internal T Detach()
        {
            DiscardSuspendedFlags();
            T environment = _active;
            _active = null;
            _ownerId = null;
            return environment;
        }
    }
}
