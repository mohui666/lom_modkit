namespace MortalModHost
{
    internal enum ModPlayModeKind
    {
        Original,
        Addon,
        Campaign
    }

    /// <summary>The selected game experience, independent of whether the Host is installed.</summary>
    internal static class ModPlayModeSession
    {
        internal static ModPlayModeKind Selected { get; private set; }

        internal static void Select(ModPlayModeKind mode)
        {
            Selected = mode;
        }

        internal static bool AllowsImportedDice(ModPackage package, VanillaImportSource source,
            string currentScript, string disclosedId)
        {
            return source != null && source.OriginalVerified && source.Target == currentScript
                && Allows(package) && package.Id == disclosedId && package.VanillaImports.ContainsValue(source);
        }

        internal static bool OwnsPreviewSlot(ModPackage package, string slot)
        {
            return ModDisclosurePolicy.IsDevelopmentPreviewPackage(package)
                && Selected == ModPlayModeKind.Campaign && Allows(package)
                && package.CampaignId == ModCampaignState.ActiveCampaignId
                && CampaignIdentity.OwnsSlot(package.CampaignId, slot);
        }

        internal static void RestartPreview(ModPackage package, string slot)
        {
            if (!OwnsPreviewSlot(package, slot) || package.Id != package.CampaignId)
                throw new System.InvalidOperationException("只能重置当前隔离槽的编辑器试玩");
            // An explicit F5 is a new run even if the archive is byte-identical.
            // Normal chapter transitions and returns to Free do not pass here.
            ModCampaignState.Enter(package);
            ModQuestSession.Reset();
        }

        internal static bool CanRefreshPreview(ModPackage previous, ModPackage next, string slot)
        {
            return OwnsPreviewSlot(previous, slot) && OwnsPreviewSlot(next, slot)
                && previous.CampaignId == previous.Id && next.CampaignId == next.Id;
        }

        internal static bool Allows(ModPackage package)
        {
            if (package == null || Selected == ModPlayModeKind.Original) return false;
            if (Selected == ModPlayModeKind.Addon)
                return package.PlayMode == "addon";
            return ModCampaignState.Active
                && string.Equals(package.Id, ModCampaignState.ActiveModId,
                    System.StringComparison.Ordinal);
        }
    }
}
