using Fungus;
using HarmonyLib;
using Mortal.Story;
using UnityEngine;
using UnityEngine.UI;

namespace MortalModHost
{
    // Owned by the stage Image, including when a scene unloads without a clear.
    internal sealed class StoryBackgroundLayer : MonoBehaviour
    {
        private Image _image;
        private Camera _camera;
        private SpriteRenderer _world;
        private SpriteRenderer[] _edges;

        internal void Bind(Stage stage, Image image)
        {
            _image = image;
            // CommonFlowchartController.Awake binds the actual shake target.
            // StoryViewImage may be inactive after ShowView("black"/"white").
            var root = stage.transform.root;
            var common = root.GetComponentInChildren<CommonFlowchartController>(true);
            var view = root.GetComponentInChildren<StoryViewImage>(true);
            var original = view != null ? view.GetComponent<SpriteRenderer>() : null;
            var field = AccessTools.Field(typeof(CommonFlowchartController), "_shakeCamera");
            _camera = common == null ? null : field?.GetValue(common) as Camera;
            if (_camera == null || !_camera.orthographic || original == null
                || original.transform.parent == null || (_camera.cullingMask & (1 << view.gameObject.layer)) == 0)
            {
                Debug.LogWarning("[MortalModHost] 未找到当前剧情的背景相机或视图，改用人物画布显示背景");
                return;
            }

            var visual = new GameObject("lom_story_background", typeof(SpriteRenderer));
            visual.layer = view.gameObject.layer;
            visual.transform.SetParent(original.transform.parent, false);
            // Stay in the native view's sorting band, just in front of its
            // sprite. Raising the sorting order could cover particle effects.
            visual.transform.localPosition = original.transform.localPosition + Vector3.back * 0.01f;
            _world = visual.GetComponent<SpriteRenderer>();
            _world.sortingLayerID = original.sortingLayerID;
            _world.sortingOrder = original.sortingOrder;
            _world.sprite = image.sprite;
            LateUpdate();
        }

        private void LateUpdate()
        {
            if (_image == null) return;
            bool ready = _world != null && _camera != null && _camera.isActiveAndEnabled
                && _world.gameObject.activeInHierarchy && _camera.orthographicSize > 0f;
            bool stage = !ready || RenderPriorityRuntime.NeedsStageBackground;
            _image.enabled = stage;
            if (_world != null) _world.enabled = !stage;
            if (!ready || stage) HideEdges();
            if (!ready) return;
            if (stage)
            {
                // Explicit stage sorting still needs the real camera displacement.
                var rect = (RectTransform)_image.transform.parent;
                Vector3 center = _camera.WorldToViewportPoint(_world.transform.position);
                _image.rectTransform.anchoredPosition = new Vector2(
                    (center.x - 0.5f) * rect.rect.width, (center.y - 0.5f) * rect.rect.height);
                return;
            }
            var sprite = _world.sprite;
            float height = _camera.orthographicSize * 2f * sprite.pixelsPerUnit;
            float scale = Mathf.Max(height / sprite.rect.height, height * _camera.aspect / sprite.rect.width);
            _world.transform.localScale = new Vector3(scale, scale, 1f);
            _world.color = _image.color;
            UpdateEdges(sprite, scale);
        }

        // A shaking camera can see beyond a cover-fit background. Reflect just
        // the exposed margins without zooming the image or moving the stage.
        private void UpdateEdges(Sprite sprite, float scale)
        {
            var center = _camera.WorldToViewportPoint(_world.transform.position);
            float height = sprite.rect.height / sprite.pixelsPerUnit;
            float width = sprite.rect.width / sprite.pixelsPerUnit;
            float halfY = height * scale / (4f * _camera.orthographicSize);
            float halfX = halfY * width / (height * _camera.aspect);
            int dx = center.x > halfX + 0.00001f ? -1 : center.x < 1f - halfX - 0.00001f ? 1 : 0;
            int dy = center.y > halfY + 0.00001f ? -1 : center.y < 1f - halfY - 0.00001f ? 1 : 0;
            if (dx == 0 && dy == 0) { HideEdges(); return; }
            if (_edges == null) _edges = new SpriteRenderer[3];
            Edge(0, dx, 0, width, height);
            Edge(1, 0, dy, width, height);
            Edge(2, dx * Mathf.Abs(dy), dy * Mathf.Abs(dx), width, height);
        }

        private void Edge(int index, int x, int y, float width, float height)
        {
            var edge = _edges[index];
            if (x == 0 && y == 0)
            {
                if (edge != null) edge.enabled = false;
                return;
            }
            if (edge == null)
            {
                var go = new GameObject("lom_background_margin", typeof(SpriteRenderer));
                go.layer = _world.gameObject.layer;
                go.transform.SetParent(_world.transform, false);
                edge = _edges[index] = go.GetComponent<SpriteRenderer>();
                edge.sprite = _world.sprite;
                edge.sortingLayerID = _world.sortingLayerID;
                edge.sortingOrder = _world.sortingOrder;
            }
            edge.transform.localPosition = new Vector3(x * width, y * height, 0f);
            edge.flipX = x != 0;
            edge.flipY = y != 0;
            edge.color = _world.color;
            edge.enabled = true;
        }

        private void HideEdges()
        {
            if (_edges == null) return;
            foreach (var edge in _edges) if (edge != null) edge.enabled = false;
        }

        private void OnDisable()
        {
            HideEdges();
            if (_world != null) _world.enabled = false;
        }

        private void OnDestroy()
        {
            if (_world != null) Destroy(_world.gameObject);
        }
    }
}
