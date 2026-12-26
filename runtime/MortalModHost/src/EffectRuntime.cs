using System;
using System.Collections;
using System.Collections.Generic;
using System.Reflection;
using HarmonyLib;
using Mortal.Story;
using UnityEngine;

namespace MortalModHost
{
    // New controls own fresh non-unique instances. Native unique caches and
    // effects created outside this bridge are never adopted or modified.
    internal static class EffectRuntime
    {
        private sealed class ParticleSettings
        {
            internal ParticleSystem System;
            internal float OriginalSpeed;
            internal ParticleSystem.MinMaxCurve? BillboardRotation;
        }

        private sealed class Instance
        {
            internal StoryEffectsController Controller;
            internal GameObject Root;
            internal ParticleSystem System;
            internal Quaternion OriginalRotation;
            internal float OriginalScaleZ;
            internal ParticleSettings[] Particles;
            internal float Rotation;
            internal EffectPlaybackState Playback;
            internal Coroutine Timer;
        }

        private static readonly FieldInfo NonUniqueInstances =
            AccessTools.Field(typeof(StoryEffectsController), "_nonUniqueInstances");
        private static readonly List<Instance> Instances = new List<Instance>();
        private static MonoBehaviour _host;
        private static ModPackage _owner;
        private static StoryEffectsController _controller;

        internal static void Init(MonoBehaviour host) { _host = host; }

        internal static void Run(StoryEffectsController controller, string name,
            float x, float y, float scaleX, float scaleY, float unique, bool play,
            string space, float rotation, float speed, float stopAfter, bool clear,
            bool restart, string tag)
        {
            if (controller == null) throw new InvalidOperationException("当前 Lua 环境没有原版特效控制器");
            if (ModOverlay.CurrentPackage == null) throw new InvalidOperationException("特效控制需要当前 MOD 会话");
            if (string.IsNullOrEmpty(name) && (play || string.IsNullOrEmpty(tag)))
                throw new ArgumentException("特效名称不能为空");
            if (!Finite(x) || !Finite(y) || !Finite(scaleX) || !Finite(scaleY) || !Finite(unique)
                || !Finite(rotation) || !Finite(speed) || speed < 0f || !Finite(stopAfter)
                || (stopAfter != -1f && stopAfter < 0f))
                throw new ArgumentOutOfRangeException("effect", "特效参数须为有限数字，速度非负，定时为 -1 或非负秒数");
            if (space != "world" && space != "screen")
                throw new ArgumentException("特效坐标必须使用 world 或 screen");
            if (!ReferenceEquals(_owner, ModOverlay.CurrentPackage) || _controller != controller)
            {
                Clear();
                _owner = ModOverlay.CurrentPackage;
                _controller = controller;
            }
            if (!play)
            {
                foreach (Instance item in Instances)
                    if (item.Playback.MatchesStop(name, tag)) Stop(item, clear);
                return;
            }

            Instance instance = unique == 1f
                ? Instances.Find(item => item.Root != null && item.Playback.CanReuse(name, tag)) : null;
            if (instance != null && instance.Playback.Name != name)
            {
                Destroy(instance);
                Instances.Remove(instance);
                instance = null;
            }
            bool created = instance == null;
            if (created)
            {
                // SetupEffect synchronously waits for Addressables before its
                // Instantiate, so exactly this appended entry is our instance.
                instance = Create(controller, name, space == "screen" ? 0f : x,
                    space == "screen" ? 0f : y, scaleX, scaleY, unique == 1f, tag);
                Instances.Add(instance);
            }
            long generation = CancelTimer(instance);
            RenderPriorityRuntime.TrackEffect(instance.Root, instance.Playback.Name, instance.Playback.Tag);
            DevDebugSession.Track(instance.Root,"effect",instance.Playback.Name);
            Transform transform = instance.Root.transform;
            transform.position = space == "screen" ? ScreenPosition(instance, x, y) : new Vector3(x, y, 0f);
            transform.localScale = new Vector3(scaleX, scaleY, instance.OriginalScaleZ);
            rotation %= 360f;
            Vector3 axis = transform.parent == null
                ? Vector3.forward : transform.parent.InverseTransformDirection(Vector3.forward);
            transform.localRotation = Quaternion.AngleAxis(rotation, axis) * instance.OriginalRotation;
            float rollDelta = instance.Rotation - rotation;
            foreach (ParticleSettings item in instance.Particles)
            {
                if (item.System == null) continue;
                float value = item.OriginalSpeed * speed;
                if (!Finite(value)) throw new ArgumentOutOfRangeException("speed", "特效速度倍率超出粒子系统数值范围");
                ParticleSystem.MainModule main = item.System.main;
                main.simulationSpeed = value;
                if (rollDelta != 0f && item.BillboardRotation.HasValue)
                {
                    // These quads face the camera or world axes, ignoring the emitter's roll.
                    // Particle rotation uses the opposite sign from the stage's Z rotation.
                    ParticleSystem.MinMaxCurve roll = OffsetRotation(item.BillboardRotation.Value, -rotation * Mathf.Deg2Rad);
                    if (main.startRotation3D) main.startRotationZ = roll;
                    else main.startRotation = roll;
                    if (!restart) RotateLiveParticles(item.System, rollDelta, main.startRotation3D);
                }
            }
            instance.Rotation = rotation;
            if (restart) instance.System.Stop(true, ParticleSystemStopBehavior.StopEmittingAndClear);
            if (!created || restart) instance.System.Play();
            if (stopAfter == 0f) Stop(instance, clear);
            else if (stopAfter > 0f)
            {
                if (_host == null) throw new InvalidOperationException("特效计时宿主尚未初始化");
                instance.Timer = _host.StartCoroutine(StopAfter(instance, generation, stopAfter, clear));
            }
        }

        private static bool Finite(float value) { return !float.IsNaN(value) && !float.IsInfinity(value); }

        private static ParticleSystem.MinMaxCurve OffsetRotation(ParticleSystem.MinMaxCurve source, float radians)
        {
            if (radians == 0f) return source;
            switch (source.mode)
            {
                case ParticleSystemCurveMode.TwoConstants:
                    return new ParticleSystem.MinMaxCurve(source.constantMin + radians, source.constantMax + radians);
                case ParticleSystemCurveMode.Curve:
                    return new ParticleSystem.MinMaxCurve(1f, OffsetCurve(source.curve, source.curveMultiplier, radians));
                case ParticleSystemCurveMode.TwoCurves:
                    return new ParticleSystem.MinMaxCurve(1f, OffsetCurve(source.curveMin, source.curveMultiplier, radians),
                        OffsetCurve(source.curveMax, source.curveMultiplier, radians));
                default:
                    return new ParticleSystem.MinMaxCurve(source.constant + radians);
            }
        }

        private static AnimationCurve OffsetCurve(AnimationCurve curve, float multiplier, float radians)
        {
            if (curve == null || curve.length == 0 || multiplier == 0f)
                return AnimationCurve.Constant(0f, 1f, radians);
            Keyframe[] keys = curve.keys;
            for (int i = 0; i < keys.Length; i++)
            {
                keys[i].value = keys[i].value * multiplier + radians;
                if (Finite(keys[i].inTangent)) keys[i].inTangent *= multiplier;
                if (Finite(keys[i].outTangent)) keys[i].outTangent *= multiplier;
            }
            return new AnimationCurve(keys) { preWrapMode = curve.preWrapMode, postWrapMode = curve.postWrapMode };
        }

        private static void RotateLiveParticles(ParticleSystem system, float delta, bool startRotation3D)
        {
            int count = system.particleCount;
            if (count == 0) return;
            var particles = new ParticleSystem.Particle[count];
            count = system.GetParticles(particles);
            for (int i = 0; i < count; i++)
            {
                Vector3 angles = particles[i].rotation3D;
                if (!startRotation3D && angles.x == 0f && angles.y == 0f)
                    particles[i].rotation = angles.z + delta;
                else
                {
                    angles.z += delta;
                    particles[i].rotation3D = angles;
                }
            }
            system.SetParticles(particles, count);
        }

        private static List<GameObject> NativeInstances(StoryEffectsController controller)
        {
            if (NonUniqueInstances == null)
                throw new InvalidOperationException("原版缺少 StoryEffectsController._nonUniqueInstances");
            var list = NonUniqueInstances.GetValue(controller) as List<GameObject>;
            if (list == null) throw new InvalidOperationException("原版特效控制器尚未初始化实例列表");
            return list;
        }

        private static Instance Create(StoryEffectsController controller, string name,
            float x, float y, float scaleX, float scaleY, bool reusable, string tag)
        {
            List<GameObject> list = NativeInstances(controller);
            int before = list.Count;
            controller.SetupEffect(name, x, y, scaleX, scaleY, 0, 1);
            if (list.Count != before + 1 || list[before] == null)
                throw new InvalidOperationException("原版没有创建预期的特效实例：" + name);
            GameObject root = list[before];
            ParticleSystem system = root.GetComponent<ParticleSystem>();
            if (system == null) throw new InvalidOperationException("原版特效根物件没有 ParticleSystem：" + name);
            ParticleSystem[] systems = root.GetComponentsInChildren<ParticleSystem>(true);
            var particles = new ParticleSettings[systems.Length];
            for (int i = 0; i < systems.Length; i++)
            {
                ParticleSystem.MainModule main = systems[i].main;
                var settings = new ParticleSettings { System = systems[i], OriginalSpeed = main.simulationSpeed };
                var renderer = systems[i].GetComponent<ParticleSystemRenderer>();
                if (renderer != null && renderer.renderMode == ParticleSystemRenderMode.Billboard
                    && (renderer.alignment == ParticleSystemRenderSpace.View || renderer.alignment == ParticleSystemRenderSpace.Facing
                        || renderer.alignment == ParticleSystemRenderSpace.World))
                    settings.BillboardRotation = main.startRotation3D ? main.startRotationZ : main.startRotation;
                particles[i] = settings;
            }
            return new Instance
            {
                Controller = controller, Root = root, System = system,
                OriginalRotation = root.transform.localRotation, OriginalScaleZ = root.transform.localScale.z,
                Particles = particles, Playback = new EffectPlaybackState(name, tag, reusable)
            };
        }

        private static Vector3 ScreenPosition(Instance instance, float x, float y)
        {
            int layers = 0;
            foreach (ParticleSystemRenderer renderer in instance.Root.GetComponentsInChildren<ParticleSystemRenderer>(true))
                if (renderer.enabled && renderer.gameObject.activeInHierarchy) layers |= 1 << renderer.gameObject.layer;
            Camera camera = null;
            // The Story camera stack renders different particle layers, including UI effects on UICamera.
            foreach (Camera candidate in Camera.allCameras)
            {
                if (candidate == null || !candidate.isActiveAndEnabled || candidate.cameraType != CameraType.Game
                    || candidate.targetTexture != null
                    || candidate.gameObject.scene != instance.Controller.gameObject.scene
                    || (candidate.cullingMask & layers) == 0) continue;
                if (camera != null) throw new InvalidOperationException("多台剧情相机可渲染特效 " + instance.Playback.Name + "，无法确定画面百分比坐标");
                camera = candidate;
            }
            if (camera == null) throw new InvalidOperationException("找不到可渲染特效 " + instance.Playback.Name + " 的剧情相机，无法使用画面百分比坐标");
            Ray ray = camera.ViewportPointToRay(new Vector3(x / 100f, 1f - y / 100f, 0f));
            float distance;
            if (!new Plane(Vector3.forward, Vector3.zero).Raycast(ray, out distance))
                throw new InvalidOperationException("剧情相机 " + camera.name + " 的射线未与特效 z=0 平面相交");
            return ray.GetPoint(distance);
        }

        private static long CancelTimer(Instance instance)
        {
            if (instance.Timer != null && _host != null) _host.StopCoroutine(instance.Timer);
            instance.Timer = null;
            return instance.Playback.NextPlayback();
        }

        private static void Stop(Instance instance, bool clear)
        {
            CancelTimer(instance);
            if (instance.System != null)
                instance.System.Stop(true, clear ? ParticleSystemStopBehavior.StopEmittingAndClear : ParticleSystemStopBehavior.StopEmitting);
        }

        private static IEnumerator StopAfter(Instance instance, long generation, float seconds, bool clear)
        {
            float elapsed = 0f;
            while (elapsed < seconds)
            {
                if (instance.Root == null || !instance.Playback.IsCurrent(generation)) yield break;
                elapsed += Time.deltaTime;
                yield return null;
            }
            if (instance.Playback.IsCurrent(generation))
            {
                instance.Timer = null;
                Stop(instance, clear);
            }
        }

        private static void Destroy(Instance instance)
        {
            Stop(instance, true);
            if (instance.Controller != null && !ReferenceEquals(instance.Root, null))
                NativeInstances(instance.Controller).Remove(instance.Root);
            if (instance.Root != null)
            {
                instance.Root.SetActive(false);
                UnityEngine.Object.Destroy(instance.Root);
            }
        }

        internal static void RegisterPriorities()
        {
            foreach (Instance instance in Instances)
                RenderPriorityRuntime.TrackEffect(instance.Root, instance.Playback.Name, instance.Playback.Tag);
        }

        internal static void Clear()
        {
            foreach (Instance instance in Instances) Destroy(instance);
            Instances.Clear();
            _owner = null;
            _controller = null;
        }
    }
}
