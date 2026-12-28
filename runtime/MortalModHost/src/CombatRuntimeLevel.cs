using System;
using System.Collections;
using System.Collections.Generic;
using System.IO;
using System.Reflection;
using HarmonyLib;
using Mortal.Combat;
using Mortal.Core;
using UnityEngine;
using UnityEngine.AddressableAssets;
using UnityEngine.ResourceManagement.AsyncOperations;
using UnityObject = UnityEngine.Object;

namespace MortalModHost
{
    /// <summary>
    /// 为每次 MOD 决斗即时创建隔离的 CombatLevel。原版 CL 不再作为本场人物、
    /// 背景、数值、事件或结果的配置来源；只从一个可运行条目保留引擎必须的音效/
    /// 音乐对象引用。赵活台词独立取通用表，不继承特定剧情对白。
    /// </summary>
    [HarmonyPatch(typeof(CombatLevelConfig), "Get")]
    internal static class CombatRuntimeLevelPatch
    {
        internal const string RuntimeLevelName = "CL_MORTALMODHOST_RUNTIME";
        private static CombatLevel _runtimeLevel;
        private static CombatStat _runtimeStat;
        internal static CombatStat SelectedPlayer { get; private set; }

        internal static bool OwnsPlayer(CombatStat stat)
        {
            return stat != null && SelectedPlayer != null && stat == SelectedPlayer;
        }
        private static CombatTalkingDialog _emptyDialog;
        private static CombatTalkingDialog _playerDialog;

        private static bool Prefix(CombatLevelConfig __instance, string name, ref CombatLevel __result)
        {
            if (!GameplaySession.PendingCombat
                || !string.Equals(name, RuntimeLevelName, StringComparison.Ordinal))
                return true;
            try
            {
                Clear();
                __result = Build(__instance);
                return false;
            }
            catch (Exception ex)
            {
                GameplayOverrideFailure.Abort("决斗运行配置", ex);
                __result = null;
                return false;
            }
        }

        private static CombatLevel Build(CombatLevelConfig config)
        {
            if (config == null || config.List == null)
                throw new InvalidOperationException("CombatLevelConfig 不可用");
            CustomGameplayRuntime.ValidateDuelEffects(CombatManager.Instance.EffectDatabase);
            CustomGameplayRuntime.ValidateOfficialSupports(CombatManager.Instance.EffectDatabase);
            string character = GameplaySession.ConfigString("character");
            CombatStat identity = CombatCharacterPolicy.IsUserCharacter(character) ? null
                : BattleOverrideResolver.TryResolveOfficialCombatStat(config, character, GameplaySession.CombatIdleAddress);
            CombatLevel source = null;
            for (int i = 0; i < config.List.Count; i++)
            {
                CombatLevel candidate = config.List[i];
                if (candidate == null || candidate.EnemyStat == null
                    || candidate.MusicData == null) continue;
                if (identity != null && candidate.EnemyStat == identity)
                {
                    source = candidate;
                    break;
                }
                if (source == null) source = candidate;
            }
            if (source == null)
                throw new InvalidOperationException("找不到可用于创建临时 CombatLevel 的原版依赖");

            _runtimeLevel = UnityObject.Instantiate(source);
            _runtimeLevel.name = RuntimeLevelName;
            _runtimeStat = UnityObject.Instantiate(identity != null ? identity : source.EnemyStat);
            _runtimeStat.name = RuntimeLevelName + "_STAT";
            ResetAuthorFacingState(_runtimeStat);
            CombatStatOverridePatch.ApplyConfiguredValues(_runtimeStat);
            if (GameplaySession.HasSelectedCombatPlayer)
            {
                string id = GameplaySession.ConfigString("player_character").Trim();
                CombatStat selected = CombatCharacterPolicy.IsUserCharacter(id) ? null
                    : BattleOverrideResolver.TryResolveOfficialCombatStat(config, id,
                        GameplaySession.CombatPlayerIdleAddress);
                // A portrait-only character still needs an NPC controller for action events.
                // Never inherit the opponent's authored stats, even for identical IDs.
                if (selected == null)
                {
                    foreach (CombatLevel level in config.List)
                    {
                        CombatStat candidate = level == null ? null : level.EnemyStat;
                        if (candidate == null || candidate.CharacterPrefab == null
                            || candidate.CombatAvatar == null
                            || candidate.CharacterPrefab.GetComponent<CombatEnemyController>() == null) continue;
                        selected = candidate;
                        break;
                    }
                }
                if (selected == null || selected.CharacterPrefab == null
                    || selected.CharacterPrefab.GetComponent<CombatEnemyController>() == null)
                    throw new InvalidOperationException("决斗我方没有可用的角色控制器：" + id);
                SelectedPlayer = UnityObject.Instantiate(selected);
                SelectedPlayer.name = RuntimeLevelName + "_PLAYER";
                ResetAuthorFacingState(SelectedPlayer);
                CombatStatOverridePatch.ApplyConfiguredValues(SelectedPlayer, true);
            }
            _emptyDialog = ScriptableObject.CreateInstance<CombatTalkingDialog>();
            _emptyDialog.NormalTalk = EmptyStrings();
            _emptyDialog.GoodTalk = EmptyStrings();
            _emptyDialog.BadTalk = EmptyStrings();
            _emptyDialog.StopAction = EmptyStrings();
            _emptyDialog.StopTalk = EmptyStrings();
            _emptyDialog.TalkAttacked = EmptyStrings();
            _emptyDialog.Coward = EmptyStrings();
            _emptyDialog.AutoAttack = EmptyStrings();
            _emptyDialog.NoAction = EmptyStrings();

            Traverse fields = Traverse.Create(_runtimeLevel);
            fields.Field("_desc").SetValue("MortalModHost runtime combat");
            // 正常路径会在同一加载协程内换成作者选择的独立背景。保留这个值只作
            // Addressables/内嵌映射损坏时的无崩溃兜底，不参与正常配置选择。
            fields.Field("_deadEnd").SetValue(false);
            fields.Field("_deadLibrary").SetValue(null);
            fields.Field("_enemyStat").SetValue(_runtimeStat);
            fields.Field("_enemyTalking").SetValue(_emptyDialog);
            // LoadCombatLevelAsset calls SetTalkingDialog before the first action.
            // The chosen enemy's level can use a story-specific player dialogue.
            if (!GameplaySession.HasSelectedCombatPlayer)
            {
                foreach (CombatLevel level in config.List)
                {
                    var dialog = level == null ? null : level.PlayerTalking;
                    if (dialog == null || dialog.name != "Player_台詞_通用"
                        || dialog.NormalTalk == null || dialog.NormalTalk.Length == 0) continue;
                    _playerDialog = UnityObject.Instantiate(dialog);
                    break;
                }
            }
            if (_playerDialog == null && !GameplaySession.HasSelectedCombatPlayer)
                Debug.LogWarning("[MortalModHost] 找不到赵活通用台词，当前决斗将跳过嘴功语录");
            fields.Field("_playerTalking").SetValue(_playerDialog != null ? _playerDialog : _emptyDialog);
            fields.Field("_talkingEvent").SetValue(null);
            fields.Field("_winResult").SetValue(new CombatResultFlag[0]);
            fields.Field("_loseResult").SetValue(new CombatResultFlag[0]);
            fields.Field("_conditionResult").SetValue(new CombatConditionResultFlag[0]);
            Sprite preparedBackground = CombatBackgroundOverridePatch.GetPreparedSprite(
                CombatManager.Instance);
            if (preparedBackground != null)
                fields.Field("_backImage").SetValue(preparedBackground);
            _runtimeLevel.Events = new List<CombatEventData>();
            LuaManagerPatch.Log?.LogInfo(
                "已即时创建隔离 CombatLevel；未继承任何固定 CL 的背景、事件、结果或作者数值");
            return _runtimeLevel;
        }

        private static void ResetAuthorFacingState(CombatStat stat)
        {
            stat.MaxHealth = 100;
            stat.DefaultHealth = 100;
            stat.MaxStamina = 100;
            stat.DefaultStamina = 100;
            stat.Strength = 0;
            stat.Stamina = 0;
            stat.Dexterity = 0;
            stat.Talking = 0;
            stat.Defence = 0;
            stat.Sword = 0;
            stat.Fist = 0;
            stat.MartialWeapon = 0;
            stat.Internal = 0;
            stat.Mental = 0;
            stat.Disposition = 0;
            stat.Training = 0;
            // 原版以 50 为道德中性分界；未填写时不能把对手默认为恶人。
            stat.Karma = 50;
            stat.Behaviour = 0;
            stat.PoisonResist = 0;
            stat.ParalyzedResist = 0;
            stat.WeaponPoisonValue = 0;
            stat.WeaponParalyzedValue = 0;
            stat.Confucianism = 0;
            stat.Buddhism = 0;
            stat.Taoism = 0;
            stat.Xingyi = 0;
            stat.StrategyLevel = 0;
            stat.WeaponHitAddition = 0;
            stat.WeaponDamageAddition = 0;
            stat.WeaponDiceAddition = 0;
            stat.AttackDamageAddition = 0;
            stat.AttackDiceAddition = 0;
            // 2026-10-17 现版 Mortal.Combat.CombatStat 已移除这两个字段。
            // 旧版仍需清空克隆对象上的加成；反射只处理这些已知旧字段，
            // 不把移除的字段猜测映射到现版的其它数值。
            AccessTools.Field(typeof(CombatStat), "HealthAddition")?.SetValue(stat, 0);
            AccessTools.Field(typeof(CombatStat), "BlockAbsorbAddition")?.SetValue(stat, 0f);
            stat.BlockDodgeAddition = 0f;
            stat.BlockParryAddition = 0f;
            stat.AttackParryAddition = 0f;
            // GetUltimateDamage 最后直接乘此倍率，0 会让旧 Story 的绝招恒为零伤害。
            stat.UltimateDamageRate = 1f;
            stat.DefenceAddition = 0;
            // 同样仅旧版存在；现版继续使用 CombatStat.Reset() 初始化状态。
            AccessTools.Field(typeof(CombatStat), "IgnoreNormalMode")?.SetValue(stat, false);
            stat.TalentItems = new List<CombatTalentItem>();
            stat.TalkRate = 0f;
            stat.AttackRate = 1f;
            stat.WeaponkRate = 0f;
            stat.UltimateRate = 0f;
            stat.BlockRate = 0f;
            stat.Reset();
        }

        private static string[] EmptyStrings() { return new string[0]; }

        internal static void Clear()
        {
            if (_runtimeLevel != null) UnityObject.Destroy(_runtimeLevel);
            if (_runtimeStat != null) UnityObject.Destroy(_runtimeStat);
            if (SelectedPlayer != null) UnityObject.Destroy(SelectedPlayer);
            SelectedPlayer = null;
            if (_emptyDialog != null) UnityObject.Destroy(_emptyDialog);
            if (_playerDialog != null) UnityObject.Destroy(_playerDialog);
            _runtimeLevel = null;
            _runtimeStat = null;
            _emptyDialog = null;
            _playerDialog = null;
        }
    }

    /// <summary>
    /// 从构建时提取并内嵌的官方 view 映射解析 Addressables 地址。不能依赖
    /// StoryViewImage 实例：章节首节点/试玩直达时它可能尚未创建。
    /// </summary>
    [HarmonyPatch(typeof(CombatManager), "LoadCombatLevelAsset")]
    internal static class CombatBackgroundOverridePatch
    {
        private static string _address;
        private static string _combatSpriteName;
        private static readonly Dictionary<int, AsyncOperationHandle<Sprite>> Handles =
            new Dictionary<int, AsyncOperationHandle<Sprite>>();
        private static Dictionary<string, string> _addresses;
        private static int _preparedManagerId;
        private static Sprite _preparedSprite;

        internal static void Capture()
        {
            _address = null;
            _combatSpriteName = null;
            try
            {
                string background = GameplaySession.ConfigString("background");
                if (string.IsNullOrWhiteSpace(background))
                    throw new InvalidOperationException("Combat 缺少独立 background");
                if (CombatBackgroundAddressPolicy.TryGetCombatSpriteName(background, out _combatSpriteName))
                {
                    LuaManagerPatch.Log?.LogInfo("Combat 专用背景已选择：" + _combatSpriteName);
                    return;
                }
                _address = OfficialViewAddress(background);
                if (string.IsNullOrEmpty(_address))
                    throw new InvalidOperationException("找不到官方背景：" + background);
                LuaManagerPatch.Log?.LogInfo(
                    "Combat 独立背景已绑定：" + background + " / " + _address);
            }
            catch (Exception ex)
            {
                // 背景是显示层；映射/Addressables 故障不得再让决斗节点抛出 Lua
                // 异常或把玩家踢回 Free。Combat 会保留临时关卡的可用背景。
                _address = null;
                LuaManagerPatch.Log?.LogError(
                    "Combat 独立背景解析失败；保留可用背景继续决斗：" + ex);
            }
        }

        internal static string OfficialViewAddress(string view)
        {
            EnsureAddressMap();
            return _addresses.TryGetValue(view, out string address) ? address : null;
        }

        private static void EnsureAddressMap()
        {
            if (_addresses != null) return;
            var parsed = new Dictionary<string, string>(StringComparer.Ordinal);
            Assembly assembly = Assembly.GetExecutingAssembly();
            using (Stream stream = assembly.GetManifestResourceStream("MortalModHost.view_map.json"))
            {
                if (stream == null) throw new InvalidOperationException("内嵌官方 view 映射缺失");
                using (var reader = new StreamReader(stream))
                {
                    var root = MiniJson.Parse(reader.ReadToEnd()) as Dictionary<string, object>;
                    if (root == null) throw new InvalidOperationException("内嵌官方 view 映射格式错误");
                    foreach (KeyValuePair<string, object> pair in root)
                    {
                        var item = pair.Value as Dictionary<string, object>;
                        object raw;
                        string address = item != null && item.TryGetValue("address", out raw)
                            ? raw as string : null;
                        if (!CombatBackgroundAddressPolicy.IsOfficialImageAddress(address))
                            throw new InvalidOperationException("官方 view 地址越界：" + pair.Key);
                        parsed.Add(pair.Key, address);
                    }
                }
            }
            if (parsed.Count == 0) throw new InvalidOperationException("内嵌官方 view 映射为空");
            _addresses = parsed;
        }

        private static void Postfix(CombatManager __instance, ref IEnumerator __result)
        {
            if (!GameplaySession.PendingCombat || __instance == null) return;
            __result = Wrap(__instance, __result);
        }

        private static IEnumerator Wrap(CombatManager manager, IEnumerator original)
        {
            // 原版 Start 在 LoadCombatLevelAsset 返回后才 Reset CombatRound，而
            // LoadCombatLevelAsset 末尾已经 StartCoroutine(InitCombatRound)。不能在
            // 原协程结束后再异步等背景，否则 InitCombatRound 先 NextRound、随后被
            // Start 的 Reset 改回 0。先完成背景请求，再让原版按正常顺序运行。
            string address = _address;
            string combatSpriteName = _combatSpriteName;
            int managerId = manager != null ? manager.GetInstanceID() : 0;
            bool failed = false;
            if (combatSpriteName != null)
            {
                try
                {
                    _preparedSprite = ResolveCombatSprite(manager, combatSpriteName);
                    _preparedManagerId = managerId;
                    LuaManagerPatch.Log?.LogInfo("Combat 专用背景已从原版关卡引用读取：" + combatSpriteName);
                }
                catch (Exception error)
                {
                    GameplayOverrideFailure.Abort("决斗专用背景", error);
                    failed = true;
                }
                if (failed) yield break;
            }
            else if (!string.IsNullOrEmpty(address))
            {
                AsyncOperationHandle<Sprite> handle = Addressables.LoadAssetAsync<Sprite>(address);
                if (managerId != 0) Handles[managerId] = handle;
                if (!handle.IsDone) yield return handle;
                if (handle.Status == AsyncOperationStatus.Succeeded && handle.Result != null)
                {
                    _preparedManagerId = managerId;
                    _preparedSprite = handle.Result;
                    LuaManagerPatch.Log?.LogInfo(
                        "Combat 独立背景已预载，交由原版关卡初始化应用：" + address);
                }
                else
                {
                    LuaManagerPatch.Log?.LogError(
                        "Combat 背景载入失败；保留可用背景继续决斗：" + address);
                }
            }
            else
            {
                LuaManagerPatch.Log?.LogWarning("Combat 独立背景不可用；保留可用背景继续决斗");
            }
            while (original != null && original.MoveNext()) yield return original.Current;
            if (manager != null && GameplaySession.PendingCombat)
                CombatLayout.ApplyBackground(manager);
        }

        private static Sprite ResolveCombatSprite(CombatManager manager, string name)
        {
            CombatLevelConfig config = Traverse.Create(manager).Field("_levelConfig").GetValue<CombatLevelConfig>();
            if (config == null || config.List == null) throw new InvalidOperationException("CombatLevelConfig 不可用");
            Sprite selected = null;
            foreach (CombatLevel level in config.List)
            {
                Sprite sprite = level != null ? level.BackImage : null;
                if (sprite == null || !string.Equals(sprite.name, name, StringComparison.Ordinal)) continue;
                if (selected != null && selected.GetInstanceID() != sprite.GetInstanceID())
                    throw new InvalidOperationException("原版存在不同的同名决斗背景，无法唯一定位：" + name);
                selected = sprite;
            }
            if (selected == null) throw new InvalidOperationException("本机原版关卡中没有此决斗背景：" + name);
            return selected;
        }

        internal static Sprite GetPreparedSprite(CombatManager manager)
        {
            if (manager == null || manager.GetInstanceID() != _preparedManagerId) return null;
            return _preparedSprite;
        }

        internal static void Clear(CombatManager manager)
        {
            if (manager == null) return;
            int managerId = manager.GetInstanceID();
            CombatLayout.RestoreBackground(manager);
            if (_preparedManagerId == managerId)
            {
                _preparedManagerId = 0;
                _preparedSprite = null;
            }
            AsyncOperationHandle<Sprite> handle;
            if (!Handles.TryGetValue(managerId, out handle)) return;
            Addressables.Release(handle);
            Handles.Remove(managerId);
        }
    }
}
