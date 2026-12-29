using System;

namespace MortalModHost
{
    // One ExecuteLuaScript call. A synchronous MOD coroutine can set the next
    // ScriptName before other Harmony prefixes see this same invocation.
    internal struct StoryDispatch<T> where T : class
    {
        [ThreadStatic] private static T _claimed;
        private readonly T _previous;
        internal string OriginalScript { get; private set; }

        internal StoryDispatch(T manager)
        {
            _previous = _claimed;
            _claimed = manager;
            OriginalScript = null;
        }

        internal void AllowOriginal(string script)
        {
            _claimed = null;
            OriginalScript = script;
        }

        internal static bool HandledByHost(T manager, string script)
        {
            return manager != null && (ReferenceEquals(manager, _claimed)
                || ModRegistry.TryGetActiveVanillaOverride(script, out _));
        }

        // Init can re-enter on the same LuaManager. Restore the enclosing call
        // on both normal return and exception.
        internal void End() { _claimed = _previous; }
    }
}
