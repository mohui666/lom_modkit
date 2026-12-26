using BepInEx;
using BepInEx.Unity.Mono;
using MortalModHost;

// Only the registered identifier is stored in the .lommod.
[BepInPlugin("lom.development." + ExtensionId, "LoM development example", "1.0.0")]
[BepInDependency("com.mohui666.mortalmodhost", ">=1.8.9")]
public sealed class ProjectPlugin : BaseUnityPlugin
{
    private const string ExtensionId = "example.rain";
    private readonly Rules rules = new Rules();
    private void Awake() => DevelopmentApi.Register(ExtensionId, rules);
    private void OnDestroy() => DevelopmentApi.Unregister(ExtensionId, rules);

    private sealed class Rules : DevelopmentExtension
    {
        public override void OnCreated(DevelopmentContext p, bool restoring)
        {
            // p.Item 是本次游戏的独立项目。不要改写其他项目和共享素材。
            UnityEngine.Debug.Log($"[开发扩展] {p.ModId}/{p.ProjectId} 创建，读档={restoring}");
        }

        public override bool CanDevelop(DevelopmentContext p)
        {
            // 示例条件。游戏会多次查询，在这里不要发放奖励。
            return p.Arguments != "locked";
        }

        public override int AdjustPoints(DevelopmentContext p, int points)
        {
            // 在编辑器把扩展参数填成 double，投入的开发点数就会翻倍。
            return p.Arguments == "double" && points <= int.MaxValue / 2 ? points * 2 : points;
        }

        public override void OnLevelUp(DevelopmentContext p, int level)
        {
            UnityEngine.Debug.Log($"[开发扩展] {p.ProjectId} 升至 {level} 级");
        }

        public override void OnUnlocked(DevelopmentContext p) =>
            UnityEngine.Debug.Log($"[开发扩展] 解锁 {p.ProjectId}");
        public override void OnRestored(DevelopmentContext p) =>
            UnityEngine.Debug.Log($"[开发扩展] 读取 {p.ProjectId} 等级 {p.Item.CurrentLevel}");
        public override void OnSelected(DevelopmentContext p) =>
            UnityEngine.Debug.Log($"[开发扩展] 切换至 {p.ProjectId}");
    }
}
