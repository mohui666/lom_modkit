using System;
using System.Collections;
using System.Collections.Generic;
using BepInEx.Logging;
using Fungus;
using HarmonyLib;
using MoonSharp.Interpreter;
using Mortal.Core;
using Mortal.Story;
using UnityEngine;

namespace MortalModHost
{
    /// <summary>
    /// Harmony prefix：拦截 <c>LuaManager.ExecuteLuaScript()</c>（private，Story 场景中由 Init() 调用）。
    /// 当前脚本名命中 mod 注册名（MOD_&lt;modid&gt;_&lt;scriptid&gt;）时，从内存中的 mod 包取 Lua 文本直接演出，
    /// 并跳过原方法——原方法会去 Resources 找官方脚本，MOD_ 前缀的脚本必然找不到，还会刷一条误导性报错。
    /// 官方脚本按当前玩法查找已启用的章节补丁，未命中时放行（return true）。
    /// </summary>
    [HarmonyPatch(typeof(LuaManager), "ExecuteLuaScript")]
    internal static class LuaManagerPatch
    {
        /// <summary>日志通道，由 Plugin.Awake 注入（patch 类是静态的，拿不到插件实例的 Logger）。</summary>
        internal static ManualLogSource Log;
        private static readonly RuntimeEnvironmentLease<LuaEnvironment> EnvironmentLease =
            new RuntimeEnvironmentLease<LuaEnvironment>();
        private static bool _abortRequested;
        private static bool _abortBusyLogged;
        private static string _pendingAbortReason;
        private static LuaManager _resumingManager;
        private static bool _chapterInitRequested;
        private static PendingExit _exitRequested;

        private sealed class PendingExit
        {
            internal string Name, Key, NextScene;
        }

        // Verified LuaManager.Init starts SceneController.UnloadLoading without
        // awaiting it. A synchronous end node can otherwise create Loading1 twice.
        // Capture the request only during our own MoonSharp Resume. The owning
        // LuaEnvironment coroutine also owns the wait, so F5 reset cancels both.
        internal static bool DeferEarlyExit(LuaManager manager, SceneController scenes,
            string name, string key, string nextScene)
        {
            bool owned = manager != null && ReferenceEquals(_resumingManager, manager)
                && EnvironmentLease.Active != null;
            if (!SceneTransitionPolicy.CanDeferExit(owned, scenes.CurrentScene, name,
                    scenes.IsPrepare, scenes.IsLoading) || Plugin.IsSceneReadyForModNavigation(scenes))
                return false;
            if (_exitRequested == null)
                _exitRequested = new PendingExit { Name = name, Key = key, NextScene = nextScene };
            return true;
        }

        internal static bool HasPendingAbort
        {
            get { return !string.IsNullOrEmpty(_pendingAbortReason); }
        }

        // Only the fixed F5 preview owns these references. They let a subsequent F5
        // request stop the old host coroutine before its Story scene is reloaded.
        private static LuaEnvironment _activeDevelopmentEnvironment;
        private static LuaManager _activeDevelopmentManager;

        // After StoryEntryExecutePatch (First), before Binarizer's normal-priority
        // redirect. Release the outgoing MOD environment before it starts the
        // next original chapter, including exits from a replaced menu.
        [HarmonyPriority(Priority.High)]
        private static bool Prefix(LuaManager __instance, out StoryDispatch<LuaManager> __state)
        {
            __state = new StoryDispatch<LuaManager>(__instance);
            CustomDiceSession.Clear();
            string scriptName = __instance.ScriptName;
            VanillaBookmarkCapture.Begin(scriptName);
            string replacementName;
            ImportedDuelContinuation duel = ImportedDuelContinuation.Pending;
            if (duel != null)
            {
                if (!duel.MatchesEntry(scriptName) || !GameplaySession.HasRecordedResult)
                {
                    AbortActivePlayback("原版整章的决斗续接没有匹配的章节、存档槽或胜负，已阻止重跑",
                        __instance, null, "imported_duel_resume", null, scriptName);
                    return false;
                }
                scriptName = duel.RegisteredName;
            }
            else if (ModRegistry.TryGetActiveVanillaOverride(scriptName, out replacementName))
                scriptName = replacementName;
            string lua;
            if (!ModRegistry.TryGetLuaByRegisteredName(scriptName, out lua))
            {
                // 契约 §6.6 兜底：MOD_ 前缀但注册表查不到（对应 mod 已删除）时，
                // 不执行原方法（去了也找不到 Resources 脚本，会报错误锁），直接回 Free 场景防软锁
                if (scriptName != null && scriptName.StartsWith("MOD_", StringComparison.Ordinal))
                {
                    Log.LogWarning("mod 脚本 " + scriptName + " 未注册（对应 mod 可能已删除），跳过演出并返回 Free 场景");
                    AbortActivePlayback(
                        "MOD 脚本未注册：" + scriptName,
                        __instance, null, "script_lookup", null, scriptName);
                    return false;
                }
                // 官方脚本：复位心情气泡硬控状态（契约 §6.10，官方演出不受 mod 影响）；
                // 清空 mod 死亡/结局文本覆盖（契约 §6.13，官方结局不受影响）
                try
                {
                    ReleaseActiveModEnvironment(true, "进入官方脚本", true);
                    // LoadLuaFunction prefixes can inspect Interpreter before the
                    // original method gets to its own InitEnvironment call.
                    LuaEnvironment officialEnvironment = Traverse.Create(__instance)
                        .Field("_luaEnvironment").GetValue<LuaEnvironment>();
                    if (officialEnvironment != null) officialEnvironment.InitEnvironment();
                }
                catch (Exception ex)
                {
                    AbortActivePlayback(
                        "进入官方脚本前无法清理 MOD Lua 环境",
                        __instance, ex, "lua_cleanup", null, scriptName);
                    return false;
                }
                MoodControl.Disabled = false;
                ModOverlay.Clear();
                CharacterIntroSupport.Clear();
                CustomAudioPlayer.StopEverything();
                CustomCharacterRuntime.HideAllOnStage();
                CustomImageRuntime.ClearAll();
                // 来源按整段演出会话污染，而不是按“当前脚本名”判断。MOD 可以链入官方脚本，
                // 此时仍必须保留披露；只有真正抵达 Title / Free 可信边界才由 Plugin 关闭。
                if (!ModDisclosure.Active)
                {
                    ModDisclosure.Disable();
                    EnvironmentLease.Detach();
                }
                else
                    Log.LogInfo("MOD 来源会话进入官方脚本 " + (scriptName ?? "(null)") + "：继续保持玩家内容披露");
                __state.AllowOriginal(scriptName);
                return true; // 官方脚本，走原方法
            }

            ModPackage package = null;
            string failureCategory = "script_setup";
            try
            {
                // 先锁定包身份与诊断上下文；后续即使 Unity/Fungus 尚未就绪，
                // 结构化错误也不会误借上一段演出的 Mod 身份。
                if (!ModRegistry.TryGetPackageByRegisteredName(scriptName, out package) || package == null)
                    throw new InvalidOperationException("注册表命中了 Lua，但找不到对应的 mod 包身份");
                if (!ModPlayModeSession.Allows(package))
                    throw new InvalidOperationException("当前玩法未启用此 MOD");
                if (duel != null && !GameplaySession.BelongsTo(package))
                    throw new InvalidOperationException("原版整章的决斗续接已换包，拒绝恢复");
                // 只有原版 Combat/Battle 已记录结果后，Story 才能重新进入并消费续接点。
                // 若场景异常返回而没有结果，绝不能从剧情开头再跑一遍并二次 Prepare。
                if (GameplaySession.HasPending && !GameplaySession.HasRecordedResult)
                    throw new InvalidOperationException(
                        "Gameplay 尚未回报结果却重新进入 MOD Story，已阻止重复执行：" + scriptName);
                RuntimeTrace.BeginScript(package, scriptName);

                // end.next_script stays in the same Story stage. Preserve only a
                // live background from the exact same package; a fresh entry or a
                // different package must never inherit another MOD's visual state.
                ModPackage previousPackage = ModOverlay.CurrentPackage;
                bool samePackage = previousPackage != null && ModDisclosure.Active
                    && string.Equals(previousPackage.Id, package.Id, StringComparison.Ordinal)
                    && string.Equals(previousPackage.PackageFingerprint,
                        package.PackageFingerprint, StringComparison.Ordinal);
                string continuedBackground = samePackage
                    ? CustomImageRuntime.ActiveBackgroundReference : "";

                // _luaEnvironment 是 private 字段（[SerializeField]），用 Harmony Traverse 取
                var env = Traverse.Create(__instance).Field("_luaEnvironment").GetValue<LuaEnvironment>();
                if (env == null)
                    throw new InvalidOperationException("LuaManager._luaEnvironment 为 null");
                // ScriptName is still the actual return destination. scriptName may
                // already refer to the registered MOD replacement for that chapter.
                var returningFlags = EnvironmentLease.PrepareStory(env, package,
                    SaveSystem.Instance?.CurrentSlot, __instance.ScriptName,
                    target => ResetLuaEnvironment(target, true));

                // 契约 §3.1：结局卡背景图按"当前演出 mod"解析——开演前把包写入 ModOverlay.CurrentPackage
                ModOverlay.CurrentPackage = package;
                CustomGameplayRuntime.EnsurePackage(package);
                failureCategory = "mandatory_disclosure";
                ModDisclosure.Enable(package);
                CharacterIntroSupport.Clear();
                CustomAudioPlayer.StopEverything();
                CustomCharacterRuntime.HideAllOnStage();
                CustomImageRuntime.ClearAll();
                if (!string.IsNullOrEmpty(continuedBackground))
                {
                    CustomImageRuntime.RestoreBackgroundForScriptContinuation(
                        continuedBackground);
                    Log.LogInfo("已保留同包跨剧情自定义背景：" + continuedBackground);
                }

                // LoadLuaFunction 会确保 MoonSharp Interpreter 已初始化；它在编译错误时可能
                // 吞异常并返回 null，因此必须显式判空，不能把空演出误报为成功。
                failureCategory = "lua_compile";
                // Ownership reset deliberately discarded the previous Script.
                // Initialize through Fungus before third-party compilation prefixes
                // bind callbacks (Coffee Companion's EventPicker uses Interpreter).
                env.InitEnvironment();
                if (env.Interpreter == null)
                    throw new InvalidOperationException("LuaEnvironment 初始化后 Interpreter 仍为空");
                if (samePackage && returningFlags != null)
                {
                    var values = new Table(env.Interpreter);
                    foreach (var pair in returningFlags)
                        values.Set(pair.Key, DynValue.NewNumber(pair.Value));
                    env.Interpreter.Globals.Set("modvars", DynValue.NewTable(values));
                }
                Closure fn = env.LoadLuaFunction(lua, scriptName + ".LuaScript");
                if (fn == null)
                    throw new InvalidOperationException("Lua 编译失败，LoadLuaFunction 返回 null");

                // 契约 §6.9/§6.10：编译后、执行前把 mod 全局函数注册进共享 MoonSharp 环境。
                failureCategory = "lua_globals";
                RegisterModGlobals(env, __instance, scriptName);
                // 契约 §6.11 兜底：LeanLocalization 切语言/OnEnable 会清空 CurrentTranslations，每次演出前重注册一遍
                try
                {
                    ReadTextRegistry.Apply();
                }
                catch (Exception ex)
                {
                    Log.LogWarning("演出前已读文本重注册失败（mod 台词将退化为裸文本）：" + ex);
                }

                // Fungus.RunLuaFunction 会吞掉异步异常；宿主自行推进，既记录 trace，
                // 又在任何失败时走强制披露的 fail-closed 中止路径。
                if (RuntimeTrace.Active)
                {
                    _activeDevelopmentEnvironment = env;
                    _activeDevelopmentManager = __instance;
                }
                failureCategory = "lua_startup";
                env.StartCoroutine(VideoRenderRuntime.WhenReady(HostRunModLua(env, fn, scriptName, __instance), package));
                Log.LogInfo("mod 脚本开始演出：" + scriptName);
            }
            catch (Exception ex)
            {
                AbortActivePlayback(
                    "mod 脚本 " + scriptName + " 演出失败",
                    __instance, ex, failureCategory, package, scriptName);
            }
            return false; // 该脚本名归 mod 管，成败都跳过原方法
        }

        private static void Postfix(StoryDispatch<LuaManager> __state)
        {
            // Preserve the allowed original name: the original Lua may call Init
            // recursively and change LuaManager.ScriptName before this returns.
            if (__state.OriginalScript != null)
                PlaytestStatusRuntime.OriginalScriptStarted(__state.OriginalScript);
        }

        private static void Finalizer(StoryDispatch<LuaManager> __state)
        {
            __state.End();
        }

        [HarmonyPatch(typeof(LuaManager), nameof(LuaManager.Init))]
        private static class ChapterInitPatch
        {
            private static bool Prefix(LuaManager __instance)
            {
                if (!ReferenceEquals(__instance, _resumingManager)) return true;
                // Init would start the next chapter during Resume and replace the
                // shared callbacks and dialogue state the outgoing chapter still uses.
                _chapterInitRequested = true;
                return false;
            }
        }

        /// <summary>
        /// Stops and forgets the current F5 execution. Resetting the protected Fungus
        /// fields is intentional: StopAllCoroutines alone leaves modflags, modvars and
        /// all host callbacks in the shared MoonSharp global table.
        /// </summary>
        internal static void StopActiveDevelopmentPlayback(bool preserveSceneCoroutines = false)
        {
            if (!RuntimeTrace.Active) return;
            CustomDiceSession.Clear();
            DialogueWritingPatch.Clear();
            GameplaySceneTransition.Reset();
            BattleNamedCharacterPatch.ClearNamedTemplates();
            GameplaySession.Reset();
            RuntimeDebugControl.Continue();

            LuaEnvironment env = _activeDevelopmentEnvironment;
            LuaManager manager = _activeDevelopmentManager;
            // A completed video keeps this Story stage visible. Retain the
            // component handles so the next F5/video can clean the same stage;
            // its Lua execution and globals are still stopped/reset below.
            if (!preserveSceneCoroutines)
            {
                _activeDevelopmentEnvironment = null;
                _activeDevelopmentManager = null;
            }
            EnvironmentLease.Detach();

            if (env == null)
                throw new InvalidOperationException("F5 热重载找不到活动 LuaEnvironment");

            Exception cleanupFailure = null;

            try
            {
                env.StopAllCoroutines();
            }
            catch (Exception ex)
            {
                cleanupFailure = ex;
                if (Log != null) Log.LogError("F5 热重载停止 LuaEnvironment 协程失败：" + ex);
            }
            try
            {
                if (manager != null && !preserveSceneCoroutines) manager.StopAllCoroutines();
            }
            catch (Exception ex)
            {
                if (cleanupFailure == null) cleanupFailure = ex;
                if (Log != null) Log.LogError("F5 热重载停止 LuaManager 协程失败：" + ex);
            }

            try
            {
                ResetLuaEnvironment(env, false);
            }
            catch (Exception ex)
            {
                if (cleanupFailure == null) cleanupFailure = ex;
                if (Log != null) Log.LogError("F5 热重载清空 MoonSharp 环境失败：" + ex);
            }

            if (cleanupFailure != null)
                throw new InvalidOperationException("F5 热重载未能完整清理旧 Lua 环境", cleanupFailure);
        }

        /// <summary>
        /// 先停演出，保留仍在执行的原版 Story 读取遮罩卸载，确认就绪后直接回 Free。
        /// 已经建立的披露保持到 Free 场景真正抵达；若转场失败，Plugin 的 IMGUI 安全遮罩继续覆盖。
        /// </summary>
        internal static bool AbortActivePlayback(
            string reason,
            LuaManager instance = null,
            Exception error = null,
            string category = "host_abort",
            ModPackage package = null,
            string registeredName = null)
        {
            bool firstAttempt = string.IsNullOrEmpty(_pendingAbortReason);
            if (firstAttempt) DevDebugSession.Aborted(category,reason,error);
            CustomDiceSession.Clear();
            DialogueWritingPatch.Clear();
            VideoRenderRuntime.Fail(reason);
            PlaytestStatusRuntime.RuntimeFailed(reason, RuntimeTrace.CurrentStory, RuntimeTrace.CurrentNode);
            if (firstAttempt)
            {
                try { ScenarioRuntime.Abort(package ?? ModOverlay.CurrentPackage); }
                catch (Exception scenarioError) { Log?.LogError("事件中止状态未能写回："+scenarioError); }
                GameplaySceneTransition.Reset();
                BattleNamedCharacterPatch.ClearNamedTemplates();
                CombatPlayerStatSession.Restore();
                GameplaySession.Reset();
                _pendingAbortReason = string.IsNullOrEmpty(reason) ? "未知 MOD 演出故障" : reason;
                RuntimeErrorReporter.Report(
                    category, _pendingAbortReason, error, package, registeredName,
                    delegate(string message) { if (Log != null) Log.LogError(message); });
            }
            reason = _pendingAbortReason;

            if (ModDisclosure.Active)
                ModDisclosure.ReportSurfaceFailure(reason);
            LuaEnvironment env = EnvironmentLease.Detach();
            try
            {
                if (instance == null)
                    instance = UnityEngine.Object.FindObjectOfType<LuaManager>();
                if (env == null && instance != null)
                    env = Traverse.Create(instance).Field("_luaEnvironment").GetValue<LuaEnvironment>();
                if (env != null)
                    ResetLuaEnvironment(env, true);
            }
            catch (Exception ex)
            {
                Log?.LogError("终止并清空 MOD LuaEnvironment 失败：" + ex);
            }
            try
            {
                var current = SceneController.Instance;
                if (instance != null && (current == null || current.CurrentScene != "Story"
                    || Plugin.IsSceneReadyForModNavigation(current)))
                    instance.StopAllCoroutines();
            }
            catch (Exception ex)
            {
                Log?.LogError("终止 LuaManager 协程失败：" + ex);
            }
            _activeDevelopmentEnvironment = null;
            _activeDevelopmentManager = null;

            try
            {
                CustomShopSession.Restore();
                ModOverlay.Clear();
                CharacterIntroSupport.Clear();
                CustomAudioPlayer.StopEverything();
                CustomCharacterRuntime.HideAllOnStage();
                CustomImageRuntime.ClearAll();
                SceneController scenes = SceneController.Instance;
                if (scenes == null)
                    throw new InvalidOperationException("SceneController.Instance 为 null");
                string currentScene = scenes.CurrentScene;
                if (string.Equals(currentScene, "Title", StringComparison.Ordinal)
                    || string.Equals(currentScene, "Free", StringComparison.Ordinal))
                    return true;
                if (scenes.IsPrepare || scenes.IsLoading
                    || (currentScene == "Story" && !Plugin.IsSceneReadyForModNavigation(scenes)))
                {
                    _abortRequested = true;
                    if (!_abortBusyLogged)
                    {
                        _abortBusyLogged = true;
                        Log?.LogWarning("场景正在切换，保持安全遮罩并等待可安全返回 Free");
                    }
                    return true;
                }
                _abortBusyLogged = false;
                // LoadFree 是异步请求。若上一条请求已结束，但仍未抵达
                // Title / Free，说明转场失败或被拦截；本次重试，而不是永久 fail-open。
                if (_abortRequested)
                    Log?.LogWarning("上一次返回 Free 未抵达可信边界，正在重试");
                _abortRequested = true;
                scenes.LoadFree();
                return true;
            }
            catch (Exception ex)
            {
                _abortRequested = false;
                _abortBusyLogged = false;
                Log?.LogError("强制返回 Free 场景失败，将保持安全遮罩并重试：" + ex);
                return false;
            }
        }

        internal static bool RetryPendingAbort()
        {
            return !HasPendingAbort || AbortActivePlayback(_pendingAbortReason);
        }

        internal static void ResetAbortGuard()
        {
            try { CustomShopSession.Restore(); }
            catch (Exception ex) { Log?.LogError("可信场景边界恢复原版商店库存失败：" + ex); }
            CustomDiceSession.Clear();
            _abortRequested = false;
            _abortBusyLogged = false;
            _pendingAbortReason = null;
            GameplaySceneTransition.Reset();
            ReleaseActiveModEnvironment(true, "抵达可信场景边界", false);
            _activeDevelopmentEnvironment = null;
            _activeDevelopmentManager = null;
        }

        internal static void CleanupRuntimeState()
        {
            CustomDiceSession.Clear();
            RuntimeDebugControl.Continue();
            GameplaySceneTransition.Reset();
            ReleaseActiveModEnvironment(true, "Runtime 禁用或卸载", false);
            _activeDevelopmentEnvironment = null;
            _activeDevelopmentManager = null;
        }

        // LuaManager.ChangeScene(name, key, nextScene) unloads Story. This also
        // covers native chapters that never call mod_gameplay_prepare.
        internal static void SuspendGameplayFlags(LuaManager manager)
        {
            var env = EnvironmentLease.Active;
            var scenes = SceneController.Instance;
            if (env == null || !ModDisclosure.Active || scenes == null
                || scenes.CurrentScene != "Story" || scenes.IsPrepare || scenes.IsLoading
                || !ReferenceEquals(env, Traverse.Create(manager).Field("_luaEnvironment").GetValue<LuaEnvironment>()))
                return;
            var table = env.Interpreter?.Globals.Get("modvars");
            if (table == null || table.Type != DataType.Table) return;
            var flags = new Dictionary<string, int>(StringComparer.Ordinal);
            foreach (var pair in table.Table.Pairs)
            {
                if (pair.Key.Type != DataType.String || pair.Value.Type != DataType.Number) continue;
                double value = pair.Value.Number;
                if (value >= int.MinValue && value <= int.MaxValue && value == Math.Truncate(value))
                    flags[pair.Key.String] = (int)value;
            }
            EnvironmentLease.SuspendFlags(env, ModOverlay.CurrentPackage,
                SaveSystem.Instance?.CurrentSlot, manager.ScriptName, flags);
        }

        internal static void DiscardSuspendedFlags() { EnvironmentLease.DiscardSuspendedFlags(); }

        internal static bool TryPrepareStoryReturn(LuaManager manager, string target)
        {
            ModPackage outgoing;
            if (!ModRegistry.TryGetPackageByRegisteredName(manager.ScriptName, out outgoing)) return false;
            var env = Traverse.Create(manager).Field("_luaEnvironment").GetValue<LuaEnvironment>();
            bool modTarget = ImportedDuelContinuation.Pending != null
                || ModRegistry.TryGetVanillaOverride(target, ModPlayModeSession.Allows, out _);
            return EnvironmentLease.TryPrepareStoryReturn(env, outgoing.Id, modTarget, previous =>
            {
                ResetLuaEnvironment(previous, true);
                // LoadLuaFunction prefixes may read Interpreter before Fungus initializes it.
                previous.InitEnvironment();
            });
        }

        private static void ReleaseActiveModEnvironment(bool stopCoroutines, string reason, bool throwOnFailure)
        {
            LuaEnvironment env = EnvironmentLease.Active;
            // A destroyed Unity component compares equal to null. Its lease
            // still owns the pending return and must be detached as well.
            if (ReferenceEquals(env, null)) return;
            try
            {
                EnvironmentLease.Release(delegate(LuaEnvironment target)
                {
                    ResetLuaEnvironment(target, stopCoroutines);
                });
                if (Log != null) Log.LogInfo("已清理 MoonSharp MOD 环境（" + reason + "）");
            }
            catch (Exception ex)
            {
                if (Log != null) Log.LogError("清理 MoonSharp MOD 环境失败（" + reason + "）：" + ex);
                if (throwOnFailure) throw;
            }
        }

        private static void ResetLuaEnvironment(LuaEnvironment env, bool stopCoroutines)
        {
            if (env == null) return;
            ActivityMenuAppearance.ClearAll();
            if (stopCoroutines)
                env.StopAllCoroutines();
            Traverse fields = Traverse.Create(env);
            fields.Field("interpreter").SetValue(null);
            fields.Field("initialised").SetValue(false);
        }

        /// <summary>
        /// 取代 Fungus 会吞异常的 RunLuaCoroutine。协程仍由 LuaEnvironment 持有，
        /// AbortActivePlayback 因此可以用 StopAllCoroutines 立即停掉它。
        /// </summary>
        private static IEnumerator HostRunModLua(LuaEnvironment env, Closure fn, string scriptName, LuaManager manager)
        {
            DynValue coroutine = null;
            Exception failure = null;
            try
            {
                Script script = env != null ? env.Interpreter : null;
                if (script == null)
                    throw new InvalidOperationException("LuaEnvironment.Interpreter 为 null");
                script.Globals["mod_narrative_left"] = new CallbackFunction((ctx, args) =>
                {
                    CharacterPresentation.NarrativeLeft(ArgBool(args, 0, false));
                    return DynValue.Nil;
                }, "mod_narrative_left");
                script.Globals["mod_char_portrait_transition"] = new CallbackFunction((ctx, args) =>
                {
                    CharacterPresentation.PortraitTransition(
                        ArgString(args, 0), ArgString(args, 1), ArgFloat(args, 2, 0f), ArgBool(args, 3, false));
                    return DynValue.Nil;
                }, "mod_char_portrait_transition");
                coroutine = script.CreateCoroutine(fn);
                if (coroutine == null || coroutine.Type != DataType.Thread || coroutine.Coroutine == null)
                    throw new InvalidOperationException("无法创建 MoonSharp 协程");
            }
            catch (Exception ex)
            {
                failure = ex;
            }

            if (failure != null)
            {
                ModPackage errorPackage;
                ModRegistry.TryGetPackageByRegisteredName(scriptName, out errorPackage);
                AbortActivePlayback(
                    "mod 脚本 " + scriptName + " 启动失败",
                    null, failure, "lua_startup", errorPackage, scriptName);
                yield break;
            }

            if (PlaytestStatusRuntime.Tracked)
            {
                const string previewPrefix = "MOD_lom_modkit_preview_";
                bool previewScript = RuntimeTrace.Active && scriptName != null && scriptName.StartsWith(previewPrefix, StringComparison.Ordinal);
                PlaytestStatusRuntime.ScriptStarted(previewScript ? "lom_modkit_preview" : "",
                    previewScript ? scriptName.Substring(previewPrefix.Length) : scriptName);
            }
            while (coroutine.Coroutine.State != CoroutineState.Dead)
            {
                // Released scripts use wait(seconds) after starting the book
                // tween. Keep the node alive until its actual fade completes,
                // including a speed change while the first image is loading.
                if (RuntimeDebugControl.Paused || EventPictureRuntime.IsFading)
                {
                    yield return null;
                    continue;
                }
                failure = null;
                DynValue yielded = null;
                bool startNextChapter = false;
                LuaManager previousManager = _resumingManager;
                bool previousChapterRequest = _chapterInitRequested;
                PendingExit previousExit = _exitRequested;
                PendingExit exit = null;
                try
                {
                    _resumingManager = manager;
                    _chapterInitRequested = false;
                    _exitRequested = null;
                    yielded = coroutine.Coroutine.Resume();
                    startNextChapter = _chapterInitRequested;
                    exit = _exitRequested;
                }
                catch (Exception ex)
                {
                    failure = ex;
                }
                finally
                {
                    _resumingManager = previousManager;
                    _chapterInitRequested = previousChapterRequest;
                    _exitRequested = previousExit;
                }
                if (failure != null)
                {
                    ModPackage errorPackage;
                    ModRegistry.TryGetPackageByRegisteredName(scriptName, out errorPackage);
                    AbortActivePlayback(
                        "mod 脚本 " + scriptName + " 运行异常",
                        null, failure, "lua_runtime", errorPackage, scriptName);
                    yield break;
                }
                if (exit != null || startNextChapter)
                {
                    // SetNextScript can already have replaced ScriptName. Keep
                    // that exact owner and let the outgoing chapter unwind.
                    if (manager == null) yield break;
                    string expected = manager.ScriptName;
                    float deadline = Time.realtimeSinceStartup + SceneTransitionPolicy.ExitTimeoutSeconds;
                    if (exit != null) Log?.LogInfo("短剧情等待 Story 读取遮罩卸载后转到 " + exit.Name);
                    while (true)
                    {
                        yield return null;
                        var scenes = SceneController.Instance;
                        if (scenes == null || manager == null || env == null) yield break;
                        bool owned = ReferenceEquals(EnvironmentLease.Active, env)
                            && manager.ScriptName == expected && !HasPendingAbort;
                        var step = SceneTransitionPolicy.CheckExit(owned, scenes.CurrentScene,
                            scenes.IsPrepare, scenes.IsLoading, Plugin.IsSceneReadyForModNavigation(scenes),
                            Time.realtimeSinceStartup, deadline);
                        if (step == SceneTransitionPolicy.ExitStep.Cancel) yield break;
                        if (step == SceneTransitionPolicy.ExitStep.Change) break;
                        if (step == SceneTransitionPolicy.ExitStep.TimedOut)
                        {
                            AbortActivePlayback("mod 脚本 " + scriptName + " 等待 Story 读取遮罩卸载超时",
                                manager, null, "lua_transition_timeout", null, scriptName);
                            yield break;
                        }
                    }
                    try
                    {
                        if (exit != null) manager.ChangeScene(exit.Name, exit.Key, exit.NextScene);
                        else manager.Init();
                    }
                    catch (Exception ex)
                    {
                        AbortActivePlayback("mod 脚本 " + scriptName + " 转场失败",
                            manager, ex, "lua_transition", null, scriptName);
                    }
                    yield break;
                }
                // End/goto/death inside a native local function must finish the
                // owning coroutine, including the enclosing native call stack.
                if (yielded != null && yielded.Type == DataType.String
                    && yielded.String == VanillaImportSource.CompletionSignal) yield break;
                yield return null;
            }
        }

        /// <summary>
        /// 契约 §6.9/§6.10/§6.13：把 mod 全局函数注册进共享 Lua 环境的全局表（编译器在 mod Lua 里发射裸全局调用）。
        /// mod_hide_mood()：即时隐藏全部圆形情绪面板（实现收敛在 MoodControl.HideAllMoodPanels）。
        /// mod_set_mood(bool)：把心情气泡硬控状态写入 MoodControl.Disabled = !value；
        /// 缺参按 false（禁用气泡）；非布尔参数按契约同样视为缺省 false。
        /// mod_set_death_text(title, desc)：死亡文本两段式覆盖（ModOverlay，短标题 + 多行描述，
        /// GameOver 画面官方同款布局显示）；单参调用按旧契约当 desc、title 留空（标题栏保持官方清空态）。
        /// mod_set_ending_text(title, desc)：结局卡片覆盖（ModOverlay，End 画面显示）。
        /// </summary>
        private static void RegisterModGlobals(LuaEnvironment env, LuaManager manager, string registeredName)
        {
            try
            {
                Script script = env.Interpreter;
                if (script == null)
                    throw new InvalidOperationException("LuaEnvironment.Interpreter 为 null");
                ActivityMenuRuntime.Bind(script);
                VanillaImportSource importedSource = null;
                script.Globals["mod_begin_vanilla_import"] = (Action<string>)(storyId =>
                {
                    ModPackage package = ModOverlay.CurrentPackage;
                    VanillaImportSource source;
                    if (package == null || !package.VanillaImports.TryGetValue(storyId, out source))
                        throw new InvalidOperationException("当前作品没有这个原版整章来源");
                    if (!source.OriginalVerified)
                    {
                        TextAsset original = Resources.Load<TextAsset>("Story/ChineseTraditional/" + source.Target);
                        if (original == null) throw new InvalidOperationException("当前游戏没有原版章节：" + source.Target);
                        source.VerifyOriginal(original.text);
                    }
                    bool native = source.Begin();
                    if (manager == null) throw new InvalidOperationException("原版章节演出尚未就绪");
                    if (!string.Equals(manager.ScriptName, source.Target, StringComparison.Ordinal))
                        manager.SetCurrentStoryScript(source.Target);
                    VanillaBookmarkCapture.Begin(source.Target);
                    MoodControl.Disabled = false;
                    importedSource = source;
                    ModDisclosure.SetOriginalContent(native);
                });
                script.Globals["mod_vanilla_source_node"] = (Action<string>)(nodeId =>
                {
                    if (importedSource == null) throw new InvalidOperationException("尚未开始原版整章演出");
                    ModDisclosure.SetOriginalContent(importedSource.Node(nodeId));
                });
                script.Globals["mod_vanilla_source_continue"] = new CallbackFunction((ctx, args) =>
                {
                    if (importedSource == null) throw new InvalidOperationException("尚未开始原版整章演出");
                    ModDisclosure.SetOriginalContent(importedSource.ContinueOriginal());
                    return DynValue.Nil;
                }, "mod_vanilla_source_continue");
                script.Globals["mod_original_duel_character"] = new CallbackFunction((ctx, args) =>
                    DynValue.NewString(ImportedDuelContinuation.CharacterKey(args[0])), "mod_original_duel_character");
                script.Globals["mod_original_duel_dialog"] = new CallbackFunction((ctx, args) =>
                    DynValue.NewString(ImportedDuelContinuation.DialogKey(args[0], args[1])), "mod_original_duel_dialog");
                script.Globals["mod_original_duel_suspend"] = new CallbackFunction((ctx, args) =>
                {
                    if (importedSource == null) throw new InvalidOperationException("决斗要求先进入结构化原版章节");
                    ImportedDuelContinuation.Suspend(ModOverlay.CurrentPackage, ArgString(args, 0),
                        ArgString(args, 1), registeredName, importedSource.Target, args[2], manager);
                    return DynValue.Nil;
                }, "mod_original_duel_suspend");
                script.Globals["mod_original_duel_resume"] = new CallbackFunction((ctx, args) =>
                {
                    ImportedDuelContinuation duel = ImportedDuelContinuation.Pending;
                    return duel == null ? DynValue.Nil : duel.Resume(
                        script, ModOverlay.CurrentPackage, ArgString(args, 0), manager);
                }, "mod_original_duel_resume");
                script.Globals["mod_original_duel_finish"] = new CallbackFunction((ctx, args) =>
                {
                    ImportedDuelContinuation duel = ImportedDuelContinuation.Pending;
                    if (duel == null) throw new InvalidOperationException("原版整章的决斗续接状态已失效");
                    duel.Finish(ModOverlay.CurrentPackage, ArgString(args, 0), ArgString(args, 1), manager);
                    return DynValue.Nil;
                }, "mod_original_duel_finish");
                script.Globals["mod_without_system_messages"] = (Func<DynValue,DynValue>)(change =>
                {
                    if (change == null || change.Type != DataType.Function)
                        throw new ArgumentException("静默数值变更需要同步函数");
                    return SystemMessageScope.Run(() => script.Call(change));
                });
                script.Globals["mod_load_vanilla_story"] = (Func<string, string, DynValue>)((target, editsJson) =>
                {
                    ModPackage package = ModOverlay.CurrentPackage;
                    if (!VanillaStoryPatch.ValidTarget(target) || package == null || !package.VanillaOverrides.ContainsKey(target))
                        throw new InvalidOperationException("当前作品未声明这个原版章节补丁");
                    // Confirmed entry: LuaManager.ExecuteLuaScript loads this exact
                    // Resources path. Assets stay in the player's installation.
                    TextAsset original = Resources.Load<TextAsset>("Story/ChineseTraditional/" + target);
                    if (original == null) throw new InvalidOperationException("当前游戏没有原版章节：" + target);
                    string patched = VanillaStoryPatch.Apply(original.text, editsJson);
                    // Match the native loader so event and choice hooks see the
                    // chapter body, rather than only the small MOD wrapper.
                    Closure function = env.LoadLuaFunction(patched, target + ".LuaScript");
                    if (function == null) throw new InvalidOperationException("原版章节补丁 Lua 编译失败：" + target);
                    // A direct F5 entry starts with the registered MOD name.
                    // Native checkpoints and bookmarks must see the original chapter.
                    if (manager == null) throw new InvalidOperationException("原版章节演出尚未就绪");
                    if (!string.Equals(manager.ScriptName, target, StringComparison.Ordinal))
                        manager.SetCurrentStoryScript(target);
                    VanillaBookmarkCapture.Begin(target);
                    MoodControl.Disabled = false;
                    return DynValue.NewClosure(function);
                });
                script.Globals["mod_event_result"] = new CallbackFunction((ctx,args) =>
                {
                    ScenarioRuntime.SetResult(ModOverlay.CurrentPackage,ArgString(args,0));
                    return DynValue.Nil;
                },"mod_event_result");
                script.Globals["mod_character_profile"] = new CallbackFunction((ctx,args) =>
                {
                    CustomProfileRuntime.Change(ModOverlay.CurrentPackage,ArgString(args,0),ArgString(args,1),RequireArgInt(args,2));
                    return DynValue.Nil;
                },"mod_character_profile");
                script.Globals["mod_trace_node"] = new CallbackFunction((ctx, args) =>
                {
                    DialogueWritingPatch.Clear();
                    CaptureTraceState(script);
                    RuntimeTrace.NodeEnter(ArgString(args, 0), ArgString(args, 1));
                    PlaytestReview.Node(script,ArgString(args,1));
                    if (PlaytestStatusRuntime.Tracked && RuntimeTrace.Active)
                        PlaytestStatusRuntime.NodeEntered(RuntimeTrace.CurrentMod, RuntimeTrace.CurrentStory, RuntimeTrace.CurrentNode);
                    if (VideoRenderRuntime.OnNode(ArgString(args, 1)))
                        return DynValue.NewYieldReq(new DynValue[0]);
                    if (RuntimeDebugControl.BeforeNode())
                        return DynValue.NewYieldReq(new DynValue[0]);
                    return DynValue.Nil;
                }, "mod_trace_node");
                script.Globals["mod_trace_choice"] = new CallbackFunction((ctx, args) =>
                {
                    int selected = args.Count > 1 && args[1].Type == DataType.Number ? (int)args[1].Number : 0;
                    RuntimeTrace.Choice(ArgString(args, 0), selected, ArgString(args, 2));
                    return DynValue.Nil;
                }, "mod_trace_choice");
                script.Globals["mod_trace_condition"] = new CallbackFunction((ctx, args) =>
                {
                    RuntimeTrace.Condition(ArgString(args, 0), ArgString(args, 1), ArgString(args, 2));
                    return DynValue.Nil;
                }, "mod_trace_condition");
                script.Globals["mod_hide_mood"] = new CallbackFunction((ctx, args) =>
                {
                    MoodControl.HideAllMoodPanels();
                    return DynValue.Nil;
                }, "mod_hide_mood");
                script.Globals["mod_set_mood"] = new CallbackFunction((ctx, args) =>
                {
                    bool show = false;
                    try
                    {
                        if (args.Count > 0) show = args[0].CastToBool();
                    }
                    catch
                    {
                        show = false; // 非布尔参数按契约缺省处理：禁用气泡
                    }
                    MoodControl.Disabled = !show;
                    if (!show) MoodControl.ClearOverrides();
                    return DynValue.Nil;
                }, "mod_set_mood");
                script.Globals["mod_refresh_mood"] = new CallbackFunction((ctx, args) =>
                {
                    MoodControl.RefreshVisible();
                    return DynValue.Nil;
                }, "mod_refresh_mood");
                script.Globals["mod_dialogue_cues"] = new CallbackFunction((ctx, args) =>
                    DynValue.NewString(DialogueCues.Prepare(ArgString(args, 0), ArgString(args, 1), ArgString(args, 2, null))),
                    "mod_dialogue_cues");
                script.Globals["mod_dialogue_address"] = new CallbackFunction((ctx, args) =>
                    DynValue.NewString(ArgString(args, 0).Replace("【当前称呼】", ArgString(args, 1))),
                    "mod_dialogue_address");
                script.Globals["mod_dialogue_name"] = new CallbackFunction((ctx, args) =>
                {
                    Action restore = CharacterPresentation.DialogueName(ArgString(args, 0, "？？？"));
                    return DynValue.NewCallback((restoreContext, restoreArgs) =>
                    {
                        restore();
                        return DynValue.Nil;
                    }, "restore_dialogue_name");
                }, "mod_dialogue_name");
                script.Globals["mod_dialogue_speed"] = new CallbackFunction((ctx, args) =>
                {
                    DialogueWritingPatch.Queue(RequireArgInt(args, 0));
                    return DynValue.Nil;
                }, "mod_dialogue_speed");
                script.Globals["mod_dialogue_continue"] = new CallbackFunction((ctx, args) =>
                {
                    DialogueWritingPatch.Queue(RequireArgInt(args, 0), continueAfterText: true);
                    return DynValue.Nil;
                }, "mod_dialogue_continue");
                script.Globals["mod_dialogue_timing"] = new CallbackFunction((ctx, args) =>
                {
                    if (args.Count < 3 || args[1].Type != DataType.Boolean || args[2].Type != DataType.Number)
                        throw new ArgumentException("对白播放设置需要自动接续开关和停留秒数");
                    DialogueWritingPatch.Queue(RequireArgInt(args, 0), args[1].Boolean, args[2].Number);
                    return DynValue.Nil;
                }, "mod_dialogue_timing");
                script.Globals["mod_character_title"] = new CallbackFunction((ctx, args) =>
                {
                    CharacterTitleRuntime.Set(ArgString(args, 0), ArgString(args, 1), ArgString(args, 2, ""));
                    return DynValue.Nil;
                }, "mod_character_title");
                script.Globals["mod_character_name"] = new CallbackFunction((ctx, args) =>
                {
                    CharacterNameRuntime.Set(ArgString(args, 0), ArgString(args, 1), ArgString(args, 2, ""));
                    return DynValue.Nil;
                }, "mod_character_name");
                script.Globals["mod_talent"] = new CallbackFunction((ctx, args) =>
                {
                    CustomTalentRuntime.Change(ModOverlay.CurrentPackage, ArgString(args, 0), RequireArgInt(args, 1));
                    return DynValue.Nil;
                }, "mod_talent");
                script.Globals["mod_character_mood"] = new CallbackFunction((ctx, args) =>
                {
                    MoodControl.SetCharacter(ArgString(args, 0), ArgString(args, 1), ArgFloat(args, 2, 0f), ArgFloat(args, 3, 0f));
                    return DynValue.Nil;
                }, "mod_character_mood");
                script.Globals["mod_dialogue_mood"] = new CallbackFunction((ctx, args) =>
                {
                    Action restore = MoodControl.BeginDialogue(ArgString(args, 0), ArgString(args, 1));
                    return DynValue.NewCallback((restoreContext, restoreArgs) =>
                    {
                        restore();
                        return DynValue.Nil;
                    }, "restore_dialogue_mood");
                }, "mod_dialogue_mood");
                script.Globals["mod_sound_fadeout"] = new CallbackFunction((ctx, args) =>
                {
                    CustomAudioPlayer.FadeOutSounds(ArgFloat(args, 0, 1f));
                    return DynValue.Nil;
                }, "mod_sound_fadeout");
                script.Globals["mod_unlock_develop"] = new CallbackFunction((ctx, args) =>
                {
                    DevelopmentProjects.Unlock(ModOverlay.CurrentPackage, ArgString(args, 0));
                    return DynValue.Nil;
                }, "mod_unlock_develop");
                script.Globals["mod_music_crossfade"] = new CallbackFunction((ctx, args) =>
                {
                    CustomAudioPlayer.Crossfade(ArgString(args, 0), ArgFloat(args, 1, 0f));
                    return DynValue.Nil;
                }, "mod_music_crossfade");
                script.Globals["mod_character_layout"] = new CallbackFunction((ctx, args) =>
                {
                    CharacterLayoutRuntime.Set(ArgString(args, 0), ArgFloat(args, 1, 0f), ArgFloat(args, 2, 0f),
                        ArgFloat(args, 3, -1f), ArgBool(args, 4, false), ArgFloat(args, 5, 0f), ReadPath(args, 6));
                    return DynValue.Nil;
                }, "mod_character_layout");
                script.Globals["mod_character_scale"] = new CallbackFunction((ctx, args) =>
                {
                    CharacterLayoutRuntime.PrepareScale(ArgString(args, 0), ArgFloat(args, 1, -1f));
                    return DynValue.Nil;
                }, "mod_character_scale");
                script.Globals["mod_character_move_preserve"] = new CallbackFunction((ctx, args) =>
                {
                    CharacterLayoutRuntime.MovePreserving(ArgString(args, 0), ArgString(args, 1), ArgString(args, 2), ArgFloat(args, 3, 1f), ReadPath(args, 4));
                    return DynValue.Nil;
                }, "mod_character_move_preserve");
                script.Globals["mod_character_face_preserve"] = new CallbackFunction((ctx, args) =>
                {
                    CharacterLayoutRuntime.FacePreserving(ArgString(args, 0), ArgString(args, 1));
                    return DynValue.Nil;
                }, "mod_character_face_preserve");
                script.Globals["mod_picture_scale_configure"] = new CallbackFunction((ctx, args) =>
                {
                    PictureScaleRuntime.Configure(ArgString(args, 0), ArgFloat(args, 1, -1f));
                    return DynValue.Nil;
                }, "mod_picture_scale_configure");
                script.Globals["mod_character_layout_reset"] = new CallbackFunction((ctx, args) =>
                {
                    CharacterLayoutRuntime.Reset(ArgString(args, 0));
                    return DynValue.Nil;
                }, "mod_character_layout_reset");
                script.Globals["mod_render_priority"] = new CallbackFunction((ctx, args) =>
                {
                    RenderPriorityRuntime.Set(ArgString(args, 0), ArgString(args, 1), ArgString(args, 2),
                        ArgFloat(args, 3, 0f), ArgBool(args, 4, true));
                    return DynValue.Nil;
                }, "mod_render_priority");
                script.Globals["mod_effect"] = new CallbackFunction((ctx, args) =>
                {
                    DynValue bound = script.Globals.Get("effects");
                    var effects = bound.Type == DataType.UserData ? bound.UserData.Object as StoryEffectsController : null;
                    string space = ArgString(args, 7, "world");
                    float center = space == "screen" ? 50f : 0f;
                    EffectRuntime.Run(effects, ArgString(args, 0), ArgFloat(args, 1, center), ArgFloat(args, 2, center),
                        ArgFloat(args, 3, 1f), ArgFloat(args, 4, 1f), ArgFloat(args, 5, 1f), ArgBool(args, 6, true),
                        space, ArgFloat(args, 8, 0f), ArgFloat(args, 9, 1f),
                        ArgFloat(args, 10, -1f), ArgBool(args, 11, false), ArgBool(args, 12, false), ArgString(args, 13));
                    return DynValue.Nil;
                }, "mod_effect");
                if (RuntimeTrace.IsDevelopmentPackage(ModOverlay.CurrentPackage))
                {
                    script.Globals["mod_capture_effect_previews"] = new CallbackFunction((ctx, args) =>
                    {
                        DynValue bound = script.Globals.Get("effects");
                        var effects = bound.Type == DataType.UserData ? bound.UserData.Object as StoryEffectsController : null;
                        EffectPreviewCapture.Start(effects, ArgString(args, 0), ArgString(args, 1));
                        return DynValue.Nil;
                    }, "mod_capture_effect_previews");
                    script.Globals["mod_capture_effect_previews_busy"] = new CallbackFunction((ctx, args) =>
                        DynValue.NewBoolean(EffectPreviewCapture.Busy), "mod_capture_effect_previews_busy");
                }
                // 契约 §6.13：死亡文本（2 参：短标题 + 多行描述，GameOver 画面两段式显示）。
                // 单参调用兼容（旧编译器/老 mod 包）：参数当描述、标题留空。
                script.Globals["mod_set_death_text"] = new CallbackFunction((ctx, args) =>
                {
                    try
                    {
                        string title = "";
                        string desc = "";
                        if (args.Count == 1)
                        {
                            desc = args[0].CastToString();
                        }
                        else if (args.Count >= 2)
                        {
                            title = args[0].CastToString();
                            desc = args[1].CastToString();
                        }
                        ModOverlay.SetDeathText(title, desc);
                    }
                    catch (Exception ex)
                    {
                        Log.LogWarning("mod_set_death_text 参数转换失败（按空文本处理）：" + ex.Message);
                        ModOverlay.SetDeathText("", "");
                    }
                    return DynValue.Nil;
                }, "mod_set_death_text");
                // Record the prose in the playthrough's native StoryKeyList.
                script.Globals["mod_record_legend_text"] = new CallbackFunction((ctx, args) =>
                {
                    LegendTextRuntime.Record(ModOverlay.CurrentPackage, ArgString(args, 0),
                        ArgString(args, 1), ArgString(args, 2));
                    return DynValue.Nil;
                }, "mod_record_legend_text");
                // 契约 §6.13/§3.1：结局卡片（2/3 参：标题 + 描述 [+ 图片引用]，End 画面显示）；参数转换异常吞掉
                script.Globals["mod_set_ending_text"] = new CallbackFunction((ctx, args) =>
                {
                    try
                    {
                        string title = args.Count > 0 ? args[0].CastToString() : "";
                        string desc = args.Count > 1 ? args[1].CastToString() : "";
                        string image = args.Count > 2 ? args[2].CastToString() : "";
                        ModOverlay.SetEnding(title, desc, image);
                    }
                    catch (Exception ex)
                    {
                        Log.LogWarning("mod_set_ending_text 参数转换失败（本次调用忽略）：" + ex.Message);
                    }
                    return DynValue.Nil;
                }, "mod_set_ending_text");
                // 自定义人物介绍卡：下一次特殊 key 的 intropanel.Show 由
                // CharacterIntroPanelPatch 接管；官方人物节点不调用本函数。
                script.Globals["mod_prepare_character_intro"] = new CallbackFunction((ctx, args) =>
                {
                    try
                    {
                        string title = args.Count > 0 ? args[0].CastToString() : "";
                        string name = args.Count > 1 ? args[1].CastToString() : "";
                        string intro = args.Count > 2 ? args[2].CastToString() : "";
                        string image = args.Count > 3 ? args[3].CastToString() : "";
                        float imageScale = args.Count > 4 && args[4].Type == DataType.Number
                            ? (float)args[4].Number : 100f;
                        float imageX = args.Count > 5 && args[5].Type == DataType.Number
                            ? (float)args[5].Number : 0f;
                        float imageY = args.Count > 6 && args[6].Type == DataType.Number
                            ? (float)args[6].Number : 0f;
                        CharacterIntroSupport.Prepare(
                            title, name, intro, image, imageScale, imageX, imageY);
                    }
                    catch (Exception ex)
                    {
                        Log.LogWarning("mod_prepare_character_intro 参数转换失败：" + ex.Message);
                        CharacterIntroSupport.Clear();
                    }
                    return DynValue.Nil;
                }, "mod_prepare_character_intro");
                script.Globals["mod_play_voice"] = new CallbackFunction((ctx, args) =>
                {
                    try
                    {
                        string voice = args.Count > 0 ? args[0].CastToString() : "";
                        CustomAudioPlayer.PlayVoice(voice);
                    }
                    catch (Exception ex)
                    {
                        Log.LogWarning("mod_play_voice 失败：" + ex.Message);
                    }
                    return DynValue.Nil;
                }, "mod_play_voice");
                script.Globals["mod_stop_voice"] = new CallbackFunction((ctx, args) =>
                {
                    CustomAudioPlayer.StopVoice();
                    return DynValue.Nil;
                }, "mod_stop_voice");
                script.Globals["mod_char_hide_all"] = new CallbackFunction((ctx, args) =>
                {
                    CustomCharacterRuntime.HideAllOnStage(ArgFloat(args, 0, 0f));
                    return DynValue.Nil;
                }, "mod_char_hide_all");
                script.Globals["mod_hide_all"] = new CallbackFunction((ctx, args) =>
                {
                    CustomCharacterRuntime.HideAllOnStage();
                    CustomImageRuntime.ClearAll();
                    return DynValue.Nil;
                }, "mod_hide_all");
                script.Globals["mod_background_show"] = new CallbackFunction((ctx, args) =>
                {
                    try
                    {
                        CustomImageRuntime.ShowBackground(
                            ArgString(args, 0), ArgFloat(args, 1, 0f));
                    }
                    catch (Exception ex)
                    {
                        Log.LogWarning("mod_background_show 失败：" + ex.Message);
                    }
                    return DynValue.Nil;
                }, "mod_background_show");
                script.Globals["mod_background_clear"] = new CallbackFunction((ctx, args) =>
                {
                    try { CustomImageRuntime.ClearBackground(ArgFloat(args, 0, 0f)); }
                    catch (Exception ex) { Log.LogWarning("mod_background_clear 失败：" + ex.Message); }
                    return DynValue.Nil;
                }, "mod_background_clear");
                script.Globals["mod_big_picture_configure"] = new CallbackFunction((ctx, args) =>
                {
                    BigPictureRuntime.Configure(ArgFloat(args, 0, 1f));
                    return DynValue.Nil;
                }, "mod_big_picture_configure");
                script.Globals["mod_big_picture_configure_hide"] = new CallbackFunction((ctx, args) =>
                {
                    if (args.Count == 0 || args[0].Type != DataType.Number)
                        throw new ArgumentException("大图淡出时长必须是非负有限数值");
                    BigPictureRuntime.ConfigureHide((float)args[0].Number);
                    return DynValue.Nil;
                }, "mod_big_picture_configure_hide");
                script.Globals["mod_event_picture_show"] = new CallbackFunction((ctx, args) =>
                {
                    EventPictureRuntime.Show(ArgString(args, 0), ArgString(args, 1, "事件"));
                    return DynValue.Nil;
                }, "mod_event_picture_show");
                script.Globals["mod_event_picture_show_fade"] = new CallbackFunction((ctx, args) =>
                {
                    EventPictureRuntime.Show(ArgString(args, 0), ArgString(args, 1, "事件"), ArgFloat(args, 2, 0f));
                    return DynValue.Nil;
                }, "mod_event_picture_show_fade");
                script.Globals["mod_event_picture_show_positioned"] = new CallbackFunction((ctx, args) =>
                {
                    EventPictureRuntime.Show(ArgString(args, 0), ArgString(args, 1, "事件"),
                        ArgFloat(args, 2, 0f), ArgFloat(args, 3, 0f), ArgFloat(args, 4, 0f));
                    return DynValue.Nil;
                }, "mod_event_picture_show_positioned");
                script.Globals["mod_event_picture_hide"] = new CallbackFunction((ctx, args) =>
                {
                    EventPictureRuntime.Hide(0f);
                    return DynValue.Nil;
                }, "mod_event_picture_hide");
                script.Globals["mod_event_picture_hide_fade"] = new CallbackFunction((ctx, args) =>
                {
                    if (args.Count == 0 || args[0].Type != DataType.Number)
                        throw new ArgumentException("事件图淡出时长必须是非负有限数值");
                    EventPictureRuntime.Hide((float)args[0].Number);
                    return DynValue.Nil;
                }, "mod_event_picture_hide_fade");
                script.Globals["mod_cg_show"] = new CallbackFunction((ctx, args) =>
                {
                    try
                    {
                        CustomImageRuntime.ShowCg(
                            ArgString(args, 0),
                            ArgFloat(args, 1, 0f),
                            ArgFloat(args, 2, 100f),
                            ArgFloat(args, 3, 0f),
                            ArgFloat(args, 4, 0f));
                    }
                    catch (Exception ex) { Log.LogWarning("mod_cg_show 失败：" + ex.Message); }
                    return DynValue.Nil;
                }, "mod_cg_show");
                script.Globals["mod_cg_hide"] = new CallbackFunction((ctx, args) =>
                {
                    try { CustomImageRuntime.HideCg(ArgFloat(args, 0, 0f)); }
                    catch (Exception ex) { Log.LogWarning("mod_cg_hide 失败：" + ex.Message); }
                    return DynValue.Nil;
                }, "mod_cg_hide");
                script.Globals["mod_overlay_show"] = new CallbackFunction((ctx, args) =>
                {
                    try
                    {
                        CustomImageRuntime.ShowOverlay(
                            ArgString(args, 0), ArgString(args, 1), ArgString(args, 2, "center"),
                            ArgFloat(args, 3, 100f), ArgFloat(args, 4, 100f),
                            ArgString(args, 5, "front"), ArgFloat(args, 6, 0f),
                            ArgFloat(args, 7, 0f), ArgFloat(args, 8, 0f));
                    }
                    catch (Exception ex) { Log.LogWarning("mod_overlay_show 失败：" + ex.Message); }
                    return DynValue.Nil;
                }, "mod_overlay_show");
                script.Globals["mod_overlay_hide"] = new CallbackFunction((ctx, args) =>
                {
                    try { CustomImageRuntime.HideOverlay(ArgString(args, 0), ArgFloat(args, 1, 0f)); }
                    catch (Exception ex) { Log.LogWarning("mod_overlay_hide 失败：" + ex.Message); }
                    return DynValue.Nil;
                }, "mod_overlay_hide");
                script.Globals["mod_gameplay_prepare"] = new CallbackFunction((ctx, args) =>
                {
                    GameplaySession.Prepare(
                        ModOverlay.CurrentPackage,
                        ArgString(args, 0), ArgString(args, 1), ArgString(args, 2),
                        ArgString(args, 3), ArgString(args, 4));
                    return DynValue.Nil;
                }, "mod_gameplay_prepare");
                script.Globals["mod_dice_prepare"] = new CallbackFunction((ctx, args) =>
                {
                    CustomDiceSession.Prepare(importedSource,
                        RequireArgInt(args, 0), ArgString(args, 1), ArgString(args, 2),
                        RequireArgInt(args, 3), ArgString(args, 4), ArgString(args, 5));
                    return DynValue.Nil;
                }, "mod_dice_prepare");
                script.Globals["mod_dice_details"] = new CallbackFunction((ctx, args) =>
                {
                    if (args.Count < 6 || args.Count > 27 || args.Count % 3 != 0)
                        throw new ArgumentException("骰子加减明细需要 1~8 组数值、名称和说明");
                    var entries = new System.Collections.Generic.List<Mortal.Story.DiceCheckAddition>();
                    for (int i = 3; i < args.Count; i += 3)
                        entries.Add(CustomDiceSession.Addition(RequireArgInt(args, i), ArgString(args, i + 1), ArgString(args, i + 2)));
                    CustomDiceSession.Prepare(importedSource, RequireArgInt(args, 0), ArgString(args, 1), ArgString(args, 2), entries, true);
                    return DynValue.Nil;
                }, "mod_dice_details");
                script.Globals["mod_dice_clear"] = new CallbackFunction((ctx, args) =>
                {
                    CustomDiceSession.Clear();
                    return DynValue.Nil;
                }, "mod_dice_clear");
                script.Globals["mod_gameplay_configure"] = new CallbackFunction((ctx, args) =>
                {
                    GameplaySession.Configure(ArgString(args, 0), ArgString(args, 1, ""),
                        name => GameplayMusic.Resolve(manager, name), ArgString(args, 2, ""));
                    return DynValue.Nil;
                }, "mod_gameplay_configure");
                script.Globals["mod_gameplay_start_scene"] = new CallbackFunction((ctx, args) =>
                {
                    string kind = ArgString(args, 0);
                    if (string.Equals(kind, "combat", StringComparison.Ordinal))
                    {
                        CustomGameplayRuntime.ValidateSupports(ModOverlay.CurrentPackage);
                        CustomCombatSkillRuntime.Validate(ModOverlay.CurrentPackage);
                        CombatCharacterBinding.Capture(ModOverlay.CurrentPackage);
                        CombatBackgroundOverridePatch.Capture();
                    }
                    GameplaySceneTransition.Begin(manager, kind);
                    return DynValue.Nil;
                }, "mod_gameplay_start_scene");
                script.Globals["mod_gameplay_consume_resume"] = new CallbackFunction((ctx, args) =>
                {
                    string target = GameplaySession.ConsumeResume(
                        ModOverlay.CurrentPackage, ArgString(args, 0));
                    return DynValue.NewString(target);
                }, "mod_gameplay_consume_resume");
                script.Globals["mod_gameplay_last_result"] = new CallbackFunction((ctx, args) =>
                {
                    string result = GameplaySession.ReadLastResult(
                        ModOverlay.CurrentPackage, ArgString(args, 0), ArgString(args, 1, ""));
                    return DynValue.NewString(result);
                }, "mod_gameplay_last_result");
                script.Globals["mod_custom_shop_begin"] = new CallbackFunction((ctx, args) =>
                {
                    CustomShopSession.Begin(ModOverlay.CurrentPackage);
                    return DynValue.Nil;
                }, "mod_custom_shop_begin");
                script.Globals["mod_custom_shop_add"] = new CallbackFunction((ctx, args) =>
                {
                    CustomShopSession.Add(
                        ModOverlay.CurrentPackage,
                        ArgString(args, 0), ArgString(args, 1), RequireArgInt(args, 2));
                    return DynValue.Nil;
                }, "mod_custom_shop_add");
                script.Globals["mod_custom_shop_end"] = new CallbackFunction((ctx, args) =>
                {
                    CustomShopSession.Complete(ModOverlay.CurrentPackage);
                    return DynValue.Nil;
                }, "mod_custom_shop_end");
                script.Globals["mod_affinity_value"] = new CallbackFunction((ctx, args) =>
                {
                    return DynValue.NewNumber(GameplayChecks.AffinityValue(ArgString(args, 0)));
                }, "mod_affinity_value");
                script.Globals["mod_item"] = new CallbackFunction((ctx, args) =>
                {
                    CustomGameplayRuntime.ChangeItem(ModOverlay.CurrentPackage,
                        ArgString(args, 0), ArgString(args, 1), RequireArgInt(args, 2));
                    return DynValue.Nil;
                }, "mod_item");
                script.Globals["mod_use_item"] = new CallbackFunction((ctx, args) =>
                {
                    CustomConsumableRuntime.UseField(ModOverlay.CurrentPackage, ArgString(args, 0));
                    return DynValue.Nil;
                }, "mod_use_item");
                script.Globals["mod_change_item"] = new CallbackFunction((ctx,args)=>
                {
                    if(args[3].Type!=DataType.Boolean)throw new ArgumentException("物品提示开关必须是布尔值");
                    CustomGameplayRuntime.ChangeItemWithMessage(ModOverlay.CurrentPackage,ArgString(args,0),ArgString(args,1),RequireArgInt(args,2),args[3].Boolean);
                    return DynValue.Nil;
                },"mod_change_item");
                script.Globals["mod_has_item"] = new CallbackFunction((ctx, args) =>
                {
                    return DynValue.NewBoolean(GameplayChecks.HasItem(
                        ArgString(args, 0), ArgString(args, 1)));
                }, "mod_has_item");
                script.Globals["mod_talent_level"] = new CallbackFunction((ctx, args) =>
                {
                    return DynValue.NewNumber(GameplayChecks.TalentLevel(ArgString(args, 0)));
                }, "mod_talent_level");
                script.Globals["mod_quest_set"] = new CallbackFunction((ctx, args) =>
                {
                    ModQuestSession.Apply(
                        ModOverlay.CurrentPackage, ArgString(args, 0), ArgString(args, 1));
                    return DynValue.Nil;
                }, "mod_quest_set");
                script.Globals["mod_quest_state"] = new CallbackFunction((ctx, args) =>
                {
                    return DynValue.NewString(ModQuestSession.Read(
                        ModOverlay.CurrentPackage, ArgString(args, 0)));
                }, "mod_quest_state");
                script.Globals["mod_persistent_get"] = new CallbackFunction((ctx, args) =>
                {
                    return DynValue.NewNumber(PersistentModState.Get(
                        ModOverlay.CurrentPackage, ArgString(args, 0)));
                }, "mod_persistent_get");
                script.Globals["mod_persistent_set"] = new CallbackFunction((ctx, args) =>
                {
                    PersistentModState.Set(
                        ModOverlay.CurrentPackage, ArgString(args, 0), RequireArgInt(args, 1));
                    return DynValue.Nil;
                }, "mod_persistent_set");
                script.Globals["mod_persistent_add"] = new CallbackFunction((ctx, args) =>
                {
                    return DynValue.NewNumber(PersistentModState.Add(
                        ModOverlay.CurrentPackage, ArgString(args, 0), RequireArgInt(args, 1)));
                }, "mod_persistent_add");
                RegisterCharacterGlobals(script);
                LegacyLuaSupport.Register(script, ModOverlay.CurrentPackage);
            }
            catch (Exception ex)
            {
                throw new InvalidOperationException("注册 mod 全局函数失败", ex);
            }
        }

        private static void RegisterCharacterGlobals(Script script)
        {
            PlayerAppearance.Clear();
            script.Globals["mod_player_appearance"] = new CallbackFunction((ctx, args) =>
            {
                PlayerAppearance.Set(ArgString(args, 0));
                return DynValue.Nil;
            }, "mod_player_appearance");
            script.Globals["mod_char_show"] = new CallbackFunction((ctx, args) =>
            {
                try
                {
                    CustomCharacterRuntime.Show(
                        ArgString(args, 0),
                        ArgString(args, 1, "normal"),
                        ArgString(args, 2, "M"),
                        ArgString(args, 3, "right"),
                        ArgFloat(args, 4, 0f),
                        ArgFloat(args, 5, 0f));
                }
                catch (Exception ex)
                {
                    Log.LogWarning("mod_char_show 失败：" + ex.Message);
                }
                return DynValue.Nil;
            }, "mod_char_show");
            script.Globals["mod_char_hide"] = new CallbackFunction((ctx, args) =>
            {
                try { CustomCharacterRuntime.Hide(ArgString(args, 0), ArgFloat(args, 1, 0f)); }
                catch (Exception ex) { Log.LogWarning("mod_char_hide 失败：" + ex.Message); }
                return DynValue.Nil;
            }, "mod_char_hide");
            script.Globals["mod_char_move"] = new CallbackFunction((ctx, args) =>
            {
                try
                {
                    CustomCharacterRuntime.Move(
                        ArgString(args, 0),
                        ArgString(args, 1),
                        ArgString(args, 2),
                        ArgFloat(args, 3, 1f));
                }
                catch (Exception ex) { Log.LogWarning("mod_char_move 失败：" + ex.Message); }
                return DynValue.Nil;
            }, "mod_char_move");
            script.Globals["mod_char_face"] = new CallbackFunction((ctx, args) =>
            {
                try { CustomCharacterRuntime.Face(ArgString(args, 0), ArgString(args, 1, "right")); }
                catch (Exception ex) { Log.LogWarning("mod_char_face 失败：" + ex.Message); }
                return DynValue.Nil;
            }, "mod_char_face");
            script.Globals["mod_char_focus"] = new CallbackFunction((ctx, args) =>
            {
                try { CustomCharacterRuntime.Focus(ArgString(args, 0)); }
                catch (Exception ex) { Log.LogWarning("mod_char_focus 失败：" + ex.Message); }
                return DynValue.Nil;
            }, "mod_char_focus");
            script.Globals["mod_char_offset"] = new CallbackFunction((ctx, args) =>
            {
                try
                {
                    CustomCharacterRuntime.Offset(
                        ArgString(args, 0),
                        ArgFloat(args, 1, 0f),
                        ArgFloat(args, 2, 0f),
                        ArgFloat(args, 3, 0.5f));
                }
                catch (Exception ex) { Log.LogWarning("mod_char_offset 失败：" + ex.Message); }
                return DynValue.Nil;
            }, "mod_char_offset");
            script.Globals["mod_char_shock"] = new CallbackFunction((ctx, args) =>
            {
                if (!CustomCharacterRuntime.Shock(ArgString(args, 0), ArgFloat(args, 1, 0.5f)))
                    throw new InvalidOperationException("震动人物尚未登场：" + ArgString(args, 0));
                return DynValue.Nil;
            }, "mod_char_shock");
            script.Globals["mod_char_dim"] = new CallbackFunction((ctx, args) =>
            {
                try { CharacterDimming.Set(ArgString(args, 0), ArgBool(args, 1, true)); }
                catch (Exception ex) { Log.LogWarning("mod_char_dim 失败：" + ex.Message); }
                return DynValue.Nil;
            }, "mod_char_dim");
            script.Globals["mod_char_dim_mode"] = new CallbackFunction((ctx, args) =>
            {
                CharacterDimming.SetMode(ArgString(args, 0), ArgBool(args, 1, true), ArgString(args, 2, "manual"));
                return DynValue.Nil;
            }, "mod_char_dim_mode");
            script.Globals["mod_char_dim_all"] = new CallbackFunction((ctx, args) =>
            {
                CharacterDimming.SetAll(ArgBool(args, 0, true), ArgString(args, 1, "manual"));
                return DynValue.Nil;
            }, "mod_char_dim_all");
            script.Globals["mod_begin_say_highlights"] = new CallbackFunction((ctx, args) =>
            {
                if (args.Count == 0 || args[0].Type != DataType.Table)
                    throw new ArgumentException("旁白点亮人物必须是字符串数组");
                var ids = new List<string>();
                foreach (TablePair pair in args[0].Table.Pairs)
                {
                    if (pair.Value.Type != DataType.String) throw new ArgumentException("旁白点亮人物必须是字符串数组");
                    ids.Add(pair.Value.String);
                }
                if (ids.Count > 0) CharacterDimming.BeginHighlights(ids);
                return DynValue.Nil;
            }, "mod_begin_say_highlights");
            script.Globals["mod_end_say_highlights"] = new CallbackFunction((ctx, args) =>
            {
                CharacterDimming.EndHighlights();
                return DynValue.Nil;
            }, "mod_end_say_highlights");
            script.Globals["mod_camera_filter"] = new CallbackFunction((ctx, args) =>
            {
                var characters = new List<string>();
                if (args.Count > 3 && args[3].Type == DataType.Table)
                    foreach (TablePair pair in args[3].Table.Pairs)
                    {
                        if (pair.Value.Type != DataType.String)
                            throw new ArgumentException("滤镜原彩人物列表必须是字符串数组");
                        characters.Add(pair.Value.String);
                    }
                CameraFilterRuntime.Set(ArgString(args, 0), ArgBool(args, 1, false), ArgFloat(args, 2, 0f), characters);
                return DynValue.Nil;
            }, "mod_camera_filter");
            script.Globals["mod_char_rotate"] = new CallbackFunction((ctx, args) =>
            {
                try
                {
                    CustomCharacterRuntime.Rotate(
                        ArgString(args, 0),
                        ArgFloat(args, 1, 180f),
                        ArgFloat(args, 2, 1f));
                }
                catch (Exception ex) { Log.LogWarning("mod_char_rotate 失败：" + ex.Message); }
                return DynValue.Nil;
            }, "mod_char_rotate");
            script.Globals["mod_char_portrait"] = new CallbackFunction((ctx, args) =>
            {
                try { CustomCharacterRuntime.SetPortrait(ArgString(args, 0), ArgString(args, 1, "normal")); }
                catch (Exception ex) { Log.LogWarning("mod_char_portrait 失败：" + ex.Message); }
                return DynValue.Nil;
            }, "mod_char_portrait");
            script.Globals["mod_char_set_speaker"] = new CallbackFunction((ctx, args) =>
            {
                try { CustomCharacterRuntime.SetSpeaker(ArgString(args, 0)); }
                catch (Exception ex) { Log.LogWarning("mod_char_set_speaker 失败：" + ex.Message); }
                return DynValue.Nil;
            }, "mod_char_set_speaker");
        }

        private static MotionPath ReadPath(MoonSharp.Interpreter.CallbackArguments args, int at)
        {
            return new MotionPath(ArgString(args, at, "linear"), ArgFloat(args, at + 1, 0f), ArgFloat(args, at + 2, 0f));
        }

        private static string ArgString(MoonSharp.Interpreter.CallbackArguments args, int index, string fallback = "")
        {
            try
            {
                if (args.Count > index)
                {
                    string value = args[index].CastToString();
                    if (!string.IsNullOrEmpty(value))
                        return value;
                }
            }
            catch { }
            return fallback;
        }

        private static float ArgFloat(MoonSharp.Interpreter.CallbackArguments args, int index, float fallback)
        {
            try
            {
                if (args.Count > index && args[index].Type == DataType.Number)
                    return (float)args[index].Number;
            }
            catch { }
            return fallback;
        }

        private static int RequireArgInt(
            MoonSharp.Interpreter.CallbackArguments args, int index)
        {
            if (args.Count <= index || args[index].Type != DataType.Number)
                throw new ArgumentException("参数 " + index + " 必须是整数");
            double value = args[index].Number;
            if (double.IsNaN(value) || double.IsInfinity(value)
                || value != Math.Truncate(value)
                || value < int.MinValue || value > int.MaxValue)
                throw new ArgumentException("参数 " + index + " 必须是整数");
            return (int)value;
        }

        [ThreadStatic] private static Dictionary<string,string> _traceScratch;
        internal static void CaptureTraceState(Script script)
        {
            if (!RuntimeTrace.Active || script == null) return;
            // RuntimeTrace copies the values under its lock. Reuse the staging
            // table only on this thread and release references after each node.
            var scratch = _traceScratch ?? new Dictionary<string,string>(StringComparer.Ordinal);
            _traceScratch = null;
            bool keep = true;
            try
            {
                ReadDebugTable(script.Globals.Get("modflags"),scratch);
                RuntimeTrace.ReplaceFlags(scratch);
                keep = scratch.Count <= 4096;
                scratch.Clear();
                ReadDebugTable(script.Globals.Get("modvars"),scratch);
                RuntimeTrace.ReplaceVariables(scratch);
            }
            finally
            {
                if (keep && scratch.Count <= 4096) { scratch.Clear(); _traceScratch = scratch; }
            }
        }

        private static void ReadDebugTable(DynValue value, Dictionary<string,string> result)
        {
            if (value == null || value.Type != DataType.Table || value.Table == null) return;
            foreach (TablePair pair in value.Table.Pairs)
            {
                string key = pair.Key != null ? pair.Key.ToPrintString() : "";
                if (key.Length == 0) continue;
                result[key] = pair.Value != null ? pair.Value.ToPrintString() : "nil";
            }
        }

        private static bool ArgBool(MoonSharp.Interpreter.CallbackArguments args, int index, bool fallback)
        {
            try
            {
                if (args.Count > index && args[index].Type == DataType.Boolean)
                    return args[index].Boolean;
            }
            catch { }
            return fallback;
        }
    }
}
