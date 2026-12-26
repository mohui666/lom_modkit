using System;
using System.Collections.Generic;
using UnityEngine;
using UnityEngine.InputSystem;
using UnityEngine.UI;
using Row = System.Collections.Generic.Dictionary<string,object>;

namespace MortalModHost
{
    internal sealed partial class DevDebugSession
    {
        private sealed class Visual
        {
            internal GameObject Root;
            internal string Kind, Key, Script, Node;
            internal int Visit;

            internal bool Contains(Vector2 point)
            {
                if (Root == null || !Root.activeInHierarchy) return false;
                if (Kind == "effect")
                {
                    var cameras = Camera.allCameras;
                    foreach (var renderer in Root.GetComponentsInChildren<ParticleSystemRenderer>())
                    {
                        if (!renderer.enabled || !renderer.isVisible) continue;
                        foreach (var camera in cameras)
                        {
                            if (!camera.isActiveAndEnabled || camera.targetTexture != null || camera.cameraType != CameraType.Game ||
                                (camera.cullingMask & (1 << renderer.gameObject.layer)) == 0) continue;
                            if (renderer.bounds.IntersectRay(camera.ScreenPointToRay(point))) return true;
                        }
                    }
                    return false;
                }
                foreach (var graphic in Root.GetComponentsInChildren<Graphic>())
                {
                    if (!graphic.isActiveAndEnabled || graphic.color.a <= .02f || graphic.canvas == null ||
                        graphic.canvasRenderer.cull || graphic.canvasRenderer.GetInheritedAlpha() <= .02f) continue;
                    var canvas = graphic.canvas.rootCanvas;
                    var camera = canvas.renderMode == RenderMode.ScreenSpaceOverlay ? null : canvas.worldCamera;
                    if (RectTransformUtility.RectangleContainsScreenPoint(graphic.rectTransform,point,camera)) return true;
                }
                return false;
            }
        }

        private readonly List<Visual> _visuals = new List<Visual>();
        private Visual _background;

        private void RememberBackground()
        {
            _background = new Visual { Kind = "background", Key = "", Script = _story, Node = _node, Visit = _visit };
        }

        // Keep source identity at creation; the transform follows subsequent
        // movement. Picking inspects the live graphics only on a user click.
        internal static void Track(GameObject root,string kind,string key = "")
        {
            var self = _active;
            if (self == null || self._values == null || !self._recording || root == null || !RuntimeTrace.Active) return;
            var targets = self._visuals;
            for (int i=targets.Count-1;i>=0;i--)
            {
                var prior = targets[i];
                if (prior.Root == null || prior.Root == root || kind != "effect" && prior.Kind == kind && prior.Key == key)
                    targets.RemoveAt(i);
            }
            if (targets.Count >= 256) targets.RemoveAt(0);
            targets.Add(new Visual { Root = root, Kind = kind, Key = key, Script = self._story, Node = self._node, Visit = self._visit });
        }

        private void CheckPointer()
        {
            var mouse = Mouse.current;
            if (mouse == null || !mouse.middleButton.wasPressedThisFrame ||
                Keyboard.current == null || !Keyboard.current.ctrlKey.isPressed) return;
            Vector2 position = mouse.position.ReadValue();
            var hits = new List<object>();
            for (int i=_visuals.Count-1;i>=0;i--)
            {
                var target = _visuals[i];
                if (target.Root == null) { _visuals.RemoveAt(i); continue; }
                if (hits.Count < 24 && target.Contains(position))
                    hits.Add(VisualInfo(target));
            }
            if (_background != null && !hits.Exists(o => (string)((Row)o)["target"] == "background"))
                hits.Add(VisualInfo(_background));
            Event("pick",new Row { {"hits",hits} });
            _dirty = true;
            _flushAt = 0f;
        }

        private static Row VisualInfo(Visual target)
        {
            return new Row {
                {"target",target.Kind},{"key",target.Key},{"script",target.Script},
                {"node",target.Node},{"visit",target.Visit}
            };
        }
    }
}
