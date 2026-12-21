using System.Collections.Generic;

namespace MortalModHost
{
    /// <summary>
    /// 包内用户素材及玩法定义。按所属 <see cref="ModPackage"/> 隔离，
    /// 两个 Mod 即使 ID 相同也不会串包。
    /// </summary>
    internal sealed class UserContent
    {
        public string Id;
        public string Type;
        public string Name;
        public string Title;
        public string Biography;
        public bool InitiallyKnown;
        public bool HasProfile;
        public List<CharacterBiographyPage> BiographyPages = new List<CharacterBiographyPage>();
        public string AvatarFile;
        public string SocialThumbnailFile;
        public int InitialAffinity;
        public int? LoverId;
        public float Scale = 100f;
        public string Extends;
        public string ArtFacing;
        public int MoodX = 50;
        public int MoodY = 90;
        public string AudioKind;
        public string MainFile;
        public string PackagePath;
        public byte[] Bytes;
        internal bool IsStoryPicture
        {
            get { return Type == "image" || Type == "item" || Type == "martial"; }
        }
        public Dictionary<string, string> Portraits;
        public string PortraitReference;
        public Dictionary<string, PortraitCalibration> PortraitLayouts = new Dictionary<string, PortraitCalibration>();
        public PortraitCalibration PortraitLayout(string portrait)
        {
            PortraitCalibration layout;
            return portrait != null && PortraitLayouts.TryGetValue(portrait, out layout) ? layout : new PortraitCalibration();
        }
        public Dictionary<string, string> CombatFrames;
        public Dictionary<string, byte[]> Files;
        public CustomGameplayDefinition Gameplay;
        // Keep the exact definition for F5 comparisons, independent of story edits.
        internal string PreviewGameplayJson;

        internal bool SamePreviewGameplay(UserContent other)
        {
            if (other == null || other.Gameplay == null || Type != other.Type
                || PreviewGameplayJson == null || PreviewGameplayJson != other.PreviewGameplayJson
                || !SameBytes(Bytes, other.Bytes)) return false;
            if (Files == null || other.Files == null) return Files == other.Files;
            if (Files.Count != other.Files.Count) return false;
            foreach (var file in Files)
            {
                if (file.Key == MainFile) continue; // Already compared as Bytes.
                byte[] bytes;
                if (!other.Files.TryGetValue(file.Key, out bytes) || !SameBytes(file.Value, bytes)) return false;
            }
            return true;
        }

        private static bool SameBytes(byte[] left, byte[] right)
        {
            if (left == right) return true;
            if (left == null || right == null || left.Length != right.Length) return false;
            for (int i = 0; i < left.Length; i++)
                if (left[i] != right[i]) return false;
            return true;
        }
    }

    internal sealed class CharacterBiographyPage
    {
        public string Text;
        public int UnlockLevel;
    }

    internal sealed class PortraitCalibration
    {
        public float X;
        public float Y;
        public float Scale = 100f;
    }
}
