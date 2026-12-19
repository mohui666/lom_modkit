using System;
using UnityEngine;

namespace MortalModHost
{
    // Arc is the displacement at half distance, in the same local units
    // as a layout offset. A default value exactly preserves linear motion.
    internal struct MotionPath
    {
        private readonly string _curve;
        private readonly Vector2 _arc;

        internal MotionPath(string curve, float x, float y)
        {
            if (!(Math.Abs(x) <= 3840 && Math.Abs(y) <= 2160))
                throw new ArgumentOutOfRangeException("arc");
            switch (curve)
            {
                case "linear": case "ease_in": case "ease_out": case "smooth": case "brake": break;
                default: throw new ArgumentException("未知的移动曲线");
            }
            _curve = curve;
            _arc = new Vector2(x, y);
        }

        internal float Progress(float time)
        {
            float t = Mathf.Clamp01(time);
            switch (_curve)
            {
                case "ease_in": return t * t;
                case "ease_out": return t * (2f - t);
                case "smooth": return t * t * (3f - 2f * t);
                case "brake": return Mathf.Min(1f, t / 0.84f);
                default: return t;
            }
        }

        internal Vector2 Local(Vector2 start, Vector2 end, float time)
        {
            float t = Progress(time);
            return Vector2.Lerp(start, end, t) + _arc * (4f * t * (1f - t));
        }

        internal Vector3 World(Transform holder, Vector3 start, Vector3 end, float time)
        {
            float t = Progress(time);
            Vector3 pos = Vector3.Lerp(start, end, t);
            if (_arc == Vector2.zero || holder.parent == null) return pos;
            return pos + holder.parent.TransformVector(_arc * (4f * t * (1f - t)));
        }
    }
}
