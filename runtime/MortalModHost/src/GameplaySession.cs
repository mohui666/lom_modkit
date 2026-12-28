using System;
using System.Collections.Generic;
using System.Globalization;
using System.Text;
using System.Text.RegularExpressions;

namespace MortalModHost
{
    /// <summary>
    /// 可随 SaveSystem 自动/手动存档保存的 Gameplay 上下文。原版 GameSave 只保存
    /// CurrentScene/CurrentSceneKey，不保存 MOD 的 combat/battle 配置，因此不能只靠
    /// 读回 GameSave 重建本场。
    /// </summary>
    internal sealed class GameplayCheckpoint
    {
        internal string ModId;
        internal string CampaignId;
        internal string PackageFingerprint;
        internal string Kind;
        internal string Story;
        internal string Node;
        internal string WinTarget;
        internal string LoseTarget;
        internal string Result;
        internal string CombatDisplayName;
        internal string CombatIdleAddress;
        internal string CombatPlayerDisplayName;
        internal string CombatPlayerIdleAddress;
        internal string StoryBackground;
        internal string SaveSlot;
        internal string SourceSlot;
        internal readonly Dictionary<string, string> Config =
            new Dictionary<string, string>(StringComparer.Ordinal);
    }

    /// <summary>
    /// 原版 Gameplay 场景与 MOD Story 之间的一次性结果信箱。这里只保存宿主状态，
    /// 不修改游戏存档；包 id + 完整 SHA-256 共同绑定所有权，避免同 id 换包接管结果。
    /// </summary>
    internal static class GameplaySession
    {
        // Keep the keys used by ChangeScene and by add-on save validation in sync.
        internal const string ModCombatKey = "MORTALMODHOST_RUNTIME";
        internal const string ModBattleKey = "0000";

        private static readonly Regex Segment = new Regex(
            "^[A-Za-z0-9_-]{1,64}$", RegexOptions.CultureInvariant);

        private static string _owner = "";
        private static string _kind = "";
        private static string _story = "";
        private static string _node = "";
        private static string _winTarget = "";
        private static string _loseTarget = "";
        private static string _result = "";
        private static string _lastKind = "";
        private static string _lastResult = "";
        private static string _lastOwner = "";
        private static string _lastStory = "";
        private static string _combatDisplayName = "";
        private static string _combatIdleAddress = "";
        private static readonly Dictionary<string, string> _config =
            new Dictionary<string, string>(StringComparer.Ordinal);

        internal static bool HasPending { get { return _owner.Length > 0; } }
        internal static bool PendingCombat
        {
            get { return HasPending && string.Equals(_kind, "combat", StringComparison.Ordinal); }
        }
        internal static bool PendingBattle
        {
            get { return HasPending && string.Equals(_kind, "battle", StringComparison.Ordinal); }
        }
        internal static object TransientContinuation { get; private set; }

        internal static void AttachTransientContinuation(ModPackage package, string story, string node, object continuation)
        {
            if (!PendingCombat || !BelongsTo(package) || _story != story || _node != node
                || continuation == null || TransientContinuation != null)
                throw new InvalidOperationException("原版整章的决斗续接与当前战斗不匹配");
            TransientContinuation = continuation;
        }
        internal static bool HasRecordedResult { get { return _result.Length > 0; } }
        internal static bool ShouldForceCombatReturn { get { return PendingCombat; } }
        internal static bool MusicOverrideApplied { get; set; }
        internal static string LastKind { get { return _lastKind; } }
        internal static string LastResult { get { return _lastResult; } }
        internal static string CombatDisplayName { get { return _combatDisplayName; } }
        internal static string CombatIdleAddress { get { return _combatIdleAddress; } }
        internal static string CombatPlayerDisplayName { get; private set; } = "";
        internal static string CombatPlayerIdleAddress { get; private set; } = "";
        internal static bool HasSelectedCombatPlayer
        {
            get { return PendingCombat && CombatCharacterPolicy.UsesSelectedPlayer(ConfigString("player_character")); }
        }
        internal static CombatRoundScript CombatRounds { get; private set; }

        internal static bool BelongsTo(ModPackage package)
        {
            return package != null && HasPending
                && string.Equals(_owner, Owner(package), StringComparison.Ordinal);
        }

        internal static GameplayCheckpoint CaptureCheckpoint(ModPackage package)
        {
            if (TransientContinuation != null)
                throw new InvalidOperationException("原版整章插入决斗的临时续接不能写入存档");
            string storyBackground = CustomImageRuntime.ActiveBackgroundReference;
            if (!HasPending && string.IsNullOrEmpty(storyBackground)) return null;
            Owner(package);
            if (HasPending && !BelongsTo(package))
                throw new InvalidOperationException("Gameplay 存档上下文不属于此 MOD");
            var checkpoint = new GameplayCheckpoint
            {
                ModId = package.Id,
                CampaignId = package.CampaignId,
                PackageFingerprint = package.PackageFingerprint,
                Kind = _kind,
                Story = _story,
                Node = _node,
                WinTarget = _winTarget,
                LoseTarget = _loseTarget,
                Result = _result,
                CombatDisplayName = _combatDisplayName,
                CombatIdleAddress = _combatIdleAddress,
                CombatPlayerDisplayName = CombatPlayerDisplayName,
                CombatPlayerIdleAddress = CombatPlayerIdleAddress,
                StoryBackground = storyBackground,
            };
            foreach (KeyValuePair<string, string> pair in _config)
                checkpoint.Config.Add(pair.Key, pair.Value);
            return checkpoint;
        }

        internal static void RestoreCheckpoint(ModPackage package, GameplayCheckpoint checkpoint)
        {
            if (package == null || checkpoint == null)
                throw new InvalidOperationException("Gameplay 自动存档上下文为空");
            Owner(package);
            if (!string.Equals(checkpoint.ModId, package.Id, StringComparison.Ordinal)
                || !string.Equals(checkpoint.CampaignId, package.CampaignId, StringComparison.Ordinal)
                || !string.Equals(checkpoint.PackageFingerprint,
                    package.PackageFingerprint, StringComparison.Ordinal))
                throw new InvalidOperationException("Gameplay 自动存档包身份不匹配");

            Reset();
            if (string.IsNullOrEmpty(checkpoint.Kind))
            {
                CustomImageRuntime.RestoreBackgroundWhenStageReady(checkpoint.StoryBackground);
                return;
            }
            Prepare(package, checkpoint.Kind, checkpoint.Story, checkpoint.Node,
                checkpoint.WinTarget, checkpoint.LoseTarget);
            var encoded = new StringBuilder();
            string rounds = null;
            foreach (KeyValuePair<string, string> pair in checkpoint.Config)
            {
                if (pair.Key == CombatRoundScript.ConfigKey)
                {
                    rounds = pair.Value;
                    continue;
                }
                if (encoded.Length > 0) encoded.Append(';');
                encoded.Append(pair.Key).Append('=').Append(pair.Value ?? "");
            }
            Configure(checkpoint.Kind, encoded.ToString(), roundScript: rounds);
            if (string.Equals(checkpoint.Kind, "combat", StringComparison.Ordinal)
                && !string.IsNullOrWhiteSpace(checkpoint.CombatDisplayName))
                BindCombatCharacter(checkpoint.CombatDisplayName, checkpoint.CombatIdleAddress);
            if (HasSelectedCombatPlayer && !string.IsNullOrWhiteSpace(checkpoint.CombatPlayerDisplayName))
                BindCombatCharacter(checkpoint.CombatPlayerDisplayName, checkpoint.CombatPlayerIdleAddress, true);
            if (!string.IsNullOrEmpty(checkpoint.Result)
                && !RecordResult(checkpoint.Kind, checkpoint.Result))
                throw new InvalidOperationException("Gameplay 自动存档结果无效");
            CustomImageRuntime.RestoreBackgroundWhenStageReady(checkpoint.StoryBackground);
        }

        internal static void Prepare(
            ModPackage package, string kind, string story, string node,
            string winTarget, string loseTarget)
        {
            string owner = Owner(package);
            RequireSegment("kind", kind);
            RequireSegment("story", story);
            RequireSegment("node", node);
            RequireSegment("win", winTarget);
            RequireSegment("lose", loseTarget);
            if (!string.Equals(kind, "combat", StringComparison.Ordinal)
                && !string.Equals(kind, "battle", StringComparison.Ordinal))
                throw new InvalidOperationException("尚未支持的 Gameplay 类型：" + kind);
            if (HasPending)
                throw new InvalidOperationException(
                    "上一场 Gameplay 尚未完成，拒绝嵌套启动：" + _kind + "/" + _story + "/" + _node);

            _owner = owner;
            _kind = kind;
            _story = story;
            _node = node;
            _winTarget = winTarget;
            _loseTarget = loseTarget;
            _result = "";
            _lastKind = "";
            _lastResult = "";
            _lastOwner = "";
            _lastStory = "";
            ClearConfig();
        }

        /// <summary>
        /// Story 场景仍在时解析并冻结本场人物身份。Combat 加载后原版
        /// CharacterPlaceholder 已被卸载，不能到那时再猜人物名或立绘地址。
        /// </summary>
        internal static void BindCombatCharacter(string displayName, string idleAddress, bool player = false)
        {
            if (!PendingCombat)
                throw new InvalidOperationException("只能为已准备的 Combat 绑定人物身份");
            if (string.IsNullOrWhiteSpace(displayName))
                throw new ArgumentException("Combat 人物名称不能为空", "displayName");
            if (player)
            {
                CombatPlayerDisplayName = displayName.Trim();
                CombatPlayerIdleAddress = idleAddress ?? "";
                return;
            }
            _combatDisplayName = displayName.Trim();
            _combatIdleAddress = idleAddress ?? "";
        }

        internal static void Configure(string kind, string encoded,
            Func<string, string> resolveMusic = null, string roundScript = null)
        {
            if (!HasPending || !string.Equals(_kind, kind, StringComparison.Ordinal))
                throw new InvalidOperationException("Gameplay 配置必须紧跟对应的 prepare");
            if (encoded == null || encoded.Length > 8192)
                throw new ArgumentException("Gameplay 配置超过 8192 字符上限");
            CombatRoundScript rounds = null;
            if (!string.IsNullOrEmpty(roundScript))
            {
                if (!PendingCombat)
                    throw new ArgumentException("只有一对一决斗支持回合对白和结束回合");
                rounds = CombatRoundScript.Parse(roundScript);
                if (rounds.DrawTarget != null)
                    RequireSegment("draw", rounds.DrawTarget);
            }
            ClearConfig();
            if (encoded.Length == 0 && rounds == null) return;
            string[] fields = encoded.Length == 0 ? Array.Empty<string>() : encoded.Split(';');
            if (fields.Length > 128)
                throw new ArgumentException("Gameplay 配置字段过多");
            foreach (string field in fields)
            {
                int pivot = field.IndexOf('=');
                if (pivot <= 0) throw new ArgumentException("Gameplay 配置格式错误");
                string key = field.Substring(0, pivot);
                string value = field.Substring(pivot + 1);
                RequireSegment("config key", key);
                if (key == CombatRoundScript.ConfigKey)
                    throw new ArgumentException("回合配置需要独立参数");
                if (value.Length > 4096)
                    throw new ArgumentException("Gameplay 配置值过长：" + key);
                if (_config.ContainsKey(key))
                    throw new ArgumentException("Gameplay 配置字段重复：" + key);
                // Freeze the game music key while the Story music collection is available.
                if (key == "music" && value.Length > 0 && resolveMusic != null)
                    value = resolveMusic(value);
                _config.Add(key, value);
            }
            if (rounds != null)
            {
                _config.Add(CombatRoundScript.ConfigKey, roundScript);
                CombatRounds = rounds;
            }
            if (string.Equals(kind, "combat", StringComparison.Ordinal))
                CombatStatusLog.DumpConfig("configure");
        }

        internal static string ConfigString(string key)
        {
            string value;
            return _config.TryGetValue(key, out value) ? value : "";
        }

        internal static bool HasConfig(string key)
        {
            return _config.ContainsKey(key);
        }

        internal static bool TryConfigInt(string key, int min, int max, out int value)
        {
            value = 0;
            string raw;
            if (!_config.TryGetValue(key, out raw)) return false;
            if (!int.TryParse(raw, NumberStyles.Integer, CultureInfo.InvariantCulture, out value)
                || value < min || value > max)
                throw new InvalidOperationException("Gameplay 整数配置越界：" + key);
            return true;
        }

        internal static bool TryConfigFloat(string key, float min, float max, out float value)
        {
            value = 0f;
            string raw;
            if (!_config.TryGetValue(key, out raw)) return false;
            if (!float.TryParse(raw, NumberStyles.Float, CultureInfo.InvariantCulture, out value)
                || float.IsNaN(value) || float.IsInfinity(value) || value < min || value > max)
                throw new InvalidOperationException("Gameplay 小数配置越界：" + key);
            return true;
        }

        internal static bool RecordResult(string kind, string result)
        {
            if (!HasPending || !string.Equals(_kind, kind, StringComparison.Ordinal))
                return false;
            if (!string.Equals(result, "win", StringComparison.Ordinal)
                && !string.Equals(result, "lose", StringComparison.Ordinal)
                && !(result == "draw" && PendingCombat && CombatRounds?.DrawTarget != null))
                return false;
            if (_result.Length > 0)
                return string.Equals(_result, result, StringComparison.Ordinal);
            _result = result;
            _lastKind = kind;
            _lastResult = result;
            _lastOwner = _owner;
            _lastStory = _story;
            return true;
        }

        internal static string ReadLastResult(ModPackage package, string story, string kind)
        {
            string owner = Owner(package);
            RequireSegment("story", story);
            if (!string.IsNullOrEmpty(kind)) RequireSegment("kind", kind);
            if (!string.Equals(_lastOwner, owner, StringComparison.Ordinal)
                || !string.Equals(_lastStory, story, StringComparison.Ordinal))
                return "";
            if (!string.IsNullOrEmpty(kind)
                && !string.Equals(_lastKind, kind, StringComparison.Ordinal))
                return "";
            return _lastResult;
        }

        internal static string ConsumeResume(ModPackage package, string story)
        {
            string target = PeekResume(package, story);
            if (target.Length > 0) ClearPending();
            return target;
        }

        internal static string PeekResume(ModPackage package, string story)
        {
            if (!HasPending) return "";
            string owner = Owner(package);
            if (!string.Equals(_owner, owner, StringComparison.Ordinal)
                || !string.Equals(_story, story, StringComparison.Ordinal))
                throw new InvalidOperationException("Gameplay 结果所有者或剧情不匹配，拒绝消费");
            if (_result.Length == 0) return "";
            if (_result == "draw") return CombatRounds.DrawTarget;
            return string.Equals(_result, "win", StringComparison.Ordinal)
                ? _winTarget : _loseTarget;
        }

        internal static void Reset()
        {
            ClearPending();
            _lastKind = "";
            _lastResult = "";
            _lastOwner = "";
            _lastStory = "";
        }

        private static void ClearPending()
        {
            TransientContinuation = null;
            _owner = "";
            _kind = "";
            _story = "";
            _node = "";
            _winTarget = "";
            _loseTarget = "";
            _result = "";
            _combatDisplayName = "";
            _combatIdleAddress = "";
            CombatPlayerDisplayName = "";
            CombatPlayerIdleAddress = "";
            MusicOverrideApplied = false;
            ClearConfig();
        }

        private static void ClearConfig()
        {
            _config.Clear();
            CombatRounds = null;
        }

        private static string Owner(ModPackage package)
        {
            if (package == null) throw new ArgumentNullException("package");
            if (string.IsNullOrEmpty(package.Id)
                || string.IsNullOrEmpty(package.PackageFingerprint)
                || package.PackageFingerprint.Length != 64)
                throw new InvalidOperationException("Gameplay 会话缺少可信的包 id / 完整 SHA-256 身份");
            return package.Id + "\n" + package.PackageFingerprint;
        }

        private static void RequireSegment(string name, string value)
        {
            if (string.IsNullOrEmpty(value) || !Segment.IsMatch(value))
                throw new ArgumentException(name + " 必须是 1~64 位字母、数字、下划线或短横线");
        }
    }
}
