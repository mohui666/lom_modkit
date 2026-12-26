using System;
using System.Collections.Generic;
using Mortal.Core;

namespace MortalModHost
{
    /// <summary>Valid for this instance only. Recreated when a save is loaded.</summary>
    public sealed class DevelopmentContext
    {
        public string ModId { get; internal set; }
        public string ProjectId { get; internal set; }
        public string Arguments { get; internal set; }
        public UpgradeItemData Item { get; internal set; }
        public PlayerStatManagerData Player => PlayerStatManagerData.Instance;
    }

    /// <summary>Implemented by a separately installed BepInEx plugin. Conditions must be side-effect free.</summary>
    public abstract class DevelopmentExtension
    {
        public virtual void OnCreated(DevelopmentContext project, bool restoring) { }
        public virtual void OnUnlocked(DevelopmentContext project) { }
        public virtual void OnRestored(DevelopmentContext project) { }
        public virtual bool CanDevelop(DevelopmentContext project) => true;
        public virtual void OnSelected(DevelopmentContext project) { }
        public virtual int AdjustPoints(DevelopmentContext project, int points) => points;
        public virtual void OnLevelUp(DevelopmentContext project, int level) { }
    }

    public static class DevelopmentApi
    {
        private static readonly Dictionary<string, DevelopmentExtension> Extensions =
            new Dictionary<string, DevelopmentExtension>(StringComparer.Ordinal);
        private static List<object> _registered;

        // Never resolve types, load assemblies or evaluate expressions from a package.
        public static void Register(string id, DevelopmentExtension extension)
        {
            if (string.IsNullOrWhiteSpace(id) || extension == null) throw new ArgumentException("无效开发扩展");
            Extensions.Add(id, extension);
            _registered = null;
        }

        public static void Unregister(string id, DevelopmentExtension extension)
        {
            if (Extensions.TryGetValue(id, out var current) && ReferenceEquals(current, extension))
            {
                Extensions.Remove(id);
                _registered = null;
            }
        }

        internal static List<object> Registered()
        {
            if (_registered != null) return _registered;
            var rows = new List<object>();
            // Leave space in the 256 KiB snapshot for watch values and errors.
            int remaining = 96 * 1024;
            foreach (var pair in Extensions)
            {
                if (rows.Count >= 256) break;
                if (pair.Key.Length > 192) continue;
                var name = pair.Value.GetType().Assembly.GetName();
                var row = new Dictionary<string,object> {
                    {"id",pair.Key},{"name",name.Name},{"version",name.Version?.ToString() ?? ""}
                };
                int size = System.Text.Encoding.UTF8.GetByteCount(ScenarioState.ToJson(row)) + 1;
                if (size > remaining) continue;
                rows.Add(row);
                remaining -= size;
            }
            return _registered = rows;
        }

        internal static DevelopmentExtension Find(string id)
        {
            return id != null && Extensions.TryGetValue(id, out var ext) ? ext : null;
        }
    }
}
