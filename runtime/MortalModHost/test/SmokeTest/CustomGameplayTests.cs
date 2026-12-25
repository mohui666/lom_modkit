using System;
using System.Collections.Generic;
using System.IO;

namespace MortalModHost
{
    internal static class CustomGameplayTests
    {
        private sealed class OldMissions
        {
            internal int Count;
            public void UpdateCheckMissions() { Count++; }
        }

        private sealed class NewMissions
        {
            internal readonly List<bool> Calls = new List<bool>();
            public void UpdateCheckMissions(bool fromLoad = false) { Calls.Add(fromLoad); }
            public void UpdateCheckMissions() { throw new Exception("应优先选择带参数的入口"); }
        }

        internal static void Run(string root)
        {
            var oldMissions = new OldMissions();
            MissionRefresh<OldMissions>.Run(oldMissions, true);
            MissionRefresh<OldMissions>.Run(oldMissions, false);
            Require(oldMissions.Count == 2, "旧版任务刷新调用次数错误");
            var missions = new NewMissions();
            MissionRefresh<NewMissions>.Run(missions, true);
            MissionRefresh<NewMissions>.Run(missions, false);
            Require(missions.Calls.Count == 2 && missions.Calls[0] && !missions.Calls[1], "读档与新旬的任务刷新参数错误");
            Reject<MissingMethodException>(() => MissionRefresh<object>.Run(new object(), true));
            var talent = Parse("{\"description\":\"独立天赋\"}", "talent");
            Require(talent.Description == "独立天赋" && talent.Skill == null && talent.Levels.Count == 0
                && talent.Effects.Count == 0 && talent.ConsumableEffects.Count == 0, "自定义天赋不得生成任何效果");
            Reject<FormatException>(() => Parse("{\"effects\":[]}", "talent"));
            var martial = Parse("{\"levels\":[{\"points\":40,\"requirements\":[{\"stat\":\"strength\",\"min\":20}],\"bonuses\":[{\"stat\":\"dexterity\",\"delta\":2}]}]}", "martial");
            Require(martial.Category == "book" && martial.Levels[0].Points == 40
                && martial.Levels[0].Requirements[0].Value == 20 && martial.Levels[0].Bonuses[0].Stat == "dexterity", "功法级别数据丢失");
            Require(martial.Levels[0].Talents.Count == 0, "旧功法没有天赋时不得新增效果");
            var newMartial = Parse("{\"levels\":[{\"points\":10,\"talents\":[{\"talent\":\"user:demo.awakening\",\"level\":1}]}]}", "martial");
            Require(newMartial.Levels[0].Talents[0].Talent == "user:demo.awakening" && newMartial.Levels[0].Talents[0].Level == 1, "升级天赋定义丢失");
            Reject<FormatException>(() => Parse("{\"levels\":[{\"points\":10,\"talents\":[{\"talent\":\"user:demo.awakening\",\"level\":0}]}]}", "martial"));
            var scripted = Parse("{\"support_lua\":\"compiled\",\"script_actions\":[{\"type\":\"effect\",\"target\":\"enemy\",\"key\":\"D101\",\"when\":{\"field\":\"self_hp\",\"op\":\"<=\",\"limit\":50}}]}", "support");
            Require(scripted.Effects[0].Key == "D101" && scripted.Effects[0].Matches(1, 50, 100)
                && !scripted.Effects[0].Matches(1, 51, 20), "脚本援助条件失效");
            Reject<FormatException>(() => Parse("{\"support_lua\":\"bad\"}", "support"));
            var stacked = Parse("{\"uses\":0,\"support_lua\":\"compiled\",\"script_actions\":[" +
                "{\"type\":\"stat\",\"target\":\"self\",\"stat\":\"dodge\",\"value\":30}," +
                "{\"type\":\"heal\",\"target\":\"self\",\"value\":2}," +
                "{\"type\":\"damage\",\"target\":\"enemy\",\"value\":5,\"chance\":20,\"chance_group\":3}," +
                "{\"type\":\"effect\",\"target\":\"enemy\",\"key\":\"D016\",\"chance\":20,\"chance_group\":3}," +
                "{\"type\":\"stamina\",\"target\":\"self\",\"value\":1,\"chance\":20}]}", "support");
            var rolls = new Queue<int>(new[] { 99, 19, 20, 0, 20, 19 });
            var hit = stacked.SelectActions(1, 100, 100, rolls.Dequeue);
            var miss = stacked.SelectActions(2, 100, 100, rolls.Dequeue);
            Require(stacked.Uses == 0 && rolls.Count == 0 && hit.Count == 3 && hit[2].Key == "D016"
                && miss.Count == 2 && miss[1].Type == "stamina", "常驻、独立概率与同段概率判定错误");
            stacked.Chance = 0;
            Require(stacked.SelectActions(1, 100, 100, () => 0).Count == 0, "未通过整组概率仍发动援助");
            Reject<FormatException>(() => Parse("{\"effects\":[{\"type\":\"stat\",\"target\":\"self\",\"stat\":\"bad\",\"value\":10}]}", "support"));
            Reject<FormatException>(() => Parse("{\"effects\":[{\"type\":\"heal\",\"target\":\"self\",\"value\":1,\"chance\":101}]}", "support"));
            var support = Parse("{\"effects\":[{\"type\":\"heal\",\"target\":\"self\",\"value\":25}]}", "support");
            Require(support.Trigger == "round_start" && support.Chance == 100 && support.Uses == 1, "援助默认值不一致");
            foreach (string invalid in new[] {
                "{\"levels\":[{\"points\":0}]}",
                "{\"levels\":[{\"points\":1.5}]}",
                "{\"levels\":[{\"points\":20,\"bonuses\":[{\"stat\":\"strength\",\"delta\":1},{\"stat\":\"strength\",\"delta\":2}]}]}" })
                Reject<FormatException>(() => Parse(invalid, "martial"));
            Reject<FormatException>(() => Parse("{\"cost\":-1}", "item"));
            Reject<FormatException>(() => Parse("{\"effects\":[{\"type\":\"heal\",\"target\":\"all\",\"value\":25}]}", "support"));

            var fieldMedicine = Parse("{\"category\":\"consumable\",\"effects\":[{\"type\":\"stat\",\"stat\":\"mental\",\"value\":10}]}", "item");
            Require(fieldMedicine.UseIn == "field" && fieldMedicine.ConsumableEffects[0].Value == 10, "养成消耗品契约不一致");
            var combatMedicine = Parse("{\"category\":\"consumable\",\"use_in\":\"combat\",\"effects\":[{\"type\":\"heal\",\"value\":25}]}", "item");
            Require(combatMedicine.UseIn == "combat" && combatMedicine.ConsumableEffects[0].Type == "heal", "决斗消耗品契约不一致");
            foreach (string invalid in new[] {
                "{\"category\":\"consumable\",\"effects\":[{\"type\":\"stat\",\"stat\":\"mental\",\"value\":0}]}",
                "{\"category\":\"consumable\",\"use_in\":\"combat\",\"effects\":[{\"type\":\"stat\",\"stat\":\"mental\",\"value\":10}]}",
                "{\"category\":\"consumable\",\"effects\":[{\"type\":\"stat\",\"stat\":\"mental\",\"value\":10,\"target\":\"enemy\"}]}" })
                Reject<FormatException>(() => Parse(invalid, "item"));
            var skill = Parse("{\"power\":20,\"animation\":{\"frames\":[\"swing.png\",\"hit.png\"],\"fps\":12,\"hit_frame\":1}}", "skill").Skill;
            Require(skill.Action == "attack" && skill.Animation.Frames.Count == 2 && skill.Animation.HitFrame == 1, "招式及动画契约不一致");
            Reject<FormatException>(() => Parse("{\"animation\":{\"frames\":[\"../hit.png\"]}}", "skill"));
            Reject<FormatException>(() => Parse("{\"animation\":{\"frames\":[\"hit.png\"],\"hit_frame\":1}}", "skill"));

            string stateRoot = Path.Combine(root, "addon-state");
            ModPackage first = Package("addon_one", 'A'), second = Package("addon_two", 'B');
            string manual = ModSaveSlotPolicy.AddonManualSlot(1), other = ModSaveSlotPolicy.AddonManualSlot(2);
            string automatic = ModSaveSlotPolicy.AddonAutoSlot("auto_battle");
            var left = new PersistentStateStore(stateRoot);
            var right = new PersistentStateStore(stateRoot);
            left.Set(first, manual, "score", 5); right.Set(second, manual, "score", 9);
            left.Flush(); right.Flush();
            Require(new PersistentStateStore(stateRoot).Get(first, manual, "score") == 5
                && new PersistentStateStore(stateRoot).Get(second, manual, "score") == 9, "多个附加 MOD 同槽变量串包");
            left.Set(first, manual, "score", 17);
            left.SaveToSlot(first, other);
            left.SaveToSlot(first, automatic);
            Require(new PersistentStateStore(stateRoot).Get(first, manual, "score") == 5, "另存/自动存档不得修改旧手动档的变量");
            Require(new PersistentStateStore(stateRoot).Get(first, other, "score") == 17
                && new PersistentStateStore(stateRoot).Get(first, automatic, "score") == 17
                && left.Get(first, manual, "score") == 17, "目标栏位必须保存实际快照并保留运行态");
            Reject<InvalidOperationException>(() => left.Get(first, "001", "score"));
            Reject<InvalidOperationException>(() => left.SaveToSlot(first, "mod_addon_other"));

            // The same campaign uses distinct slot snapshots, even when the
            // second route chose another answer and the third missed the choice.
            for (int route = 0; route < 3; ++route)
            {
                var branch = new PersistentStateStore(stateRoot);
                var slot = ModSaveSlotPolicy.AddonManualSlot(3 + route);
                if (route == 0) branch.Set(first, slot, "echo_umbrella", 1);
                branch.Set(first, slot, "after_rain", 1);
                branch.Flush();
            }
            for (int route = 2; route >= 0; --route)
            {
                var reloaded = new PersistentStateStore(stateRoot);
                var slot = ModSaveSlotPolicy.AddonManualSlot(3 + route);
                Require(reloaded.Get(first, slot, "after_rain") == 1
                    && reloaded.Get(first, slot, "echo_umbrella") == (route == 0 ? 1 : 0),
                    "读档后的送伞伏笔与分支不符");
            }

            GameplayCheckpointStore.Initialize(stateRoot);
            GameplaySession.Reset();
            CustomImageRuntime.ActiveBackgroundReference = "";
            GameplaySession.Prepare(second, "combat", "main", "fight", "win", "lose");
            GameplaySession.Configure("combat", "player_supports=user:demo.helper");
            Reject<InvalidOperationException>(() => GameplaySession.CaptureCheckpoint(first));
            GameplayCheckpointStore.Save(second, automatic, manual);
            GameplaySession.Reset();
            ModPackage owner; GameplayCheckpoint checkpoint;
            Require(GameplayCheckpointStore.TryLoadAddon(automatic, new[] { first, second }, out owner, out checkpoint)
                && owner.Id == second.Id && checkpoint.SourceSlot == manual
                && checkpoint.Config["player_supports"] == "user:demo.helper", "附加 MOD 战斗存档的实际所有者未恢复");
            Require(!GameplayCheckpointStore.TryLoadAddon(automatic, new[] { Package("addon_two", 'C') }, out owner, out checkpoint),
                "换包后不能冒认旧决斗 checkpoint");
            Require(!GameplayCheckpointStore.TryLoadAddon("001", new[] { first, second }, out owner, out checkpoint),
                "原版档不能被当作附加 MOD checkpoint");
            CheckAddonBattleLoads(stateRoot, second, automatic, manual, other);
            Console.WriteLine("PASS custom gameplay: definition validation, addon state isolation, save-as/autosave snapshots and checkpoint ownership (offline)");
        }

        private static void CheckAddonBattleLoads(string root, ModPackage addon, string automatic,
            string manual, string other)
        {
            ModPackage owner;
            var packages = new[] { addon };
            GameplayCheckpoint Resolve(string scene, string key, bool modStory = false)
                => GameplayCheckpointStore.ResolveAddonLoad(automatic, manual, packages, scene, key,
                    modStory, false, out owner);

            // The preceding save belongs to this package and this manual slot.
            Require(Resolve("Combat", GameplaySession.ModCombatKey, true)?.Node == "fight"
                && owner == addon, "必须使用已校验的附加 MOD 决斗上下文");
            Reject<InvalidOperationException>(() => GameplayCheckpointStore.ResolveAddonLoad(
                automatic, other, packages, "Combat", GameplaySession.ModCombatKey, true, false, out _));
            Reject<InvalidOperationException>(() => Resolve("Battle", GameplaySession.ModBattleKey));
            Reject<InvalidOperationException>(() => GameplayCheckpointStore.ResolveAddonLoad(
                automatic, manual, new[] { Package(addon.Id, 'C') }, "Combat", "1813_01", false, false, out _));

            GameplaySession.Prepare(addon, "battle", "main", "siege", "win", "lose");
            GameplayCheckpointStore.Save(addon, automatic, manual);
            GameplaySession.Reset();
            Require(Resolve("Battle", GameplaySession.ModBattleKey, true)?.Node == "siege",
                "附加 MOD 战役应恢复自身的上下文");

            // A native fight overwrites the previous mod fight in the same automatic slot.
            GameplayCheckpointStore.Save(addon, automatic, manual);
            Require(Resolve("Combat", "1813_01") == null && owner == null,
                "原版＋MOD 中的原版决斗自动档无需导入时间或 MOD 上下文");
            Require(Resolve("Battle", "3001") == null && owner == null,
                "原版＋MOD 中的原版战役自动档应可直接读取");
            Reject<InvalidOperationException>(() => Resolve("Combat", GameplaySession.ModCombatKey));
            Reject<InvalidOperationException>(() => Resolve("Battle", GameplaySession.ModBattleKey));
            Reject<InvalidOperationException>(() => Resolve("Combat", "1813_01", true));
            Reject<InvalidOperationException>(() => Resolve("Battle", ""));
            Reject<InvalidOperationException>(() => GameplayCheckpointStore.ResolveAddonLoad(
                manual, null, packages, "Combat", "1813_01", false, false, out _));
            Require(GameplayCheckpointStore.ResolveAddonLoad(manual, null, packages, "Battle",
                "0000", false, true, out _) == null, "已标记的原版战斗导入档仍可读取");

            CustomImageRuntime.ActiveBackgroundReference = "user:demo.woods";
            GameplayCheckpointStore.Save(addon, automatic, manual);
            CustomImageRuntime.ActiveBackgroundReference = "";
            Require(Resolve("Combat", "1813_01")?.StoryBackground == "user:demo.woods",
                "原版战斗应保留独立的剧情背景");
            Reject<InvalidOperationException>(() => Resolve("Combat", GameplaySession.ModCombatKey));
            File.WriteAllText(Path.Combine(root, automatic + ".gameplay.json"), "{");
            Reject<InvalidOperationException>(() => Resolve("Combat", "1813_01"));
            GameplayCheckpointStore.Clear(addon, automatic);
            Console.WriteLine("PASS addon battle loads: vanilla autosaves, imported battles and invalid checkpoints (offline)");
        }

        private static CustomGameplayDefinition Parse(string json, string type)
        {
            return CustomGameplayDefinition.Parse((Dictionary<string, object>)MiniJson.Parse(json), type);
        }
        private static ModPackage Package(string id, char fingerprint)
        {
            return new ModPackage { Id = id, CampaignId = id, PlayMode = "addon", PackageFingerprint = new string(fingerprint, 64) };
        }
        private static void Require(bool value, string message)
        {
            if (!value) throw new Exception(message);
        }
        private static void Reject<T>(Action action) where T : Exception
        {
            try { action(); } catch (T) { return; }
            throw new Exception("应拒绝的自定义玩法数据被接受：" + typeof(T).Name);
        }
    }
}
