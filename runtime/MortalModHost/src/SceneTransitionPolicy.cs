namespace MortalModHost
{
    /// <summary>
    /// SceneController 的 IsPrepare/IsLoading 只描述目标场景载入阶段；目标场景已经
    /// 激活但其 Loading1 仍等待目标控制器卸载时，两个属性都可能为 false。
    /// 此时再次开始战役会重复载入同名 Loading1，并让后续 UnloadLoading 永久等待。
    /// </summary>
    internal static class SceneTransitionPolicy
    {
        internal enum ExitStep { Cancel, Wait, Change, TimedOut }
        internal const float ExitTimeoutSeconds = 30f;

        // Only a synchronous exit from our own Lua resume can be deferred.
        // A native load already in progress belongs to another transition.
        internal static bool CanDeferExit(bool owned, string current, string target,
            bool preparing, bool loading)
        {
            return owned && current == "Story" && !preparing && !loading
                && (target == "Free" || target == "Title" || target == "End" || target == "GameOver");
        }

        internal static ExitStep CheckExit(bool sameOwner, string current, bool preparing,
            bool loading, bool ready, float now, float deadline)
        {
            if (!sameOwner || current != "Story" || preparing || loading) return ExitStep.Cancel;
            if (ready) return ExitStep.Change;
            return now < deadline ? ExitStep.Wait : ExitStep.TimedOut;
        }

        internal static bool IsReady(
            bool isPrepare, bool isLoading, string currentLoadingScene)
        {
            return !isPrepare && !isLoading
                && string.IsNullOrEmpty(currentLoadingScene);
        }
    }
}
