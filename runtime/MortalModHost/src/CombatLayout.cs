using HarmonyLib;
using Mortal.Combat;
using UnityEngine;
using UnityEngine.UI;

namespace MortalModHost
{
    // CombatManager.LoadCombatLevelAsset assigns the same BackImage to two
    // independent scene instances. Never resize the source Sprite or camera.
    internal static class CombatLayout
    {
        internal static float Factor(string key) =>
            GameplaySession.TryConfigInt(key, 10, 400, out int n) ? n / 100f : 1f;

        internal static float Offset(string key) =>
            GameplaySession.TryConfigInt(key, -200, 200, out int n) ? n / 100f : 0f;

        private static CombatManager _owner;
        private static Transform _world, _ui;
        private static Vector3 _worldScale, _uiScale, _worldPosition, _uiPosition;

        internal static void ApplyBackground(CombatManager manager)
        {
            RestoreBackground(manager);
            float w = Factor("background_width"), h = Factor("background_height");
            float x = Offset("background_x"), y = Offset("background_y");
            if (w == 1f && h == 1f && x == 0f && y == 0f) return;
            var fields = Traverse.Create(manager);
            var sprite = fields.Field("_backSprite").GetValue<SpriteRenderer>();
            var image = fields.Field("_backImage").GetValue<Image>();
            _owner = manager;
            Vector3 factor = new Vector3(w, h, 1f);
            if (sprite != null)
            {
                _world = sprite.transform;
                _worldScale = _world.localScale;
                _worldPosition = _world.localPosition;
                Vector3 size = sprite.bounds.size;
                _world.localScale = Vector3.Scale(_worldScale, factor);
                _world.position += new Vector3(x * size.x, y * size.y, 0f);
            }
            if (image != null)
            {
                _ui = image.rectTransform;
                _uiScale = _ui.localScale;
                _uiPosition = _ui.localPosition;
                Rect rect = image.rectTransform.rect;
                _ui.localScale = Vector3.Scale(_uiScale, factor);
                _ui.localPosition += new Vector3(x * rect.width * _uiScale.x, y * rect.height * _uiScale.y, 0f);
            }
        }

        internal static void RestoreBackground(CombatManager manager)
        {
            if (_owner != manager) return;
            if (_world != null) { _world.localScale = _worldScale; _world.localPosition = _worldPosition; }
            if (_ui != null) { _ui.localScale = _uiScale; _ui.localPosition = _uiPosition; }
            _world = _ui = null;
            _owner = null;
        }
    }
}
