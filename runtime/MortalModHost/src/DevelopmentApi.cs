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

        // Never resolve types, load assemblies or evaluate expressions from a package.
        public static void Register(string id, DevelopmentExtension extension)
        {
            if (string.IsNullOrWhiteSpace(id) || extension == null) throw new ArgumentException("无效开发扩展");
            Extensions.Add(id, extension);
        }

        public static void Unregister(string id, DevelopmentExtension extension)
        {
            if (Extensions.TryGetValue(id, out var current) && ReferenceEquals(current, extension))
                Extensions.Remove(id);
        }

        internal static DevelopmentExtension Find(string id)
        {
            return id != null && Extensions.TryGetValue(id, out var ext) ? ext : null;
        }
    }
}
