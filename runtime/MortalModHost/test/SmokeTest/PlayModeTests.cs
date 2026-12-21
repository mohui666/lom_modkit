using System;
using System.Linq;

namespace MortalModHost
{
    internal static class PlayModeTests
    {
        internal static void Run()
        {
            var addon = new ModPackage { Id = "addon_one", PlayMode = "addon" };
            var other = new ModPackage { Id = "other", PlayMode = "addon" };
            var story = new ModPackage { Id = "story", PlayMode = "sandbox" };
            try
            {
                ModCampaignState.Active = true;
                ModCampaignState.ActiveModId = story.Id;
                ModPlayModeSession.Select(ModPlayModeKind.Original);
                Require(!ModPlayModeSession.Allows(addon) && !ModPlayModeSession.Allows(story),
                    "纯原版不得触发已安装 MOD，即使存在上一场战役状态");
                ModPlayModeSession.Select(ModPlayModeKind.Addon);
                Require(ModPlayModeSession.Allows(addon) && ModPlayModeSession.Allows(other)
                    && !ModPlayModeSession.Allows(story), "原版＋MOD只启用附加剧情");
                ModPlayModeSession.Select(ModPlayModeKind.Campaign);
                Require(ModPlayModeSession.Allows(story) && !ModPlayModeSession.Allows(addon),
                    "纯MOD只允许当前作品，不得触发其他已安装包");
                ModCampaignState.ActiveModId = addon.Id;
                Require(ModPlayModeSession.Allows(addon) && !ModPlayModeSession.Allows(other)
                    && !ModPlayModeSession.Allows(story), "切换作品必须同时切换允许的包");
                ModCampaignState.Clear();
                Require(!ModPlayModeSession.Allows(addon), "尚未进入作品不得自动触发剧情");
                CheckStorySessions();
            }
            finally
            {
                ModCampaignState.Clear();
                ModPlayModeSession.Select(ModPlayModeKind.Original);
            }
        }

        private static void CheckStorySessions()
        {
            var preview = new ModPackage { Id = "lom_modkit_preview", CampaignId = "lom_modkit_preview",
                PackagePath = "__lom_modkit_preview.lommod" };
            string slot = CampaignIdentity.SaveSlot(preview.CampaignId);
            ModCampaignState.Active = true;
            ModCampaignState.ActiveModId = preview.Id;
            ModCampaignState.ActiveCampaignId = preview.CampaignId;
            Require(ModPlayModeSession.OwnsPreviewSlot(preview, slot)
                && !ModPlayModeSession.OwnsPreviewSlot(preview, "001")
                && !ModPlayModeSession.OwnsPreviewSlot(preview, ModSaveSlotPolicy.AddonManualSlot(1))
                && !ModPlayModeSession.OwnsPreviewSlot(preview, CampaignIdentity.SaveSlot("other")),
                "仅所属试玩槽可以在自由模式直接重播");
            CheckPreviewReplay(preview, slot);
            ModPlayModeSession.Select(ModPlayModeKind.Addon);
            Require(!ModPlayModeSession.OwnsPreviewSlot(preview, slot), "附加玩法不能复用上一场试玩状态");
            var addon = new ModPackage { Id = "example", PlayMode = "addon", Entry = "patch17",
                Scenario = new ScenarioConfig() };
            var source = VanillaImportSource.FromNative("ch1_1", "", true, true, new string[0], new uint[0]);
            addon.VanillaImports.Add("patch17", source);
            Require(ModPlayModeSession.AllowsImportedDice(addon, source, "ch1_1", addon.Id)
                && !ModPlayModeSession.AllowsImportedDice(addon, source, "ch1_2", addon.Id)
                && !ModPlayModeSession.AllowsImportedDice(addon, source, "ch1_1", null)
                && !ModPlayModeSession.AllowsImportedDice(addon, source, "ch1_1", "other")
                && !ModPlayModeSession.AllowsImportedDice(addon, null, "ch1_1", addon.Id),
                "原版脚本名下的骰子需要本包已核实且正在执行的补丁");

            foreach (string script in new[] { "patch17", "event", "disabled", "internal" })
                addon.LuaScripts.Add(script, "return");
            addon.VanillaOverrides.Add("ch1_1", "patch17");
            addon.Scenario.Events.Add(new ScenarioEvent { Id = "first", Script = "event", Enabled = true });
            addon.Scenario.Events.Add(new ScenarioEvent { Id = "second", Script = "event", Enabled = true });
            addon.Scenario.Events.Add(new ScenarioEvent { Id = "off", Script = "disabled" });
            var other = new ModPackage { Id = "other", PlayMode = "addon", Entry = "conflict" };
            other.LuaScripts.Add("conflict", "return");
            other.VanillaOverrides.Add("ch1_1", "conflict");
            ModRegistry.Rebuild(new[] { addon, other });
            var entries = AddonQuickStart.Entries(addon).ToArray();
            Require(entries.Length == 2 && entries[0].StartScript == "ch1_1"
                && entries[1].StartScript == "MOD_example_event" && entries.All(x => x.IsAvailable())
                && !AddonQuickStart.Entries(other).Any(), "列出有效补丁和启用事件，排除重复、内部及冲突入口");
            ModRegistry.Rebuild(new[] { other });
            Require(entries.All(x => !x.IsAvailable()), "刷新后不可再使用过期入口");
            ModPlayModeSession.Select(ModPlayModeKind.Original);
            Require(!AddonQuickStart.Entries(other).Any()
                && !ModPlayModeSession.AllowsImportedDice(addon, source, "ch1_1", addon.Id),
                "纯原版不得使用附加剧情入口和 MOD 骰子");
            ModRegistry.Rebuild(new ModPackage[0]);
        }

        private static void CheckPreviewReplay(ModPackage previous, string slot)
        {
            var next = new ModPackage { Id = previous.Id, CampaignId = previous.Id,
                PackagePath = previous.PackagePath, PackageFingerprint = new string('B', 64) };
            previous.PackageFingerprint = new string('A', 64);
            Require(ModPlayModeSession.CanRefreshPreview(previous, next, slot)
                && !ModPlayModeSession.CanRefreshPreview(previous, next, "001"),
                "更换试玩包只允许复用当前试玩隔离槽");
            next.PackagePath = "published.lommod";
            Require(!ModPlayModeSession.CanRefreshPreview(previous, next, slot)
                && !ModPlayModeSession.CanRefreshPreview(next, previous, slot),
                "同名正式作品不能接管试玩注册，也不能被试玩包替换");

            next.PackagePath = previous.PackagePath;
            previous.Campaign = new CampaignConfig { Id = previous.Id, NewGame = true };
            next.Campaign = new CampaignConfig { Id = next.Id, NewGame = true, DisableOfficialEvents = true };
            ModPlayModeSession.RestartPreview(previous, slot);
            ModQuestSession.Apply(previous, "quest", "start");
            bool rejected = false;
            try { ModPlayModeSession.RestartPreview(next, "001"); }
            catch (InvalidOperationException) { rejected = true; }
            Require(rejected && ModQuestSession.Read(previous, "quest") == "active"
                && !ModCampaignState.DisableOfficialEvents, "错误槽请求不得清空当前试玩任务或改变事件开关");
            ModPlayModeSession.RestartPreview(previous, slot);
            Require(ModQuestSession.Read(previous, "quest") == "inactive", "同包重新试玩允许重新开始任务");
            ModQuestSession.Apply(previous, "quest", "start");
            ModPlayModeSession.RestartPreview(next, slot);
            Require(ModQuestSession.Read(next, "quest") == "inactive" && ModCampaignState.DisableOfficialEvents,
                "换包重试清除旧任务身份并采用本次试玩的事件开关");
            ModQuestSession.Reset();

            previous.UserContents["t"] = new UserContent { Type = "talent",
                Gameplay = new CustomGameplayDefinition(), PreviewGameplayJson = "talent-v1" };
            var talent = new UserContent { Type = "talent", Gameplay = new CustomGameplayDefinition(),
                PreviewGameplayJson = "talent-v1" };
            next.UserContents["t"] = talent;
            next.UserContents["actor"] = new UserContent { Type = "character" };
            next.LuaScripts["patch17"] = "return";
            Require(previous.HasSamePreviewGameplay(next), "只改剧情和人物应保留已获得的天赋");
            talent.PreviewGameplayJson = "talent-v2";
            Require(!previous.HasSamePreviewGameplay(next), "修改玩法内容需要重新注册");
            talent.PreviewGameplayJson = "talent-v1";
            next.UserContents["skill"] = new UserContent { Type = "skill", Gameplay = new CustomGameplayDefinition(),
                PreviewGameplayJson = "skill", Files = new System.Collections.Generic.Dictionary<string, byte[]>
                    { { "frame.png", new byte[] { 1 } } } };
            Require(!previous.HasSamePreviewGameplay(next) && !next.HasSamePreviewGameplay(previous),
                "增删玩法定义需要重新注册");
            previous.UserContents["skill"] = new UserContent { Type = "skill", Gameplay = new CustomGameplayDefinition(),
                PreviewGameplayJson = "skill", Files = new System.Collections.Generic.Dictionary<string, byte[]>
                    { { "frame.png", new byte[] { 2 } } } };
            Require(!previous.HasSamePreviewGameplay(next), "招式帧文件同名换图需要重新注册");
        }

        private static void Require(bool condition, string message)
        {
            if (!condition) throw new InvalidOperationException(message);
        }
    }
}
