using System;
using System.Reflection;
using System.Runtime.ExceptionServices;

namespace MortalModHost
{
    // The optional parameter added in 1.0.6001.5 changes the CLR member
    // reference. Never emit a direct call to either version of the game DLL.
    internal static class MissionRefresh<T> where T : class
    {
        internal static readonly MethodInfo Target = Find(new[] { typeof(bool) }) ?? Find(Type.EmptyTypes);

        private static MethodInfo Find(Type[] signature)
        {
            var method = typeof(T).GetMethod("UpdateCheckMissions", BindingFlags.Public | BindingFlags.Instance,
                null, signature, null);
            if (method == null || method.ReturnType != typeof(void) || method.ContainsGenericParameters) return null;
            var parameters = method.GetParameters();
            if (parameters.Length != signature.Length) return null;
            for (int i = 0; i < parameters.Length; i++)
                if (parameters[i].ParameterType != signature[i]) return null;
            return method;
        }

        internal static void Run(T missions, bool fromLoad)
        {
            if (Target == null)
                throw new MissingMethodException(typeof(T).FullName, "UpdateCheckMissions(bool) / UpdateCheckMissions()");
            try
            {
                Target.Invoke(missions, Target.GetParameters().Length == 0 ? null : new object[] { fromLoad });
            }
            catch (TargetInvocationException ex) when (ex.InnerException != null)
            {
                ExceptionDispatchInfo.Capture(ex.InnerException).Throw();
                throw;
            }
        }
    }
}
