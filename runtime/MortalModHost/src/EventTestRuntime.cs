using System;
using System.Collections;
using Mortal.Core;
using Mortal.Story;
using UnityEngine;

namespace MortalModHost
{
    // Reach the real event scheduler from an isolated editor campaign. This does
    // not force a condition result. An optional original source is played by the
    // game's own script; the boundary mode remains available for old requests.
    internal static class EventTestRuntime
    {
        private static ModPackage _package;
        private static PreviewRequest _request;
        private static bool _waitingForReturn;

        internal static void Arm(ModPackage package, PreviewRequest request)
        {
            if (!RuntimeTrace.IsDevelopmentPackage(package) || package.Id != "lom_modkit_preview"
                || package.Scenario == null || !request.FreshCampaign)
                throw new InvalidOperationException("事件测试仅允许编辑器临时包");
            DevelopmentNavigationPolicy.ValidatePreview(package, request);
            request.ValidateEvent(package.Scenario,
                script => Resources.Load<TextAsset>("Story/ChineseTraditional/" + script) != null);
            Clear();
            _package = package;
            _request = request;
        }

        internal static void Clear()
        {
            _package = null;
            _request = null;
            _waitingForReturn = false;
        }

        internal static bool DeferSetupReturn(LuaManager manager, string key, string nextScene)
        {
            if (!IsSetup(manager) || StoryReady()) return false;
            if (!_waitingForReturn)
            {
                _waitingForReturn = true;
                ScenarioRuntime.Log?.LogInfo("事件测试等待 Story 读取遮罩撤下，再继续转场。");
                manager.StartCoroutine(ReturnWhenReady(manager, key, nextScene, _request));
            }
            return true;
        }

        private static bool IsSetup(LuaManager manager)
        {
            return _package != null && _request != null && manager != null
                && manager.ScriptName == _package.GetRegisteredScriptName(_package.Entry);
        }

        private static bool StoryReady()
        {
            var scenes = SceneController.Instance;
            return scenes != null && scenes.CurrentScene == "Story" && Plugin.IsSceneReadyForModNavigation(scenes);
        }

        private static IEnumerator ReturnWhenReady(LuaManager manager, string key, string nextScene, PreviewRequest request)
        {
            // Init runs the script while UnloadLoading is still active. Starting a second
            // scene load now can overwrite the Loading1 name before the first unload clears it.
            float deadline = Time.realtimeSinceStartup + 30f;
            while (ReferenceEquals(_request, request) && IsSetup(manager))
            {
                if (StoryReady())
                {
                    _waitingForReturn = false;
                    try { manager.ChangeScene("Free", key, nextScene); }
                    catch (Exception error)
                    {
                        Clear();
                        LuaManagerPatch.AbortActivePlayback("事件测试转场失败", manager, error, "event_test");
                    }
                    yield break;
                }
                if (Time.realtimeSinceStartup >= deadline)
                {
                    Clear();
                    LuaManagerPatch.AbortActivePlayback("事件测试等待 Story 读取遮罩撤下超时", manager, null, "event_test");
                    yield break;
                }
                yield return null;
            }
            if (ReferenceEquals(_request, request)) Clear();
        }

        internal static bool TryContinue(LuaManager manager)
        {
            if (!IsSetup(manager)) return false;
            var package = _package;
            var request = _request;
            Clear();
            DevelopmentNavigationRuntime.ArmPreview(package, request);
            var engine = ScenarioRuntime.Open(package);
            var selected = package.Scenario.Events.Find(e => e.Id == request.EventId);
            ScenarioRuntime.Log?.LogInfo("事件测试条件：" + request.EventId + " = " + engine.Test(selected.When)
                + "；随后沿真实调度，仍受概率、优先级和原版任务影响。");
            if (request.Target == null) return false;
            manager.StartCoroutine(EnterOriginal(manager, request));
            return true;
        }

        private static IEnumerator EnterOriginal(LuaManager manager, PreviewRequest request)
        {
            yield return null;
            try
            {
                if (manager == null || SceneController.Instance == null || SceneController.Instance.CurrentScene != "Story")
                    throw new InvalidOperationException("事件测试的 Story 场景已不可用");
                if (request.SourceScript != null)
                    manager.SetNextScript(request.SourceScript);
                else
                {
                    if (request.From != null) manager.SetCurrentStoryScript(request.From);
                    manager.SetNextScript(request.Target);
                }
                manager.Init();
            }
            catch (Exception error)
            {
                LuaManagerPatch.AbortActivePlayback("原版入口事件测试失败", manager, error, "event_test");
            }
        }
    }
}
