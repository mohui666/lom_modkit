using System;
using System.Collections.Generic;
using System.IO;
using System.Reflection;
using System.Text;
using System.Threading.Tasks;
using BepInEx;
using BepInEx.Configuration;
using BepInEx.Logging;
using BepInEx.Unity.Mono;
using BepInEx.Unity.Mono.Configuration;
using HarmonyLib;
using Mortal.Combat;
using BattleGameLevelManager = Mortal.Battle.GameLevelManager;
using BattleGameOverType = Mortal.Battle.GameOverType;
using Mortal.Core;
using Mortal.Free;
using Mortal.Story;
using UnityEngine;
using UnityEngine.InputSystem;

namespace MortalModHost
{
    /// <summary>
    /// 活侠传 mod 宿主插件入口：发现 .lommod 包 → 解析 → Harmony 注入 LuaManager → Free 场景内 IMGUI 菜单演出。
    /// 运行行为契约见 docs/chs/mod_format.md §6。
    /// </summary>
    [BepInPlugin(GUID, NAME, VERSION)]
    [BepInDependency(CoffeeCompanionCompatibility.Guid, BepInDependency.DependencyFlags.SoftDependency)]
    public class Plugin : BaseUnityPlugin
    {
        public const string GUID = "com.mohui666.mortalmodhost";
        public const string NAME = "MortalModHost";
        public const string VERSION = "1.8.1";

        internal static Plugin Instance { get; private set; }

        private static readonly KeyboardShortcut CompanionMenuKey = new KeyboardShortcut(KeyCode.F11);
        private static readonly KeyboardShortcut CompanionStoryKey = new KeyboardShortcut(KeyCode.F11, KeyCode.LeftShift);
        private static readonly KeyboardShortcut CompanionDebuggerKey = new KeyboardShortcut(KeyCode.F11, KeyCode.LeftControl);
        private static readonly KeyboardShortcut CompanionBookmarkKey = new KeyboardShortcut(KeyCode.F11, KeyCode.LeftAlt);

        private const int WindowId = 886310; // IMGUI 窗口 id，取个不易与其他插件撞车的数
        private const int DebugWindowId = 886311;

        /// <summary>本轮解析到的全部 mod 包（patch 与菜单共用）。</summary>
        internal static List<ModPackage> LoadedMods { get; private set; }
        internal string LastNavigationError { get; private set; }
        internal static bool CanScheduleEvents { get { return Instance!=null && Instance._runtimeReady && Instance._enabled.Value && !Instance._disablePendingForDisclosure && ModPlayModeSession.Selected != ModPlayModeKind.Original; } }

        internal static ModPackage FindCampaignPackage(string campaignId)
        {
            if (string.IsNullOrEmpty(campaignId) || LoadedMods == null) return null;
            for (int i = 0; i < LoadedMods.Count; i++)
            {
                ModPackage package = LoadedMods[i];
                if (package != null
                    && string.Equals(package.CampaignId, campaignId, StringComparison.Ordinal))
                    return package;
            }
            return null;
        }

        internal static ModPackage FindPackageForSlot(string slot)
        {
            if (string.IsNullOrEmpty(slot) || LoadedMods == null) return null;
            for (int i = 0; i < LoadedMods.Count; i++)
            {
                ModPackage package = LoadedMods[i];
                if (package != null && CampaignIdentity.OwnsSlot(package.CampaignId, slot))
                    return package;
            }
            return null;
        }

        private ConfigEntry<bool> _enabled;
        private ConfigEntry<KeyboardShortcut> _menuHotkey;
        private ConfigEntry<string> _menuLanguage;
        private ConfigEntry<KeyboardShortcut> _vanillaStoryHotkey;
        private ConfigEntry<KeyboardShortcut> _debuggerHotkey;
        private ConfigEntry<KeyboardShortcut> _storyBookmarkHotkey;
        private ConfigEntry<bool> _hotkeyMigrationCompleted;
        private ConfigEntry<string> _lastSelectedCampaignId;
        private bool _harmonyPatched;
        private bool _runtimeReady;
        private bool _disablePendingForDisclosure;
        private bool _applicationQuitting;
        private bool _originalRunInBackground;
        private bool _runInBackgroundOverridden;

        private bool _showMenu;
        private bool _showMenuLanguagePicker;
        private static readonly string[] MenuLanguageCodes = { "", "chs", "cht", "ja", "ko" };
        private static readonly string[] MenuLanguageNames = { "", "简体中文", "繁體中文", "日本語", "한국어" };
        private bool _inTitleScene; // 当前菜单是否处于标题画面（Title 场景仅提供战役区）
        private bool _titleFallbackMenu;
        private Rect _windowRect;
        private int _menuTab;
        private int _menuScreenWidth, _menuScreenHeight;
        private Vector2 _scroll;
        private float _nextPreviewPoll;
        private PreviewRequest _loadedPreviewRequest;
        private (long Length, long Created, long Written) _loadedPreviewPackage;
        private PreviewScan _pendingPreviewScan;
        private string _previewWaitingScene = "";
        private bool _showDebugger;
        private Rect _debugWindowRect = new Rect(20f, 20f, 520f, 680f);
        private Vector2 _debugScroll;
        private GameObject _debugInputCanvas;
        private RectTransform _debugInputRect;

        private void Awake()
        {
            VideoWorkerRuntime.Initialize();
            try { InitializeRuntime(); }
            catch (Exception error)
            {
                VideoWorkerRuntime.InitializationFailed(error);
                throw;
            }
        }

        private void InitializeRuntime()
        {
            Instance = this;
            _enabled = Config.Bind("General", "Enabled", true,
                "总开关。false 时禁用热键、mod 菜单与 LuaManager 注入；若 mod 剧情正在演出，为保持强制披露，会延迟到回到官方枢纽后卸载补丁。");
            _menuHotkey = Config.Bind("General", "MenuHotkey", new KeyboardShortcut(KeyCode.F8),
                "打开/关闭 mod 菜单的快捷键（Free 自由场景与 Title 标题画面生效，契约 §6.3）。旧默认 F9 与同机 MortalInstantWin 冲突，启动时自动迁移为 F8。");
            _menuLanguage = Config.Bind("General", "ToolsLanguage", "", new ConfigDescription(
                "开发工具界面语言；空值跟随游戏，chs 简体、cht 繁体、ja 日语、ko 韩语。只影响工具界面，不切换游戏或作品语言。",
                new AcceptableValueList<string>("", "chs", "cht", "ja", "ko")));
            I18n.SetMenuLanguage(_menuLanguage.Value);
            _vanillaStoryHotkey = Config.Bind("General", "VanillaStoryHotkey", new KeyboardShortcut(KeyCode.F7),
                "切换「禁用原版游戏剧情」的全局临时开关（任意场景可切换；会话级，不持久化）。开启后跳过返回 Free 时自动触发及地点点击触发的官方主线、支线和默认脚本，mod 触发器仍优先。");
            _debuggerHotkey = Config.Bind("Development", "DebuggerHotkey", new KeyboardShortcut(KeyCode.F10),
                "仅编辑器 F5 开发包生效：显示/隐藏 Runtime Debugger。正式 Mod 不启用调试器。");
            _storyBookmarkHotkey = Config.Bind("General", "StoryBookmarkHotkey", new KeyboardShortcut(KeyCode.F6,KeyCode.LeftControl),
                "标记当前原版章节与对白，供编辑器快速定位；同时更新只读任务时间线。默认 Ctrl+F6。");
            _hotkeyMigrationCompleted = Config.Bind("Migration", "MenuHotkeyF9ToF8Completed", false,
                "内部一次性迁移标记。设为 true 后 Runtime 不会再自动改写 MenuHotkey。除非排查旧配置迁移，请勿修改。");
            _lastSelectedCampaignId = Config.Bind("Campaign", "LastSelectedCampaignId", "",
                "最近一次在官方 MOD 战役页选择的稳定 campaign_id。仅用于显示最近入口，不会自动开始或读档。");
            AutoDialogueRuntime.Speed = Config.Bind("Dialogue", "AutoSpeed", AutoDialogueSpeed.Standard,
                "MOD 自动播放阅读速度：Slow / Standard / Fast。文字显示完成后按字数计时，语音结束后至少保留0.3秒。");
            MigrateLegacyHotkey();

            // 契约 §6.13：死亡/结局文本覆盖的静态初始态（重复启动时防止残留上次会话的文本）
            ModOverlay.Clear();
            // 契约 §2：mod 战役运行态同样重置（插件重载后不残留旧战役的禁原版事件状态）
            ModCampaignState.Clear();
            BattleNamedCharacterPatch.ClearNamedTemplates();
            GameplaySession.Reset();
            ModQuestSession.Reset();
            PersistentModState.Log = Logger;
            PersistentModState.Initialize(Path.Combine(
                Paths.ConfigPath, "MortalModHost", "campaign_state"));
            GameplayCheckpointStore.Initialize(Path.Combine(
                Paths.ConfigPath, "MortalModHost", "campaign_state"));
            AddonSaveDependencies.Initialize(Path.Combine(
                Paths.ConfigPath, "MortalModHost", "campaign_state"));
            ModSaveIsolation.Log = Logger;
            ModSaveIsolation.Initialize(SaveSystem.Instance);

            // mods 目录：BepInEx/plugins/MortalModHost/mods/（契约 §6.1）
            string modsDir = Path.Combine(Paths.PluginPath, "MortalModHost", "mods");
            Logger.LogInfo("MortalModHost " + VERSION + " 启动；游戏版本 "
                + (string.IsNullOrEmpty(Application.version) ? "<unknown>" : Application.version)
                + "；扫描 mods 目录：" + modsDir);

            ApplyModScan(ScanMods(modsDir, Application.version, null));

            if (_enabled.Value)
            {
                EnableBackgroundExecution();
                ApplyHarmonyPatch();
            }
            else
                Logger.LogInfo("MortalModHost 已禁用：未挂载 Harmony 补丁");
            _enabled.SettingChanged += OnEnabledChanged;
            VideoWorkerRuntime.RequireRuntime(_runtimeReady);
        }

        private void OnEnabledChanged(object sender, EventArgs args)
        {
            if (_enabled.Value)
            {
                _disablePendingForDisclosure = false;
                EnableBackgroundExecution();
                ApplyHarmonyPatch();
                if (_runtimeReady)
                    Logger.LogInfo("MortalModHost 已启用");
                else
                    Logger.LogError("MortalModHost 无法安全挂载运行时，MOD 演出入口保持关闭");
                return;
            }

            _showMenu = false;
            if (ModDisclosurePolicy.ShouldDeferHostDisable(ModDisclosure.Active))
            {
                // 已开演的 mod 协程不会因 Unpatch 自动停止。此时强拆补丁/台标会给出
                // 一键隐藏「非官方剧情」披露的路径，因此延迟到官方 Title/Free 再完成禁用。
                _disablePendingForDisclosure = true;
                Logger.LogWarning("当前 mod 剧情仍在演出：已关闭菜单/热键，将在回到 Title/Free 后卸载补丁；非官方剧情披露会保持。");
                return;
            }

            CompleteDisable();
        }

        private void CompleteDisable()
        {
            RouteRuntimeCapture.Reset();
            _disablePendingForDisclosure = false;
            VanillaModCampaignPanel.Remove();
            RemoveHarmonyPatches();
            LuaManagerPatch.CleanupRuntimeState();
            RestoreBackgroundExecution();
            _showMenu = false;
            ModCampaignState.Clear();
            BattleNamedCharacterPatch.ClearNamedTemplates();
            GameplaySession.Reset();
            ModQuestSession.Reset();
            PersistentModState.ResetMemory();
            ModOverlay.Clear();
            ModDisclosure.Disable();
            CustomAudioPlayer.ReleaseAll();
            CustomCharacterRuntime.ClearAll();
            CombatCustomAvatarPatch.Clear();
            CombatStatOverridePatch.Clear();
            CustomImageRuntime.ClearAll();
            CustomGameplayRuntime.Clear();
            Logger.LogInfo("MortalModHost 已禁用：Harmony 补丁及运行态效果已清除");
        }

        /// <summary>
        /// 旧版本默认热键是 F9，与同机 MortalInstantWin 冲突；现默认改 F8。
        /// 已有 cfg 里 MenuHotkey 若仍是 F9（旧默认残留），首次改写为 F8 并记录完成标记。
        /// 标记落盘后永不重复迁移，因此用户之后主动设置 F9 不会在下次启动被覆盖。
        /// </summary>
        private void MigrateLegacyHotkey()
        {
            if (_hotkeyMigrationCompleted.Value) return;
            try
            {
                string path = Config.ConfigFilePath;
                string migrated;
                bool markCompleted;
                bool changed = HotkeyMigration.TryRewriteLegacyHotkeyOnce(
                    File.Exists(path) ? File.ReadAllText(path) : "",
                    _hotkeyMigrationCompleted.Value,
                    out migrated,
                    out markCompleted);
                if (changed)
                {
                    File.WriteAllText(path, migrated);
                    Config.Reload();
                    Logger.LogInfo("检测到旧默认热键 F9 残留（与 MortalInstantWin 冲突），已一次性迁移为 F8。");
                }
                else if (_menuHotkey.Value.MainKey == KeyCode.F9 && !HasModifiers(_menuHotkey.Value))
                {
                    // cfg 文件缺失或该行未落盘：直接改当前值（BepInEx 会自动保存）
                    _menuHotkey.Value = new KeyboardShortcut(KeyCode.F8);
                    Logger.LogInfo("检测到旧默认热键 F9，已迁移为 F8。");
                }
                if (markCompleted)
                {
                    _hotkeyMigrationCompleted.Value = true;
                    Config.Save();
                }
            }
            catch (Exception ex)
            {
                Logger.LogWarning("热键 F9→F8 迁移失败：" + ex.Message);
            }
        }

        private void EnableBackgroundExecution()
        {
            if (_runInBackgroundOverridden) return;
            _originalRunInBackground = Application.runInBackground;
            Application.runInBackground = true;
            _runInBackgroundOverridden = true;
            Logger.LogInfo("已开启 runInBackground（失焦时 Update 仍跑）");
        }

        private void RestoreBackgroundExecution()
        {
            if (!_runInBackgroundOverridden) return;
            Application.runInBackground = _originalRunInBackground;
            _runInBackgroundOverridden = false;
            Logger.LogInfo("已恢复 runInBackground 原值：" + _originalRunInBackground);
        }

        private static bool HasModifiers(KeyboardShortcut shortcut)
        {
            foreach (KeyCode modifier in shortcut.Modifiers) return true;
            return false;
        }

        /// <summary>挂 Harmony patch。目标方法/字段找不到时明确报错而不是静默失效。</summary>
        private void ApplyHarmonyPatch()
        {
            if (_harmonyPatched) return;
            _runtimeReady = false;
            LuaManagerPatch.Log = Logger;
            PlaytestStatusRuntime.LogError = message => Logger.LogError(message);
            NewGameDataPatch.Log = Logger;
            FreePositionPatch.Log = Logger;
            ScenarioRuntime.Log = Logger;
            MoodControl.Log = Logger;
            ReadTextPatch.Log = Logger;
            GameOverOverlayPatch.Log = Logger;
            EndGamePanelOverlayPatch.Log = Logger;
            LegendTextRuntime.Log = Logger;
            EndGameOverlayPatch.Log = Logger;
            ModOverlay.Log = Logger;
            NewGamePlusPatch.Log = Logger;
            DiceRevolutionPatch.Log = Logger;
            VanillaStorySwitch.Log = Logger;
            CharacterIntroSupport.Log = Logger;
            CustomAudioPlayer.Log = Logger;
            CustomAudioPlayer.Init(this);
            CustomCharacterRuntime.Log = Logger;
            CustomCharacterRuntime.Init(this);
            CharacterLayoutRuntime.Init(this);
            CharacterRotationRuntime.Init(this);
            EffectRuntime.Init(this);
            EffectPreviewCapture.Init(this);
            VideoRenderRuntime.Init(this);
            CustomImageRuntime.Log = Logger;
            CustomImageRuntime.Init(this);
            EventPictureRuntime.Init(this);
            ModDisclosure.Log = Logger;

            bool ok = true;
            ok &= CheckTarget("StoryManager._autoDialog", AccessTools.Field(typeof(StoryManager), "_autoDialog"));
            ok &= CheckTarget("StoryManager._skipDialog", AccessTools.Field(typeof(StoryManager), "_skipDialog"));
            ok &= CheckTarget("LuaManager.ExecuteLuaScript",
                AccessTools.Method(typeof(LuaManager), "ExecuteLuaScript"));
            ok &= CheckTarget("SaveSystem.NewGameData",
                AccessTools.Method(typeof(SaveSystem), "NewGameData"));
            ok &= CheckTarget("SaveSystem.SetSlot",
                AccessTools.Method(typeof(SaveSystem), "SetSlot", new Type[] { typeof(string) }));
            ok &= CheckTarget("SaveSystem.LoadGameData",
                AccessTools.Method(typeof(SaveSystem), "LoadGameData", Type.EmptyTypes));
            ok &= CheckTarget("SaveSystem.SaveGameData",
                PersistentStateSavePatch.TargetMethod());
            ok &= CheckTarget("SaveGamePanel.OnPanelOpen",
                AccessTools.Method(typeof(SaveGamePanel), "OnPanelOpen", Type.EmptyTypes));
            ok &= CheckTarget("SaveGamePanel._saveSlots",
                AccessTools.Field(typeof(SaveGamePanel), "_saveSlots"));
            ok &= CheckTarget("SaveSlotPanel.Setup",
                AccessTools.Method(typeof(SaveSlotPanel), "Setup", Type.EmptyTypes));
            ok &= CheckTarget("SaveSlotPanel._slot",
                AccessTools.Field(typeof(SaveSlotPanel), "_slot"));
            ok &= CheckTarget("SaveSystem.AutoSaveStoryData",
                AccessTools.Method(typeof(SaveSystem), "AutoSaveStoryData", Type.EmptyTypes));
            ok &= CheckTarget("SaveSystem.AutoSaveFreeData",
                AccessTools.Method(typeof(SaveSystem), "AutoSaveFreeData", Type.EmptyTypes));
            ok &= CheckTarget("SaveSystem.AutoSaveBattleData",
                AccessTools.Method(typeof(SaveSystem), "AutoSaveBattleData", Type.EmptyTypes));
            ok &= CheckTarget("SaveSystem.AutoSaveData(string)",
                AccessTools.Method(typeof(SaveSystem), "AutoSaveData", new Type[] { typeof(string) }));
            ok &= CheckTarget("SaveSystem.AutoLoadGameData(string)",
                AccessTools.Method(typeof(SaveSystem), "AutoLoadGameData", new Type[] { typeof(string) }));
            ok &= CheckTarget("SaveSystem.SaveUniverseData",
                AccessTools.Method(typeof(SaveSystem), "SaveUniverseData", Type.EmptyTypes));
            ok &= CheckTarget("SaveSystem._currentSlot",
                AccessTools.Field(typeof(SaveSystem), "_currentSlot"));
            ok &= CheckTarget("MenuPanel.LoadButtonClick",
                AccessTools.Method(typeof(MenuPanel), "LoadButtonClick", Type.EmptyTypes));
            ok &= CheckTarget("MenuPanel._loadPanel",
                AccessTools.Field(typeof(MenuPanel), "_loadPanel"));
            ok &= CheckTarget("PausePanel.LoadButtonClick",
                AccessTools.Method(typeof(Mortal.Battle.PausePanel), "LoadButtonClick", Type.EmptyTypes));
            ok &= CheckTarget("PausePanel._loadPanel",
                AccessTools.Field(typeof(Mortal.Battle.PausePanel), "_loadPanel"));
            ok &= CheckTarget("FreePositionData.GetExecuteScript",
                AccessTools.Method(typeof(FreePositionData), "GetExecuteScript"));
            ok &= CheckTarget("FreeManager.Start",AccessTools.Method(typeof(FreeManager),"Start",Type.EmptyTypes));
            ok &= CheckTarget("LuaManager.ChangeScene",AccessTools.Method(typeof(LuaManager),"ChangeScene",new Type[]{typeof(string),typeof(string),typeof(string)}));
            foreach (string field in new[]{"_menuOpen","_saveOpen","_statOpen"})
                ok &= CheckTarget("FreeManager."+field,AccessTools.Field(typeof(FreeManager),field));
            ok &= CheckTarget("PositionController.OnPositionClick",
                AccessTools.Method(typeof(PositionController), "OnPositionClick"));
            ok &= CheckTarget("PositionController.HasTriggerSubMissions",
                AccessTools.Method(typeof(PositionController), "HasTriggerSubMissions"));
            ok &= CheckTarget("MissionManagerData.get_MainMissionStart",
                AccessTools.Method(typeof(MissionManagerData), "get_MainMissionStart"));
            ok &= CheckTarget("MissionManagerData.UpdateCheckMissions",
                MissionRefresh<MissionManagerData>.Target);
            ok &= CheckTarget("MissionManagerData.HasAnyMissionTrigger",
                AccessTools.Method(typeof(MissionManagerData), "HasAnyMissionTrigger"));
            ok &= CheckTarget("PositionController._positionData",
                AccessTools.Field(typeof(PositionController), "_positionData"));
            ok &= CheckTarget("PositionController._position",
                AccessTools.Field(typeof(PositionController), "_position"));
            ok &= CheckTarget("LeanLocalization.UpdateTranslations(bool)",
                AccessTools.Method(typeof(Lean.Localization.LeanLocalization), "UpdateTranslations", new Type[] { typeof(bool) }));
            ok &= CheckTarget("StoryCharacterController.ShowMood",
                AccessTools.Method(typeof(StoryCharacterController), "ShowMood", new Type[0]));
            ok &= CheckTarget("GameOverController.Start",
                AccessTools.Method(typeof(GameOverController), "Start"));
            ok &= CheckTarget("EndGamePanel.Open",
                AccessTools.Method(typeof(EndGamePanel), "Open"));
            ok &= CheckTarget("EndGameController.Start",
                AccessTools.Method(typeof(EndGameController), "Start"));
            ok &= CheckTarget("PlayerStatManagerData.get_NewGamePlus",
                AccessTools.Method(typeof(PlayerStatManagerData), "get_NewGamePlus"));
            ok &= CheckTarget("DiceMenuDialog.CheckRevolution",
                AccessTools.Method(typeof(DiceMenuDialog), "CheckRevolution"));
            ok &= CheckTarget("DiceMenuDialog.ChangeDiceRange",
                AccessTools.Method(typeof(DiceMenuDialog), "ChangeDiceRange", Type.EmptyTypes));
            ok &= CheckTarget("CheckPointManager.Dice(string,int)",
                AccessTools.Method(typeof(CheckPointManager), "Dice",
                    new Type[] { typeof(string), typeof(int) }));
            ok &= CheckTarget("CharacterIntroPanel.Show(string)",
                AccessTools.Method(typeof(CharacterIntroPanel), "Show", new Type[] { typeof(string) }));
            ok &= CheckTarget("LuaManager.PlayMusic",
                AccessTools.Method(typeof(LuaManager), "PlayMusic", new Type[] { typeof(string) }));
            ok &= CheckTarget("LuaManager.PlaySound",
                AccessTools.Method(typeof(LuaManager), "PlaySound", new Type[] { typeof(string) }));
            ok &= CheckTarget("LuaManager.PlayEnvSound",
                AccessTools.Method(typeof(LuaManager), "PlayEnvSound", new Type[] { typeof(string) }));
            ok &= CheckTarget("LuaManager.StopMusic",
                AccessTools.Method(typeof(LuaManager), "StopMusic", Type.EmptyTypes));
            ok &= CheckTarget("LuaManager.FadeOutMusic",
                AccessTools.Method(typeof(LuaManager), "FadeOutMusic", new Type[] { typeof(float) }));
            ok &= CheckTarget("LuaManager.FadeOutEnvSound",
                AccessTools.Method(typeof(LuaManager), "FadeOutEnvSound", new Type[] { typeof(float) }));
            ok &= CheckTarget("SoundManager.PlayMusic",
                AccessTools.Method(typeof(SoundManager), "PlayMusic", new Type[] { typeof(string) }));
            ok &= CheckTarget("SoundManager.StopMusic",
                AccessTools.Method(typeof(SoundManager), "StopMusic", Type.EmptyTypes));
            ok &= CheckTarget("SceneController.LoadNewScene",
                AccessTools.Method(typeof(SceneController), "LoadNewScene", new Type[] { typeof(string) }));
            ok &= CheckTarget("SceneController._currentLoadingScene",
                AccessTools.Field(typeof(SceneController), "_currentLoadingScene"));
            ok &= CheckTarget("SceneController.LoadNextScene",
                AccessTools.Method(typeof(SceneController), "LoadNextScene", Type.EmptyTypes));
            ok &= CheckTarget("CombatManager.GameOver(bool)",
                AccessTools.Method(typeof(CombatManager), "GameOver", new Type[] { typeof(bool) }));
            ok &= CheckTarget("CombatActionController.SetStat(CombatStat)",
                AccessTools.Method(typeof(CombatActionController), "SetStat",
                    new Type[] { typeof(CombatStat) }));
            ok &= CheckTarget("CombatStatController.SetStat",
                AccessTools.Method(typeof(CombatStatController), "SetStat",
                    new Type[] { typeof(CombatStat) }));
            ok &= CheckTarget("CombatManager.SetPlayerStat",
                AccessTools.Method(typeof(CombatManager), "SetPlayerStat", Type.EmptyTypes));
            ok &= CheckTarget("PlayerStatData.Set(GameStatType,int)",
                AccessTools.Method(typeof(PlayerStatData), "Set",
                    new Type[] { typeof(GameStatType), typeof(int) }));
            ok &= CheckTarget("GameStat.SetValue",
                AccessTools.Method(typeof(GameStat), "SetValue", new Type[] { typeof(int) }));
            ok &= CheckTarget("PlayerTalentDataCollection.Set",
                AccessTools.Method(typeof(PlayerTalentDataCollection), "Set",
                    new Type[] { typeof(string), typeof(int) }));
            ok &= CheckTarget("CombatStatController.ResetData",
                AccessTools.Method(typeof(CombatStatController), "ResetData", Type.EmptyTypes));
            ok &= CheckTarget("CombatCharacterStatusUI.SetSliderValue",
                AccessTools.Method(typeof(CombatCharacterStatusUI), "SetSliderValue"));
            ok &= CheckTarget("CombatCharacterStatusUI.UpdateRadarStat",
                AccessTools.Method(typeof(CombatCharacterStatusUI), "UpdateRadarStat", Type.EmptyTypes));
            ok &= CheckTarget("Entity.ResetType",
                AccessTools.Method(typeof(Mortal.Battle.Entity), "ResetType", Type.EmptyTypes));
            ok &= CheckTarget("AutoSaveSlotPanel.OnTitleClick",
                AccessTools.Method(typeof(AutoSaveSlotPanel), "OnTitleClick", Type.EmptyTypes));
            ok &= CheckTarget("AutoSaveSlotPanel.Setup",
                AccessTools.Method(typeof(AutoSaveSlotPanel), "Setup", Type.EmptyTypes));
            ok &= CheckTarget("AutoSaveSlotPanel._slot",
                AccessTools.Field(typeof(AutoSaveSlotPanel), "_slot"));
            ok &= CheckTarget("LoadSlotPanel.OnTitleClick",
                AccessTools.Method(typeof(LoadSlotPanel), "OnTitleClick", Type.EmptyTypes));
            ok &= CheckTarget("LoadGamePanel._autoSaveSlot",
                AccessTools.Field(typeof(LoadGamePanel), "_autoSaveSlot"));
            ok &= CheckTarget("CombatEnemyController.SetData",
                AccessTools.Method(typeof(CombatEnemyController), "SetData", Type.EmptyTypes));
            ok &= CheckTarget("CombatManager.OnDisable",
                AccessTools.Method(typeof(CombatManager), "OnDisable", Type.EmptyTypes));
            ok &= CheckTarget("CombatStatController.get_CharacterName",
                AccessTools.Method(typeof(CombatStatController), "get_CharacterName", Type.EmptyTypes));
            ok &= CheckTarget("CombatManager._enemyAction",
                AccessTools.Field(typeof(CombatManager), "_enemyAction"));
            ok &= CheckTarget("CombatManager._playerAction",
                AccessTools.Field(typeof(CombatManager), "_playerAction"));
            ok &= CheckTarget("CombatManager._levelConfig",
                AccessTools.Field(typeof(CombatManager), "_levelConfig"));
            ok &= CheckTarget("CombatManager._combatLevel",
                AccessTools.Field(typeof(CombatManager), "_combatLevel"));
            ok &= CheckTarget("CombatCharacterController._combatStat",
                AccessTools.Field(typeof(CombatCharacterController), "_combatStat"));
            ok &= CheckTarget("CombatLevel.get_DeadEnd",
                AccessTools.Method(typeof(CombatLevel), "get_DeadEnd", Type.EmptyTypes));
            ok &= CheckTarget("GameLevelManager.ShowGameOver(GameOverType,bool)",
                AccessTools.Method(typeof(BattleGameLevelManager), "ShowGameOver",
                    new Type[] { typeof(BattleGameOverType), typeof(bool) }));
            if (!ok)
            {
                Logger.LogError("部分 Harmony 目标缺失（游戏版本可能已变更）：为保证玩家内容披露，已禁用全部 MOD 演出入口");
                return;
            }
            try
            {
                var harmony = new Harmony(GUID);
                harmony.PatchAll(); // patch 本程序集全部 [HarmonyPatch] 类
                CoffeeCompanionCompatibility.Install(harmony, Logger);
                MoveCoffeeDefaultHotkeys();
                Logger.LogInfo("菜单热键：" + _menuHotkey.Value
                    + "；原版剧情开关热键：" + _vanillaStoryHotkey.Value);
                RequireOwnedPatch("CombatActionController.SetStat(CombatStat)",
                    AccessTools.Method(typeof(CombatActionController), "SetStat",
                        new Type[] { typeof(CombatStat) }));
                RequireOwnedPatch("CombatStatController.SetStat",
                    AccessTools.Method(typeof(CombatStatController), "SetStat",
                        new Type[] { typeof(CombatStat) }));
                RequireOwnedPatch("CombatCharacterStatusUI.SetSliderValue",
                    AccessTools.Method(typeof(CombatCharacterStatusUI), "SetSliderValue"));
                RequireOwnedPatch("CombatEnemyController.SetData",
                    AccessTools.Method(typeof(CombatEnemyController), "SetData", Type.EmptyTypes));
                RequireOwnedPatch("CombatManager.OnDisable",
                    AccessTools.Method(typeof(CombatManager), "OnDisable", Type.EmptyTypes));
                RequireOwnedPatch("CombatStatController.get_CharacterName",
                    AccessTools.Method(typeof(CombatStatController), "get_CharacterName", Type.EmptyTypes));
                PatchBattleNamedCharacters();
                PatchSteamRestart();
                _harmonyPatched = true;
                _runtimeReady = true;
                PlaytestReview.Publish(true);
                Logger.LogInfo("Harmony patch 已挂载：ExecuteLuaScript / NewGameData / MOD 手动、自动、universe 存档隔离 / Free 自动与地点剧情抑制 / GetExecuteScript / UpdateTranslations / ShowMood / CharacterIntroPanel / GameOver/EndGamePanel/EndGame / NewGamePlus / DiceRevolution / CustomAudio / SoundManager / LoadNewScene / Combat/Battle 结果回流");
            }
            catch (Exception ex)
            {
                new Harmony(GUID).UnpatchSelf();
                new Harmony(GUID + ".battle-named").UnpatchSelf();
                new Harmony(GUID + ".steamrestart").UnpatchSelf();
                BattleNamedCharacterPatch.Ready = false;
                _harmonyPatched = false;
                _runtimeReady = false;
                Logger.LogError("Harmony 挂载失败：为保证玩家内容披露，已回滚补丁并关闭全部 MOD 演出入口。" + ex);
            }
        }

        private void RemoveHarmonyPatches()
        {
            if (_harmonyPatched)
            {
                new Harmony(GUID).UnpatchSelf();
                new Harmony(GUID + ".battle-named").UnpatchSelf();
                new Harmony(GUID + ".steamrestart").UnpatchSelf();
            }
            BattleNamedCharacterPatch.Ready = false;
            _harmonyPatched = false;
            PlaytestReview.End("stopped");
            PlaytestReview.Publish(false);
            _runtimeReady = false;
        }

        /// <summary>
        /// 具名战役人物属于可隔离的增强补丁。它挂载失败时保留标题入口和核心
        /// Runtime；真正使用具名人物的战役会 fail-closed，而不会静默生成错误阵容。
        /// </summary>
        private void PatchBattleNamedCharacters()
        {
            const string harmonyId = GUID + ".battle-named";
            BattleNamedCharacterPatch.Ready = false;
            try
            {
                MethodInfo target = AccessTools.Method(
                    typeof(Mortal.Battle.NpcSpawner), "Setup",
                    new Type[] { typeof(int), typeof(GameObject) });
                MethodInfo prefix = AccessTools.Method(
                    typeof(BattleNamedCharacterPatch), "Prefix");
                MethodInfo postfix = AccessTools.Method(
                    typeof(BattleNamedCharacterPatch), "Postfix");
                if (target == null || prefix == null || postfix == null)
                    throw new MissingMethodException("NpcSpawner.Setup 或具名人物补丁方法不存在");
                if (AccessTools.Field(typeof(Mortal.Battle.NpcSpawner), "_specialNPCs") == null
                    || AccessTools.Field(typeof(Mortal.Battle.NpcSpawner), "_npcQueue") == null)
                    throw new MissingFieldException("NpcSpawner 具名人物队列字段不存在");
                if (prefix.ReturnType != typeof(void))
                    throw new InvalidOperationException("Harmony Prefix 返回类型必须是 void");

                new Harmony(harmonyId).Patch(
                    target,
                    prefix: new HarmonyMethod(prefix),
                    postfix: new HarmonyMethod(postfix));
                BattleNamedCharacterPatch.Ready = true;
                Logger.LogInfo("战役具名角色补丁已挂载");
            }
            catch (Exception ex)
            {
                new Harmony(harmonyId).UnpatchSelf();
                BattleNamedCharacterPatch.Ready = false;
                Logger.LogError(
                    "战役具名角色补丁挂载失败：标题入口与其他 MOD 功能继续可用；"
                    + "包含具名角色的战役将安全取消。" + ex);
            }
        }

        /// <summary>
        /// Steam 从非 steam.exe 子进程拉起时会 RestartAppIfNecessary 自杀。
        /// 前缀直接返回 false，已经挂上 BepInEx 的那局就能留在标题画面。
        /// </summary>
        private void PatchSteamRestart()
        {
            MethodInfo method = AccessTools.Method("Steamworks.SteamAPI:RestartAppIfNecessary");
            if (method == null)
            {
                Logger.LogWarning("未找到 SteamAPI.RestartAppIfNecessary，跳过防重启补丁");
                return;
            }
            new Harmony(GUID + ".steamrestart").Patch(method,
                prefix: new HarmonyMethod(typeof(Plugin), nameof(SkipSteamRestart)));
            Logger.LogInfo("已拦截 SteamAPI.RestartAppIfNecessary（非 Steam 直启也不会自杀）");
        }

        private static bool SkipSteamRestart(ref bool __result)
        {
            __result = false;
            return false;
        }

        private bool CheckTarget(string name, MemberInfo member)
        {
            if (member != null) return true;
            Logger.LogError("找不到 Harmony 目标：" + name);
            return false;
        }

        private string _previousScene = ""; // 上一帧场景名，用于检测离开 GameOver/End（契约 §6.13）

        private void Update()
        {
            if (!VideoWorkerRuntime.Tick()) return;
            GifImageRuntime.Tick();
            UpdateDebuggerInputBlocker();
            CustomCharacterRuntime.UpdateMoods();
            if (LuaManagerPatch.HasPendingAbort)
                LuaManagerPatch.RetryPendingAbort();
            if (_disablePendingForDisclosure)
            {
                UpdateOverlaySceneTracking();
                MaintainModDisclosure();
                if (!ModDisclosure.Active)
                    CompleteDisable();
                return;
            }
            if (!_enabled.Value || !_runtimeReady) { DevelopmentNavigationRuntime.Clear(); return; }
            PlaytestReview.Tick();
            var reviewKeyboard = Keyboard.current;
            if (!VideoRenderRuntime.Busy && reviewKeyboard != null && reviewKeyboard.shiftKey.isPressed
                && !reviewKeyboard.ctrlKey.isPressed && !reviewKeyboard.altKey.isPressed)
            {
                if (reviewKeyboard[Key.F6].wasPressedThisFrame) PlaytestReview.HandleChord(KeyCode.F6);
                if (reviewKeyboard[Key.F10].wasPressedThisFrame) PlaytestReview.HandleChord(KeyCode.F10);
            }
            AutoDialogueRuntime.Tick();
            VideoRenderRuntime.Tick();
            UpdateOverlaySceneTracking();
            DevelopmentNavigationRuntime.Maintain();
            bool traceActive = RuntimeTrace.Active;
            if (traceActive && IsHotkeyDown(_debuggerHotkey.Value))
                _showDebugger = !_showDebugger;
            MaintainModDisclosure();
            VanillaModCampaignPanel.Maintain();

            try { HandlePreviewRequest(); }
            catch (Exception error)
            {
                PlaytestStatusRuntime.Fail("处理试玩请求失败：" + error.Message, RuntimeTrace.CurrentStory, RuntimeTrace.CurrentNode);
                throw;
            }
            if (VideoRenderRuntime.Busy) return;

            // F7：任意场景可切换，返回 Free 的自动任务与下一次地点点击都会生效；独立于 F8 菜单分支。
            HandleVanillaStoryHotkey();

            if (!IsHotkeyDown(_menuHotkey.Value)) return;

            // 诊断日志：热键按下时无条件记录场景名与门控结果，方便定位"热键被抢/场景不符"类反馈
            string scene = SceneController.Instance != null ? SceneController.Instance.CurrentScene : "(SceneController 未就绪)";
            bool isTitle;
            if (!IsMenuScene(out isTitle))
            {
                Logger.LogInfo("检测到菜单热键按下（当前场景：" + scene + "），当前场景不支持 mod 菜单，已忽略。");
                return;
            }
            if (isTitle)
            {
                OpenMenuFromVanillaTitle();
                return;
            }
            if (ModPlayModeSession.Selected == ModPlayModeKind.Original) return;
            _showMenu = !_showMenu;
            if (_showMenu) { _showMenuLanguagePicker = false; ClampWindowToScreen(); }
            Logger.LogInfo("检测到菜单热键按下（当前场景：" + scene + "），" + (_showMenu ? "已打开菜单。" : "已关闭菜单。"));
        }

        private void MaintainModDisclosure()
        {
            if (ModDisclosure.Active) ModDisclosure.Tick();
        }

        private void LateUpdate()
        {
            // Fungus/MoonSharp 协程通常在 Update 阶段推进；LateUpdate 再校验一次，
            // 缩短第三方脚本或组件在同帧改动披露 UI 后的可见窗口。
            if (ModDisclosure.Active)
                MaintainModDisclosure();
        }

        private sealed class ModScan
        {
            internal List<ModPackage> Packages;
            internal readonly List<(LogLevel Level, string Message)> Messages =
                new List<(LogLevel Level, string Message)>();
        }

        private sealed class PreviewScan
        {
            internal PreviewRequest Request;
            internal (long Length, long Created, long Written) PackageStamp;
            internal Task<ModScan> Task;
        }

        private static ModScan ScanMods(string modsDir, string gameVersion, IReadOnlyList<ModPackage> previous)
        {
            var scanned = new ModScan();
            scanned.Packages = ModLoader.ScanMods(modsDir,
                message => scanned.Messages.Add((LogLevel.Info, message)),
                message => scanned.Messages.Add((LogLevel.Warning, message)),
                package =>
                {
                    CompatibilityResult compatibility = RuntimeCompatibility.Evaluate(package, VERSION, gameVersion);
                    foreach (string warning in compatibility.Warnings)
                        scanned.Messages.Add((LogLevel.Warning, "mod " + package.Id + " 兼容性提示：" + warning));
                    if (!compatibility.IsCompatible)
                        scanned.Messages.Add((LogLevel.Error, "拒绝加载 mod " + package.Id + "（"
                            + Path.GetFileName(package.PackagePath) + "）：" + compatibility.Error));
                    return compatibility.IsCompatible;
                }, previous, Paths.GameRootPath);
            return scanned;
        }

        /// <summary>只在主线程切换与清理游戏资源、脚本注册和 LeanLocalization。</summary>
        private void ApplyModScan(ModScan scanned)
        {
            foreach (var message in scanned.Messages)
                Logger.Log(message.Level, message.Message);
            CustomAudioPlayer.ReleaseAll();
            CustomCharacterRuntime.ClearAll();
            CustomImageRuntime.ClearAll();
            LoadedMods = ModRegistry.Rebuild(scanned.Packages, msg => Logger.LogWarning(msg));
            ReadTextRegistry.Rebuild(LoadedMods, msg => Logger.LogWarning(msg));
            try
            {
                ReadTextRegistry.Apply();
            }
            catch (Exception ex)
            {
                Logger.LogError("已读文本注册进 LeanLocalization 失败（mod 台词将退化为裸文本）：" + ex);
            }
            ReadTextRegistry.SelfCheck(msg => Logger.LogInfo(msg), msg => Logger.LogWarning(msg));
            foreach (var mod in LoadedMods)
                Logger.LogInfo(FormatModSummary(mod));
            Logger.LogInfo("mod 扫描完成：成功 " + LoadedMods.Count + " 个，注册脚本 " + ModRegistry.Count + " 个。");
        }

        private ModScan PreparePreviewScan(PreviewRequest request, string requestPath, string modsDir,
            (long Length, long Created, long Written) packageStamp)
        {
            if (_pendingPreviewScan != null)
            {
                var pending = _pendingPreviewScan;
                if (!pending.Task.IsCompleted) return null;
                _pendingPreviewScan = null;
                if (request.IsSameFile(pending.Request) && packageStamp == pending.PackageStamp
                    && request.IsCurrent(requestPath))
                    return pending.Task.GetAwaiter().GetResult();
                // Observe the discarded task if its directory scan failed.
                if (pending.Task.IsFaulted) _ = pending.Task.Exception;
            }

            // The editor writes the fixed package first and publishes its request
            // last. Do not apply a newer package for a request being replaced.
            if (request.ModId == "lom_modkit_preview" && packageStamp.Written > request.SourceStamp.Written)
                return null;
            string gameVersion = Application.version;
            var previous = LoadedMods;
            _pendingPreviewScan = new PreviewScan
            {
                Request = request,
                PackageStamp = packageStamp,
                Task = Task.Run(() => ScanMods(modsDir, gameVersion, previous))
            };
            _nextPreviewPoll = Time.unscaledTime;
            PlaytestStatusRuntime.Waiting("游戏已启动，正在准备试玩包");
            return null;
        }

        /// <summary>
        /// 消费编辑器的单次试玩请求。Free 场景直接演出；Title 场景使用隔离存档开局；
        /// 其它演出场景暂存请求，回到安全场景后自动继续。
        /// </summary>
        private void HandlePreviewRequest()
        {
            if (_pendingPreviewScan != null && !_pendingPreviewScan.Task.IsCompleted) return;
            if (_pendingPreviewScan == null && Time.unscaledTime < _nextPreviewPoll) return;
            _nextPreviewPoll = Time.unscaledTime + (RuntimeTrace.Active ? 0.09f : 0.35f);
            string pluginDir = Path.Combine(Paths.PluginPath, "MortalModHost");
            string requestPath = Path.Combine(pluginDir, "preview-request.json");
            if (!File.Exists(requestPath))
            {
                if (_pendingPreviewScan?.Task.IsFaulted == true) _ = _pendingPreviewScan.Task.Exception;
                _pendingPreviewScan = null;
                return;
            }

            PreviewRequest request;
            string error;
            if (!PreviewRequest.TryRead(requestPath, out request, out error))
            {
                if (error == null) return; // the editor is replacing or clearing this request
                VideoWorkerRuntime.RejectPreview("视频后台试玩请求无效：" + error);
                Logger.LogWarning("试玩请求无效，已删除：" + error);
                TryDelete(requestPath, "无效试玩请求");
                return;
            }

            if (!VideoWorkerRuntime.AcceptPreview(request)) return;
            if (VideoRenderRuntime.BlockPreview(request, requestPath)) return;
            PlaytestStatusRuntime.Observe(request, pluginDir);

            SceneController sceneController = SceneController.Instance;
            string scene = sceneController != null ? sceneController.CurrentScene : "";
            bool hotReload = !request.FreshCampaign && ModDisclosurePolicy.CanHotReloadDevelopmentPreview(
                RuntimeTrace.Active, ModDisclosure.Active, ModDisclosure.ModId, request.ModId);
            if (scene != "Title" && scene != "Free" && !(scene == "Story" && hotReload))
            {
                // Wait before applying the scan, which releases the current package's
                // audio and character/image registrations during a rescan.
                if (_previewWaitingScene != scene)
                    Logger.LogInfo("试玩请求等待标题、自由场景或当前编辑器试玩演出就绪。");
                _previewWaitingScene = scene;
                PlaytestStatusRuntime.Waiting("游戏已启动，等待标题、自由场景或当前开发演出就绪；当前场景：" + scene);
                return;
            }

            // Init starts UnloadLoading on LuaManager. Wait before stopping that
            // manager's coroutines, or F5 can strand Loading1 and reload it twice.
            if (!IsSceneReadyForModNavigation(sceneController))
            {
                string waitingKey = scene + ":loading";
                if (_previewWaitingScene != waitingKey)
                    Logger.LogInfo("试玩请求正在等待原版 " + scene + " 场景撤下读取遮罩。");
                _previewWaitingScene = waitingKey;
                PlaytestStatusRuntime.Waiting("游戏已启动，正在等待 " + scene + " 场景撤下读取遮罩");
                return;
            }

            string modsDir = Path.Combine(pluginDir, "mods");
            string previewPath = Path.Combine(modsDir, ModLoader.PreviewPackageFileName);
            var packageStamp = PreviewRequest.FileStamp(previewPath);
            if (!request.IsSameFile(_loadedPreviewRequest) || _loadedPreviewPackage != packageStamp)
            {
                ModScan prepared = PreparePreviewScan(request, requestPath, modsDir, packageStamp);
                if (prepared == null || PreviewRequest.FileStamp(previewPath) != packageStamp) return;
                EventTestRuntime.Clear();
                if (hotReload)
                {
                    Logger.LogInfo("收到新的 F5 试玩包，清理当前开发演出并从节点 " + request.NodeId + " 重启。");
                    try
                    {
                        PlaytestReview.End("replaced");
                        ModDisclosure.PrepareDevelopmentHotReload();
                        RuntimeTrace.PrepareHotReload(request.NodeId);
                        CleanupDevelopmentPlayback();
                    }
                    catch (Exception ex)
                    {
                        PlaytestStatusRuntime.Fail("F5 热重载清理失败：" + ex.Message, RuntimeTrace.CurrentStory, RuntimeTrace.CurrentNode);
                        LuaManagerPatch.AbortActivePlayback(
                            "F5 热重载清理失败", null, ex, "hot_reload");
                        return;
                    }
                }
                ApplyModScan(prepared);
                _loadedPreviewRequest = request;
                _loadedPreviewPackage = packageStamp;
                _previewWaitingScene = "";
            }

            if (!request.IsCurrent(requestPath) || PreviewRequest.FileStamp(previewPath) != packageStamp)
                return;

            ModPackage target = null;
            foreach (var mod in LoadedMods)
                if (string.Equals(mod.Id, request.ModId, StringComparison.Ordinal))
                {
                    target = mod;
                    break;
                }
            if (target == null || !string.Equals(target.Entry, request.ScriptId, StringComparison.Ordinal))
            {
                VideoWorkerRuntime.RejectPreview("视频后台预览包未加载或入口不匹配");
                if (PlaytestStatusRuntime.Tracked)
                {
                    PlaytestStatusRuntime.Fail("预览包未加载或入口不匹配：" + request.ModId + "/" + request.ScriptId, null, null);
                    DeleteCurrentPreviewRequest(requestPath, request, "失败的试玩请求");
                    return;
                }
                Logger.LogWarning("试玩包尚未加载或入口不匹配，将继续等待：" + request.ModId + "/" + request.ScriptId);
                return;
            }
            if (!RuntimeTrace.IsDevelopmentPackage(target))
                VideoWorkerRuntime.RejectPreview("视频后台只能执行固定的编辑器临时包");
            if (RuntimeTrace.IsDevelopmentPackage(target) && target.CampaignId != target.Id)
            {
                PlaytestStatusRuntime.Fail("编辑器临时包的战役编号与试玩专用槽不匹配，请重新生成试玩包。", null, null);
                DeleteCurrentPreviewRequest(requestPath, request, "错误的试玩隔离槽");
                return;
            }
            if (request.RequestId != null && !RuntimeTrace.IsDevelopmentPackage(target))
            {
                PlaytestStatusRuntime.Fail("试玩状态请求只能进入固定的编辑器临时包，当前加载的同名作品不是该包", null, null);
                Logger.LogWarning("试玩状态请求拒绝进入非编辑器同名作品：" + target.PackagePath);
                DeleteCurrentPreviewRequest(requestPath, request, "无效试玩状态请求");
                return;
            }

            int videoReady = VideoRenderRuntime.Prepare(request);
            if (videoReady <= 0)
            {
                if (videoReady < 0) DeleteCurrentPreviewRequest(requestPath, request, "无效视频生成请求");
                return;
            }

            bool reloadCurrentPreview = ModDisclosurePolicy.CanHotReloadDevelopmentPreview(
                    RuntimeTrace.Active,
                    ModDisclosure.Active,
                    ModDisclosure.ModId,
                    target.Id)
                && RuntimeTrace.IsDevelopmentPackage(target)
                && scene == "Story";
            PlaytestStatusRuntime.Dispatch();
            PlaytestReview.Start(request);
            if (request.FreshCampaign)
            {
                try { EventTestRuntime.Arm(target, request); }
                catch (InvalidOperationException eventError)
                {
                    EventTestRuntime.Clear();
                    NavigationFailed("事件测试未启动：" + eventError.Message);
                    DeleteCurrentPreviewRequest(requestPath, request, "无效事件测试请求");
                    return;
                }
                StartCampaign(target);
                if (LastNavigationError == null) CompletePreviewRequest(requestPath, request, target);
                else { EventTestRuntime.Clear(); DeleteCurrentPreviewRequest(requestPath, request, "失败的事件测试请求"); }
            }
            else if (reloadCurrentPreview)
            {
                Logger.LogInfo("F5 热重载：从节点 " + request.NodeId + " 重新载入 Story 场景");
                PlayMod(target);
                CompletePreviewRequest(requestPath, request, target);
            }
            else if (scene == "Free" && (!RuntimeTrace.IsDevelopmentPackage(target)
                || ModPlayModeSession.OwnsPreviewSlot(target, SaveSystem.Instance?.CurrentSlot)))
            {
                _previewWaitingScene = "";
                Logger.LogInfo("收到编辑器试玩请求：" + request.ScriptId + "/" + request.NodeId + "（自由场景直接演出）");
                PlayMod(target);
                CompletePreviewRequest(requestPath, request, target);
            }
            else if (scene == "Title" || scene == "Free")
            {
                // A development package cannot play in an original, add-on or
                // unrelated campaign save. Enter the isolated preview slot first.
                _previewWaitingScene = "";
                Logger.LogInfo("收到编辑器试玩请求：" + request.ScriptId + "/" + request.NodeId + "（隔离存档开局）");
                StartCampaign(target);
                CompletePreviewRequest(requestPath, request, target);
            }
            else if (!string.Equals(_previewWaitingScene, scene, StringComparison.Ordinal))
            {
                _previewWaitingScene = scene;
                Logger.LogInfo("试玩请求正在等待 Title/Free 安全场景，当前场景：" + (scene.Length > 0 ? scene : "未就绪"));
            }
        }

        private void CompletePreviewRequest(string requestPath, PreviewRequest request, ModPackage package)
        {
            DeleteCurrentPreviewRequest(requestPath, request, "已完成试玩请求");
            // A replacement editor request owns its own temporary file. Only
            // remove the fixed path if it is still the one prepared above.
            if (!File.Exists(requestPath) && package.Id == "lom_modkit_preview"
                && string.Equals(Path.GetFileName(package.PackagePath), ModLoader.PreviewPackageFileName, StringComparison.OrdinalIgnoreCase)
                && PreviewRequest.FileStamp(package.PackagePath) == _loadedPreviewPackage)
                TryDelete(package.PackagePath, "编辑器临时试玩包");
            _loadedPreviewRequest = null;
        }

        private void DeleteCurrentPreviewRequest(string path, PreviewRequest request, string label)
        {
            if (request.IsCurrent(path)) TryDelete(path, label);
        }

        private void TryDelete(string path, string label)
        {
            try
            {
                if (File.Exists(path)) File.Delete(path);
            }
            catch (Exception ex)
            {
                Logger.LogWarning("无法删除" + label + "：" + ex.Message);
            }
        }

        /// <summary>
        /// 契约 §6.13：场景切换离开 GameOver/End 时清除 mod 死亡/结局文本覆盖。
        /// 只盯"上一帧是 GameOver/End 且现在变了"，进入这些场景（含经由 Loading 场景的过渡）不清除。
        /// </summary>
        private void UpdateOverlaySceneTracking()
        {
            if (SceneController.Instance == null) return;
            string scene = SceneController.Instance.CurrentScene;
            if (scene == _previousScene) return;
            if (_previousScene == "GameOver" || _previousScene == "End")
                ModOverlay.Clear();
            // 可见披露：Title / Free 是官方枢纽，强制关；Loading / GameOver / End 保持，
            // 否则进死亡/结局卡时标已经没了。
            if (!ModDisclosurePolicy.ShouldKeepOnScene(scene))
            {
                ModDisclosure.Disable();
                LuaManagerPatch.ResetAbortGuard();
                BattleNamedCharacterPatch.ClearNamedTemplates();
                GameplaySession.Reset();
                if (scene == "Title")
                {
                    SelectPlayMode(ModPlayModeKind.Original);
                    CustomGameplayRuntime.Clear();
                    RestoreOfficialSlotAtTitle();
                    ModCampaignState.Clear();
                    ModQuestSession.Reset();
                    PersistentModState.ResetMemory();
                }
            }
            // waveOut 不跟场景走：回标题/自由/死亡/结局/Loading 时再兜一层停播。
            if (scene == "Title" || scene == "Free" || scene == "GameOver"
                || scene == "End" || scene == "Loading")
            {
                CustomAudioPlayer.StopEverything();
                CustomCharacterRuntime.ClearAll();
                CustomImageRuntime.ClearAll();
                CustomGameplayRuntime.ClearSupports();
            }
            _previousScene = scene;
        }

        private void RestoreOfficialSlotAtTitle()
        {
            SaveSystem saves = SaveSystem.Instance;
            if (saves == null || !ModSaveIsolation.IsModSlot(saves.CurrentSlot)) return;
            if (string.IsNullOrEmpty(ModSaveIsolation.LastOfficialSlot))
                ModSaveIsolation.Initialize(saves);
            string official = ModSaveIsolation.LastOfficialSlot;
            if (string.IsNullOrEmpty(official) || ModSaveIsolation.IsModSlot(official))
            {
                Logger.LogWarning(
                    "已回到标题，但没有可确认的原版槽；保持 Universe 文件不变并拒绝把 MOD 槽写入其中");
                return;
            }
            try
            {
                saves.SetSlot(official);
                Logger.LogInfo("回到标题：CurrentSlot 已从 MOD 隔离槽恢复为原版槽 " + official);
            }
            catch (Exception ex)
            {
                Logger.LogError("回到标题时恢复原版槽失败；Universe 保护仍保持：" + ex);
            }
        }

        internal void SelectPlayMode(ModPlayModeKind mode)
        {
            if (ModPlayModeSession.Selected == mode) return;
            DevelopmentNavigationRuntime.Clear();
            VanillaModCampaignPanel.Remove();
            CustomGameplayRuntime.Clear();
            ModPlayModeSession.Select(mode);
            VanillaStorySwitch.Enabled = false;
            _showMenu = false;
            if (mode != ModPlayModeKind.Campaign) ModCampaignState.Clear();
            Logger.LogInfo("玩法已切换：" + mode);
        }

        internal void EnterOriginalMode()
        {
            SelectPlayMode(ModPlayModeKind.Original);
            CustomGameplayRuntime.Clear();
            ModCampaignState.Clear();
            ModQuestSession.Reset();
            PersistentModState.ResetMemory();
            RestoreOfficialSlotAtTitle();
        }

        internal bool TryOpenPlayModePicker()
        {
            if (!_enabled.Value || !_runtimeReady || !IsMenuScene(out bool title) || !title)
                return false;
            ModSaveBrowser.ShowModes(VanillaTitleModEntry.OpenOriginalGame,
                OpenAddonMenuFromTitle, OpenMenuFromVanillaTitle);
            return true;
        }

        private void OpenAddonMenuFromTitle()
        {
            bool title;
            if (!_runtimeReady || !IsMenuScene(out title) || !title) return;
            SelectPlayMode(ModPlayModeKind.Addon);
            VanillaModCampaignPanel.OpenAddonMenu();
        }

        private void OnDestroy()
        {
            PlaytestReview.End("exit");
            PlaytestReview.Publish(false);
            DevelopmentNavigationRuntime.Clear();
            ModMenuTheme.Release();
            VideoRenderRuntime.Shutdown();
            GifImageRuntime.Clear();
            if (_debugInputCanvas != null) Destroy(_debugInputCanvas);
            RouteRuntimeCapture.Reset();
            if (_enabled != null)
                _enabled.SettingChanged -= OnEnabledChanged;
            if (ModDisclosure.Active && !_applicationQuitting)
            {
                LuaManagerPatch.AbortActivePlayback(
                    "MortalModHost 正在卸载，正在清理活动中的 MOD 演出",
                    null, null, "host_unload");
                // 恶意 Lua 可通过 UnityEngine.Object.Destroy 销毁 BepInEx 宿主。此时不得
                // 连带撤下披露：独立 guardian / Canvas 回调会继续自愈、遮罩和重试
                // 回 Free，只有真正到达 Title / Free 可信边界才会清除。
            }
            VanillaModCampaignPanel.Remove();
            RemoveHarmonyPatches();
            LuaManagerPatch.CleanupRuntimeState();
            RestoreBackgroundExecution();
            DialogueFontRuntime.Clear();
            CustomAudioPlayer.ReleaseAll();
            CustomCharacterRuntime.ClearAll();
            CustomImageRuntime.ClearAll();
            CustomGameplayRuntime.Clear();
            if (Instance == this) Instance = null;
            if (_applicationQuitting || !ModDisclosure.Active)
                ModDisclosure.Disable();
            PlaytestStatusRuntime.Shutdown();
        }

        private void OnApplicationQuit()
        {
            RouteRuntimeCapture.Reset();
            _applicationQuitting = true;
            PlaytestStatusRuntime.Shutdown();
        }

        /// <summary>
        /// mod 菜单可用场景：Free（自由模式：演出剧情 + 开新战役）与 Title（标题画面：仅开新战役）。
        /// Story/Battle/GameOver/End 等演出场景不出菜单，避免遮挡演出。out isTitle 标识是否标题画面。
        /// </summary>
        private static bool IsMenuScene(out bool isTitle)
        {
            isTitle = false;
            if (SceneController.Instance == null) return false;
            string scene = SceneController.Instance.CurrentScene;
            if (scene == "Free") return IsSceneReadyForModNavigation(SceneController.Instance);
            if (scene == "Title")
            {
                isTitle = true;
                return true;
            }
            return false;
        }

        internal bool TryOpenInGameModLoadMenu(object loadHost)
        {
            if (ModPlayModeSession.Selected == ModPlayModeKind.Original) return false;
            if (ModPlayModeSession.Selected == ModPlayModeKind.Addon)
                return VanillaModCampaignPanel.OpenAddonSaves(false);
            bool isTitle;
            string slot = SaveSystem.Instance != null ? SaveSystem.Instance.CurrentSlot : "";
            if (!ModSaveSlotPolicy.ShouldHijackInGameLoad(
                IsMenuScene(out isTitle) && isTitle,
                ModCampaignState.Active,
                slot))
                return false;
            if (!_enabled.Value || !_runtimeReady || loadHost == null) return false;
            CommonPanel host = Traverse.Create(loadHost).Field("_loadPanel").GetValue<CommonPanel>();
            if (host == null)
            {
                Logger.LogWarning("游戏内读取面板不可用，保留原版读档页");
                return false;
            }
            LoadGamePanel panel = host.GetComponentInChildren<LoadGamePanel>(true);
            if (panel == null) panel = LoadGamePanel.Instance;
            string preferred = ModSaveSlotPolicy.PreferredInGameCampaignId(
                ModCampaignState.ActiveCampaignId, slot);
            bool opened = VanillaModCampaignPanel.OpenExisting(
                host,
                panel,
                LoadedMods,
                StartCampaign,
                LoadCampaign,
                LoadCampaignAuto,
                preferred,
                preferred,
                delegate(string campaignId)
                {
                    _lastSelectedCampaignId.Value = campaignId ?? "";
                    Config.Save();
                },
                msg => Logger.LogInfo(msg),
                msg => Logger.LogWarning(msg));
            if (opened)
                Logger.LogInfo("游戏内读取已切换为当前 MOD 战役存档页：" + preferred);
            return opened;
        }

        private void OpenMenuFromVanillaTitle()
        {
            bool isTitle;
            if (!_enabled.Value || !_runtimeReady || !IsMenuScene(out isTitle) || !isTitle)
                return;
            SelectPlayMode(ModPlayModeKind.Campaign);
            _inTitleScene = true;
            _showMenu = false;
            _titleFallbackMenu = false;

            // 空列表同样交给官方风格面板处理。VanillaModCampaignPanel 会显示
            // “未加载兼容战役”状态；不能在这里提前转去 IMGUI，否则玩家会误以为
            // 标题入口无效，也无法确认 MOD 战役页本身是否可正常打开。
            bool opened = VanillaModCampaignPanel.Open(
                LoadedMods,
                StartCampaign,
                LoadCampaign,
                LoadCampaignAuto,
                _lastSelectedCampaignId.Value,
                delegate(string campaignId)
                {
                    _lastSelectedCampaignId.Value = campaignId ?? "";
                    Config.Save();
                },
                msg => Logger.LogInfo(msg),
                msg => Logger.LogWarning(msg));
            if (opened)
            {
                Logger.LogInfo("通过标题画面入口打开原版风格 MOD 战役选择/存档页。"
                    + (HasModCampaignEntry(LoadedMods) ? "" : "当前没有兼容战役，面板已显示空状态。"));
                return;
            }

            if (TryOpenVanillaCampaignPanelFallback())
                return;

            Logger.LogWarning("MOD 战役页无法打开，回退显示备用选择面板。");

            if (TryOpenVanillaCampaignPanelFallback())
            {
                Logger.LogInfo("原版读档页打开成功：关闭 MOD 入口覆盖，仅显示官方备援界面。");
                return;
            }

            _titleFallbackMenu = true;
            _showMenu = true;
            ClampWindowToScreen();
            Logger.LogWarning("备用选择面板已显示：未检测到可用兼容 MOD 或官方读档页回退失败。");
        }

        internal static bool IsSceneReadyForModNavigation(SceneController scenes)
        {
            if (scenes == null) return false;
            string currentLoadingScene;
            try
            {
                currentLoadingScene = Traverse.Create(scenes)
                    .Field("_currentLoadingScene").GetValue<string>();
            }
            catch
            {
                // 游戏更新导致私有字段不可读时必须 fail-closed，不能冒险并发切场景。
                return false;
            }
            return SceneTransitionPolicy.IsReady(
                scenes.IsPrepare, scenes.IsLoading, currentLoadingScene);
        }

        private bool TryOpenVanillaCampaignPanelFallback()
        {
            bool hasModCampaign = HasModCampaignEntry(LoadedMods);
            if (!hasModCampaign)
                Logger.LogInfo("未检测到可用兼容 MOD 战役：回退打开原版读档页。");
            else
                Logger.LogWarning("MOD 战役页无法打开，回退打开原版读档页。");

            TitleManager title = TitleManager.Instance;
            if (title == null) return false;
            try
            {
                title.OpenSlot();
                return true;
            }
            catch (Exception ex)
            {
                Logger.LogWarning("回退打开原版读档页失败：" + ex.Message);
                return false;
            }
        }

        private static bool HasModCampaignEntry(IList<ModPackage> packages)
        {
            if (packages == null) return false;
            for (int i = 0; i < packages.Count; i++)
            {
                ModPackage package = packages[i];
                if (package != null && package.Campaign != null && package.Campaign.NewGame)
                    return true;
            }
            return false;
        }

        private static void RequireOwnedPatch(string name, MethodBase method)
        {
            Patches info = method == null ? null : Harmony.GetPatchInfo(method);
            if (info != null)
            {
                foreach (string owner in info.Owners)
                    if (string.Equals(owner, GUID, StringComparison.Ordinal)) return;
            }
            throw new MissingMethodException("Harmony 未实际挂载必需补丁：" + name);
        }

        /// <summary>
        /// F7 全局临时开关：切换 <see cref="VanillaStorySwitch.Enabled"/>。
        /// 任意场景都可切换；开关不会强制中断已经开始的 Story 演出，而是在下一次
        /// Free 场景地点点击时生效。
        /// 开关状态是会话级的，不进 cfg：重载插件即复位。
        /// </summary>
        private void HandleVanillaStoryHotkey()
        {
            if (ModPlayModeSession.Selected == ModPlayModeKind.Original) return;
            if (!IsHotkeyDown(_vanillaStoryHotkey.Value)) return;
            VanillaStorySwitch.Toggle();
        }

        private void MoveCoffeeDefaultHotkeys()
        {
            if (!CoffeeCompanionCompatibility.IsLoaded) return;
            // Coffee's detector reads live BepInEx config entries. The actual
            // shortcut has to be visible there or Coffee unbinds its own keys.
            MoveDefaultHotkey(_menuHotkey, CompanionMenuKey);
            MoveDefaultHotkey(_vanillaStoryHotkey, CompanionStoryKey);
            MoveDefaultHotkey(_debuggerHotkey, CompanionDebuggerKey);
            MoveDefaultHotkey(_storyBookmarkHotkey, CompanionBookmarkKey);
            CoffeeCompanionCompatibility.RecoverCoffeeHotkeys(Config, Logger, new HashSet<KeyCode>
            {
                _menuHotkey.Value.MainKey, _vanillaStoryHotkey.Value.MainKey,
                _debuggerHotkey.Value.MainKey, _storyBookmarkHotkey.Value.MainKey
            });
        }

        private static void MoveDefaultHotkey(ConfigEntry<KeyboardShortcut> binding, KeyboardShortcut companionKey)
        {
            if (binding.Value.Equals(binding.DefaultValue)) binding.Value = companionKey;
        }

        /// <summary>
        /// 用新 InputSystem 判定快捷键。不能用 BepInEx 自带的 KeyboardShortcut.IsDown()——
        /// 它走旧 UnityEngine.Input，本游戏只启用新输入系统，运行时会抛 InvalidOperationException。
        /// 接受 KeyboardShortcut 参数：菜单（F8）与原版剧情开关（F7）共用同一判定逻辑。
        /// </summary>
        private bool IsHotkeyDown(KeyboardShortcut shortcut)
        {
            Keyboard keyboard = Keyboard.current;
            if (keyboard == null) return false;
            Key mainKey;
            if (!TryConvertKeyCode(shortcut.MainKey, out mainKey) || mainKey == Key.None)
                return false;
            if (!keyboard[mainKey].wasPressedThisFrame)
                return false;
            int requiredModifiers = 0;
            foreach (KeyCode modifier in shortcut.Modifiers)
            {
                Key modifierKey;
                if (!TryConvertKeyCode(modifier, out modifierKey) || !keyboard[modifierKey].isPressed)
                    return false;
                requiredModifiers++;
            }
            if (!shortcut.Equals(CompanionMenuKey) && !shortcut.Equals(CompanionStoryKey)
                && !shortcut.Equals(CompanionDebuggerKey)) return true;
            int heldModifiers = (keyboard.ctrlKey.isPressed ? 1 : 0)
                + (keyboard.altKey.isPressed ? 1 : 0) + (keyboard.shiftKey.isPressed ? 1 : 0);
            return requiredModifiers == heldModifiers;
        }

        /// <summary>KeyCode 与 InputSystem.Key 基本同名，仅 Control 系列命名不同（LeftControl→LeftCtrl），做个映射。</summary>
        private static bool TryConvertKeyCode(KeyCode keyCode, out Key key)
        {
            return HotkeyKeyCache.TryConvert(keyCode, out key);
        }

        private void UpdateDebuggerInputBlocker()
        {
            bool debuggerVisible = RuntimeTrace.Active && _showDebugger;
            bool navigationVisible = _showMenu;
            bool visible = _enabled != null && _enabled.Value && (debuggerVisible || navigationVisible);
            if (!visible)
            {
                if (_debugInputCanvas != null) _debugInputCanvas.SetActive(false);
                return;
            }
            if (_debugInputCanvas == null)
            {
                // IMGUI does not participate in UGUI raycasts. Block only the
                // debugger rectangle so its buttons cannot click the game below.
                _debugInputCanvas = new GameObject("ModkitDebuggerInput", typeof(Canvas), typeof(UnityEngine.UI.GraphicRaycaster));
                DontDestroyOnLoad(_debugInputCanvas);
                Canvas canvas = _debugInputCanvas.GetComponent<Canvas>();
                canvas.renderMode = RenderMode.ScreenSpaceOverlay;
                canvas.sortingOrder = short.MaxValue;
                var hit = new GameObject("WindowHitArea", typeof(RectTransform), typeof(UnityEngine.UI.Image));
                hit.transform.SetParent(_debugInputCanvas.transform, false);
                hit.GetComponent<UnityEngine.UI.Image>().color = Color.clear;
                _debugInputRect = hit.GetComponent<RectTransform>();
                _debugInputRect.anchorMin = _debugInputRect.anchorMax = _debugInputRect.pivot = new Vector2(0f, 1f);
            }
            _debugInputCanvas.SetActive(true);
            Rect blocked = navigationVisible ? new Rect(0, 0, Screen.width, Screen.height) : _debugWindowRect;
            _debugInputRect.anchoredPosition = new Vector2(blocked.x, -blocked.y);
            _debugInputRect.sizeDelta = blocked.size;
        }

        private void OnGUI()
        {
            if (VideoRenderRuntime.Busy) return;
            if (_enabled != null && _enabled.Value && _runtimeReady) PlaytestReview.Draw(Event.current);
            HandleStoryBookmarkKey(Event.current);
            if (_enabled != null && _enabled.Value && RuntimeTrace.Active && _showDebugger)
            {
                _debugWindowRect.height = Mathf.Min(680f, Math.Max(240f, Screen.height - 40f));
                _debugWindowRect = GUI.Window(DebugWindowId, _debugWindowRect, DrawDebuggerWindow,
                    I18n.MenuT("debug.window", _debuggerHotkey.Value));
            }
            bool isTitle;
            if (!_enabled.Value || !_runtimeReady
                || ModPlayModeSession.Selected == ModPlayModeKind.Original
                || !IsMenuScene(out isTitle))
            {
                _showMenu = false; // 切场景/禁用时自动关窗，按钮也随之隐藏
                return;
            }
            _inTitleScene = isTitle;
            // MOD 管理与原版玩法分开；纯原版不显示常驻 MOD 操作按钮。
            if (!_inTitleScene) DrawEntryButton();
            if (_showMenu)
            {
                ClampWindowToScreen();
                GUISkin previousSkin = GUI.skin;
                Matrix4x4 previousMatrix = GUI.matrix;
                try
                {
                    GUI.skin = ModMenuTheme.Skin;
                    float scale = ModMenuTheme.Scale;
                    GUIUtility.ScaleAroundPivot(new Vector2(scale, scale), Vector2.zero);
                    ModMenuTheme.Fill(new Rect(0, 0, Screen.width / scale, Screen.height / scale), ModMenuTheme.Backdrop);
                    ModMenuTheme.Shadow(_windowRect);
                    _windowRect = GUI.Window(WindowId, _windowRect, DrawWindow, "", GUI.skin.window);
                }
                finally { GUI.skin = previousSkin; GUI.matrix = previousMatrix; }
            }
        }

        private void HandleStoryBookmarkKey(Event input)
        {
            if (_enabled == null || !_enabled.Value || !_runtimeReady || input == null
                || input.type != EventType.KeyDown)
                return;
            KeyboardShortcut shortcut = _storyBookmarkHotkey.Value;
            if (input.keyCode != shortcut.MainKey || (shortcut.Equals(CompanionBookmarkKey) && (input.control || input.shift)))
                return;
            // Use the modifiers carried by this key event. A quick chord can be
            // fully released before the next MonoBehaviour.Update polls Keyboard.
            foreach (KeyCode modifier in shortcut.Modifiers)
            {
                bool down;
                if (modifier == KeyCode.LeftControl || modifier == KeyCode.RightControl) down = input.control;
                else if (modifier == KeyCode.LeftShift || modifier == KeyCode.RightShift) down = input.shift;
                else if (modifier == KeyCode.LeftAlt || modifier == KeyCode.RightAlt) down = input.alt;
                else if (modifier == KeyCode.LeftCommand || modifier == KeyCode.RightCommand) down = input.command;
                else
                {
                    Key key;
                    down = Keyboard.current != null && TryConvertKeyCode(modifier, out key) && Keyboard.current[key].isPressed;
                }
                if (!down) return;
            }
            input.Use();
            try
            {
                string path = VanillaBookmarkCapture.Mark(Paths.GameRootPath);
                if (StoryMainUI.Instance != null) StoryMainUI.Instance.DisplayMessageText("已标记原版章节，可在编辑器打开游戏标记");
                Logger.LogInfo("原版章节标记："+path);
                try { VanillaBookmarkCapture.ExportTimeline(Paths.GameRootPath); }
                catch (Exception error) { Logger.LogWarning("章节已标记，时间线读取失败："+error.Message); }
            }
            catch (Exception error)
            {
                Logger.LogWarning("标记原版章节失败："+error.Message);
                if (StoryMainUI.Instance != null) StoryMainUI.Instance.DisplayMessageText(error.Message);
            }
        }

        private void DrawDebuggerWindow(int id)
        {
            try
            {
                GUILayout.BeginHorizontal();
                string state = RuntimeDebugControl.Paused ? I18n.MenuT("debug.state.paused")
                    : RuntimeDebugControl.PausePending ? I18n.MenuT("debug.state.pending") : I18n.MenuT("debug.state.running");
                GUILayout.Label(I18n.MenuT("debug.state") + ": " + state);
                if (GUILayout.Button(I18n.MenuT("debug.pause"))) RuntimeDebugControl.PauseBeforeNextNode();
                bool oldEnabled = GUI.enabled;
                GUI.enabled = RuntimeDebugControl.Paused;
                if (GUILayout.Button(I18n.MenuT("debug.step"))) RuntimeDebugControl.Step();
                GUI.enabled = oldEnabled;
                if (GUILayout.Button(I18n.MenuT("debug.continue"))) RuntimeDebugControl.Continue();
                GUILayout.EndHorizontal();
                _debugScroll = GUILayout.BeginScrollView(_debugScroll);
                GUILayout.Label(I18n.MenuT("debug.mod") + ": " + RuntimeTrace.CurrentMod);
                GUILayout.Label(I18n.MenuT("debug.story") + ": " + RuntimeTrace.CurrentStory);
                GUILayout.Label(I18n.MenuT("debug.node") + ": " + RuntimeTrace.CurrentNode);
                GUILayout.Label(I18n.MenuT("debug.characters") + ": " + JoinOrNone(CustomCharacterRuntime.ActiveCharacterIds()));
                GUILayout.Label(I18n.MenuT("debug.music") + ": " + EmptyAsNone(CustomAudioPlayer.CurrentMusic));
                GUILayout.Label(I18n.MenuT("debug.voice") + ": " + EmptyAsNone(CustomAudioPlayer.CurrentVoice));
                DrawDebugMap(I18n.MenuT("debug.variables"), RuntimeTrace.VariablesSnapshot());
                DrawDebugMap(I18n.MenuT("debug.flags"), RuntimeTrace.FlagsSnapshot());
                GUILayout.Label(I18n.MenuT("debug.trace"));
                List<RuntimeTrace.Entry> entries = RuntimeTrace.Snapshot();
                int start = Math.Max(0, entries.Count - 24);
                for (int i = start; i < entries.Count; i++)
                {
                    RuntimeTrace.Entry item = entries[i];
                    GUILayout.Label("#" + item.Sequence + " " + item.EventType + "  "
                        + EmptyAsNone(item.NodeId) + (string.IsNullOrEmpty(item.Detail) ? "" : "  " + item.Detail));
                }
                GUILayout.EndScrollView();
                if (GUILayout.Button(I18n.MenuT("debug.hide"))) _showDebugger = false;
            }
            catch (Exception ex)
            {
                GUILayout.Label(I18n.MenuT("debug.draw_error") + ": " + ex.Message);
            }
            GUI.DragWindow(new Rect(0f, 0f, _debugWindowRect.width, 20f));
        }

        private static void DrawDebugMap(string title, Dictionary<string, string> values)
        {
            GUILayout.Label(title + " (" + values.Count + ")");
            if (values.Count == 0) { GUILayout.Label("  " + I18n.MenuT("debug.none")); return; }
            int shown = 0;
            foreach (var pair in values)
            {
                GUILayout.Label("  " + pair.Key + " = " + pair.Value);
                if (++shown >= 50) { GUILayout.Label("  …"); break; }
            }
        }

        /// <summary>
        /// Clears every package-owned runtime surface before replacing the F5 package.
        /// The Story scene reload removes official dialog UI; this method handles all
        /// host-owned resources immediately so no old coroutine or asset survives a frame.
        /// </summary>
        private static void CleanupDevelopmentPlayback()
        {
            LuaManagerPatch.StopActiveDevelopmentPlayback();
            CharacterIntroSupport.Clear();
            ModOverlay.Clear();
            CustomAudioPlayer.ReleaseAll();
            CustomCharacterRuntime.ClearAll();
            CustomImageRuntime.ClearAll();
            MoodControl.Disabled = false;
        }

        private static string JoinOrNone(List<string> values)
        {
            return values == null || values.Count == 0 ? I18n.MenuT("debug.none") : string.Join(", ", values.ToArray());
        }

        private static string EmptyAsNone(string value)
        {
            return string.IsNullOrEmpty(value) ? I18n.MenuT("debug.none") : value;
        }

        /// <summary>Free 场景左下角常驻小按钮：不依赖热键的菜单入口；菜单打开时隐藏，避免重复。</summary>
        private void DrawEntryButton()
        {
            if (_showMenu) return;
            GUISkin previous = GUI.skin;
            Matrix4x4 matrix = GUI.matrix;
            try
            {
                GUI.skin = ModMenuTheme.Skin;
                float scale = ModMenuTheme.Scale;
                GUIUtility.ScaleAroundPivot(new Vector2(scale, scale), Vector2.zero);
                if (GUI.Button(new Rect(18, Screen.height / scale - 56, 124, 36), I18n.MenuT("menu.title"), ModMenuTheme.Entry))
                {
                    _showMenu = true;
                    ClampWindowToScreen();
                    Logger.LogInfo("通过左下角按钮打开 mod 菜单。");
                }
            }
            finally { GUI.skin = previous; GUI.matrix = matrix; }
        }

        private void DrawWindow(int id)
        {
            float width = _windowRect.width, height = _windowRect.height;
            const float inset = 26;
            float right = width - inset;
            float languageWidth = Mathf.Clamp(width * .20f, 122, 176);
            Rect close = new Rect(right - 34, 21, 34, 34);
            Rect language = new Rect(close.x - languageWidth - 12, 23, languageWidth, 30);

            ModMenuTheme.Fill(new Rect(inset, 24, 3, 28), ModMenuTheme.Accent);
            GUI.Label(new Rect(inset + 14, 14, language.x - inset - 25, 47), I18n.MenuT("menu.title"), ModMenuTheme.HeaderTitle);
            if (GUI.Button(close, new GUIContent("×", I18n.MenuT("close")), ModMenuTheme.Close))
                CloseModMenu();
            string languageName = I18n.MenuLanguage.Length == 0 ? I18n.MenuT("menu.language_auto") : MenuLanguageNames[Array.IndexOf(MenuLanguageCodes, I18n.MenuLanguage)];
            if (GUI.Button(language, new GUIContent(languageName + "  ▾", I18n.MenuT("menu.language_hint")), ModMenuTheme.Link))
                _showMenuLanguagePicker = !_showMenuLanguagePicker;

            bool windowEnabled = GUI.enabled;
            GUI.enabled = windowEnabled && !_showMenuLanguagePicker;
            ModMenuTheme.RuleAt(inset, 68, right - inset);
            float tabWidth = Mathf.Clamp(width * .24f, 100, 148);
            const float tabY = 80;
            if (GUI.Button(new Rect(inset, tabY, tabWidth, 38), I18n.MenuT("menu.works"),
                _menuTab == 0 ? ModMenuTheme.SelectedTab : ModMenuTheme.Tab))
                _menuTab = 0;
            bool previous = GUI.enabled;
            GUI.enabled = previous && DevelopmentNavigationRuntime.HasContext && !_inTitleScene;
            if (GUI.Button(new Rect(inset + tabWidth + 8, tabY, tabWidth, 38),
                new GUIContent(I18n.MenuT("menu.developer"), GUI.enabled ? "" : I18n.MenuT("menu.developer_unavailable")),
                _menuTab == 1 ? ModMenuTheme.SelectedTab : ModMenuTheme.Tab))
                _menuTab = 1;
            GUI.enabled = previous;

            string mode = I18n.MenuT(ModPlayModeSession.Selected == ModPlayModeKind.Addon ? "menu.context_addon" : "menu.context_campaign");
            float modeWidth = Mathf.Max(96, ModMenuTheme.QuietChip.CalcSize(new GUIContent(mode)).x + 10);
            if (right - modeWidth > inset + (tabWidth + 8) * 2)
                GUI.Label(new Rect(right - modeWidth, tabY + 5, modeWidth, 28), mode, ModMenuTheme.QuietChip);

            Rect content = new Rect(inset, 135, right - inset, height - 215);
            if (_menuTab == 1 && DevelopmentNavigationRuntime.HasContext && !_inTitleScene)
            {
                if (DevelopmentNavigationRuntime.Draw(content)) _showMenu = false;
            }
            else
            {
                _menuTab = 0;
                DrawWorkshopWorks(content);
            }

            DrawWorkshopFooter(new Rect(inset, height - 64, right - inset, 64));
            GUI.enabled = windowEnabled;
            if (_showMenuLanguagePicker)
                DrawMenuLanguagePicker(new Rect(language.x, language.yMax + 7, language.width, MenuLanguageCodes.Length * 38 + 14));
        }

        private void DrawWorkshopWorks(Rect area)
        {
            GUILayout.BeginArea(area);
            _scroll = GUILayout.BeginScrollView(_scroll);
            if (_titleFallbackMenu)
            {
                bool hasAddons = LoadedMods.Exists(m => m.PlayMode == "addon");
                GUILayout.BeginVertical(ModMenuTheme.Card);
                GUILayout.Label(I18n.MenuT(hasAddons ? "campaign.addon_only" : "campaign.none"), ModMenuTheme.Heading);
                GUILayout.Space(8);
                GUILayout.Label(I18n.MenuT(hasAddons ? "campaign.addon_hint" : "campaign.none_hint"), ModMenuTheme.Muted);
                GUILayout.EndVertical();
            }
            else if (_inTitleScene || !LoadedMods.Exists(ModPlayModeSession.Allows))
            {
                GUILayout.BeginVertical(ModMenuTheme.Card);
                GUILayout.Label(I18n.MenuT(_inTitleScene && LoadedMods.Count != 0 ? "title.hint" : "empty"), ModMenuTheme.Body);
                GUILayout.EndVertical();
            }
            else
            {
                foreach (var mod in LoadedMods)
                    if (ModPlayModeSession.Allows(mod)) DrawModEntry(mod, area.width - 52);
            }
            GUILayout.EndScrollView();
            GUILayout.EndArea();
        }

        private void DrawWorkshopFooter(Rect area)
        {
            ModMenuTheme.RuleAt(area.x, area.y, area.width);
            string speedLabel = I18n.MenuT("auto.speed");
            float labelWidth = Mathf.Clamp(ModMenuTheme.Single.CalcSize(new GUIContent(speedLabel)).x + 16, 100, area.width * .39f);
            GUI.Label(new Rect(area.x, area.y + 15, labelWidth, 32), speedLabel, ModMenuTheme.Single);
            float buttonWidth = Mathf.Clamp((area.width - labelWidth - 70) / 3, 42, 66);
            float x = area.x + labelWidth;
            foreach (AutoDialogueSpeed speed in Enum.GetValues(typeof(AutoDialogueSpeed)))
            {
                if (GUI.Button(new Rect(x, area.y + 15, buttonWidth, 32), I18n.MenuT("auto." + speed.ToString().ToLowerInvariant()),
                    AutoDialogueRuntime.Speed.Value == speed ? ModMenuTheme.SelectedTab : ModMenuTheme.Link))
                    AutoDialogueRuntime.Speed.Value = speed;
                x += buttonWidth + 4;
            }
            float hintWidth = area.xMax - x - 12;
            if (hintWidth > 0)
            {
                string hint = string.IsNullOrEmpty(GUI.tooltip) ? I18n.MenuT("menu.shortcut", _menuHotkey.Value) : GUI.tooltip;
                GUI.Label(new Rect(x + 12, area.y + 8, hintWidth, 46), hint, ModMenuTheme.Shortcut);
            }
        }

        private void DrawMenuLanguagePicker(Rect area)
        {
            GUI.Box(area, GUIContent.none, ModMenuTheme.Card);
            for (int i = 0; i < MenuLanguageCodes.Length; i++)
            {
                string text = i == 0 ? I18n.MenuT("menu.language_auto") : MenuLanguageNames[i];
                if (GUI.Button(new Rect(area.x + 7, area.y + 7 + i * 38, area.width - 14, 34), text,
                    I18n.MenuLanguage == MenuLanguageCodes[i] ? ModMenuTheme.SelectedRow : ModMenuTheme.Row))
                {
                    SelectMenuLanguage(MenuLanguageCodes[i]);
                    GUI.FocusControl(null);
                }
            }
            var input = Event.current;
            if (input.type == EventType.MouseDown && !area.Contains(input.mousePosition))
            { _showMenuLanguagePicker = false; input.Use(); }
        }

        private void SelectMenuLanguage(string language)
        {
            I18n.SetMenuLanguage(language);
            _menuLanguage.Value = language;
            DevelopmentNavigationRuntime.RefreshPresentation();
            _showMenuLanguagePicker = false;
        }

        private void CloseModMenu()
        {
            _showMenu = false;
            _showMenuLanguagePicker = false;
            _titleFallbackMenu = false;
        }

        /// <summary>
        /// 开始新战役（契约 §6.4）：隔离存档槽 SetSlot("mod_campaign_&lt;campaign_id&gt;") → 官方 NewGameData()
        /// （NewGameDataPatch postfix 把首脚本替换为本 mod 入口）→ LoadStory。
        /// 同时记录 ModCampaignState（该 mod 的 campaign.disable_official_events），战役期间
        /// Free 场景自动任务与位置点击的官方脚本由对应 patch 据其抑制；官方开局时由
        /// NewGameDataPatch 清除。
        /// 等价于 TitleManager.NewGame() 的调用序列（Mortal.Core.decompiled.cs:8377）。
        /// Free 自由场景与 Title 标题画面均可调用（SaveSystem/SceneController 是常驻单例）；
        /// 标题画面直接可开新战役，无需先进自由模式。
        /// </summary>
        internal void StartAddon(string slot)
        {
            NavigateAddon(slot, null, true);
        }

        internal void StartAddonAt(AddonQuickStart entry)
        {
            var saves = SaveSystem.Instance;
            var scenes = SceneController.Instance;
            if (saves == null || scenes == null || scenes.CurrentScene != "Title"
                || ModPlayModeSession.Selected != ModPlayModeKind.Addon || !entry.IsAvailable())
                throw new InvalidOperationException("此剧情入口已失效，请返回标题重新选择。");
            string slot = AddonOriginalProgress.FindEmptySlot(saves, null);
            NavigateAddon(slot, null, true, startScript: entry.StartScript);
        }

        internal void LoadAddon(string slot)
        {
            NavigateAddon(slot, null, false);
        }

        internal void LoadAddonAuto(string autoKind)
        {
            if (!ModSaveSlotPolicy.IsOfficialAutoSlot(autoKind))
                throw new System.ArgumentException("无效的附加 MOD 自动档类型");
            NavigateAddon(null, autoKind, false);
        }

        internal void ContinueAddonFromOriginal(string originalSlot)
        {
            SaveSystem saves = SaveSystem.Instance;
            SceneController scenes = SceneController.Instance;
            if (!_runtimeReady || saves == null || !IsSceneReadyForModNavigation(scenes)
                || scenes.CurrentScene != "Title" || ModPlayModeSession.Selected != ModPlayModeKind.Addon)
                throw new InvalidOperationException("请从标题画面的原版＋MOD读档页选择原版进度。");
            GameSave snapshot = AddonOriginalProgress.Read(saves, originalSlot);
            AddonOriginalProgress.ValidateSnapshot(snapshot);
            NavigateAddon(AddonOriginalProgress.FindEmptySlot(saves, originalSlot), null, false, snapshot);
        }

        private void NavigateAddon(string slot, string autoKind, bool newGame, GameSave original = null,
            string startScript = null)
        {
            SaveSystem saves = SaveSystem.Instance;
            SceneController scenes = SceneController.Instance;
            if (!_runtimeReady || saves == null || !IsSceneReadyForModNavigation(scenes))
                throw new InvalidOperationException("存档或场景系统尚未就绪");
            string saveSlot = slot;
            GameSave selectedSave = original;
            if (autoKind != null)
            {
                saveSlot = ModSaveSlotPolicy.AddonAutoSlot(autoKind);
                AutoGameSave automatic = saves.GetAutoSaveData(saveSlot);
                if (automatic == null || automatic.GameSave == null)
                    throw new InvalidOperationException("附加 MOD 自动档不存在或已损坏");
                slot = automatic.Slot;
                selectedSave = automatic.GameSave;
            }
            if (!ModSaveSlotPolicy.IsAddonManualSlot(slot))
                throw new InvalidOperationException("存档不属于原版＋MOD模式");
            long? originalBattleTick = original != null && AddonOriginalProgress.IsBattle(original)
                ? original.TimeTick : (long?)null;
            if (!newGame && original == null)
            {
                if (autoKind == null) selectedSave = saves.GetSaveData(slot);
                if (selectedSave == null)
                    throw new InvalidOperationException("附加 MOD 存档不存在或已损坏");
                if (!AddonSaveDependencies.HasRecord(saveSlot))
                    throw new InvalidOperationException("此存档缺少所需 MOD 的记录，无法确认内容完整，未读取。");
                List<string> missing = AddonSaveDependencies.Missing(saveSlot, LoadedMods, out originalBattleTick);
                if (missing.Count != 0)
                    throw new InvalidOperationException("此存档缺少 MOD：" + string.Join("、", missing)
                        + "。请重新安装或启用后再读取，原存档已保留。");
            }
            ModSaveIsolation.BeforeEnterModSlot(saves.CurrentSlot);
            string previousOfficialSlot = ModSaveIsolation.LastOfficialSlot;
            try
            {
                SelectPlayMode(ModPlayModeKind.Addon);
                ResetModRuntimeForLoad();
                CustomGameplayRuntime.Clear();
                foreach (ModPackage package in LoadedMods)
                    if (ModPlayModeSession.Allows(package))
                        CustomGameplayRuntime.EnsurePackage(package);
                saves = SaveSystem.Instance;
                saves.SetSlot(slot);
                ModCampaignState.Clear();
                ModQuestSession.Reset();
                if (newGame || original != null)
                {
                    foreach (ModPackage package in LoadedMods)
                    {
                        if (!ModPlayModeSession.Allows(package)) continue;
                        PersistentModState.BeginNewCampaign(package);
                        if (newGame) GameplayCheckpointStore.Clear(package, slot);
                    }
                }
                if (newGame)
                {
                    NewGameDataPatch.PendingCampaign = null;
                    saves.NewGameData();
                    if (startScript != null)
                    {
                        // SaveSystem.NewGameData has already saved the prologue.
                        // Persist both pointers so loading this slot replays the chosen chapter.
                        var stat = PlayerStatManagerData.Instance;
                        stat.SetStoryScript(startScript);
                        stat.SetStartScript(startScript);
                        saves.SaveGameData();
                        Logger.LogInfo("直达 MOD 剧情：" + startScript + "（" + slot + "）");
                    }
                    PersistentModState.FlushCurrent();
                    AddonSaveDependencies.Record(slot, LoadedMods);
                    scenes.LoadStory();
                }
                else
                {
                    if (original != null)
                        AddonOriginalProgress.Commit(saves, slot, original, () =>
                        {
                            GameplayCheckpointStore.ClearAddonManualSlot(slot);
                            PersistentModState.FlushCurrent();
                            AddonSaveDependencies.Record(slot, LoadedMods, originalBattleTick);
                        });
                    if (SoundManager.Instance != null) SoundManager.Instance.StopMusic();
                    if (autoKind == null) saves.LoadGameData();
                    else saves.AutoLoadGameData(saveSlot);
                    if (MissionManagerData.Instance != null)
                        MissionRefresh<MissionManagerData>.Run(MissionManagerData.Instance, fromLoad: true);
                    ModPackage owner;
                    GameplayCheckpoint checkpoint;
                    if (GameplayCheckpointStore.TryLoadAddon(saveSlot, LoadedMods, out owner, out checkpoint))
                        RestoreGameplayForLoadedSave(owner, saveSlot, false,
                            autoKind != null ? slot : null);
                    else
                    {
                        string loadedScene = PlayerStatManagerData.Instance.CurrentScene;
                        bool nativeBattle = originalBattleTick.HasValue && selectedSave.TimeTick == originalBattleTick.Value
                            && AddonOriginalProgress.IsBattle(selectedSave);
                        if ((loadedScene == "Combat" || loadedScene == "Battle") && !nativeBattle)
                            throw new InvalidOperationException("战斗存档缺少附加 MOD 上下文");
                    }
                    scenes.LoadCurrentScene();
                }
                _showMenu = false;
                Logger.LogInfo("原版＋MOD：" + (newGame ? "新游戏 " : original != null ? "继续原版进度 " : "读取 ") + saveSlot);
            }
            catch
            {
                EnterOriginalMode();
                RestoreOfficialSlotAfterCampaignFailure(saves, previousOfficialSlot);
                throw;
            }
        }

        private void StartCampaign(ModPackage mod)
        {
            StartCampaign(mod, mod != null ? CampaignIdentity.SaveSlot(mod.CampaignId) : null);
        }

        private void StartCampaign(ModPackage mod, string isolatedSlot)
        {
            LastNavigationError = null;
            if (!_runtimeReady)
            {
                NavigationFailed("运行时未安全就绪：已拒绝开始 MOD 战役");
                return;
            }
            if (mod == null || mod.Campaign==null || !mod.Campaign.NewGame || !CampaignIdentity.OwnsSlot(mod.CampaignId, isolatedSlot))
            {
                NavigationFailed("无法开始新战役：隔离手动槽不属于该战役");
                return;
            }
            SaveSystem saves = SaveSystem.Instance;
            SceneController scenes = SceneController.Instance;
            if (saves == null || scenes == null)
            {
                NavigationFailed("无法开始新战役：SaveSystem/SceneController 单例尚未就绪");
                return;
            }
            if (!IsSceneReadyForModNavigation(scenes))
            {
                NavigationFailed("无法开始新战役：原版场景或读取遮罩尚未完成，请稍后重试");
                return;
            }
            string slot = isolatedSlot;
            string previousOfficialSlot = ModSaveIsolation.IsModSlot(saves.CurrentSlot)
                ? ModSaveIsolation.LastOfficialSlot : saves.CurrentSlot;
            Logger.LogInfo("开始新战役：" + mod.Id + "（隔离存档槽 " + slot + "）");
            ModSaveIsolation.BeforeEnterModSlot(saves.CurrentSlot);
            try
            {
                DevelopmentNavigationRuntime.Clear();
                SelectPlayMode(ModPlayModeKind.Campaign);
                CustomGameplayRuntime.Clear();
                saves = SaveSystem.Instance;
                saves.SetSlot(slot);
                // SetSlot postfix 会丢弃上一槽的内存快照；新战役随后以空 sidecar 开局。
                PersistentModState.BeginNewCampaign(mod);
                GameplayCheckpointStore.Clear(mod, slot);
                NewGameDataPatch.CampaignFailure = null;
                NewGameDataPatch.PendingCampaign = mod;
                // 契约 §2：记录 mod 战役运行态——该战役期间 Free 自动任务与位置点击是否禁用原版事件
                // 由本 mod 的 disable_official_events 决定（官方开局时 NewGameDataPatch 清除）；
                // 同时记录战役 mod id，位置触发器按当前战役 mod 隔离（见 FreePositionPatch）。
                ModCampaignState.Enter(mod);
                CustomGameplayRuntime.EnsurePackage(mod);
                saves = SaveSystem.Instance;
                ModQuestSession.Reset();
                if (mod.Campaign.DisableOfficialEvents)
                    Logger.LogInfo("该战役已声明 disable_official_events：返回 Free 的自动任务与位置点击不再触发原版故事脚本（仅 mod 触发器命中）。");
                saves.NewGameData();
                if (!string.IsNullOrEmpty(NewGameDataPatch.CampaignFailure))
                    throw new InvalidOperationException(
                        "MOD 首脚本或隔离存档写入失败：" + NewGameDataPatch.CampaignFailure);
                // NewGameData 直接调用私有 ExecuteSaveData，不会经过 SaveGameData()
                // 的 Harmony postfix；新槽的空 sidecar 必须在官方开局文件成功写入后落盘。
                PersistentModState.FlushCurrent();
                // 显式“重新开始”后，旧周目的三个隔离自动槽不能继续出现在该战役页。
                string[] autoKinds = { "auto", "auto_free", "auto_battle" };
                for (int i = 0; i < autoKinds.Length; i++)
                {
                    saves.DeleteSaveData(ModSaveSlotPolicy.IsolatedAutoSlotForCampaign(
                        mod.CampaignId, autoKinds[i]));
                    GameplayCheckpointStore.Clear(mod,
                        ModSaveSlotPolicy.IsolatedAutoSlotForCampaign(
                            mod.CampaignId, autoKinds[i]));
                }
                scenes.LoadStory();
                _showMenu = false;
            }
            catch (Exception ex)
            {
                NewGameDataPatch.PendingCampaign = null;
                NewGameDataPatch.CampaignFailure = null;
                ModCampaignState.Clear();
                ModQuestSession.Reset();
                PersistentModState.ResetMemory();
                RestoreOfficialSlotAfterCampaignFailure(saves, previousOfficialSlot);
                NavigationFailed("MOD 新战役初始化失败；已回滚到进入前的原版槽：" + ex);
                return;
            }
        }

        /// <summary>
        /// 从 mod_campaign_&lt;campaign_id&gt; 隔离槽继续已有战役。读取顺序与原版
        /// LoadSlotPanel.OnTitleClick 一致，并恢复该包的战役隔离状态。
        /// </summary>
        private void LoadCampaign(ModPackage mod)
        {
            LoadCampaign(mod, mod != null ? CampaignIdentity.SaveSlot(mod.CampaignId) : null);
        }

        private void LoadCampaign(ModPackage mod, string isolatedSlot)
        {
            LastNavigationError = null;
            if (!_runtimeReady || mod == null)
            {
                NavigationFailed("运行时未安全就绪：已拒绝读取 MOD 战役");
                return;
            }
            if (!CampaignIdentity.OwnsSlot(mod.CampaignId, isolatedSlot))
            {
                NavigationFailed("无法读取 MOD 战役：隔离手动槽不属于该战役");
                return;
            }
            SaveSystem saves = SaveSystem.Instance;
            SceneController scenes = SceneController.Instance;
            if (saves == null || !IsSceneReadyForModNavigation(scenes))
            {
                NavigationFailed("无法读取 MOD 战役：存档或场景系统尚未就绪");
                return;
            }
            string slot = isolatedSlot;
            string previousOfficialSlot = ModSaveIsolation.IsModSlot(saves.CurrentSlot)
                ? ModSaveIsolation.LastOfficialSlot : saves.CurrentSlot;
            try
            {
                if (saves.GetSaveData(slot) == null)
                    throw new InvalidOperationException("隔离存档不存在或已经损坏");
                ModSaveIsolation.BeforeEnterModSlot(saves.CurrentSlot);
                SelectPlayMode(ModPlayModeKind.Campaign);
                ModCampaignState.Enter(mod);
                CustomGameplayRuntime.Clear();
                CustomGameplayRuntime.EnsurePackage(mod);
                saves = SaveSystem.Instance;
                saves.SetSlot(slot);
                ResetModRuntimeForLoad();
                if (SoundManager.Instance != null) SoundManager.Instance.StopMusic();
                saves.LoadGameData();
                ModCampaignState.Enter(mod);
                ModQuestSession.Reset();
                if (MissionManagerData.Instance != null)
                    MissionRefresh<MissionManagerData>.Run(MissionManagerData.Instance, fromLoad: true);
                RestoreGameplayForLoadedSave(mod, slot, false, slot);
                Logger.LogInfo("继续 MOD 战役：" + mod.Id + "（隔离存档槽 " + slot + "）");
                scenes.LoadCurrentScene();
                _showMenu = false;
            }
            catch (Exception ex)
            {
                ModCampaignState.Clear();
                ModQuestSession.Reset();
                PersistentModState.ResetMemory();
                RestoreOfficialSlotAfterCampaignFailure(saves, previousOfficialSlot);
                NavigationFailed("读取 MOD 战役失败，未切换场景：" + ex);
            }
        }

        /// <summary>从该战役自己的隔离自动槽继续；槽名由稳定 campaign_id 派生。</summary>
        private void LoadCampaignAuto(ModPackage mod, string autoKind)
        {
            LastNavigationError = null;
            if (!_runtimeReady || mod == null || !ModSaveSlotPolicy.IsOfficialAutoSlot(autoKind))
            {
                NavigationFailed("无效的 MOD 自动存档读取请求");
                return;
            }
            SaveSystem saves = SaveSystem.Instance;
            SceneController scenes = SceneController.Instance;
            if (saves == null || !IsSceneReadyForModNavigation(scenes))
            {
                NavigationFailed("无法读取 MOD 自动存档：存档或场景系统尚未就绪");
                return;
            }
            string mainSlot = CampaignIdentity.SaveSlot(mod.CampaignId);
            string isolated = ModSaveSlotPolicy.IsolatedAutoSlotForCampaign(
                mod.CampaignId, autoKind);
            string previousOfficialSlot = ModSaveIsolation.IsModSlot(saves.CurrentSlot)
                ? ModSaveIsolation.LastOfficialSlot : saves.CurrentSlot;
            try
            {
                AutoGameSave auto = saves.GetAutoSaveData(isolated);
                if (auto == null || auto.GameSave == null)
                    throw new InvalidOperationException("隔离自动存档不存在或已经损坏");
                string resumeSlot = !string.IsNullOrEmpty(auto.Slot)
                    && CampaignIdentity.OwnsSlot(mod.CampaignId, auto.Slot)
                    ? auto.Slot : mainSlot;
                ModSaveIsolation.BeforeEnterModSlot(saves.CurrentSlot);
                SelectPlayMode(ModPlayModeKind.Campaign);
                ModCampaignState.Enter(mod);
                CustomGameplayRuntime.Clear();
                CustomGameplayRuntime.EnsurePackage(mod);
                saves = SaveSystem.Instance;
                saves.SetSlot(resumeSlot);
                ResetModRuntimeForLoad();
                if (SoundManager.Instance != null) SoundManager.Instance.StopMusic();
                saves.AutoLoadGameData(isolated);
                ModCampaignState.Enter(mod);
                ModQuestSession.Reset();
                if (MissionManagerData.Instance != null)
                    MissionRefresh<MissionManagerData>.Run(MissionManagerData.Instance, fromLoad: true);
                RestoreGameplayForLoadedSave(
                    mod, isolated,
                    string.Equals(autoKind, "auto_battle", StringComparison.Ordinal),
                    string.Equals(autoKind, "auto_battle", StringComparison.Ordinal)
                        ? resumeSlot : null);
                Logger.LogInfo("继续 MOD 战役自动存档：" + mod.CampaignId + "/" + autoKind);
                scenes.LoadCurrentScene();
                _showMenu = false;
            }
            catch (Exception ex)
            {
                ModCampaignState.Clear();
                ModQuestSession.Reset();
                PersistentModState.ResetMemory();
                RestoreOfficialSlotAfterCampaignFailure(saves, previousOfficialSlot);
                NavigationFailed("读取 MOD 自动存档失败，未切换场景：" + ex);
            }
        }

        private void NavigationFailed(string message)
        {
            LastNavigationError = message.Split(new[] { '\r', '\n' }, 2)[0];
            PlaytestStatusRuntime.RuntimeFailed(LastNavigationError, RuntimeTrace.CurrentStory, RuntimeTrace.CurrentNode);
            Logger.LogError(message);
        }

        private void RestoreGameplayForLoadedSave(
            ModPackage mod, string saveSlot, bool required, string expectedSourceSlot)
        {
            GameplayCheckpoint checkpoint;
            if (!GameplayCheckpointStore.TryLoad(mod, saveSlot, out checkpoint))
            {
                PlayerStatManagerData stats = PlayerStatManagerData.Instance;
                bool combatSave = stats != null
                    && string.Equals(stats.CurrentScene, "Combat", StringComparison.Ordinal);
                if (required || combatSave)
                    throw new InvalidOperationException(
                        "战斗存档缺少 MOD Gameplay 上下文，拒绝进入错误的战斗：" + saveSlot);
                return;
            }
            if (!string.IsNullOrEmpty(expectedSourceSlot)
                && !string.Equals(checkpoint.SourceSlot, expectedSourceSlot,
                    StringComparison.Ordinal))
                throw new InvalidOperationException(
                    "Gameplay 上下文与原版自动档所属手动槽不一致：" + saveSlot);
            GameplaySession.RestoreCheckpoint(mod, checkpoint);
            CustomGameplayRuntime.ValidateSupports(mod);
            CustomCombatSkillRuntime.Validate(mod);
            ModOverlay.CurrentPackage = mod;
            ModDisclosure.Enable(mod);
            if (GameplaySession.PendingCombat)
                CombatBackgroundOverridePatch.Capture();
            Logger.LogInfo("已恢复 MOD Gameplay 上下文：" + checkpoint.Kind + "/"
                + checkpoint.Story + "/" + checkpoint.Node + "（" + saveSlot + "）");
        }

        /// <summary>
        /// 读取隔离档是一个明确的 Host 生命周期边界。必须先结束旧来源披露和
        /// Gameplay 临时覆盖，否则从任意 MOD 或战斗暂停页读档时，Enable 会把同一
        /// 读取请求误判为跨包嵌套演出。
        /// </summary>
        private static void ResetModRuntimeForLoad()
        {
            DevelopmentNavigationRuntime.Clear();
            GameplaySession.Reset();
            GameplaySceneTransition.Reset();
            CombatPlayerStatSession.Restore();
            BattleNamedCharacterPatch.ClearNamedTemplates();
            CustomAudioPlayer.StopEverything();
            CustomCharacterRuntime.HideAllOnStage();
            CustomImageRuntime.ClearAll();
            RuntimeTrace.Reset();
            LuaManagerPatch.ResetAbortGuard();
            ModDisclosure.Disable();
        }

        private void RestoreOfficialSlotAfterCampaignFailure(
            SaveSystem saves, string previousOfficialSlot)
        {
            saves = SaveSystem.Instance;
            if (saves == null || string.IsNullOrEmpty(previousOfficialSlot)
                || ModSaveIsolation.IsModSlot(previousOfficialSlot)) return;
            try
            {
                saves.SetSlot(previousOfficialSlot);
                Logger.LogWarning("已恢复进入 MOD 战役前的原版槽 " + previousOfficialSlot);
            }
            catch (Exception restoreEx)
            {
                Logger.LogError("恢复原版槽失败；已停止后续 MOD 操作：" + restoreEx);
            }
        }

        private void DrawModEntry(ModPackage mod, float textWidth)
        {
            GUILayout.BeginVertical(ModMenuTheme.Card);
            bool canPlay = mod.Scenario == null;
            const float playWidth = 104;
            float headerWidth = canPlay ? textWidth - playWidth - 24 : textWidth;
            GUILayout.BeginHorizontal();
            GUILayout.BeginVertical(GUILayout.Width(headerWidth));
            string name = ModDisclosurePolicy.SafePackageName(mod);
            GUILayout.Label(name, ModMenuTheme.Heading, GUILayout.Height(ModMenuTheme.LabelHeight(name, ModMenuTheme.Heading, headerWidth)));
            string author = ModDisclosurePolicy.SafePackageAuthor(mod);
            string version = ModDisclosurePolicy.SafePackageVersion(mod);
            string metadata = string.IsNullOrEmpty(version) ? author
                : string.IsNullOrEmpty(author) ? "v" + version : author + "  ·  v" + version;
            if (!string.IsNullOrEmpty(metadata))
                GUILayout.Label(metadata, ModMenuTheme.Caption, GUILayout.Height(ModMenuTheme.LabelHeight(metadata, ModMenuTheme.Caption, headerWidth)));
            GUILayout.EndVertical();
            if (canPlay)
            {
                GUILayout.FlexibleSpace();
                if (GUILayout.Button(I18n.MenuT("play"), ModMenuTheme.Primary, GUILayout.Width(playWidth), GUILayout.Height(38)))
                    PlayMod(mod);
            }
            GUILayout.EndHorizontal();

            string description = ModDisclosurePolicy.SafePackageDescription(mod);
            if (!string.IsNullOrEmpty(description))
            {
                GUILayout.Space(10);
                GUILayout.Label(description, ModMenuTheme.Body, GUILayout.Height(ModMenuTheme.LabelHeight(description, ModMenuTheme.Body, textWidth)));
            }
            GUILayout.Space(6);
            string scripts = I18n.MenuT("entry.scripts", mod.Entry, mod.LuaScripts.Count);
            GUILayout.Label(scripts, ModMenuTheme.Caption, GUILayout.Height(ModMenuTheme.LabelHeight(scripts, ModMenuTheme.Caption, textWidth)));
            if (!canPlay)
            {
                GUILayout.Space(6);
                string kind = I18n.MenuT(mod.PlayMode == "addon" ? "menu.scenario_addon" : "menu.scenario_campaign");
                GUILayout.Label(kind, ModMenuTheme.Muted, GUILayout.Height(ModMenuTheme.LabelHeight(kind, ModMenuTheme.Muted, textWidth)));
            }
            GUILayout.EndVertical();
        }

        /// <summary>演出入口脚本：写入 CurrentStoryScript（注册名）后切 Story 场景，由 Harmony prefix 接管实际加载。</summary>
        private void PlayMod(ModPackage mod)
        {
            if (!_runtimeReady)
            {
                PlaytestStatusRuntime.Fail("运行时未安全就绪：已拒绝演出 MOD", null, null);
                Logger.LogError("运行时未安全就绪：已拒绝演出 MOD");
                return;
            }
            PlayerStatManagerData stat = PlayerStatManagerData.Instance;
            SceneController scenes = SceneController.Instance;
            if (stat == null || scenes == null)
            {
                PlaytestStatusRuntime.Fail("无法演出 MOD：人物状态或场景系统单例尚未就绪", null, null);
                Logger.LogError("无法演出 mod：PlayerStatManagerData/SceneController 单例尚未就绪");
                return;
            }
            string registeredName = mod.GetRegisteredScriptName(mod.Entry);
            Logger.LogInfo("演出 mod 剧情：" + registeredName);
            stat.SetStoryScript(registeredName);
            scenes.LoadStory();
            _showMenu = false;
        }

        private void ClampWindowToScreen()
        {
            float scale = ModMenuTheme.Scale;
            float width = Screen.width / scale, height = Screen.height / scale;
            if (_menuScreenWidth != Screen.width || _menuScreenHeight != Screen.height)
            {
                _menuScreenWidth = Screen.width; _menuScreenHeight = Screen.height;
                _menuTab = DevelopmentNavigationRuntime.HasContext ? 1 : 0;
            }
            bool developer = _menuTab == 1 && DevelopmentNavigationRuntime.HasContext && !_inTitleScene;
            int works = 0;
            if (!developer && !_inTitleScene)
            {
                foreach (var mod in LoadedMods)
                {
                    if (ModPlayModeSession.Allows(mod) && ++works == 3) break;
                }
            }
            float desiredHeight = developer ? 748 : works <= 1 ? 420 : works == 2 ? 554 : 666;
            _windowRect.width = Mathf.Min(developer ? 1140 : 920, width - 48);
            _windowRect.height = Mathf.Min(desiredHeight, height - 48);
            _windowRect.position = new Vector2((width - _windowRect.width) / 2, (height - _windowRect.height) / 2);
        }

        /// <summary>把单个 mod 的元信息和脚本清单拼成多行日志文本。</summary>
        private static string FormatModSummary(ModPackage mod)
        {
            var sb = new StringBuilder();
            sb.Append("已加载 mod：").Append(mod.Id)
              .Append("\n  名称：").Append(ModDisclosurePolicy.SafePackageName(mod))
              .Append("\n  版本：").Append(ModDisclosurePolicy.SafePackageVersion(mod))
              .Append("\n  作者（自报）：").Append(ModDisclosurePolicy.SafePackageAuthor(mod))
              .Append("\n  简介：").Append(ModDisclosurePolicy.SafePackageDescription(mod))
              .Append("\n  SHA-256：").Append(mod.PackageFingerprint)
              .Append("\n  入口脚本：").Append(mod.Entry)
              .Append("（注册名 ").Append(mod.GetRegisteredScriptName(mod.Entry)).Append("）")
              .Append("\n  Lua 脚本（").Append(mod.LuaScripts.Count).Append(" 个）：");

            var ids = new List<string>(mod.LuaScripts.Keys);
            ids.Sort(StringComparer.Ordinal);
            foreach (var scriptId in ids)
            {
                sb.Append("\n    - ").Append(scriptId)
                  .Append("（").Append(mod.LuaScripts[scriptId].Length).Append(" 字符）");
            }
            return sb.ToString();
        }

    }
}
