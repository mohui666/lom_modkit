using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Security.Cryptography;
using System.Text;

namespace MortalModHost
{
    /// <summary>
    /// ModLoader/MiniJson/ModRegistry/HotkeyMigration 离线冒烟测试：构造 1 个好包 + 3 个坏包，验证解析、容错与热键迁移。
    /// 断言失败抛异常（退出码非 0），全部通过打印 PASS。
    /// </summary>
    internal static class Program
    {
        private static int Main(string[] args)
        {
            try
            {
                bool requireNative = args.Contains("--require-native-integrity")
                    || Environment.GetEnvironmentVariable("LOM_REQUIRE_NATIVE_INTEGRITY") == "1";
                if (args.Contains("--native-integrity-only"))
                {
                    NativeIntegrityTests.Run(requireNative);
                    return 0;
                }
                if (args.Contains("--native-modules-only"))
                {
                    NativeIntegrityTests.Run(requireNative);
                    NativeSha256Tests.Run(requireNative);
                    NativePackageIntegrityTests.Run(requireNative);
                    NativeArchivePathTests.Run(requireNative);
                    NativeJsonWriteTests.Run(requireNative);
                    NativeJsonTests.Run(requireNative);
                    NativeTextScanTests.Run(requireNative);
                    NativeStoryPatchTests.Run(requireNative);
                    NativeSourceCompareTests.Run(requireNative);
                    NativeScenarioPlanTests.Run(requireNative);
                    ScenarioPresentationTests.Run();
                    NativeStateCodecTests.Run(requireNative);
                    Console.WriteLine("PASS slot ownership differential: " + SlotOwnershipTests.Run() + " checks");
                    ReadTextRegistryTests.Run();
                    NativePcmConvertTests.Run(requireNative);
                    NativeAudioMixTests.Run(requireNative);
                    NativeOggSourceTests.Run(requireNative);
                    return 0;
                }
                CharacterDimmingStateTests.Run();
                return Run(requireNative);
            }
            catch (Exception ex)
            {
                // Never let an assertion escape Main: on Windows an unhandled CLR
                // exception opens an application-error dialog and can hang CI.
                Console.Error.WriteLine("FAIL: " + ex);
                return 1;
            }
        }

        private static int Run(bool requireNative)
        {
            LegendTextTests.Run();
            NativeIntegrityTests.Run(requireNative);
            NativeSha256Tests.Run(requireNative);
            NativePackageIntegrityTests.Run(requireNative);
            NativeArchivePathTests.Run(requireNative);
            NativeJsonWriteTests.Run(requireNative);
            NativeJsonTests.Run(requireNative);
            NativeTextScanTests.Run(requireNative);
            NativeStoryPatchTests.Run(requireNative);
            NativeSourceCompareTests.Run(requireNative);
            NativeScenarioPlanTests.Run(requireNative);
            ScenarioPresentationTests.Run();
            NativeStateCodecTests.Run(requireNative);
            Console.WriteLine("PASS slot ownership differential: " + SlotOwnershipTests.Run() + " checks");
            ReadTextRegistryTests.Run();
            NativePcmConvertTests.Run(requireNative);
            NativeAudioMixTests.Run(requireNative);
            NativeOggSourceTests.Run(requireNative);
            CharacterRotationRuntimeTests.Run();
            CharacterMovementRuntimeTests.Run();
            AutoDialogueTimingTests.Run();
            VideoRenderRequestTests.Run();
            VideoFrameWriterTests.Run();
            VideoWorkerRuntimeTests.Run();
            PlaytestStatusTests.Run();
            DevelopmentNavigationTests.Run();
            DevelopmentEventCatalogTests.Run();
            DevelopmentEventTextTests.Run();
            CombatIdentityPolicyTests.Run();
            ModSaveBrowserTests.Run();
            AddonSaveDependencyTests.Run();
            EffectPlaybackTests.Run();
            VanillaStoryPatchTests.Run();
            VanillaImportSourceTests.Run();
            LegacyExtensionsTests.Run();
            // 临时目录里造测试包，跑完即删
            string modsDir = Path.Combine(Path.GetTempPath(), "lommod_smoketest_" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(modsDir);
            try
            {
                string demoPackagePath = Path.Combine(modsDir, "demo_mod.lommod");
                WriteGoodPackage(demoPackagePath);
                File.WriteAllText(Path.Combine(modsDir, "badzip.lommod"), "这不是 zip");            // 坏 zip
                WriteZip(Path.Combine(modsDir, "nomanifest.lommod"),                             // 缺 manifest
                    ("lua/main.lua", "say(\"hi\")"));
                WriteZip(Path.Combine(modsDir, "noentry.lommod"),                                // 缺 entry lua
                    ("manifest.json", "{\"format\":1,\"id\":\"noentry\",\"name\":\"缺入口\",\"version\":\"0.1\",\"entry\":\"main\"}"),
                    ("lua/other.lua", "say(\"other\")"));
                // texts.json 非法 → 包仍加载，文本忽略 + 1 警告（契约 §A 可选文件容错）
                WriteV3Zip(Path.Combine(modsDir, "badtexts.lommod"),
                    ("manifest.json", "{\"format\":3,\"package_format\":3,\"story_schema\":2,\"content_schema\":1,\"id\":\"badtexts\",\"campaign_id\":\"badtexts-campaign\",\"entry\":\"main\",\"campaign\":{\"new_game\":true}}"),
                    ("lua/main.lua", "say(\"m\")"),
                    ("texts.json", "{\"MOD_badtexts_main_n1\": 123}"));
                WriteZip(Path.Combine(modsDir, "future-format.lommod"),
                    ("manifest.json", "{\"format\":1,\"package_format\":2,\"id\":\"future\",\"entry\":\"main\"}"),
                    ("lua/main.lua", "say(\"m\")"));
                WriteZip(Path.Combine(modsDir, "future-story.lommod"),
                    ("manifest.json", "{\"format\":1,\"package_format\":1,\"story_schema\":2,\"id\":\"futurestory\",\"entry\":\"main\"}"),
                    ("lua/main.lua", "say(\"m\")"));

                var warnings = new List<string>();
                var infos = new List<string>();
                var mods = ModLoader.ScanMods(modsDir, infos.Add, warnings.Add);

                // 应加载出 2 个好包（badtexts 的 texts.json 容错 + demo_mod）
                Assert(mods.Count == 2, "应加载 2 个好包，实际 " + mods.Count);
                var mod = mods.First(m => m.Id == "demo_mod");
                Assert(mod.Id == "demo_mod", "id 解析错误：" + mod.Id);
                Assert(mod.PackageFingerprint == ComputeFileSha256(demoPackagePath),
                    "包指纹必须等于最终 .lommod 原始字节的 SHA-256");
                Assert(mod.PackageFingerprint.Length == 64 && mod.PackageFingerprint.All(IsUpperHex),
                    "包指纹必须是 64 位大写十六进制");
                Assert(mod.Name == "示例 Mod", "name 解析错误（含中文）：" + mod.Name);
                Assert(mod.Version == "1.0.1", "version 解析错误：" + mod.Version);
                Assert(mod.Author == "somebody", "author 解析错误：" + mod.Author);
                Assert(mod.MinHostVersion == "0.5.0" && mod.TestedHostVersion == "1.0.1"
                    && mod.TestedGameVersion == "1.2.3",
                    "兼容性 metadata 解析错误");
                Assert(mod.Entry == "main", "entry 解析错误：" + mod.Entry);
                Assert(mod.LuaScripts.Count == 2, "应有 2 个 lua 脚本，实际 " + mod.LuaScripts.Count);
                Assert(mod.LuaScripts.ContainsKey("main") && mod.LuaScripts.ContainsKey("extra"), "脚本 id 清单错误");
                Assert(mod.LuaScripts["main"].Contains("node_n1"), "lua 内容未读入内存");
                Assert(mod.GetRegisteredScriptName("main") == "MOD_demo_mod_main", "注册名前缀错误：" + mod.GetRegisteredScriptName("main"));
                // 契约 §A：texts.json 解析（含中文文本）
                Assert(mod.Texts.Count == 2, "texts.json 应含 2 条文本，实际 " + mod.Texts.Count);
                Assert(mod.Texts.ContainsKey("MOD_demo_mod_main_n1") && mod.Texts["MOD_demo_mod_main_n1"] == "你好", "texts.json 条目 n1 解析错误");
                Assert(mod.Texts.ContainsKey("MOD_demo_mod_main_n2") && mod.Texts["MOD_demo_mod_main_n2"] == "第二句\"带引号\"", "texts.json 条目 n2 解析错误");
                var badTexts = mods.First(m => m.Id == "badtexts");
                Assert(badTexts.Texts.Count == 0, "坏 texts.json 应被忽略，实际 " + badTexts.Texts.Count);
                // 契约 §3.1：assets/ 下图片读入内存（键=包内正斜杠路径、字节逐位对比）；
                // 非图片条目不进入图片资源表。
                Assert(mod.Assets.Count == 2, "assets 应读入 2 项图片资源，实际 " + mod.Assets.Count);
                byte[] endingPng;
                byte[] expectedPng = Convert.FromBase64String(PngBase64);
                Assert(mod.Assets.TryGetValue("assets/ending.png", out endingPng)
                    && endingPng.Length == expectedPng.Length
                    && endingPng.SequenceEqual(expectedPng),
                    "assets/ending.png 未读入或字节不一致（长度 " + (endingPng == null ? -1 : endingPng.Length) + "）");
                Assert(!mod.Assets.ContainsKey("assets/bgm.ogg"), "非图片条目不应读入内存");
                Assert(mod.Assets["assets/huge.png"].Length == 9 * 1024 * 1024, "图片资源应完整读入");
                Assert(warnings.Count == 6, "应有 6 条坏包警告，实际 " + warnings.Count + "：" + string.Join(" | ", warnings));

                // ModRegistry：注册名命中/未命中/冲突时保留先加载者
                var dup = new ModPackage { Id = "demo_mod", Entry = "main" }; // 与好包同 id，制造注册名冲突
                dup.LuaScripts["main"] = "say(\"dup\")";
                ModRegistry.Rebuild(new ModPackage[] { mod, dup }, warnings.Add);
                string lua;
                Assert(ModRegistry.TryGetLuaByRegisteredName("MOD_demo_mod_main", out lua), "注册名 MOD_demo_mod_main 应命中");
                Assert(lua.Contains("node_n1"), "冲突时应保留先加载包的内容，实际：" + lua);
                Assert(ModRegistry.TryGetLuaByRegisteredName("MOD_demo_mod_extra", out lua), "注册名 MOD_demo_mod_extra 应命中");
                Assert(!ModRegistry.TryGetLuaByRegisteredName("MOD_demo_mod_nope", out lua), "不存在的脚本不应命中");
                Assert(!ModRegistry.TryGetLuaByRegisteredName("act1", out lua), "官方脚本名不应命中");
                Assert(!ModRegistry.TryGetLuaByRegisteredName(null, out lua), "null 不应命中");
                // 契约 §3.1：按注册名查所属 mod 包（结局卡背景图按当前演出 mod 的 assets 解析）
                ModPackage byName;
                Assert(ModRegistry.TryGetPackageByRegisteredName("MOD_demo_mod_main", out byName) && byName == mod,
                    "注册名 MOD_demo_mod_main 应查到 demo_mod 包");
                Assert(!ModRegistry.TryGetPackageByRegisteredName("MOD_demo_mod_nope", out byName), "不存在的脚本不应查到包");
                Assert(!ModRegistry.TryGetPackageByRegisteredName(null, out byName), "null 不应查到包");
                Assert(ModRegistry.Count == 2, "注册表应含 2 个脚本，实际 " + ModRegistry.Count);
                Assert(warnings.Count == 7, "注册名冲突应新增 1 条警告，实际共 " + warnings.Count + "：" + string.Join(" | ", warnings));

                // 分隔符碰撞也必须按整包拒绝：a_b/c 与 a/b_c 都会生成 MOD_a_b_c。
                var left = new ModPackage { Id = "a_b", Entry = "c" };
                left.LuaScripts["c"] = "say(\"left\")";
                var right = new ModPackage { Id = "a", Entry = "b_c" };
                right.LuaScripts["b_c"] = "say(\"right\")";
                var collisionWarnings = new List<string>();
                ModRegistry.Rebuild(new ModPackage[] { left, right }, collisionWarnings.Add);
                Assert(ModRegistry.Count == 1 && ModRegistry.IsPackageFullyRegistered(left)
                    && !ModRegistry.IsPackageFullyRegistered(right),
                    "跨 id/script 的注册名碰撞必须原子拒绝后加载整包");
                Assert(collisionWarnings.Count == 1 && collisionWarnings[0].Contains("整包忽略"),
                    "原子拒绝注册名碰撞应给出明确警告");

                // HotkeyMigration：cfg 里旧默认 F9 → F8，其余内容一律不动
                string migrated;
                Assert(HotkeyMigration.TryRewriteLegacyHotkey("[General]\nMenuHotkey = F9\n", out migrated)
                    && migrated == "[General]\nMenuHotkey = F8\n", "基本改写不符：" + migrated);
                Assert(HotkeyMigration.TryRewriteLegacyHotkey("MenuHotkey = F9\r\n", out migrated)
                    && migrated == "MenuHotkey = F8\r\n", "CRLF 改写不符：" + migrated);
                Assert(HotkeyMigration.TryRewriteLegacyHotkey("MenuHotkey = F9 \n", out migrated)
                    && migrated == "MenuHotkey = F8 \n", "行尾空格改写不符：" + migrated);
                Assert(!HotkeyMigration.TryRewriteLegacyHotkey("MenuHotkey = F10\n", out migrated), "用户改过的值不应动");
                Assert(!HotkeyMigration.TryRewriteLegacyHotkey("# MenuHotkey = F9\n", out migrated), "注释行不应动");
                Assert(!HotkeyMigration.TryRewriteLegacyHotkey("MenuHotkey = LeftControl + F9\n", out migrated), "带修饰键不应动");
                Assert(!HotkeyMigration.TryRewriteLegacyHotkey("", out migrated), "空文本不应动");
                bool markMigrationCompleted;
                Assert(HotkeyMigration.TryRewriteLegacyHotkeyOnce(
                        "MenuHotkey = F9\n", false, out migrated, out markMigrationCompleted)
                    && migrated == "MenuHotkey = F8\n" && markMigrationCompleted,
                    "首次 F9 迁移必须改写并要求持久化完成标记");
                Assert(!HotkeyMigration.TryRewriteLegacyHotkeyOnce(
                        "MenuHotkey = F9\n", true, out migrated, out markMigrationCompleted)
                    && migrated == null && !markMigrationCompleted,
                    "迁移完成后用户主动设回 F9 必须保留");
                Assert(!HotkeyMigration.TryRewriteLegacyHotkeyOnce(
                        "MenuHotkey = F10\n", false, out migrated, out markMigrationCompleted)
                    && migrated == null && markMigrationCompleted,
                    "首次检查即使无需改写也必须落一次性标记");

                TestCampaign();
                CampaignRegressionTests.Run();
                ScenarioTests.Run();
                TestLocalization();
                TestRuntimeCompatibility();
                TestRuntimeTrace();
                DevDebugTests.Run(modsDir);
                TestRuntimeEnvironmentLease();
                TestGameplayFlagReturn();
                TestLegacyLuaSessions();
                TestStructuredRuntimeError();
                TestArchiveLimits();
                TestArchivePathValidation();
                TestStoryLuaIntegrity();
                TestManifestIdentifiers();
                TestPackageFingerprint();
                TestSharedMedia();
                TestPreviewPackagePrecedence();
                TestCompatibilityBeforePackagePrecedence();
                TestAtomicPackageIdentitySelection();
                TestCombatBackgroundAddressPolicy();
                TestCombatSpriteLayoutPolicy();
                TestCombatRadarPolicy();
                TestCombatVitalPolicy();
                TestPreviewRequest(modsDir);
                TestUserContent();
                TestCharacterExtensions();
                TestDisclosurePolicy();
                TestDisclosureIntegrity();
                TestProvenanceWatermarkProtocol();
                TestProvenanceWatermarkCodec();
                TestGameplaySession();
                TestModQuestSession();
                TestModSaveSlotPolicy();
                PlayModeTests.Run();
                TestPersistentStateStore(Path.Combine(modsDir, "campaign_state"));
                CustomGameplayTests.Run(modsDir);
                CharacterProfileTests.Run(modsDir);
                CustomConsumableTests.Run();

                Console.WriteLine("--- 扫描信息 ---");
                infos.ForEach(Console.WriteLine);
                Console.WriteLine("--- 坏包/容错警告（含 1 条注册冲突） ---");
                warnings.ForEach(Console.WriteLine);
                Console.WriteLine("PASS: Runtime 离线测试全部通过（ZIP 安全、Story/Lua 完整性、版本兼容、注册隔离、一次性热键迁移、campaign、披露与生命周期状态）。");
                return 0;
            }
            finally
            {
                Directory.Delete(modsDir, recursive: true);
            }
        }

        private static void TestRuntimeTrace()
        {
            RuntimeTrace.Reset();
            var preview = new ModPackage
            {
                Id = "lom_modkit_preview", Name = "F5", Entry = "main",
                PackagePath = Path.Combine(Path.GetTempPath(), "__lom_modkit_preview.lommod")
            };
            RuntimeTrace.BeginScript(preview, "MOD_lom_modkit_preview_main");
            Assert(RuntimeTrace.IsDevelopmentPackage(preview), "固定包名和 id 应识别为开发试玩包");
            Assert(!RuntimeTrace.IsDevelopmentPackage(new ModPackage
                { Id = "lom_modkit_preview", PackagePath = "renamed.lommod" }),
                "仅伪造开发 id、但包名不匹配时不得启用开发能力");
            Assert(RuntimeDebugControl.Active && !RuntimeDebugControl.Paused, "F5 调试控制应启用且默认继续运行");
            RuntimeDebugControl.PauseBeforeNextNode();
            Assert(RuntimeDebugControl.PausePending && RuntimeDebugControl.BeforeNode() && RuntimeDebugControl.Paused,
                "Pause 必须在下一节点体执行前生效");
            RuntimeDebugControl.Step();
            Assert(!RuntimeDebugControl.Paused && RuntimeDebugControl.PausePending && RuntimeDebugControl.BeforeNode(),
                "Step 应放行当前节点并在再下一节点前暂停");
            RuntimeDebugControl.Continue();
            Assert(!RuntimeDebugControl.Paused && !RuntimeDebugControl.PausePending, "Continue 应清除暂停请求");
            RuntimeTrace.NodeEnter("c1", "choice");
            RuntimeTrace.Choice("c1", 1, "b1");
            RuntimeTrace.NodeEnter("b1", "branch");
            RuntimeTrace.Condition("b1", "true", "e1");
            RuntimeTrace.NodeEnter("e1", "end");
            RuntimeTrace.RuntimeError("synthetic");
            RuntimeTrace.ReplaceVariables(new Dictionary<string, string> { { "chapter", "2" } });
            RuntimeTrace.ReplaceFlags(new Dictionary<string, string> { { "READY", "true" } });
            var events = RuntimeTrace.Snapshot();
            Assert(RuntimeTrace.Active, "固定 F5 试玩包应启用 trace");
            Assert(events.Exists(item => item.EventType == "mod_enter"), "缺 mod_enter");
            Assert(events.Exists(item => item.EventType == "story_enter" && item.StoryId == "main"), "缺 story_enter");
            Assert(events.Exists(item => item.EventType == "node_enter" && item.NodeId == "c1"), "缺 node_enter");
            Assert(events.Exists(item => item.EventType == "choice"), "缺 choice");
            Assert(events.Exists(item => item.EventType == "condition_result"), "缺 condition_result");
            Assert(events.Exists(item => item.EventType == "goto" && item.Detail == "b1"), "缺推断 goto");
            Assert(events.Exists(item => item.EventType == "end"), "缺 end");
            Assert(events.Exists(item => item.EventType == "runtime_error"), "缺 runtime_error");
            Assert(RuntimeTrace.VariablesSnapshot()["chapter"] == "2", "变量快照错误");
            Assert(RuntimeTrace.FlagsSnapshot()["READY"] == "true", "Flag 快照错误");
            RuntimeTrace.PrepareHotReload("selected_2");
            events = RuntimeTrace.Snapshot();
            Assert(RuntimeTrace.Active && !RuntimeDebugControl.Paused && !RuntimeDebugControl.PausePending,
                "热重载边界必须保持 F5 trace 并解除旧暂停状态");
            Assert(RuntimeTrace.CurrentNode == "", "热重载必须清空旧节点");
            Assert(RuntimeTrace.VariablesSnapshot().Count == 0 && RuntimeTrace.FlagsSnapshot().Count == 0,
                "热重载必须清空旧 Lua 变量/Flag 快照");
            Assert(events.Exists(item => item.EventType == "hot_reload" && item.Detail == "restart=selected_2"),
                "缺少带目标节点的 hot_reload 事件");
            RuntimeTrace.BeginScript(preview, "MOD_lom_modkit_preview_main");
            Assert(RuntimeTrace.Snapshot().Exists(item => item.EventType == "hot_reload"),
                "热重载后的新脚本必须保留有界历史分隔事件");
            for (int i = 0; i < RuntimeTrace.Capacity + 20; i++)
                RuntimeTrace.Record("node_enter", "n" + i, "stress");
            Assert(RuntimeTrace.Snapshot().Count == RuntimeTrace.Capacity, "trace ring buffer 必须有界");

            int retained = RuntimeTrace.Snapshot().Count;
            RuntimeTrace.BeginScript(new ModPackage { Id = "ordinary", Entry = "main", PackagePath = "ordinary.lommod" }, "MOD_ordinary_main");
            RuntimeTrace.Record("node_enter", "should_not_record", "");
            Assert(!RuntimeTrace.Active && !RuntimeDebugControl.Active && RuntimeTrace.Snapshot().Count == retained,
                "普通 Mod 默认不得记录 trace 或改变执行路径");
            RuntimeTrace.Reset();
        }

        [System.Runtime.CompilerServices.MethodImpl(System.Runtime.CompilerServices.MethodImplOptions.NoInlining)]
        private static WeakReference BindOldScript(LegacyLuaSessions<object> sessions, ModPackage package)
        {
            var script = new object();
            sessions.Register(script, package);
            return new WeakReference(script);
        }

        private static void TestLegacyLuaSessions()
        {
            var sessions = new LegacyLuaSessions<object>();
            var ext = new LegacyExtensionsConfig();
            ext.Equivalents["Condition"] = new Dictionary<string, string> { { "allow", "return true" } };
            var a = new ModPackage { Id = "a", LegacyExtensions = ext };
            var b = new ModPackage { Id = "b", LegacyExtensions = ext };
            object first = new string('a', 2), second = new string('a', 2);
            sessions.Register(first, a);
            sessions.Register(second, b);
            Assert(sessions.Find(first) == a && sessions.Find(second) == b,
                "相等但不同的解释器必须分别查到各自的旧 MOD");
            sessions.Register(first, b);
            Assert(sessions.Find(first) == b, "同一解释器换包必须替换旧映射");
            sessions.Register(first, new ModPackage());
            Assert(sessions.Find(first) == null, "普通包不可沿用之前的 LuaEquivalent");
            var oldScript = BindOldScript(sessions, a);
            GC.Collect();
            GC.WaitForPendingFinalizers();
            GC.Collect();
            Assert(!oldScript.IsAlive && sessions.Find(second) == b,
                "退出的脚本可回收，仍在演出的脚本必须保留原映射");
            GC.KeepAlive(a);
            GC.KeepAlive(b);
        }

        private sealed class FakeRuntimeEnvironment
        {
            internal string Global;
            internal int ResetCount;
        }

        private static void TestGameplayFlagReturn()
        {
            var lease = new RuntimeEnvironmentLease<FakeRuntimeEnvironment>();
            var owner = new ModPackage { Id = "demo", PackageFingerprint = new string('a', 64) };
            var other = new ModPackage { Id = "other", PackageFingerprint = owner.PackageFingerprint };
            var replacement = new ModPackage { Id = owner.Id, PackageFingerprint = new string('b', 64) };
            var first = new FakeRuntimeEnvironment();
            var next = new FakeRuntimeEnvironment();
            Action<FakeRuntimeEnvironment> reset = env => { env.Global = null; env.ResetCount++; };
            void Suspend()
            {
                lease.PrepareStory(first, owner, "slot", "a", reset);
                first.Global = "nonportable";
                lease.SuspendFlags(first, owner, "slot", "c", new Dictionary<string, int> {
                    { "test_flag", 1 }, { "Test_flag", 0 }, { "下限", int.MinValue }, { "上限", int.MaxValue }
                });
            }
            Dictionary<string, int> Return() => lease.PrepareStory(next, owner, "slot", "c", reset);
            Suspend();
            var flags = Return();
            Assert(first.Global == null && next.Global == null && flags != null
                && flags["test_flag"] == 1 && flags["Test_flag"] == 0
                && flags["下限"] == int.MinValue && flags["上限"] == int.MaxValue,
                "同包战役回到新 Story 环境应只恢复整数旗标");
            next.Global = "updated";
            Assert(lease.PrepareStory(next, owner, "slot", "d", reset) == null
                && next.Global == "updated" && lease.PrepareStory(first, owner, "slot", "c", reset) == null,
                "同一环境的后续章节不重放快照，换环境也不能再消费一次");

            foreach (var mismatch in new[] {
                (other, "slot", "c"), (replacement, "slot", "c"),
                (owner, "different", "c"), (owner, "slot", "unexpected")
            })
            {
                Suspend();
                Assert(lease.PrepareStory(next, mismatch.Item1, mismatch.Item2, mismatch.Item3, reset) == null
                    && lease.PrepareStory(first, owner, "slot", "c", reset) == null,
                    "换包、换版本、换槽或意外章节必须消费并丢弃旧旗标");
            }
            Suspend();
            lease.DiscardSuspendedFlags();
            Assert(Return() == null, "同槽读档也不得恢复临时旗标");
            Suspend();
            lease.Detach();
            Assert(Return() == null, "重新 F5 不得继承临时旗标");
            Suspend();
            lease.Release(reset);
            Assert(Return() == null, "退出剧情必须清空临时旗标");
            Suspend();
            Assert(lease.TryPrepareStoryReturn(first, owner.Id, false, reset) && lease.Active == null,
                "#129 真正的原版续接必须在第三方加载前清理旧环境");
            first.Global = "original coroutine";
            lease.Release(reset);
            Assert(first.Global == "original coroutine" && Return() == null,
                "#129 后续清理不得中止原版协程，原版结束后也不得复用之前的旗标");
        }

        /// <summary>
        /// MoonSharp-independent lifecycle state machine: the same MOD may keep globals across
        /// chapters, while every owner/environment transition and unload must clear them.
        /// </summary>
        private static void TestRuntimeEnvironmentLease()
        {
            var lease = new RuntimeEnvironmentLease<FakeRuntimeEnvironment>();
            var first = new FakeRuntimeEnvironment { Global = "stale-before-first-use" };
            var second = new FakeRuntimeEnvironment { Global = "foreign" };
            Action<FakeRuntimeEnvironment> reset = env =>
            {
                env.ResetCount++;
                env.Global = null;
            };

            Assert(lease.Prepare(first, "mod_a", reset)
                    && first.ResetCount == 1 && first.Global == null
                    && object.ReferenceEquals(lease.Active, first) && lease.OwnerId == "mod_a",
                "首次进入 MOD 必须先清理宿主环境再取得所有权");
            first.Global = "mod_a_state";
            Assert(!lease.Prepare(first, "mod_a", reset)
                    && first.ResetCount == 1 && first.Global == "mod_a_state",
                "同一 MOD/环境连续章节必须保留本 MOD 会话状态");
            Assert(lease.Prepare(first, "mod_b", reset)
                    && first.ResetCount == 2 && first.Global == null && lease.OwnerId == "mod_b",
                "同环境切换 MOD 必须清除前一 MOD 全局变量");
            first.Global = "mod_b_state";
            Assert(lease.Prepare(second, "mod_b", reset)
                    && first.ResetCount == 3 && first.Global == null
                    && second.ResetCount == 1 && second.Global == null
                    && object.ReferenceEquals(lease.Active, second),
                "同 MOD 换环境也必须同时清理旧环境和新环境");
            lease.Release(reset);
            int releasedCount = second.ResetCount;
            lease.Release(reset);
            Assert(lease.Active == null && lease.OwnerId == null
                    && second.ResetCount == releasedCount,
                "卸载清理必须清空所有权且可重复调用");

            // Model a foreign ExecuteLuaScript prefix starting a coroutine before
            // LuaManagerPatch reaches its ordinary original-script cleanup.
            lease.Prepare(first, "event", reset);
            first.Global = "event state";
            Assert(!lease.TryPrepareStoryReturn(second, "event", false, reset)
                    && !lease.TryPrepareStoryReturn(first, "other", false, reset)
                    && first.Global == "event state" && lease.Active == first,
                "过期的章节续接不得清理其他环境或其他 MOD");
            Assert(lease.TryPrepareStoryReturn(first, "event", true, reset)
                    && !lease.Prepare(first, "event", reset) && first.Global == "event state",
                "续接目标由同包整章覆盖时保留会话");
            Assert(lease.TryPrepareStoryReturn(first, "event", false, reset)
                    && first.Global == null && lease.Active == null,
                "续接原版须在开始下一段前释放旧环境");
            // The early loader starts on the now clean environment.
            int beforeOriginal = first.ResetCount;
            lease.Release(reset);
            Assert(first.ResetCount == beforeOriginal,
                "原版前置补丁的后续清理不得停止已启动的原版协程");

            var throwing = new RuntimeEnvironmentLease<FakeRuntimeEnvironment>();
            throwing.Prepare(first, "mod_a", reset);
            bool prepareThrew = false;
            try
            {
                throwing.Prepare(second, "mod_b", env =>
                {
                    reset(env);
                    if (object.ReferenceEquals(env, second))
                        throw new InvalidOperationException("synthetic incoming reset failure");
                });
            }
            catch (InvalidOperationException) { prepareThrew = true; }
            Assert(prepareThrew && throwing.Active == null && throwing.OwnerId == null,
                "切换清理失败后不得保留旧 MOD/环境身份");

            throwing.Prepare(first, "mod_a", reset);
            bool releaseThrew = false;
            try { throwing.Release(_ => { throw new InvalidOperationException("synthetic release failure"); }); }
            catch (InvalidOperationException) { releaseThrew = true; }
            Assert(releaseThrew && throwing.Active == null && throwing.OwnerId == null,
                "卸载清理回调失败后状态也必须先被清空");
        }

        private static void TestRuntimeCompatibility()
        {
            var legacy = new ModPackage { Id = "legacy" };
            CompatibilityResult result = RuntimeCompatibility.Evaluate(legacy, "1.0.0", "1.2.3");
            Assert(result.IsCompatible && result.Warnings.Count == 0,
                "旧 manifest 无兼容字段时必须正常工作");

            var supported = new ModPackage
            {
                Id = "supported",
                MinHostVersion = "0.9.0",
                TestedHostVersion = "1.0.0",
                GameVersion = "1.2.3",
                TestedGameVersion = "1.2.3"
            };
            result = RuntimeCompatibility.Evaluate(supported, "1.0.0", "1.2.3");
            Assert(result.IsCompatible && result.Warnings.Count == 0,
                "匹配的 Host/游戏版本声明应通过");

            supported.MinHostVersion = "1.1.0";
            result = RuntimeCompatibility.Evaluate(supported, "1.0.0", "1.2.3");
            Assert(!result.IsCompatible && result.Error.Contains("Host >= 1.1.0"),
                "Host 低于硬门槛必须给明确错误");

            supported.MinHostVersion = "0.9.0";
            supported.TestedHostVersion = "0.9.9";
            supported.GameVersion = null;
            supported.TestedGameVersion = "1.2.2";
            result = RuntimeCompatibility.Evaluate(supported, "1.0.0", "1.2.3");
            Assert(result.IsCompatible && result.Warnings.Count == 2,
                "超出作者测试的 Host/游戏版本应警告但继续加载");

            supported.TestedHostVersion = "1.0.0";
            supported.GameVersion = "1.2.2";
            supported.TestedGameVersion = null;
            result = RuntimeCompatibility.Evaluate(supported, "1.0.0", "1.2.3");
            Assert(!result.IsCompatible && result.Error.Contains("需要游戏版本 1.2.2"),
                "game_version 精确硬门槛不匹配时必须拒绝");

            supported.GameVersion = null;
            supported.MinHostVersion = "not-semver";
            result = RuntimeCompatibility.Evaluate(supported, "1.0.0", "1.2.3");
            Assert(!result.IsCompatible && result.Error.Contains("min_host_version"),
                "手工包的非法兼容字段必须在运行时明确拒绝");
        }

        private sealed class ThrowingToStringException : Exception
        {
            public override string ToString()
            {
                throw new InvalidOperationException("secondary formatter failure");
            }
        }

        private static void TestStructuredRuntimeError()
        {
            RuntimeTrace.Reset();
            RuntimeErrorReporter.ResetForTests();
            var package = new ModPackage
            {
                Id = "ordinary_mod",
                Name = "Ordinary \"Mod\"\nName",
                Version = "2.3.4",
                Entry = "main",
                PackagePath = "ordinary.lommod"
            };
            RuntimeTrace.BeginScript(package, "MOD_ordinary_mod_chapter_2");
            RuntimeTrace.NodeEnter("say_7", "say");
            RuntimeTrace.Choice("choice_1", 2, "say_7");
            Assert(!RuntimeTrace.Active, "普通 Mod 不得启用完整开发 trace");
            Assert(RuntimeTrace.DiagnosticSnapshot(16).Count >= 3,
                "普通 Mod 必须保留有界故障 breadcrumb");

            var logs = new List<string>();
            StructuredRuntimeError report = RuntimeErrorReporter.Report(
                "lua_runtime", "演出失败", new InvalidOperationException("boom\nline"),
                package, "MOD_ordinary_mod_chapter_2", logs.Add);
            Assert(report.ModId == "ordinary_mod" && report.ModName == package.Name,
                "结构化错误缺 mod id/name");
            Assert(report.Version == "2.3.4" && report.Story == "chapter_2"
                && report.Node == "say_7", "结构化错误缺 version/story/node");
            Assert(report.Category == "lua_runtime" && report.Error.Contains("boom"),
                "结构化错误缺 category/error");
            Assert(report.RecentTrace.Length >= 3 && report.RecentTrace.Length <= 16,
                "结构化错误 recent trace 必须存在且有界");
            Assert(logs.Count == 1 && logs[0].StartsWith("[mod-runtime-error] ", StringComparison.Ordinal),
                "结构化错误必须写单条可识别日志");
            var json = (Dictionary<string, object>)MiniJson.Parse(report.ToJson());
            foreach (string key in new[] { "mod_id", "mod_name", "version", "story", "node", "category", "error", "recent_trace" })
                Assert(json.ContainsKey(key), "结构化错误 JSON 缺字段 " + key);
            Assert((string)json["mod_id"] == "ordinary_mod"
                && (string)json["story"] == "chapter_2"
                && (string)json["node"] == "say_7"
                && (string)json["category"] == "lua_runtime",
                "结构化错误 JSON 字段错误");
            Assert(((List<object>)json["recent_trace"]).Count == report.RecentTrace.Length,
                "结构化错误 JSON recent_trace 错误");
            Assert(object.ReferenceEquals(RuntimeErrorReporter.LastSnapshot(), report),
                "最后一条结构化错误必须可供诊断包读取");

            for (int i = 0; i < RuntimeTrace.DiagnosticCapacity + 9; i++)
                RuntimeTrace.Record("node_enter", "bounded_" + i, "say");
            Assert(RuntimeTrace.DiagnosticSnapshot(100).Count == RuntimeTrace.DiagnosticCapacity,
                "普通 Mod diagnostic breadcrumb 必须有界");

            // Exception.ToString 与日志 sink 同时故障时，报告器仍必须返回且不抛。
            StructuredRuntimeError fallback = RuntimeErrorReporter.Report(
                "lua_runtime", new string('x', 10000), new ThrowingToStringException(),
                package, "MOD_ordinary_mod_chapter_2",
                delegate(string ignored) { throw new InvalidOperationException("logger failed"); });
            Assert(fallback != null && fallback.Error.Length <= 8193
                && MiniJson.Parse(fallback.ToJson()) is Dictionary<string, object>,
                "错误格式化/日志二次失败不得让报告器崩溃");

            // 未注册脚本不能错误继承上一 Mod 的身份、节点或 breadcrumb。
            StructuredRuntimeError missing = RuntimeErrorReporter.Report(
                "script_lookup", "missing", null, null, "MOD_deleted_main");
            Assert(missing.ModId == "" && missing.ModName == "" && missing.Version == ""
                && missing.Story == "MOD_deleted_main" && missing.Node == ""
                && missing.RecentTrace.Length == 0,
                "未注册脚本结构化错误不得串用上一 Mod 上下文");
            StructuredRuntimeError mismatched = RuntimeErrorReporter.Report(
                "script_setup", "broken setup", null, null, "MOD_another_main");
            Assert(mismatched.ModId == "" && mismatched.Node == ""
                && mismatched.RecentTrace.Length == 0,
                "无法核对注册名时不得串用上一 Mod 上下文");
            RuntimeTrace.Reset();
        }

        /// <summary>Story 本地化包：请求语言 → fallback → default → legacy，且注册表无需重扫。</summary>
        private static void TestLocalization()
        {
            string modsDir = Path.Combine(Path.GetTempPath(), "lommod_localization_" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(modsDir);
            try
            {
                WriteV3Zip(Path.Combine(modsDir, "localized.lommod"),
                    ("manifest.json", "{\"format\":3,\"package_format\":3,\"story_schema\":2,\"content_schema\":1,\"id\":\"localized\",\"campaign_id\":\"localized-campaign\",\"entry\":\"main\",\"campaign\":{\"new_game\":true}}"),
                    ("lua/main.lua", "say(\"legacy\")"),
                    ("texts.json", "{\"MOD_localized_main_s1\":\"legacy\"}"),
                    ("localization.json", "{\"schema\":1,\"default_locale\":\"chs\",\"fallback_locale\":\"cht\",\"locales\":[\"chs\",\"cht\",\"ja\",\"ko\"]}"),
                    ("lua/chs/main.lua", "say(\"简中\")"),
                    ("lua/cht/main.lua", "say(\"繁中\")"),
                    ("lua/ja/main.lua", "say(\"日本語\")"),
                    ("lua/ko/main.lua", "say(\"한국어\")"),
                    ("texts/chs.json", "{\"MOD_localized_main_s1\":\"简中\"}"),
                    ("texts/cht.json", "{\"MOD_localized_main_s1\":\"繁中\"}"),
                    ("texts/ja.json", "{\"MOD_localized_main_s1\":\"日本語\"}"),
                    ("texts/ko.json", "{\"MOD_localized_main_s1\":\"한국어\"}"));
                var warnings = new List<string>();
                var mods = ModLoader.ScanMods(modsDir, _ => { }, warnings.Add);
                Assert(mods.Count == 1 && warnings.Count == 0, "本地化包应无警告加载：" + string.Join(" | ", warnings));
                var mod = mods[0];
                Assert(mod.DefaultLocale == "chs" && mod.FallbackLocale == "cht", "locale 元数据解析错误");
                Assert(mod.GetLuaScript("main", "ja").Contains("日本語"), "ja Lua 选择错误");
                Assert(mod.GetLuaScript("main", "fr").Contains("繁中"), "未知语言应选择 fallback Lua");
                Assert(mod.GetTexts("ko")["MOD_localized_main_s1"] == "한국어", "ko texts 选择错误");
                ModRegistry.Rebuild(mods);
                string lua;
                I18n.CurrentStoryLocale = "ja";
                Assert(ModRegistry.TryGetLuaByRegisteredName("MOD_localized_main", out lua) && lua.Contains("日本語"), "注册表首次语言选择错误");
                I18n.CurrentStoryLocale = "ko";
                Assert(ModRegistry.TryGetLuaByRegisteredName("MOD_localized_main", out lua) && lua.Contains("한국어"), "切换语言后不重扫也应选择新脚本");
                I18n.CurrentStoryLocale = "chs";

                WriteV3Zip(Path.Combine(modsDir, "incomplete.lommod"),
                    ("manifest.json", "{\"format\":3,\"package_format\":3,\"story_schema\":2,\"content_schema\":1,\"id\":\"incomplete\",\"campaign_id\":\"incomplete-campaign\",\"entry\":\"main\",\"campaign\":{\"new_game\":true}}"),
                    ("lua/main.lua", "say(\"legacy-safe\")"),
                    ("texts.json", "{}"),
                    ("localization.json", "{\"schema\":1,\"default_locale\":\"chs\",\"fallback_locale\":\"chs\"}"),
                    ("lua/chs/main.lua", "say(\"partial\")"),
                    ("texts/chs.json", "{}"));
                warnings.Clear();
                mods = ModLoader.ScanMods(modsDir, _ => { }, warnings.Add);
                var incomplete = mods.First(item => item.Id == "incomplete");
                Assert(incomplete.LocalizedLuaScripts.Count == 0 && incomplete.GetLuaScript("main", "ja").Contains("legacy-safe"),
                    "不完整 locale 资源必须整组回退 legacy");
                Assert(warnings.Exists(item => item.Contains("incomplete") && item.Contains("已回退默认语言")),
                    "不完整 locale 资源应明确告警");
            }
            finally
            {
                Directory.Delete(modsDir, recursive: true);
            }
        }

        private static void TestPreviewRequest(string tempDir)
        {
            string path = Path.Combine(tempDir, "preview-request.json");
            File.WriteAllText(path,
                "{\"format\":1,\"mod_id\":\"lom_modkit_preview\",\"script_id\":\"main\",\"node_id\":\"n3\"}");
            PreviewRequest request;
            string error;
            Assert(PreviewRequest.TryRead(path, out request, out error), "合法试玩请求应解析成功：" + error);
            Assert(request.ModId == "lom_modkit_preview" && request.ScriptId == "main" && request.NodeId == "n3",
                "试玩请求字段解析错误");
            Assert(!request.FreshCampaign, "旧试玩请求不能重置战役");
            Assert(request.IsCurrent(path), "加载任务应识别尚未替换的试玩请求");
            var firstRequest = request;
            DateTime originalTimestamp = File.GetLastWriteTimeUtc(path);
            File.WriteAllText(path,
                "{\"format\":1,\"mod_id\":\"lom_modkit_preview\",\"script_id\":\"main\",\"node_id\":\"n4\"}");
            File.SetLastWriteTimeUtc(path, originalTimestamp);
            Assert(PreviewRequest.TryRead(path, out request, out error) && request.NodeId == "n4"
                && !firstRequest.IsCurrent(path), "同时间同长度但内容更新的请求必须淘汰旧加载任务");
            File.WriteAllText(path, "{\"format\":1,\"mod_id\":\"lom_modkit_preview\",\"script_id\":\"event_test_setup_1\",\"node_id\":\"notice\",\"fresh_campaign\":true,\"event_id\":\"test\",\"target\":\"section_01_free_03\",\"from\":\"section_01_free_start_02\"}");
            Assert(PreviewRequest.TryRead(path, out request, out error) && request.FreshCampaign && request.EventId == "test", "事件测试请求应保留隔离开局与目标");
            File.WriteAllText(path, "{\"format\":1,\"mod_id\":\"some_other_mod\",\"script_id\":\"main\",\"node_id\":\"n3\",\"fresh_campaign\":true,\"event_id\":\"test\"}");
            Assert(!PreviewRequest.TryRead(path, out request, out error), "其他作品不能请求重置测试战役");
            File.WriteAllText(path,
                "{\"format\":1,\"mod_id\":\"bad id\",\"script_id\":\"main\",\"node_id\":\"n3\"}");
            Assert(!PreviewRequest.TryRead(path, out request, out error) && error.Contains("mod_id"),
                "含空格的试玩 id 应被拒绝");
        }

        /// <summary>契约 §2 campaign 段：解析、触发器 script 校验、条件判定、位置名映射。独立临时目录不影响上面的断言。</summary>
        private static void TestCampaign()
        {
            string modsDir = Path.Combine(Path.GetTempPath(), "lommod_campaign_" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(modsDir);
            try
            {
                // 好包：new_game + disable_official_events + 两个触发器（一个带 when_flag_set + 时间/好感条件，一个带 when_flag_clear）
                WriteV3Zip(Path.Combine(modsDir, "campaign_ok.lommod"),
                    ("manifest.json", "{\"format\":3,\"package_format\":3,\"story_schema\":2,\"content_schema\":1,\"id\":\"camp\",\"campaign_id\":\"camp-main\",\"name\":\"战役\",\"version\":\"1.0\",\"entry\":\"main\",\"campaign\":{\"new_game\":true,\"disable_official_events\":true,\"triggers\":[{\"type\":\"position\",\"position\":\"Center\",\"script\":\"train\",\"when_flag_set\":\"F_A\",\"when_month\":4,\"when_stage\":1,\"when_affinity\":{\"character\":\"brother4\",\"min\":-3}},{\"type\":\"position\",\"position\":\"Door\",\"script\":\"gate\",\"when_flag_clear\":\"F_B\"}]}}"),
                    ("lua/main.lua", "say(\"m\")"),
                    ("lua/train.lua", "say(\"t\")"),
                    ("lua/gate.lua", "say(\"g\")"));
                // 触发器 script 指向不存在的脚本 → 该触发器丢弃 + 1 警告，包仍加载
                WriteV3Zip(Path.Combine(modsDir, "campaign_badtrigger.lommod"),
                    ("manifest.json", "{\"format\":3,\"package_format\":3,\"story_schema\":2,\"content_schema\":1,\"id\":\"badtrig\",\"campaign_id\":\"badtrig-main\",\"entry\":\"main\",\"campaign\":{\"new_game\":true,\"triggers\":[{\"type\":\"position\",\"position\":\"Mall\",\"script\":\"ghost\"}]}}"),
                    ("lua/main.lua", "say(\"m\")"));
                // 未知 trigger type → 整包拒绝 + 1 警告
                WriteZip(Path.Combine(modsDir, "campaign_badtype.lommod"),
                    ("manifest.json", "{\"package_format\":3,\"story_schema\":2,\"content_schema\":1,\"id\":\"badtype\",\"campaign_id\":\"badtype-main\",\"entry\":\"main\",\"campaign\":{\"new_game\":true,\"triggers\":[{\"type\":\"time\",\"position\":\"Mall\",\"script\":\"main\"}]}}"),
                    ("lua/main.lua", "say(\"m\")"));
                // when_month 越界（13）→ 整包拒绝 + 1 警告（契约 §2.1 校验）
                WriteZip(Path.Combine(modsDir, "campaign_badmonth.lommod"),
                    ("manifest.json", "{\"package_format\":3,\"story_schema\":2,\"content_schema\":1,\"id\":\"badmonth\",\"campaign_id\":\"badmonth-main\",\"entry\":\"main\",\"campaign\":{\"new_game\":true,\"triggers\":[{\"type\":\"position\",\"position\":\"Mall\",\"script\":\"main\",\"when_month\":13}]}}"),
                    ("lua/main.lua", "say(\"m\")"));
                // campaign.new_game 非布尔 → 整包拒绝 + 1 警告
                WriteZip(Path.Combine(modsDir, "campaign_badbool.lommod"),
                    ("manifest.json", "{\"package_format\":3,\"story_schema\":2,\"content_schema\":1,\"id\":\"badbool\",\"campaign_id\":\"badbool-main\",\"entry\":\"main\",\"campaign\":{\"new_game\":\"yes\"}}"),
                    ("lua/main.lua", "say(\"m\")"));
                // campaign.disable_official_events 非布尔 → 整包拒绝 + 1 警告（契约 §2）
                WriteZip(Path.Combine(modsDir, "campaign_baddisable.lommod"),
                    ("manifest.json", "{\"package_format\":3,\"story_schema\":2,\"content_schema\":1,\"id\":\"baddisable\",\"campaign_id\":\"baddisable-main\",\"entry\":\"main\",\"campaign\":{\"new_game\":true,\"disable_official_events\":\"yes\"}}"),
                    ("lua/main.lua", "say(\"m\")"));
                WriteZip(Path.Combine(modsDir, "campaign_fractionalaffinity.lommod"),
                    ("manifest.json", "{\"package_format\":3,\"story_schema\":2,\"content_schema\":1,\"id\":\"fractional\",\"campaign_id\":\"fractional-main\",\"entry\":\"main\",\"campaign\":{\"new_game\":true,\"triggers\":[{\"type\":\"position\",\"position\":\"Mall\",\"script\":\"main\",\"when_affinity\":{\"character\":\"brother4\",\"min\":1.5}}]}}"),
                    ("lua/main.lua", "say(\"m\")"));
                WriteZip(Path.Combine(modsDir, "campaign_overflowaffinity.lommod"),
                    ("manifest.json", "{\"package_format\":3,\"story_schema\":2,\"content_schema\":1,\"id\":\"overflow\",\"campaign_id\":\"overflow-main\",\"entry\":\"main\",\"campaign\":{\"new_game\":true,\"triggers\":[{\"type\":\"position\",\"position\":\"Mall\",\"script\":\"main\",\"when_affinity\":{\"character\":\"brother4\",\"min\":2147483648}}]}}"),
                    ("lua/main.lua", "say(\"m\")"));

                var warnings = new List<string>();
                var mods = ModLoader.ScanMods(modsDir, _ => { }, warnings.Add);
                Assert(mods.Count == 2, "应加载 2 个包，实际 " + mods.Count + "：" + string.Join(" | ", warnings));
                Assert(warnings.Count == 7, "应有 7 条警告，实际 " + warnings.Count + "：" + string.Join(" | ", warnings));

                var ok = mods[0].Id == "badtrig" ? mods[1] : mods[0];
                Assert(ok.Id == "camp", "campaign_ok 应加载，实际 " + ok.Id);
                Assert(ok.Campaign != null && ok.Campaign.NewGame, "new_game 解析错误");
                Assert(ok.Campaign.DisableOfficialEvents, "disable_official_events 解析错误（应为 true）");
                Assert(ok.Campaign.Triggers.Count == 2, "应有 2 个触发器，实际 " + ok.Campaign.Triggers.Count);
                var t0 = ok.Campaign.Triggers[0];
                Assert(t0.Position == "Center" && t0.Script == "train" && t0.WhenFlagSet == "F_A" && t0.WhenFlagClear == null,
                    "触发器 0 字段错误：" + t0.Position + "/" + t0.Script + "/" + t0.WhenFlagSet + "/" + t0.WhenFlagClear);
                Assert(t0.WhenMonth == 4, "触发器 0 when_month 应为 4，实际 " + (t0.WhenMonth == null ? "null" : t0.WhenMonth.Value.ToString()));
                Assert(t0.WhenStage == 1, "触发器 0 when_stage 应为 1");
                Assert(t0.WhenAffinity != null && t0.WhenAffinity.Character == "brother4" && t0.WhenAffinity.Min == -3,
                    "触发器 0 when_affinity 解析错误");
                // 无条件触发器的 when_month/when_stage/when_affinity 应为 null（未写字段不解析）
                var t1 = ok.Campaign.Triggers[1];
                Assert(t1.Position == "Door" && t1.Script == "gate" && t1.WhenFlagClear == "F_B" && t1.WhenFlagSet == null,
                    "触发器 1 字段错误");
                Assert(t1.WhenMonth == null && t1.WhenStage == null && t1.WhenAffinity == null,
                    "触发器 1 不应有时间/好感条件");
                Assert(ok.GetRegisteredScriptName(t0.Script) == "MOD_camp_train", "触发器脚本注册名错误");

                var badTrig = mods[0].Id == "badtrig" ? mods[0] : mods[1];
                Assert(badTrig.Campaign != null && badTrig.Campaign.Triggers.Count == 0, "坏触发器应被丢弃");
                Assert(badTrig.Campaign.NewGame, "v3 campaign.new_game 必须为 true");
                Assert(!badTrig.Campaign.DisableOfficialEvents, "未写 disable_official_events 应为 false");

                // 无 campaign 段的包 → Campaign 为 null（沿用首个目录的 demo_mod 验证过，这里直接测解析容错）
                var bare = new CampaignTrigger { Position = "Center", Script = "s" };
                var keys = new List<string> { "F_A" };
                // IsConditionMet：无条件恒真；when_flag_set 要求命中；when_flag_clear 要求不命中
                Assert(bare.IsConditionMet(null) && bare.IsConditionMet(keys), "无条件触发器应恒真");
                Assert(t0.IsConditionMet(keys), "when_flag_set 已设置应生效");
                Assert(!t0.IsConditionMet(new List<string>()), "when_flag_set 未设置不应生效");
                Assert(!t0.IsConditionMet(null), "when_flag_set 遇 null 列表不应生效");
                Assert(!t1.IsConditionMet(new List<string> { "F_B" }), "when_flag_clear 已设置不应生效");
                Assert(t1.IsConditionMet(keys) && t1.IsConditionMet(null), "when_flag_clear 未设置应生效");

                // PositionNameMap：中文枚举名 → 契约 id
                Assert(PositionNameMap.ToContractId("校場") == "Center", "校場 映射错误");
                Assert(PositionNameMap.ToContractId("正心堂") == "Mall", "正心堂 映射错误");
                Assert(PositionNameMap.ToContractId("神秘房子") == "Secret", "神秘房子 映射错误");
                Assert(PositionNameMap.ToContractId("無") == null, "無 不应有映射");
                Assert(PositionNameMap.ToContractId("不存在的") == null && PositionNameMap.ToContractId(null) == null, "未知名应返回 null");

                Console.WriteLine("--- campaign 警告（预期 7 条） ---");
                warnings.ForEach(Console.WriteLine);
            }
            finally
            {
                Directory.Delete(modsDir, recursive: true);
            }
        }

        private static void TestArchiveLimits()
        {
            string modsDir = Path.Combine(Path.GetTempPath(), "lommod_limits_" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(modsDir);
            try
            {
                string hugeText = Path.Combine(modsDir, "huge_text.lommod");
                string largeLua = "return nil --" + new string(' ', 4 * 1024 * 1024);
                WriteZip(hugeText,
                    ("manifest.json", "{\"format\":3,\"package_format\":3,\"story_schema\":2,\"content_schema\":1,\"id\":\"huge\",\"campaign_id\":\"huge\",\"entry\":\"main\",\"campaign\":{\"new_game\":true}}"),
                    ("story/main.json", "{\"id\":\"main\"}"), ("lua/main.lua", largeLua));
                RefreshV3Integrity(hugeText);

                string deepJson = Path.Combine(modsDir, "deep_json.lommod");
                string nested = new string('[', 129) + "0" + new string(']', 129);
                WriteZip(deepJson,
                    ("manifest.json", "{\"format\":1,\"id\":\"deep\",\"entry\":\"main\",\"extra\":" + nested + "}"),
                    ("lua/main.lua", "say(\"m\")"));

                var warnings = new List<string>();
                var mods = ModLoader.ScanMods(modsDir, _ => { }, warnings.Add);
                Assert(mods.Count == 1 && mods[0].LuaScripts["main"] == largeLua, "应完整读取大文本条目");
                Assert(warnings.Count == 1, "嵌套过深应产生一条警告：" + string.Join(" | ", warnings));
                Assert(warnings.Any(x => x.Contains("JSON 嵌套层数超过")), "应报告 JSON 嵌套上限");
            }
            finally
            {
                Directory.Delete(modsDir, recursive: true);
            }
        }

        /// <summary>
        /// ZIP 路径规则必须在读取 manifest/Lua 前 fail closed，且不依赖宿主文件系统是否
        /// 区分大小写。每个异常包同时包含可加载的 manifest/Lua，确保拒载原因来自包结构。
        /// </summary>
        private static void TestArchivePathValidation()
        {
            string modsDir = Path.Combine(Path.GetTempPath(), "lommod_paths_" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(modsDir);
            try
            {
                string manifest = "{\"format\":1,\"id\":\"path_test\",\"entry\":\"main\"}";
                string lua = "say(\"ok\")";
                WriteZip(Path.Combine(modsDir, "traversal.lommod"),
                    ("manifest.json", manifest), ("lua/main.lua", lua), ("../outside.txt", "x"));
                WriteZip(Path.Combine(modsDir, "absolute.lommod"),
                    ("manifest.json", manifest), ("lua/main.lua", lua), ("C:/outside.txt", "x"));
                WriteZip(Path.Combine(modsDir, "duplicate.lommod"),
                    ("manifest.json", manifest), ("lua/main.lua", lua), ("lua/main.lua", lua));
                WriteZip(Path.Combine(modsDir, "case_collision.lommod"),
                    ("manifest.json", manifest), ("lua/main.lua", lua), ("LUA/MAIN.LUA", lua));
                WriteZip(Path.Combine(modsDir, "file_directory_collision.lommod"),
                    ("manifest.json", manifest), ("lua/main.lua", lua),
                    ("assets", "not a directory"), ("assets/picture.png", "x"));

                var warnings = new List<string>();
                var mods = ModLoader.ScanMods(modsDir, _ => { }, warnings.Add);
                Assert(mods.Count == 0, "路径穿越、绝对路径、重复、大小写冲突及文件/目录冲突包都必须拒载");
                Assert(warnings.Count == 5, "五种异常 ZIP 应各产生一条拒载警告：" + string.Join(" | ", warnings));
                Assert(warnings.Any(x => x.Contains("不安全") || x.Contains("绝对路径")), "应报告路径穿越/绝对路径");
                Assert(warnings.Any(x => x.Contains("重复路径")), "应报告精确重复路径");
                Assert(warnings.Any(x => x.Contains("大小写冲突")), "应报告大小写冲突路径");
                Assert(warnings.Any(x => x.Contains("文件和目录")), "应报告文件/目录前缀冲突");
            }
            finally
            {
                Directory.Delete(modsDir, recursive: true);
            }
        }

        /// <summary>新包把每份 Story 原始字节与对应生成 Lua 绑定；替换任一侧或漏记脚本均拒载。</summary>
        private static void TestStoryLuaIntegrity()
        {
            string modsDir = Path.Combine(Path.GetTempPath(), "lommod_story_lua_" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(modsDir);
            try
            {
                const string manifest = "{\"format\":3,\"package_format\":3,\"story_schema\":2,\"content_schema\":1,\"id\":\"integrity\",\"campaign_id\":\"integrity-campaign\",\"entry\":\"main\",\"campaign\":{\"new_game\":true}}";
                const string story = "{\"id\":\"main\",\"start\":\"end\",\"nodes\":[{\"id\":\"end\",\"type\":\"end\"}]}";
                const string lua = "return mod_end()";
                string valid = Path.Combine(modsDir, "valid.lommod");
                WriteV3Zip(valid, ("manifest.json", manifest),
                    ("story/main.json", story), ("lua/main.lua", lua));

                string tamperedStory = Path.Combine(modsDir, "tampered_story.lommod");
                File.Copy(valid, tamperedStory);
                ReplaceTextEntry(tamperedStory, "story/main.json", story + " ");
                RefreshPackageContentOnly(tamperedStory);

                string tamperedLua = Path.Combine(modsDir, "tampered_lua.lommod");
                File.Copy(valid, tamperedLua);
                ReplaceTextEntry(tamperedLua, "lua/main.lua", lua + " -- replaced");
                RefreshPackageContentOnly(tamperedLua);

                string missingRow = Path.Combine(modsDir, "missing_row.lommod");
                WriteV3Zip(missingRow,
                    ("manifest.json", manifest.Replace("integrity-campaign", "missing-row-campaign").Replace("\"integrity\"", "\"missing_row\"")),
                    ("story/main.json", story), ("story/extra.json", story.Replace("main", "extra")),
                    ("lua/main.lua", lua), ("lua/extra.lua", lua));
                string mainOnlyRecord = "algorithm=" + ModLoader.StoryLuaHashAlgorithm + "\n"
                    + "story/main.json\t" + ComputeSha256(story)
                    + "\tlua/main.lua\t" + ComputeSha256(lua) + "\n";
                ReplaceTextEntry(missingRow, ModLoader.StoryLuaHashEntry, mainOnlyRecord);
                RefreshPackageContentOnly(missingRow);

                WriteZip(Path.Combine(modsDir, "v2_legacy.lommod"),
                    ("manifest.json", "{\"format\":2,\"package_format\":2,\"story_schema\":1,\"content_schema\":1,\"id\":\"v2_missing\",\"entry\":\"main\"}"),
                    ("story/main.json", story), ("lua/main.lua", lua));

                var warnings = new List<string>();
                var mods = ModLoader.ScanMods(modsDir, _ => { }, warnings.Add);
                Assert(mods.Count == 1 && mods[0].Id == "integrity",
                    "只有完整且未篡改的 v3 包应加载");
                Assert(warnings.Count == 4,
                    "三种 Story/Lua 篡改及旧 v2 包应各产生一条警告：" + string.Join(" | ", warnings));
                Assert(warnings.Count(x => x.Contains("Story/Lua")
                        || x.Contains("story-lua.sha256")) == 3,
                    "三种内容替换必须由 Story/Lua 绑定明确拒绝");
                Assert(warnings.Any(x => x.Contains("package_format")),
                    "旧 v2 包必须给出版本拒绝提示");
            }
            finally
            {
                Directory.Delete(modsDir, recursive: true);
            }
        }

        private static void TestManifestIdentifiers()
        {
            string modsDir = Path.Combine(Path.GetTempPath(), "lommod_ids_" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(modsDir);
            try
            {
                WriteZip(Path.Combine(modsDir, "bad_id.lommod"),
                    ("manifest.json", "{\"format\":1,\"id\":\"Official/../fake\",\"entry\":\"main\"}"),
                    ("lua/main.lua", "say(\"x\")"));
                WriteZip(Path.Combine(modsDir, "bad_entry.lommod"),
                    ("manifest.json", "{\"format\":1,\"id\":\"safe_id\",\"entry\":\"../main\"}"),
                    ("lua/main.lua", "say(\"x\")"));
                WriteZip(Path.Combine(modsDir, "bad_script.lommod"),
                    ("manifest.json", "{\"format\":1,\"id\":\"safe_id2\",\"entry\":\"main\"}"),
                    ("lua/main.lua", "say(\"x\")"),
                    ("lua/bad name.lua", "say(\"y\")"));

                var warnings = new List<string>();
                var mods = ModLoader.ScanMods(modsDir, _ => { }, warnings.Add);
                Assert(mods.Count == 0, "运行时必须拒绝绕过编译器的非法 id/entry/script id");
                Assert(warnings.Count == 3, "三个非法标识包应各报告一次：" + string.Join(" | ", warnings));
            }
            finally
            {
                Directory.Delete(modsDir, recursive: true);
            }
        }

        private static void TestSharedMedia()
        {
            string dir = Directory.CreateDirectory(Path.Combine(Path.GetTempPath(), "lom_shared_" + Guid.NewGuid().ToString("N"))).FullName;
            try
            {
                string path = Path.Combine(dir, "shared.lommod");
                var large = new List<(string name, string content)> {
                    ("manifest.json", "{\"format\":3,\"package_format\":3,\"story_schema\":2,\"content_schema\":1,\"id\":\"sharing\",\"campaign_id\":\"sharing-campaign\",\"entry\":\"main\",\"min_host_version\":\"1.8.5\",\"campaign\":{\"new_game\":true}}"),
                    ("lua/main.lua", "say(\"one\")"),
                    ("assets/user/image/demo.a/a.png", "image")
                };
                for (int i = 0; i < 2500; ++i) large.Add(("assets/probe" + i + ".png", "image"));
                string map = "[" + string.Join(",", Enumerable.Range(0, 16000).Select(i =>
                    "[\"assets/user/image/demo.b/alias" + i + ".png\",\"assets/user/image/demo.a/a.png\"]")) + "]";
                Assert(map.Length > 1024 * 1024, "共享索引测试未覆盖旧容量限制");
                large.Add(("asset-aliases.json", map));
                WriteV3Zip(path, large.ToArray());
                var diagnostics = new List<string>();
                var loaded = ModLoader.ScanMods(dir, _ => { }, diagnostics.Add);
                Assert(loaded.Count == 1 && loaded[0].Assets.ContainsKey("assets/user/image/demo.b/alias15999.png"), string.Join("\n", diagnostics));
                File.Delete(path);
                foreach (string source in new [] { "assets/user/image/demo.a/a.png", "lua/main.lua", "assets/user/image/demo.b/b.png" })
                {
                    WriteV3Zip(path,
                        ("manifest.json", "{\"format\":3,\"package_format\":3,\"story_schema\":2,\"content_schema\":1,\"id\":\"sharing\",\"campaign_id\":\"sharing-campaign\",\"entry\":\"main\",\"min_host_version\":\"1.8.5\",\"campaign\":{\"new_game\":true}}"),
                        ("lua/main.lua", "say(\"one\")"),
                        ("assets/user/image/demo.a/a.png", "image"),
                        ("assets/user/image/demo.b/content.json", "{\"schema\":1,\"id\":\"demo.b\",\"type\":\"image\",\"name\":\"B\",\"files\":{\"main\":\"b.png\"}}"),
                        ("asset-aliases.json", "[[\"assets/user/image/demo.b/b.png\",\"" + source + "\"]]"));
                    var warnings = new List<string>();
                    var mods = ModLoader.ScanMods(dir, _ => { }, warnings.Add);
                    if (source.EndsWith("/a.png"))
                    {
                        Assert(mods.Count == 1 && mods[0].UserContents.ContainsKey("demo.b"), string.Join("\n", warnings));
                        Assert(ReferenceEquals(mods[0].UserContents["demo.b"].Bytes, mods[0].Assets[source]), "未共享图片");
                    }
                    else Assert(mods.Count == 0, "允许了非法共享素材来源 " + source);
                    File.Delete(path);
                }
            }
            finally { Directory.Delete(dir, true); }
        }

        private static void TestPackageFingerprint()
        {
            string modsDir = Path.Combine(Path.GetTempPath(), "lommod_sha_" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(modsDir);
            try
            {
                string first = Path.Combine(modsDir, "a.lommod");
                WriteV3Zip(first,
                    ("manifest.json", "{\"format\":3,\"package_format\":3,\"story_schema\":2,\"content_schema\":1,\"id\":\"sha_a\",\"campaign_id\":\"sha-a-campaign\",\"name\":\"A\",\"entry\":\"main\",\"official\":true,\"verified\":true,\"sha256\":\"FAKE\",\"campaign\":{\"new_game\":true}}"),
                    ("lua/main.lua", "say(\"one\")"));
                string copied = Path.Combine(modsDir, "b.lommod");
                File.Copy(first, copied);
                string changed = Path.Combine(modsDir, "c.lommod");
                WriteV3Zip(changed,
                    ("manifest.json", "{\"format\":3,\"package_format\":3,\"story_schema\":2,\"content_schema\":1,\"id\":\"sha_c\",\"campaign_id\":\"sha-c-campaign\",\"name\":\"C\",\"entry\":\"main\",\"campaign\":{\"new_game\":true}}"),
                    ("lua/main.lua", "say(\"two\")"));

                var warnings = new List<string>();
                var mods = ModRegistry.Rebuild(ModLoader.ScanMods(modsDir, _ => { }, warnings.Add), warnings.Add);
                Assert(mods.Count == 2, "重复 campaign_id 的逐字节副本必须拒绝");
                ModPackage a = mods.First(x => x.Id == "sha_a");
                ModPackage c = mods.First(x => x.Id == "sha_c");
                Assert(ComputeFileSha256(first) == ComputeFileSha256(copied),
                    "逐字节复制或改文件名不能改变内容指纹");
                Assert(warnings.Any(x => x.Contains("campaign_id") && x.Contains("冲突")),
                    "重复 campaign_id 必须明确告警并拒载后一个包");
                Assert(a.PackageFingerprint != c.PackageFingerprint, "包内容改变后指纹必须改变");
                Assert(a.PackageFingerprint == ComputeFileSha256(first), "Host 指纹应与独立 SHA-256 计算一致");
                Assert(a.PackageFingerprint != "FAKE", "manifest 自报 official/verified/sha256 不得覆盖 Host 指纹");
            }
            finally
            {
                Directory.Delete(modsDir, recursive: true);
            }
        }

        /// <summary>1x1 透明 PNG（契约 §3.1 结局卡背景图冒烟：读入字节逐位对比）。</summary>
        private const string PngBase64 =
            "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

        /// <summary>按契约 §1/§2/§A/§3.1 造一个完整好包（含 story/ 源文件，运行时应忽略它）。</summary>
        private static void WriteGoodPackage(string path)
        {
            WriteZip(path,
                ("manifest.json", "{\"format\":3,\"package_format\":3,\"story_schema\":2,\"content_schema\":1,\"id\":\"demo_mod\",\"campaign_id\":\"demo-campaign\",\"name\":\"示例 Mod\",\"version\":\"1.0.1\",\"author\":\"somebody\",\"description\":\"一句话简介\",\"entry\":\"main\",\"min_host_version\":\"0.5.0\",\"tested_host_version\":\"1.0.1\",\"tested_game_version\":\"1.2.3\",\"campaign\":{\"new_game\":true}}"),
                ("story/main.json", "{\"id\":\"main\"}"),
                ("story/extra.json", "{\"id\":\"extra\"}"),
                ("lua/main.lua", "local function node_n1() say(\"你好\") end\nreturn node_n1()"),
                ("lua/extra.lua", "say(\"extra\")"),
                ("texts.json", "{\"MOD_demo_mod_main_n1\": \"你好\", \"MOD_demo_mod_main_n2\": \"第二句\\\"带引号\\\"\"}"));
            // 二进制条目分别覆盖图片和非图片的加载规则。
            AppendBinaryEntries(path,
                ("assets/ending.png", Convert.FromBase64String(PngBase64)),
                ("assets/huge.png", new byte[9 * 1024 * 1024]),
                ("assets/bgm.ogg", new byte[] { 1, 2, 3, 4 }));
            RefreshV3Integrity(path);
        }

        private static void TestPreviewPackagePrecedence()
        {
            string modsDir = Path.Combine(Path.GetTempPath(), "lommod_preview_precedence_"
                + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(modsDir);
            try
            {
                const string manifest = "{\"format\":3,\"package_format\":3,\"story_schema\":2,"
                    + "\"content_schema\":1,\"id\":\"lom_modkit_preview\","
                    + "\"campaign_id\":\"lom_modkit_preview\",\"entry\":\"main\","
                    + "\"campaign\":{\"new_game\":true}}";
                string legacy = Path.Combine(modsDir, "lom_modkit_preview.lommod");
                string preferred = Path.Combine(modsDir, "__lom_modkit_preview.lommod");
                WriteV3Zip(legacy,
                    ("manifest.json", manifest),
                    ("lua/main.lua", "-- legacy preview\ncombat_start({ character = 'artist1' })"));
                WriteV3Zip(preferred,
                    ("manifest.json", manifest),
                    ("lua/main.lua", "-- current preview\ncombat_start({ character = 'user:test.weiyuan', strength = 100 })"));

                var warnings = new List<string>();
                List<ModPackage> mods = ModLoader.ScanMods(modsDir, _ => { }, warnings.Add);
                Assert(mods.Count == 1, "新旧试玩包并存时只能加载正式试玩包");
                Assert(string.Equals(Path.GetFileName(mods[0].PackagePath),
                    "__lom_modkit_preview.lommod", StringComparison.OrdinalIgnoreCase),
                    "试玩包优先级不能由目录枚举顺序决定");
                Assert(mods[0].LuaScripts["main"].Contains("strength = 100"),
                    "必须执行当前试玩包而不是旧残留内容");
                Assert(warnings.Count == 1 && warnings[0].Contains("忽略旧预览残留"),
                    "忽略旧试玩包必须给出可诊断告警：" + string.Join(" | ", warnings));

                var reused = ModLoader.ScanMods(modsDir, null, null, previousPackages: mods);
                Assert(ReferenceEquals(reused[0], mods[0]), "同字节的已验证包不应重新解析");
                DateTime timestamp = File.GetLastWriteTimeUtc(preferred);
                WriteV3Zip(preferred,
                    ("manifest.json", manifest),
                    ("lua/main.lua", "-- current preview\ncombat_start({ character = 'user:test.weiyuan', strength = 125 })"));
                File.SetLastWriteTimeUtc(preferred, timestamp);
                var rescanned = ModLoader.ScanMods(modsDir, null, null, previousPackages: reused);
                Assert(rescanned.Count == 1 && !ReferenceEquals(rescanned[0], reused[0])
                    && rescanned[0].LuaScripts["main"].Contains("strength = 125"),
                    "时间未变但内容改变的试玩包必须重新验证和读取");
            }
            finally
            {
                Directory.Delete(modsDir, recursive: true);
            }
        }

        private static void TestCompatibilityBeforePackagePrecedence()
        {
            string modsDir = Path.Combine(Path.GetTempPath(), "lommod_compatible_precedence_"
                + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(modsDir);
            try
            {
                const string manifest = "{\"format\":3,\"package_format\":3,\"story_schema\":2,"
                    + "\"content_schema\":1,\"id\":\"compatible\",\"campaign_id\":\"shared\","
                    + "\"entry\":\"main\",\"min_host_version\":\"1.1.3\","
                    + "\"tested_host_version\":\"1.1.3\",\"campaign\":{\"new_game\":true}}";
                Func<ModPackage, bool> accept = package =>
                    RuntimeCompatibility.Evaluate(package, "1.1.3", "release_1.0.6001.0").IsCompatible;
                string incompatible = Path.Combine(modsDir, "a-incompatible.lommod");
                string compatible = Path.Combine(modsDir, "z-compatible.lommod");
                WriteV3Zip(incompatible,
                    ("manifest.json", manifest.Replace("\"compatible\"", "\"future\"")
                        .Replace("1.1.3", "9.0.0")), ("lua/main.lua", "-- incompatible"));
                WriteV3Zip(compatible,
                    ("manifest.json", manifest), ("lua/main.lua", "-- compatible"));

                var warnings = new List<string>();
                var mods = ModLoader.ScanMods(modsDir, _ => { }, warnings.Add, accept);
                Assert(mods.Count == 1 && mods[0].Id == "compatible",
                    "排序靠前的不兼容包不能占用 campaign_id 并挡住兼容包");
                Assert(warnings.Count == 0, "不兼容包不能造成虚假的 campaign_id 冲突");
                File.Move(incompatible, Path.Combine(modsDir, "zz-incompatible.lommod"));
                mods = ModLoader.ScanMods(modsDir, _ => { }, warnings.Add, accept);
                Assert(mods.Count == 1 && mods[0].Id == "compatible",
                    "兼容包的选择不能依赖不兼容包的文件名排序");

                string previewDir = Path.Combine(modsDir, "preview");
                Directory.CreateDirectory(previewDir);
                string previewManifest = manifest.Replace("\"compatible\"", "\"lom_modkit_preview\"")
                    .Replace("\"shared\"", "\"lom_modkit_preview\"");
                WriteV3Zip(Path.Combine(previewDir, "__lom_modkit_preview.lommod"),
                    ("manifest.json", previewManifest.Replace("1.1.3", "9.0.0")),
                    ("lua/main.lua", "-- incompatible preferred preview"));
                WriteV3Zip(Path.Combine(previewDir, "lom_modkit_preview.lommod"),
                    ("manifest.json", previewManifest), ("lua/main.lua", "-- compatible legacy preview"));
                mods = ModLoader.ScanMods(previewDir, _ => { }, warnings.Add, accept);
                Assert(mods.Count == 1 && Path.GetFileName(mods[0].PackagePath) == "lom_modkit_preview.lommod",
                    "不兼容的正式试玩包不能使仍兼容的旧试玩包消失");
            }
            finally
            {
                Directory.Delete(modsDir, recursive: true);
            }
        }

        private static void TestAtomicPackageIdentitySelection()
        {
            var first = new ModPackage { Id = "first", CampaignId = "claimed", Entry = "main" };
            first.LuaScripts["main"] = "-- first";
            var rejected = new ModPackage { Id = "first", CampaignId = "available", Entry = "main" };
            rejected.LuaScripts["main"] = "-- duplicate id";
            var later = new ModPackage { Id = "later", CampaignId = "available", Entry = "main" };
            later.LuaScripts["main"] = "-- later";
            var warnings = new List<string>();
            var loaded = ModRegistry.Rebuild(new[] { first, rejected, later }, warnings.Add);
            Assert(loaded.Count == 2 && loaded.Contains(later) && ModRegistry.IsPackageFullyRegistered(later),
                "重复 mod id 被拒绝后，不能继续占用其 campaign_id 并阻挡正常包");

            var candidate = ModRegistry.Prepare(new[] { rejected, later });
            Assert(candidate.Packages.Count == 1 && candidate.Packages[0] == rejected
                && ModRegistry.IsPackageFullyRegistered(first) && ModRegistry.IsPackageFullyRegistered(later)
                && !ModRegistry.IsPackageFullyRegistered(rejected),
                "准备新试玩包时须先处理冲突，保留当前演出的注册表直到请求通过校验");
            candidate.Install();
            Assert(ModRegistry.IsPackageFullyRegistered(rejected) && !ModRegistry.IsPackageFullyRegistered(first)
                && !ModRegistry.IsPackageFullyRegistered(later), "切换后只允许使用本次已确认的包");

            first.Id = "a_b";
            first.Entry = "c";
            first.LuaScripts.Clear(); first.LuaScripts["c"] = "-- first";
            rejected.Id = "a";
            rejected.Entry = "b_c";
            rejected.LuaScripts.Clear(); rejected.LuaScripts["b_c"] = "-- same registered name";
            loaded = ModRegistry.Rebuild(new[] { first, rejected, later }, warnings.Add);
            Assert(loaded.Count == 2 && loaded.Contains(later) && ModRegistry.IsPackageFullyRegistered(later),
                "注册名冲突被拒绝后，不能继续占用其 campaign_id");

            rejected.Id = later.Id;
            rejected.Entry = "main";
            rejected.CampaignId = first.CampaignId;
            rejected.LuaScripts.Clear(); rejected.LuaScripts["main"] = "-- duplicate campaign";
            loaded = ModRegistry.Rebuild(new[] { first, rejected, later }, warnings.Add);
            Assert(loaded.Count == 2 && loaded.Contains(later) && ModRegistry.IsPackageFullyRegistered(later),
                "campaign_id 冲突被拒绝后，不能继续占用其 mod id 或注册名");
        }

        private static void TestCombatBackgroundAddressPolicy()
        {
            string spriteName;
            Assert(CombatBackgroundAddressPolicy.TryGetCombatSpriteName(
                "combat:back_combat_backmountain_1", out spriteName)
                && spriteName == "back_combat_backmountain_1",
                "决斗专用背景必须保留精确 Sprite 名称供原版引用查找");
            foreach (string key in new[] { null, "", "center", "combat:", "Combat:back_combat_backmountain_1" })
                Assert(!CombatBackgroundAddressPolicy.TryGetCombatSpriteName(key, out spriteName)
                    && spriteName == null,
                    "旧背景与不完整的新背景标识不能误入专用 Sprite 查找");
            Assert(CombatBackgroundAddressPolicy.IsOfficialImageAddress(
                "Assets/__Project/Images/Background/screen_section_001_center2.jpg"),
                "官方背景映射中的 JPG 必须允许");
            Assert(CombatBackgroundAddressPolicy.IsOfficialImageAddress(
                "Assets/__Project/Images/Background/screen_alchemy.PNG"),
                "官方 PNG 扩展名应大小写无关");
            Assert(!CombatBackgroundAddressPolicy.IsOfficialImageAddress(
                "Assets/__Project/Images_Evil/Background/x.png"),
                "相似但越界的目录前缀不得通过");
            Assert(!CombatBackgroundAddressPolicy.IsOfficialImageAddress(
                "Assets/__Project/Images/Background/x.asset"),
                "非图片 Addressables 地址不得通过");
        }

        private static void TestCombatSpriteLayoutPolicy()
        {
            Assert(CombatSpriteLayoutPolicy.FitScale(4f, 8f, 2f, 2f) == 2f,
                "应取宽高限制中更紧的缩放");
            Assert(CombatSpriteLayoutPolicy.FitScale(0f, 8f, 2f, 2f) == 0f,
                "无效占位尺寸不得缩放");
            Assert(CombatSpriteLayoutPolicy.AlignCenterX(10f, 7f) == 3f,
                "水平应对齐占位中心");
            Assert(CombatSpriteLayoutPolicy.AlignCenterY(10f, 4f) == 6f,
                "无独立四帧时必须叠到官方待机中心，不得贴底");
            Assert(CombatSpriteLayoutPolicy.SharedIdleIndex(new[] { true, true, true }) == 0
                    && CombatSpriteLayoutPolicy.SharedIdleIndex(new[] { false, true }) == 1,
                "无独立战斗动画时所有状态必须共用 idle 占位，避免切攻击上移");
            Assert(CombatStatDisplayPolicy.SliderMax == 100,
                "决斗详情滑条必须按 CombatStat 的 100 上限显示，不能用玩家 GameStat.Max=50");
        }

        private static void TestCombatRadarPolicy()
        {
            Assert(CombatStatDisplayPolicy.ExtendDuelRadarAxis(80, 0.02f) == 0.02f
                    && CombatStatDisplayPolicy.ExtendDuelRadarAxis(150, 0.5f) == 0.5f
                    && CombatStatDisplayPolicy.ExtendDuelRadarAxis(200, 1f) == 1f,
                "普通外层能力值沿用原版半径和最小显示值");
            Assert(CombatStatDisplayPolicy.ExtendDuelRadarAxis(250, 1f) == 1.5f
                    && CombatStatDisplayPolicy.ExtendDuelRadarAxis(400, 1f) == 3f,
                "超过 200 后依旧每 100 点延伸一个半径");
        }

        private static void TestCombatVitalPolicy()
        {
            Assert(CombatVitalPolicy.AddHealthBaseBonus(280, 120) == 400,
                "赵活额外基础血量必须累加在原版体力/被动换算结果上");
            Assert(CombatVitalPolicy.AddHealthBaseBonus(int.MaxValue, 1) == int.MaxValue,
                "赵活生命上限相加不得发生整数溢出");
        }

        /// <summary>往已存在的 zip 追加二进制条目（Assets 图片测试用）。</summary>
        private static void AppendBinaryEntries(string path, params (string name, byte[] data)[] entries)
        {
            using (var stream = File.Open(path, FileMode.Open))
            using (var zip = new ZipArchive(stream, ZipArchiveMode.Update))
            {
                foreach (var (name, data) in entries)
                {
                    var entry = zip.CreateEntry(name);
                    using (var writer = entry.Open())
                        writer.Write(data, 0, data.Length);
                }
            }
        }

        private static void WriteZip(string path, params (string name, string content)[] entries)
        {
            using (var stream = File.Create(path))
            using (var zip = new ZipArchive(stream, ZipArchiveMode.Create))
            {
                foreach (var (name, content) in entries)
                {
                    var entry = zip.CreateEntry(name);
                    using (var writer = new StreamWriter(entry.Open(), new UTF8Encoding(false)))
                        writer.Write(content);
                }
            }
        }

        /// <summary>
        /// 为应当成功加载的 fixture 补齐 v3 的 Story/Lua 与全包完整性记录。
        /// 调用者必须显式提供 v3 manifest；测试不会把旧清单静默升级。
        /// </summary>
        private static void WriteV3Zip(
            string path, params (string name, string content)[] entries)
        {
            WriteZip(path, entries);
            RefreshV3Integrity(path);
        }

        private static void RefreshV3Integrity(string path)
        {
            using (var stream = File.Open(path, FileMode.Open, FileAccess.ReadWrite))
            using (var zip = new ZipArchive(stream, ZipArchiveMode.Update))
            {
                ZipArchiveEntry oldStoryRecord = zip.GetEntry(ModLoader.StoryLuaHashEntry);
                if (oldStoryRecord != null) oldStoryRecord.Delete();
                ZipArchiveEntry oldPackageRecord = zip.GetEntry(ModLoader.PackageContentHashEntry);
                if (oldPackageRecord != null) oldPackageRecord.Delete();

                var luaNames = zip.Entries
                    .Where(entry => entry.Name.Length != 0
                        && entry.FullName.StartsWith("lua/", StringComparison.Ordinal)
                        && entry.FullName.EndsWith(".lua", StringComparison.Ordinal)
                        && entry.FullName.Substring(4).Split('/').Length <= 2)
                    .Select(entry => entry.FullName)
                    .OrderBy(name => name, StringComparer.Ordinal)
                    .ToList();
                foreach (string luaName in luaNames)
                {
                    string storyId = Path.GetFileNameWithoutExtension(luaName);
                    string storyName = "story/" + storyId + ".json";
                    if (zip.GetEntry(storyName) == null)
                    {
                        ZipArchiveEntry story = zip.CreateEntry(storyName);
                        using (var writer = new StreamWriter(
                            story.Open(), new UTF8Encoding(false)))
                            writer.Write("{\"id\":\"" + storyId + "\"}");
                    }
                }

                var storyRecord = new StringBuilder(
                    "algorithm=" + ModLoader.StoryLuaHashAlgorithm + "\n");
                foreach (string luaName in luaNames)
                {
                    string storyName = "story/" + Path.GetFileNameWithoutExtension(luaName) + ".json";
                    storyRecord.Append(storyName).Append('\t')
                        .Append(HashZipEntry(zip.GetEntry(storyName))).Append('\t')
                        .Append(luaName).Append('\t')
                        .Append(HashZipEntry(zip.GetEntry(luaName))).Append('\n');
                }
                ZipArchiveEntry storyRecordEntry = zip.CreateEntry(ModLoader.StoryLuaHashEntry);
                using (var writer = new StreamWriter(
                    storyRecordEntry.Open(), new UTF8Encoding(false)))
                    writer.Write(storyRecord.ToString());
            }
            // ZipArchiveEntry.Length 在同一 Update 会话写过条目后不可用；关闭并
            // 重开，确保包内容哈希严格覆盖已经落盘的最终条目字节。
            using (var stream = File.Open(path, FileMode.Open, FileAccess.ReadWrite))
            using (var zip = new ZipArchive(stream, ZipArchiveMode.Update))
            {
                string packageHash = ComputePackageContentSha256(zip);
                ZipArchiveEntry packageRecordEntry = zip.CreateEntry(ModLoader.PackageContentHashEntry);
                using (var writer = new StreamWriter(
                    packageRecordEntry.Open(), new UTF8Encoding(false)))
                    writer.Write("algorithm=" + ModLoader.PackageContentHashAlgorithm
                        + "\nsha256=" + packageHash + "\n");
            }
        }

        private static void ReplaceTextEntry(string path, string name, string content)
        {
            using (var stream = File.Open(path, FileMode.Open, FileAccess.ReadWrite))
            using (var zip = new ZipArchive(stream, ZipArchiveMode.Update))
            {
                ZipArchiveEntry old = zip.GetEntry(name);
                if (old == null) throw new InvalidOperationException("fixture 缺少条目 " + name);
                old.Delete();
                ZipArchiveEntry replacement = zip.CreateEntry(name);
                using (var writer = new StreamWriter(
                    replacement.Open(), new UTF8Encoding(false)))
                    writer.Write(content);
            }
        }

        private static void RefreshPackageContentOnly(string path)
        {
            using (var stream = File.Open(path, FileMode.Open, FileAccess.ReadWrite))
            using (var zip = new ZipArchive(stream, ZipArchiveMode.Update))
            {
                ZipArchiveEntry old = zip.GetEntry(ModLoader.PackageContentHashEntry);
                if (old != null) old.Delete();
            }
            using (var stream = File.Open(path, FileMode.Open, FileAccess.ReadWrite))
            using (var zip = new ZipArchive(stream, ZipArchiveMode.Update))
            {
                string packageHash = ComputePackageContentSha256(zip);
                ZipArchiveEntry record = zip.CreateEntry(ModLoader.PackageContentHashEntry);
                using (var writer = new StreamWriter(record.Open(), new UTF8Encoding(false)))
                    writer.Write("algorithm=" + ModLoader.PackageContentHashAlgorithm
                        + "\nsha256=" + packageHash + "\n");
            }
        }

        private static string HashZipEntry(ZipArchiveEntry entry)
        {
            using (var sha = SHA256.Create())
            using (var input = entry.Open())
                return string.Concat(sha.ComputeHash(input).Select(b => b.ToString("X2")));
        }

        private static string ComputePackageContentSha256(ZipArchive zip)
        {
            using (var sha = SHA256.Create())
            {
                foreach (ZipArchiveEntry entry in zip.Entries
                    .Where(item => item.Name.Length != 0
                        && item.FullName != ModLoader.PackageContentHashEntry)
                    .OrderBy(item => item.FullName, StringComparer.Ordinal))
                {
                    byte[] name = Encoding.UTF8.GetBytes(entry.FullName);
                    Transform(sha, BigEndian((ulong)name.Length, 4));
                    Transform(sha, name);
                    Transform(sha, BigEndian((ulong)entry.Length, 8));
                    using (Stream input = entry.Open())
                    {
                        var buffer = new byte[81920];
                        int read;
                        while ((read = input.Read(buffer, 0, buffer.Length)) > 0)
                            sha.TransformBlock(buffer, 0, read, buffer, 0);
                    }
                }
                sha.TransformFinalBlock(new byte[0], 0, 0);
                return string.Concat(sha.Hash.Select(b => b.ToString("X2")));
            }
        }

        private static void TestCharacterExtensions()
        {
            string root = Path.Combine(Path.GetTempPath(), "lommod_portrait_ext_" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(root);
            try
            {
                byte[] image = Convert.FromBase64String(PngBase64);
                for (int i = 0; i < 2; i++)
                {
                    string id = "extension" + i;
                    string path = Path.Combine(root, id + ".lommod");
                    string character = "assets/user/character/demo.extra/";
                    string json = "{\"content_schema\":1,\"id\":\"demo.extra\",\"type\":\"character\",\"name\":\"新表情\",\"extends\":\"special825\",\"files\":{\"main\":\"tired.png\"},\"portraits\":{\"tired\":\"tired.png\"},\"scale\":280.5}";
                    WriteV3Zip(path,
                        ("manifest.json", "{\"format\":3,\"package_format\":3,\"story_schema\":2,\"content_schema\":1,\"id\":\"" + id + "\",\"campaign_id\":\"" + id + "-campaign\",\"entry\":\"main\",\"campaign\":{\"new_game\":true}}"),
                        ("lua/main.lua", "say(\"test\")"),
                        (character + "content.json", json));
                    AppendBinaryEntries(path, (character + "tired.png", image));
                    RefreshV3Integrity(path);
                }
                var warnings = new List<string>();
                var packages = ModLoader.ScanMods(root, _ => { }, warnings.Add);
                Assert(packages.Count == 2 && warnings.Count == 0, "同一原版人物在两个包内扩展应独立加载");
                foreach (ModPackage package in packages)
                {
                    UserContent extra = package.CharacterExtensions["special825"];
                    Assert(extra.Extends == "special825" && extra.Scale == 280.5f
                        && extra.Portraits.Count == 1 && extra.Portraits.ContainsKey("tired")
                        && !extra.Portraits.ContainsKey("normal") && extra.Files.ContainsKey("tired.png"),
                        "原版扩展应保留新增表情和小数缩放，不能隐式覆盖 normal");
                }
                Assert(!ReferenceEquals(packages[0].CharacterExtensions["special825"],
                    packages[1].CharacterExtensions["special825"]), "原版扩展资源必须按 MOD 包隔离");

                string duplicate = Path.Combine(root, "duplicate.lommod");
                File.Copy(Path.Combine(root, "extension0.lommod"), duplicate);
                using (var zip = ZipFile.Open(duplicate, ZipArchiveMode.Update))
                {
                    var entry = zip.CreateEntry("assets/user/character/demo.second/content.json");
                    using (var writer = new StreamWriter(entry.Open(), new UTF8Encoding(false)))
                        writer.Write("{\"content_schema\":1,\"id\":\"demo.second\",\"type\":\"character\",\"name\":\"重复\",\"extends\":\"special825\",\"files\":{\"main\":\"tired.png\"},\"portraits\":{\"tired\":\"tired.png\"}}");
                    var png = zip.CreateEntry("assets/user/character/demo.second/tired.png");
                    using (var stream = png.Open()) stream.Write(image, 0, image.Length);
                }
                RefreshV3Integrity(duplicate);
                warnings.Clear();
                packages = ModLoader.ScanMods(root, _ => { }, warnings.Add);
                Assert(packages.Count == 2 && warnings.Any(w => w.Contains("同一包不能提供多份人物扩展")),
                    "同包重复原版人物扩展必须明确拒绝整包，不能任意挑一份");
            }
            finally { Directory.Delete(root, recursive: true); }
        }

        /// <summary>用户内容协议与包内解析：合法加载、非法路径拒绝、Mod 间隔离。</summary>
        private static void TestUserContent()
        {
            string error;
            ContentRef parsed;
            Assert(ContentRef.IsUserRef("user:mohui.boss_theme"), "user: 前缀应识别");
            Assert(!ContentRef.IsUserRef("普通_001"), "官方 ID 不应识别为 user:");
            Assert(ContentRef.TryParse("user:mohui.boss_theme", out parsed, out error)
                && parsed.ContentId == "mohui.boss_theme"
                && parsed.Namespace == "mohui"
                && parsed.LocalId == "boss_theme",
                "合法引用解析失败：" + error);
            Assert(!ContentRef.TryParse("user:../evil", out parsed, out error) && error != null,
                "路径穿越 ID 应被拒绝");
            Assert(!ContentRef.TryParse("user:MOHUI.Boss", out parsed, out error),
                "大写 ID 应被拒绝");
            Assert(!ContentRef.TryParse("user:mohui/boss", out parsed, out error),
                "含斜杠 ID 应被拒绝");
            Assert(!ContentRef.IsSafePackageRelative("assets/user/audio/../evil/content.json"),
                "包内穿越路径应拒绝");
            Assert(!ContentRef.IsSafePackageRelative("assets/bgm.ogg"),
                "非 assets/user 路径应拒绝");
            Assert(ContentRef.IsSafePackageRelative("assets/user/audio/mohui.boss_theme/boss_theme.ogg"),
                "合法包内音频路径应接受");
            Assert(ContentRef.IsSafePackageRelative("assets/user/character/mohui.luoxue/normal.png"),
                "合法包内角色立绘路径应接受");
            Assert(ContentRef.IsSafePackageRelative("assets/user/image/mohui.moon_bg/moon.jpg"),
                "合法包内统一图片路径应接受");

            string modsDir = Path.Combine(Path.GetTempPath(), "lommod_usercontent_" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(modsDir);
            try
            {
                string contentJson =
                    "{\"schema\":1,\"content_schema\":1,\"id\":\"mohui.boss_theme\",\"type\":\"audio\",\"name\":\"决战曲\",\"audio_kind\":\"music\",\"files\":{\"main\":\"boss_theme.ogg\"},\"character\":\"user:mohui.luoxue\"}";
                string contentJsonB =
                    "{\"schema\":1,\"id\":\"mohui.boss_theme\",\"type\":\"audio\",\"name\":\"另一首\",\"audio_kind\":\"music\",\"files\":{\"main\":\"boss_theme.ogg\"}}";
                WriteV3Zip(Path.Combine(modsDir, "mod_a.lommod"),
                    ("manifest.json", "{\"format\":3,\"package_format\":3,\"story_schema\":2,\"content_schema\":1,\"id\":\"mod_a\",\"campaign_id\":\"audio-a-campaign\",\"name\":\"A\",\"version\":\"1\",\"author\":\"t\",\"description\":\"t\",\"entry\":\"main\",\"campaign\":{\"new_game\":true}}"),
                    ("lua/main.lua", "say(\"a\")"),
                    ("assets/user/audio/mohui.boss_theme/content.json", contentJson),
                    ("assets/user/talent/demo.awakening/content.json", "{\"content_schema\":1,\"id\":\"demo.awakening\",\"type\":\"talent\",\"name\":\"万木逢春\",\"description\":\"独立天赋\\n暂时没有效果\",\"files\":{\"main\":\"\"}}"));
                WriteV3Zip(Path.Combine(modsDir, "mod_b.lommod"),
                    ("manifest.json", "{\"format\":3,\"package_format\":3,\"story_schema\":2,\"content_schema\":1,\"id\":\"mod_b\",\"campaign_id\":\"audio-b-campaign\",\"name\":\"B\",\"version\":\"1\",\"author\":\"t\",\"description\":\"t\",\"entry\":\"main\",\"campaign\":{\"new_game\":true}}"),
                    ("lua/main.lua", "say(\"b\")"),
                    ("assets/user/audio/mohui.boss_theme/content.json", contentJsonB));
                AppendBinaryEntries(Path.Combine(modsDir, "mod_a.lommod"),
                    ("assets/user/audio/mohui.boss_theme/boss_theme.ogg", new byte[] { 1, 2, 3, 4 }));
                AppendBinaryEntries(Path.Combine(modsDir, "mod_b.lommod"),
                    ("assets/user/audio/mohui.boss_theme/boss_theme.ogg", new byte[] { 9, 9, 9, 9 }),
                    ("assets/user/audio/Bad.Id/content.json", Encoding.UTF8.GetBytes("{\"schema\":1,\"id\":\"Bad.Id\"}")));
                RefreshV3Integrity(Path.Combine(modsDir, "mod_a.lommod"));
                RefreshV3Integrity(Path.Combine(modsDir, "mod_b.lommod"));
                WriteZip(Path.Combine(modsDir, "invalid_path.lommod"),
                    ("manifest.json", "{\"format\":1,\"id\":\"invalid_path\",\"entry\":\"main\"}"),
                    ("lua/main.lua", "say(\"invalid\")"),
                    ("assets/user/audio/../evil/content.json", "{\"schema\":1}"));

                var warnings = new List<string>();
                var mods = ModLoader.ScanMods(modsDir, _ => { }, warnings.Add);
                Assert(mods.Count == 2, "应加载 2 个含用户音频的包，实际 " + mods.Count + "：" + string.Join(" | ", warnings));
                var a = mods[0].Id == "mod_a" ? mods[0] : mods[1];
                var b = mods[0].Id == "mod_b" ? mods[0] : mods[1];
                UserContent ca;
                UserContent cb;
                Assert(a.TryGetUserContent("mohui.boss_theme", out ca) && ca.Bytes != null && ca.Bytes[0] == 1,
                    "mod_a 应解析到自己的音频字节");
                Assert(b.TryGetUserContent("mohui.boss_theme", out cb) && cb.Bytes != null && cb.Bytes[0] == 9,
                    "mod_b 应解析到自己的音频字节（不得串用 mod_a）");
                Assert(ca.Name == "决战曲" && ca.AudioKind == "music", "mod_a metadata 解析错误");
                UserContent talent;
                Assert(a.TryGetUserContent("demo.awakening", out talent) && talent.Type == "talent"
                    && talent.Name == "万木逢春" && talent.Gameplay.Description == "独立天赋\n暂时没有效果"
                    && talent.Bytes == null && talent.Gameplay.Skill == null,
                    "自定义天赋应在没有图片或任何战斗效果时独立加载");
                Assert(!b.TryGetUserContent("demo.awakening", out talent), "自定义天赋不能串到另一个包");
                Assert(!a.Assets.ContainsKey("assets/user/audio/mohui.boss_theme/boss_theme.ogg"),
                    "用户音频不应进入图片 Assets 表");
                Assert(warnings.Exists(w => w.Contains("非法用户内容路径") || w.Contains("Bad.Id") || w.Contains("解析失败")),
                    "非法路径/非法 ID 应产生警告，实际：" + string.Join(" | ", warnings));
            }
            finally
            {
                Directory.Delete(modsDir, recursive: true);
            }

            string charDir = Path.Combine(Path.GetTempPath(), "lommod_userchar_" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(charDir);
            try
            {
                string charJson =
                    "{\"schema\":1,\"content_schema\":1,\"id\":\"mohui.luoxue\",\"type\":\"character\",\"name\":\"洛雪\",\"scale\":80,\"art_facing\":\"right\",\"portrait_reference\":\"normal\",\"portrait_layouts\":{\"happy\":{\"x\":-24.5,\"y\":-80,\"scale\":85.5}},\"files\":{\"main\":\"normal.png\"},\"portraits\":{\"normal\":\"normal.png\",\"happy\":\"happy.png\"}}";
                string imageJson =
                    "{\"schema\":1,\"content_schema\":1,\"id\":\"mohui.moon_bg\",\"type\":\"image\",\"name\":\"月夜\",\"files\":{\"main\":\"moon.jpg\"}}";
                charJson = charJson.Substring(0, charJson.Length - 1) + ",\"avatar\":\"happy.png\",\"initial_affinity\":37}";
                byte[] png = new byte[] {
                    0x89,0x50,0x4E,0x47,0x0D,0x0A,0x1A,0x0A,0x00,0x00,0x00,0x0D,0x49,0x48,0x44,0x52,
                    0x00,0x00,0x00,0x01,0x00,0x00,0x00,0x01,0x08,0x02,0x00,0x00,0x00,0x90,0x77,0x53,
                    0xDE,0x00,0x00,0x00,0x0C,0x49,0x44,0x41,0x54,0x78,0x9C,0x63,0xF8,0xCF,0xC0,
                    0x00,0x00,0x00,0x03,0x00,0x01,0x00,0x05,0xFE,0xD4,0xEF,0x00,0x00,0x00,0x00,
                    0x49,0x45,0x4E,0x44,0xAE,0x42,0x60,0x82
                };
                WriteV3Zip(Path.Combine(charDir, "mod_c.lommod"),
                    ("manifest.json", "{\"format\":3,\"package_format\":3,\"story_schema\":2,\"content_schema\":1,\"id\":\"mod_c\",\"campaign_id\":\"character-c-campaign\",\"name\":\"C\",\"version\":\"1\",\"author\":\"t\",\"description\":\"t\",\"entry\":\"main\",\"campaign\":{\"new_game\":true}}"),
                    ("lua/main.lua", "say(\"c\")"),
                    ("assets/user/character/mohui.luoxue/content.json", charJson),
                    ("assets/user/image/mohui.moon_bg/content.json", imageJson));
                AppendBinaryEntries(Path.Combine(charDir, "mod_c.lommod"),
                    ("assets/user/character/mohui.luoxue/normal.png", png),
                    ("assets/user/character/mohui.luoxue/happy.png", png),
                    ("assets/user/image/mohui.moon_bg/moon.jpg", png));
                RefreshV3Integrity(Path.Combine(charDir, "mod_c.lommod"));
                var charMods = ModLoader.ScanMods(charDir, _ => { }, _ => { });
                Assert(charMods.Count == 1, "应加载含自定义角色的包");
                UserContent ch;
                Assert(charMods[0].TryGetUserContent("mohui.luoxue", out ch)
                    && ch.Type == "character"
                    && ch.Portraits != null
                    && ch.Portraits.ContainsKey("happy")
                    && ch.AvatarFile == "happy.png" && ch.InitialAffinity == 37
                    && ch.Files != null
                    && ch.Files.ContainsKey("happy.png")
                    && ch.Scale == 80
                    && ch.ArtFacing == "right" && ch.PortraitReference == "normal"
                    && ch.PortraitLayout("happy").X == -24.5f && ch.PortraitLayout("happy").Y == -80f
                    && ch.PortraitLayout("happy").Scale == 85.5f && ch.PortraitLayout("normal").Scale == 100f,
                    "自定义角色应解析 portraits、立绘字节、体型与原图朝向");
                UserContent image;
                Assert(charMods[0].TryGetUserContent("mohui.moon_bg", out image)
                    && image.Type == "image"
                    && image.Bytes != null
                    && image.Bytes.Length == png.Length
                    && image.PackagePath == "assets/user/image/mohui.moon_bg/moon.jpg",
                    "统一图片应从当前 ModPackage 读取 metadata、路径与字节");
                Assert(object.ReferenceEquals(
                        ch.Files["normal.png"],
                        charMods[0].Assets["assets/user/character/mohui.luoxue/normal.png"])
                    && object.ReferenceEquals(
                        ch.Files["happy.png"],
                        charMods[0].Assets["assets/user/character/mohui.luoxue/happy.png"]),
                    "用户角色图片在 Assets 与 Files 间应复用同一字节数组，不能重复占用内存");
            }
            finally
            {
                Directory.Delete(charDir, recursive: true);
            }
        }

        /// <summary>
        /// 包身份会话在 Title / Free 结束；可见和隐形画面水印统一停用。
        /// </summary>
        private static void TestDisclosurePolicy()
        {
            Assert(!ModDisclosurePolicy.WatermarksEnabled && !ModDisclosurePolicy.VisibleWatermarks,
                "普通试玩与视频导出均不应建立可见或隐形画面水印，保留包身份会话");
            Assert(ModDisclosurePolicy.ShouldKeepOnScene("Story"), "Story 应保持披露");
            Assert(ModDisclosurePolicy.ShouldKeepOnScene("GameOver"), "GameOver 应保持披露");
            Assert(ModDisclosurePolicy.ShouldKeepOnScene("End"), "End 应保持披露");
            Assert(ModDisclosurePolicy.ShouldKeepOnScene("Loading"), "Loading 应保持披露");
            Assert(ModDisclosurePolicy.ShouldKeepOnScene("Battle"), "Battle 应保持披露");
            Assert(ModDisclosurePolicy.ShouldKeepOnScene(null), "未知场景应保持披露");
            Assert(ModDisclosurePolicy.ShouldKeepOnScene(""), "空场景名应保持披露");
            Assert(!ModDisclosurePolicy.ShouldKeepOnScene("Title"), "Title 应关闭披露");
            Assert(!ModDisclosurePolicy.ShouldKeepOnScene("Free"), "Free 应关闭披露");
            Assert(ModDisclosurePolicy.ShouldDeferHostDisable(true), "披露活动时必须延迟总开关禁用");
            Assert(!ModDisclosurePolicy.ShouldDeferHostDisable(false), "无披露时应立即允许禁用");
            Assert(ModDisclosurePolicy.LabelKey == "disclosure.label", "文案 key 应变");

            var previewIdentity = new ModPackage
            {
                Id = "lom_modkit_preview",
                PackagePath = Path.Combine(Path.GetTempPath(), "__lom_modkit_preview.lommod")
            };
            Assert(ModDisclosurePolicy.CanReplaceDevelopmentPreview(
                    true, true, "lom_modkit_preview", previewIdentity),
                "只有活动披露与 F5 trace 同时命中时才可更新固定试玩包身份");
            Assert(!ModDisclosurePolicy.CanReplaceDevelopmentPreview(
                    false, true, "lom_modkit_preview", previewIdentity)
                && !ModDisclosurePolicy.CanReplaceDevelopmentPreview(
                    true, false, "lom_modkit_preview", previewIdentity)
                && !ModDisclosurePolicy.CanReplaceDevelopmentPreview(
                    true, true, "other", previewIdentity),
                "缺少活动披露、F5 trace 或同一开发 id 时必须拒绝身份替换");
            previewIdentity.PackagePath = "renamed.lommod";
            Assert(!ModDisclosurePolicy.CanReplaceDevelopmentPreview(
                    true, true, "lom_modkit_preview", previewIdentity),
                "改名包不得借 F5 热重载切换活动披露身份");

            Assert(ModDisclosurePolicy.CanHotReloadDevelopmentPreview(
                    true, true, "lom_modkit_preview", "lom_modkit_preview"),
                "活动中的固定编辑器试玩会话必须允许 F5 热重载");
            Assert(!ModDisclosurePolicy.CanHotReloadDevelopmentPreview(
                    true, false, "lom_modkit_preview", "lom_modkit_preview")
                && !ModDisclosurePolicy.CanHotReloadDevelopmentPreview(
                    false, true, "lom_modkit_preview", "lom_modkit_preview")
                && !ModDisclosurePolicy.CanHotReloadDevelopmentPreview(
                    true, true, null, "lom_modkit_preview")
                && !ModDisclosurePolicy.CanHotReloadDevelopmentPreview(
                    true, true, "lom_modkit_preview", "other"),
                "可信边界残留 Trace、无披露或非固定试玩 ID 都必须按新试玩处理");

            const string fingerprint = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";
            Assert(ModDisclosurePolicy.IsValidPackageFingerprint(fingerprint), "64 位十六进制 SHA-256 应合法");
            Assert(!ModDisclosurePolicy.IsValidPackageFingerprint("abcdef")
                && !ModDisclosurePolicy.IsValidPackageFingerprint(new string('Z', 64)),
                "短指纹和非十六进制指纹必须拒绝");
            Assert(ModDisclosurePolicy.ShortFingerprint(fingerprint) == "ABCDEF0123456789",
                "界面必须显示 SHA-256 前 16 位，不能退回过短指纹");

            string dirty = "  ＜color=red＞官\r\n\t方\0\u202E\u2066\u200B  名＜/color＞  ";
            string clean = ModDisclosurePolicy.SanitizeDisplayText(dirty, 40);
            Assert(!clean.Contains('<') && !clean.Contains('>') && !clean.Any(char.IsControl)
                && !clean.Any(c => CharUnicodeInfo.GetUnicodeCategory(c) == UnicodeCategory.Format)
                && clean.IndexOf('\r') < 0 && clean.IndexOf('\n') < 0,
                "显示身份必须清除富文本尖括号、换行、控制与双向/零宽格式字符：" + clean);

            string emoji = ModDisclosurePolicy.SanitizeDisplayText("A😀B", 3);
            Assert(emoji == "A😀B", "合法 emoji 代理对必须完整保留：" + emoji);
            new UTF8Encoding(false, true).GetBytes(emoji); // 孤立代理会抛异常
            string supplementaryFormat = char.ConvertFromUtf32(0xE0001); // LANGUAGE TAG，Unicode Cf
            Assert(ModDisclosurePolicy.SanitizeDisplayText("A" + supplementaryFormat + "B", 3) == "AB",
                "辅助平面 Format 字符也必须被移除");
            string truncated = ModDisclosurePolicy.SanitizeDisplayText(new string('名', 40), 5);
            Assert(truncated == "名名名名名…", "超长显示字段应按文本元素截断并加省略号：" + truncated);

            var hostile = new ModPackage
            {
                Id = "safe_id",
                Name = "\r\n\u202E＜b＞官方续作＜/b＞",
                Author = "作者\n\u2066伪造",
                PackageFingerprint = fingerprint
            };
            Assert(ModDisclosurePolicy.SafePackageName(hostile) == "b官方续作/b",
                "名称只可作为清洗后的次要身份显示");
            Assert(ModDisclosurePolicy.SafePackageAuthor(hostile) == "作者 伪造",
                "作者自报字段必须单行并移除方向控制字符");
            hostile.Name = " \r\n ";
            Assert(ModDisclosurePolicy.SafePackageName(hostile) == "safe_id",
                "空名称必须回退到已验证的 mod id");
        }

        private static void TestDisclosureIntegrity()
        {
            const string fingerprint = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";
            Assert(DisclosureIntegrity.FixedStamp() == "MOD / UNOFFICIAL",
                "关闭可见绘制不能改变已有会话封印的固定身份载荷");
            Assert(DisclosureIntegrity.IsFixedStampIntact(),
                "固定水印摘要完整性校验失败");
            string watermark = DisclosureIntegrity.VisibleWatermarkText("ABCDEF0123456789");
            Assert(watermark.Contains("MOD / UNOFFICIAL")
                    && watermark.Contains("ABCDEF0123456789")
                    && watermark.IndexOf('\n') < 0,
                "既有身份文本编码仍应保留固定标记和包指纹");
            byte[] seal = DisclosureIntegrity.CreateSessionSeal("demo_mod", fingerprint);
            Assert(DisclosureIntegrity.VerifySessionSeal("demo_mod", fingerprint, seal),
                "原始会话身份应通过 HMAC 完整性校验");
            seal[0] ^= 0x01;
            Assert(!DisclosureIntegrity.VerifySessionSeal("demo_mod", fingerprint, seal)
                    && !DisclosureIntegrity.VerifySessionSeal("other_mod", fingerprint,
                        DisclosureIntegrity.CreateSessionSeal("demo_mod", fingerprint)),
                "篡改封印或切换 mod id 必须被拒绝");
            Assert(DisclosureIntegrity.ProtectedObjectName("dialog", fingerprint)
                    == DisclosureIntegrity.ProtectedObjectName("dialog", fingerprint)
                    && DisclosureIntegrity.ProtectedObjectName("dialog", fingerprint)
                        != DisclosureIntegrity.ProtectedObjectName("edge", fingerprint),
                "保护对象名必须按角色稳定派生且互不相同");
        }

        private static void TestProvenanceWatermarkProtocol()
        {
            const string goldenPacket = "4C4F4D5701010000720435D441F942141A10BE8AA833C8741C08EE6D";
            const string goldenHash = "720435D441F942141A10BE8AA833C874";
            byte[] encoded = ProvenanceWatermarkProtocol.Encode("demo_mod", 1);
            Assert(BitConverter.ToString(encoded).Replace("-", "") == goldenPacket,
                "水印协议 C#/Python 黄金 payload 必须一致");
            Assert(BitConverter.ToString(ProvenanceWatermarkProtocol.HashModId("demo_mod"))
                    .Replace("-", "") == goldenHash,
                "水印协议 C#/Python mod_id hash 必须一致");
            ProvenanceWatermarkProtocol.Packet packet;
            string error;
            Assert(ProvenanceWatermarkProtocol.TryDecode(encoded, out packet, out error)
                    && packet.Protocol == 1 && packet.Algorithm == 1
                    && packet.ModIdHashHex == goldenHash && packet.ChecksumValid,
                "合法水印 payload 应通过结构与 CRC-32 校验：" + error);
            byte[] bits = ProvenanceWatermarkProtocol.ToBits(encoded);
            Assert(bits.Length == 224 && bits[0] == 0 && bits[1] == 1,
                "水印 bit 序必须固定为逐字节 MSB-first");
            Assert(ProvenanceWatermarkProtocol.FromBits(bits).SequenceEqual(encoded),
                "水印 payload 与 bit 序列必须无损往返");

            byte[] corrupted = (byte[])encoded.Clone();
            corrupted[12] ^= 1;
            Assert(ProvenanceWatermarkProtocol.TryParse(corrupted, out packet, out error)
                    && packet != null && !packet.ChecksumValid,
                "结构解析应保留 CRC 失败状态供离线检测器报告");
            Assert(!ProvenanceWatermarkProtocol.TryDecode(corrupted, out packet, out error)
                    && error.Contains("CRC-32"),
                "严格解码必须拒绝 CRC 损坏 payload");
            corrupted = (byte[])encoded.Clone();
            corrupted[0] = 0;
            Assert(!ProvenanceWatermarkProtocol.TryParse(corrupted, out packet, out error)
                    && error.Contains("magic"),
                "错误 magic 必须拒绝");
            bool invalidIdRejected = false;
            try { ProvenanceWatermarkProtocol.Encode("Official.Mod", 1); }
            catch (ArgumentException) { invalidIdRejected = true; }
            Assert(invalidIdRejected, "非法 mod id 不得进入水印身份哈希");
        }

        private static void TestProvenanceWatermarkCodec()
        {
            byte[] packet = ProvenanceWatermarkProtocol.Encode("demo_mod", 1);
            byte[] encoded = ProvenanceWatermarkCodec.HammingEncode(packet);
            for (int offset = 0; offset < encoded.Length; offset += 7)
                encoded[offset + (offset / 7) % 7] ^= 1;
            int corrections;
            byte[] decoded = ProvenanceWatermarkCodec.HammingDecode(encoded, out corrections);
            Assert(decoded.SequenceEqual(packet) && corrections == 56,
                "Hamming(7,4) 必须修正每个 codeword 的单 bit 错误");

            int[] cells;
            sbyte[] polarity;
            ProvenanceWatermarkCodec.CarrierLayout(out cells, out polarity);
            Assert(cells.Length == 392 && cells.Distinct().Count() == 392
                    && cells.Take(8).SequenceEqual(new[] { 388, 301, 111, 85, 164, 305, 22, 72 }),
                "C#/Python keyed PRNG 载波排列必须一致");
            sbyte[] signs = ProvenanceWatermarkCodec.CarrierSigns(packet);
            byte[] recovered = ProvenanceWatermarkCodec.RecoverEccBits(signs);
            decoded = ProvenanceWatermarkCodec.HammingDecode(recovered, out corrections);
            Assert(decoded.SequenceEqual(packet) && corrections == 0,
                "空间载波映射必须无损往返 ECC payload");

            byte[] tile = ProvenanceWatermarkCodec.BuildTileRgba(packet);
            string tileHash;
            using (var sha = SHA256.Create())
                tileHash = string.Concat(sha.ComputeHash(tile).Select(b => b.ToString("X2")));
            Assert(tile.Length == 448 * 224 * 4
                    && tileHash == "D075861FB031C39D390AD27C45C4FF3B858E7804CC0BC8510E3B75D5AA68831C",
                "C#/Python 中频 RGBA tile 黄金向量必须一致");
        }

        private static void TestGameplaySession()
        {
            var package = new ModPackage
            {
                Id = "demo_mod", Entry = "main",
                PackageFingerprint = new string('A', 64)
            };
            GameplaySession.Reset();
            Assert(!GameplaySession.HasPending && GameplaySession.LastResult == "",
                "Gameplay 初始态必须为空");
            GameplaySession.Prepare(package, "combat", "main", "fight1", "win1", "lose1");
            Assert(GameplaySession.PendingCombat && GameplaySession.ShouldForceCombatReturn
                    && !GameplaySession.HasRecordedResult,
                "combat 准备后必须进入有所有者的待决态");
            GameplaySession.Configure(
                "combat", "max_health=800;attack_rate=0.65;stamina_power=77;internal=31;player_max_health=1000;talents=1010:2,2010:1");
            GameplaySession.BindCombatCharacter("叶云舟", "combat/special003/normal");
            Assert(!GameplaySession.HasSelectedCombatPlayer && GameplaySession.CombatPlayerDisplayName == "",
                "旧版决斗省略 player_character 时沿用主角");
            Assert(GameplaySession.CombatDisplayName == "叶云舟"
                    && GameplaySession.CombatIdleAddress == "combat/special003/normal",
                "Combat 名称与 fallback 立绘必须绑定到同一所选人物");
            GameplayCheckpoint checkpoint = GameplaySession.CaptureCheckpoint(package);
            GameplaySession.Reset();
            GameplaySession.RestoreCheckpoint(package, checkpoint);
            Assert(GameplaySession.PendingCombat
                    && GameplaySession.ConfigString("max_health") == "800"
                    && GameplaySession.ConfigString("player_max_health") == "1000"
                    && GameplaySession.CombatDisplayName == "叶云舟",
                "Combat 自动存档必须恢复完整 Gameplay 上下文和赵活生命覆盖，而不是只恢复 runtime scene key");
            int configuredHealth;
            int configuredStaminaPower;
            int configuredInternal;
            float configuredRate;
            Assert(GameplaySession.TryConfigInt("max_health", 1, 10000000, out configuredHealth)
                    && configuredHealth == 800,
                "Combat 整数覆盖必须按 InvariantCulture 有界解析");
            Assert(GameplaySession.TryConfigFloat("attack_rate", 0f, 1f, out configuredRate)
                    && Math.Abs(configuredRate - 0.65f) < 0.0001f,
                "Combat 概率覆盖必须按 InvariantCulture 解析");
            Assert(GameplaySession.TryConfigInt("stamina_power", 0, 10000, out configuredStaminaPower)
                    && configuredStaminaPower == 77
                    && GameplaySession.TryConfigInt("internal", 0, 10000, out configuredInternal)
                    && configuredInternal == 31,
                "内力 stamina_power 与内功 internal 必须作为两个独立配置键传递");
            Assert(GameplaySession.ConfigString("talents") == "1010:2,2010:1",
                "Combat 技能表必须原样保存在有所有者的会话中");
            Assert(GameplaySession.ConsumeResume(package, "main") == "",
                "原版战斗尚未回报结果时不得提前续接");
            Assert(!GameplaySession.RecordResult("combat", "draw"),
                "未配置僵持分支的旧决斗不能记录 draw");
            Assert(GameplaySession.RecordResult("combat", "win"), "应接受原版 Combat win");
            Assert(GameplaySession.LastKind == "combat" && GameplaySession.LastResult == "win"
                    && GameplaySession.HasRecordedResult,
                "必须保留最后一次真实结果");
            Assert(GameplaySession.ConsumeResume(package, "main") == "win1"
                    && !GameplaySession.HasPending,
                "win 结果必须一次性映射到作者目标并清除待决态");
            Assert(GameplaySession.ReadLastResult(package, "main", "combat") == "win",
                "消费后应保留同包同剧情的真实 Combat 结果供 battle_result 读取");
            Assert(GameplaySession.ReadLastResult(package, "main", "battle") == "",
                "结果 kind 不匹配时必须返回空值");
            Assert(GameplaySession.ReadLastResult(new ModPackage
                {
                    Id = package.Id, Entry = "main", PackageFingerprint = new string('B', 64)
                }, "main", "combat") == "",
                "同 id 不同完整 SHA-256 的包不得读取最后结果");
            Assert(GameplaySession.ConsumeResume(package, "main") == "",
                "同一结果不得被重复消费");

            GameplaySession.Prepare(package, "combat", "main", "fight2", "win2", "lose2");
            Assert(GameplaySession.RecordResult("combat", "lose")
                    && GameplaySession.ConsumeResume(package, "main") == "lose2",
                "lose 结果必须映射到失败目标");

            GameplaySession.Prepare(package, "combat", "main", "fight3", "win3", "lose3");
            Assert(GameplaySession.RecordResult("combat", "win"), "第二次 win 应可记录");
            bool rejected = false;
            try
            {
                GameplaySession.ConsumeResume(new ModPackage
                {
                    Id = package.Id, Entry = "main", PackageFingerprint = new string('B', 64)
                }, "main");
            }
            catch (InvalidOperationException) { rejected = true; }
            Assert(rejected && GameplaySession.HasPending,
                "同 id 不同完整 SHA-256 的包不得消费旧包战斗结果");
            GameplaySession.Reset();
            Assert(!GameplaySession.HasConfig("max_health")
                    && GameplaySession.CombatDisplayName == ""
                    && GameplaySession.CombatIdleAddress == "",
                "Reset 必须清除战斗覆盖配置和人物身份");

            GameplaySession.Prepare(package, "battle", "main", "war1", "friend", "enemy");
            Assert(GameplaySession.PendingBattle && !GameplaySession.PendingCombat,
                "battle 待决态必须与 combat 区分");
            GameplaySession.Configure("battle", "friend_people=3;enemy_health=300");
            int friendPeople;
            Assert(GameplaySession.TryConfigInt("friend_people", 0, 10000, out friendPeople)
                    && friendPeople == 3,
                "Battle 三方配置必须绑定 battle 会话");
            Assert(!GameplaySession.RecordResult("combat", "win")
                    && !GameplaySession.RecordResult("battle", "draw")
                    && GameplaySession.RecordResult("battle", "lose"),
                "battle 结果只能由匹配类型记录");
            Assert(GameplaySession.ConsumeResume(package, "main") == "enemy",
                "EnemyWin 必须映射到作者的 battle 失败目标");
            GameplaySession.Reset();
        }

        private static void TestModQuestSession()
        {
            var package = new ModPackage
            {
                Id = "quest_mod", Entry = "main",
                CampaignId = "quest-campaign",
                Campaign = new CampaignConfig { Id = "quest-campaign", NewGame = true },
                PackageFingerprint = new string('C', 64)
            };
            ModCampaignState.Clear();
            ModQuestSession.Reset();
            Assert(ModQuestSession.Read(package, "find_student") == "inactive",
                "不存在的 MOD 任务必须读取为 inactive");
            ModQuestSession.Apply(package, "find_student", "start");
            Assert(ModQuestSession.Read(package, "find_student") == "active",
                "start 必须把 MOD 任务推进为 active");
            ModQuestSession.Apply(package, "find_student", "update");
            ModQuestSession.Apply(package, "find_student", "complete");
            Assert(ModQuestSession.Read(package, "find_student") == "completed",
                "complete 必须把 active 任务推进为 completed");

            bool badTransition = false;
            try { ModQuestSession.Apply(package, "find_student", "complete"); }
            catch (InvalidOperationException) { badTransition = true; }
            Assert(badTransition, "已结束任务不得再次 complete");

            ModCampaignState.Enter(package);
            bool badOwner = false;
            try
            {
                ModQuestSession.Read(new ModPackage
                {
                    Id = "other_mod", Entry = "main",
                    PackageFingerprint = new string('D', 64)
                }, "find_student");
            }
            catch (InvalidOperationException) { badOwner = true; }
            Assert(badOwner, "活动战役期间其他包不得读取或接管任务状态");
            ModCampaignState.Clear();
            ModQuestSession.Reset();
        }

        private static void TestPersistentStateStore(string root)
        {
            var package = new ModPackage
            {
                Id = "state_mod", Entry = "main",
                CampaignId = "state-campaign",
                Campaign = new CampaignConfig { Id = "state-campaign", NewGame = true },
                PackageFingerprint = new string('E', 64)
            };
            const string slot = "mod_campaign_state-campaign";
            var store = new PersistentStateStore(root);
            Assert(store.Get(package, slot, "missing") == 0,
                "未定义持久变量必须读取为 0");
            store.Set(package, slot, "chapter", 4);
            Assert(store.Add(package, slot, "bandit_killed", 1) == 1,
                "add 必须从缺省 0 开始并返回新值");
            string stateFile = Path.Combine(root, "mod_campaign_state-campaign.state.json");
            Assert(!File.Exists(stateFile), "未调用 Flush 前不得提前写 sidecar");
            store.Flush();
            Assert(File.Exists(stateFile), "Flush 必须原子写出 sidecar");
            string serialized = File.ReadAllText(stateFile);
            Assert(serialized.IndexOf("bandit_killed", StringComparison.Ordinal)
                    < serialized.IndexOf("chapter", StringComparison.Ordinal),
                "sidecar 变量键必须稳定排序");

            var updatedPackage = new ModPackage
            {
                Id = package.Id, Entry = "main", CampaignId = package.CampaignId,
                Campaign = package.Campaign, PackageFingerprint = new string('F', 64)
            };
            var reloaded = new PersistentStateStore(root);
            Assert(reloaded.Get(updatedPackage, slot, "chapter") == 4
                    && reloaded.Get(updatedPackage, slot, "bandit_killed") == 1,
                "同 mod id 更新包后必须从同一隔离槽恢复持久变量");
            string title;
            Assert(!reloaded.TryGetCharacterTitle(updatedPackage, slot, "player", out title),
                "旧 sidecar 无称号字段时必须保持原版称号");
            reloaded.SetCharacterTitle(updatedPackage, slot, "player", "唐门新秀");
            reloaded.SetCharacterTitle(updatedPackage, slot, "brother1", "");
            reloaded.SetCharacterTitle(updatedPackage, slot, "user:demo.actor", "客卿");
            reloaded.Flush();
            reloaded.ResetMemory();
            Assert(reloaded.TryGetCharacterTitle(updatedPackage, slot, "player", out title) && title == "唐门新秀",
                "赵活称号必须随存档恢复");
            Assert(reloaded.TryGetCharacterTitle(updatedPackage, slot, "brother1", out title) && title == "",
                "隐藏称号必须和恢复原称号区分");
            const string titleCopy = "mod_campaign_state-campaign_s003";
            reloaded.SetCharacterTitle(updatedPackage, slot, "player", "大侠");
            reloaded.SaveToSlot(updatedPackage, titleCopy);
            Assert(new PersistentStateStore(root).TryGetCharacterTitle(updatedPackage, titleCopy, "player", out title) && title == "大侠"
                && new PersistentStateStore(root).TryGetCharacterTitle(updatedPackage, slot, "player", out title) && title == "唐门新秀",
                "另存和自动档要保存当前称号，不能改写旧手动档");
            reloaded.SetCharacterTitle(updatedPackage, slot, "player", null);
            Assert(!reloaded.TryGetCharacterTitle(updatedPackage, slot, "player", out title), "恢复原称号必须删除覆盖");
            string name;
            Assert(!reloaded.TryGetCharacterName(updatedPackage, slot, "player", out name), "旧称号 sidecar 无姓名字段时保留原名");
            reloaded.SetCharacterName(updatedPackage, slot, "player", "叶云舟");
            reloaded.SetCharacterName(updatedPackage, slot, "trainee_girl1", "小圆");
            reloaded.Flush();
            reloaded.ResetMemory();
            Assert(reloaded.TryGetCharacterName(updatedPackage, slot, "trainee_girl1", out name) && name == "小圆"
                && reloaded.TryGetCharacterTitle(updatedPackage, slot, "brother1", out title) && title == "",
                "自定义姓名保存恢复后不得改变已隐藏的称号");
            reloaded.SetCharacterName(updatedPackage, slot, "trainee_girl1", "小宁");
            reloaded.SaveToSlot(updatedPackage, titleCopy);
            Assert(new PersistentStateStore(root).TryGetCharacterName(updatedPackage, titleCopy, "trainee_girl1", out name) && name == "小宁"
                && new PersistentStateStore(root).TryGetCharacterName(updatedPackage, slot, "trainee_girl1", out name) && name == "小圆",
                "姓名另存应保存当前值，保留旧槽");
            reloaded.SetCharacterName(updatedPackage, slot, "player", null);
            Assert(!reloaded.TryGetCharacterName(updatedPackage, slot, "player", out name), "恢复原名清除姓名覆盖");
            Assert(reloaded.CharacterAffinity(updatedPackage, slot, "user:demo.actor", 23) == 23,
                "旧 sidecar 不含人物好感时应采用素材初始值");
            reloaded.SetCharacterAffinity(updatedPackage, slot, "user:demo.actor", 61);
            reloaded.Flush();
            var affinityReloaded = new PersistentStateStore(root);
            Assert(affinityReloaded.CharacterAffinity(updatedPackage, slot, "user:demo.actor", 23) == 61,
                "自定义人物好感应在磁盘保存后恢复");
            affinityReloaded.SetCharacterAffinity(updatedPackage, slot, "user:demo.actor", 17);
            affinityReloaded.SaveToSlot(updatedPackage, titleCopy);
            Assert(new PersistentStateStore(root).CharacterAffinity(updatedPackage, titleCopy, "user:demo.actor", 23) == 17
                && new PersistentStateStore(root).CharacterAffinity(updatedPackage, slot, "user:demo.actor", 23) == 61,
                "人物好感另存应保存当前值，保留旧槽");
            bool wrongSlot = false;
            try { reloaded.Get(updatedPackage, "universe", "chapter"); }
            catch (InvalidOperationException) { wrongSlot = true; }
            Assert(wrongSlot, "官方/其他存档槽不得读取 MOD 持久变量");
            bool badIdentity = false;
            try
            {
                reloaded.Get(new ModPackage
                {
                    Id = "../escape", Entry = "main", PackageFingerprint = new string('G', 64)
                }, "mod_../escape", "chapter");
            }
            catch (InvalidOperationException) { badIdentity = true; }
            Assert(badIdentity, "sidecar 必须独立拒绝路径型 id 与非十六进制指纹");

            reloaded.BeginNewCampaign(updatedPackage, slot);
            Assert(reloaded.CharacterAffinity(updatedPackage, slot, "user:demo.actor", 23) == 23,
                "新战役清除自定义人物好感，恢复素材初始值");
            Assert(!reloaded.TryGetCharacterName(updatedPackage, slot, "trainee_girl1", out name), "新战役清除姓名覆盖");
            Assert(!reloaded.TryGetCharacterTitle(updatedPackage, slot, "brother1", out title), "新战役必须清除称号覆盖");
            Assert(reloaded.Get(updatedPackage, slot, "chapter") == 0,
                "开始新战役必须清空旧 sidecar 的内存状态");
            reloaded.Flush();
            Assert(new PersistentStateStore(root).Get(updatedPackage, slot, "chapter") == 0,
                "新战役空状态必须覆盖旧 sidecar");

            const string secondSlot = "mod_campaign_state-campaign_s002";
            var second = new PersistentStateStore(root);
            second.BeginNewCampaign(updatedPackage, secondSlot);
            second.Set(updatedPackage, secondSlot, "chapter", 9);
            second.Flush();
            Assert(new PersistentStateStore(root).Get(updatedPackage, slot, "chapter") == 0
                    && new PersistentStateStore(root).Get(updatedPackage, secondSlot, "chapter") == 9,
                "002 空白 MOD 存档必须拥有独立的 Host sidecar，不能清空 001");

            GameplayCheckpointStore.Initialize(root);
            // Checkpoint files created before player selection have no player portrait keys.
            const string oldSlot = "mod_campaign_state-campaign_auto_battle";
            GameplaySession.Prepare(updatedPackage, "combat", "main", "legacy", "win", "lose");
            GameplaySession.Configure("combat", "character=brother4;player_max_health=100");
            GameplaySession.BindCombatCharacter("叶云舟", "combat/brother4/normal");
            GameplayCheckpointStore.Save(updatedPackage, oldSlot, secondSlot);
            GameplaySession.Reset();
            string oldPath = Path.Combine(root, oldSlot + ".gameplay.json");
            var earlier = File.ReadAllLines(oldPath).Where(line => !line.Contains("\"combat_player_")).ToArray();
            File.WriteAllLines(oldPath, earlier, new UTF8Encoding(false));
            GameplayCheckpoint legacy;
            Assert(GameplayCheckpointStore.TryLoad(updatedPackage, oldSlot, out legacy), "旧版决斗自动档仍可读");
            GameplaySession.RestoreCheckpoint(updatedPackage, legacy);
            Assert(!GameplaySession.HasSelectedCombatPlayer && GameplaySession.CombatPlayerDisplayName == ""
                    && GameplaySession.ConfigString("player_max_health") == "100",
                "缺少我方身份的旧存档保留原主角和生命加成");
            GameplaySession.Reset();
            GameplayCheckpointStore.Clear(updatedPackage, oldSlot);

            GameplaySession.Prepare(updatedPackage, "combat", "main", "fight1", "win", "lose");
            GameplaySession.Configure("combat",
                "character=brother4;background=night;player_character=user:test.actor;player_strength=42;player_talents=0034:2", roundScript:
                "{\"limit\":3,\"draw\":\"stalemate\",\"dialogues\":[{\"round\":2,\"speaker\":\"player\",\"text\":\"山;路=远\"},"
                + "{\"round\":2,\"speaker\":\"enemy\",\"text\":\"那就到此。\"}]}");
            GameplaySession.BindCombatCharacter("叶云舟", "combat/brother4/normal");
            GameplaySession.BindCombatCharacter("我方角色", "", true);
            CustomImageRuntime.ActiveBackgroundReference = "user:state_mod.courtyard";
            const string autoSlot = "mod_campaign_state-campaign_auto_battle";
            GameplayCheckpointStore.Save(updatedPackage, autoSlot, secondSlot);
            GameplaySession.Reset();
            GameplayCheckpoint loaded;
            Assert(GameplayCheckpointStore.TryLoad(updatedPackage, autoSlot, out loaded)
                    && loaded.SourceSlot == secondSlot
                    && loaded.Config["background"] == "night"
                    && loaded.StoryBackground == "user:state_mod.courtyard",
                "Battle 自动档必须和产生它的手动槽、完整 Gameplay 配置及剧情背景绑定");
            CustomImageRuntime.ActiveBackgroundReference = "";
            GameplaySession.RestoreCheckpoint(updatedPackage, loaded);
            Assert(GameplaySession.PendingCombat
                    && GameplaySession.ConfigString("character") == "brother4"
                    && GameplaySession.HasSelectedCombatPlayer
                    && GameplaySession.CombatPlayerDisplayName == "我方角色"
                    && GameplaySession.CombatDisplayName == "叶云舟"
                    && GameplaySession.CombatIdleAddress == "combat/brother4/normal"
                    && GameplaySession.CombatPlayerIdleAddress == ""
                    && GameplaySession.ConfigString("player_strength") == "42"
                    && GameplaySession.ConfigString("player_talents") == "0034:2"
                    && CustomImageRuntime.ActiveBackgroundReference == "user:state_mod.courtyard",
                "读取 Battle 自动档必须恢复原来的战斗和剧情背景，而不是重新执行错误剧情");
            CombatRoundScript rounds = GameplaySession.CombatRounds;
            var lines = rounds.DialogueAfter(2);
            Assert(lines.Count == 2 && lines[0].Speaker == "player" && lines[0].Text == "山;路=远"
                    && lines[1].Speaker == "enemy" && rounds.DialogueAfter(1).Count == 0
                    && !rounds.EndsAfter(2) && rounds.EndsAfter(3) && rounds.DrawTarget == "stalemate",
                "回合对白及结束回合必须按原顺序随决斗存档恢复");
            Assert(GameplaySession.RecordResult("combat", "draw")
                    && !GameplaySession.RecordResult("combat", "win"),
                "已记录的僵持结果须优先保留");
            GameplayCheckpointStore.Save(updatedPackage, autoSlot, secondSlot);
            GameplaySession.Reset();
            Assert(GameplaySession.CombatRounds == null, "下一场决斗不应沿用回合配置");
            Assert(GameplayCheckpointStore.TryLoad(updatedPackage, autoSlot, out loaded)
                    && loaded.Result == "draw",
                "转场前保存的僵持结果必须能恢复");
            GameplaySession.RestoreCheckpoint(updatedPackage, loaded);
            Assert(GameplaySession.ConsumeResume(updatedPackage, "main") == "stalemate"
                    && GameplaySession.ConsumeResume(updatedPackage, "main") == ""
                    && GameplaySession.ReadLastResult(updatedPackage, "main", "combat") == "draw",
                "僵持分支只续接一次，战斗结果节点仍能读取 draw");
            Assert(!GameplaySession.HasSelectedCombatPlayer && GameplaySession.CombatPlayerDisplayName == ""
                    && GameplaySession.CombatPlayerIdleAddress == "",
                "消耗分支后不能残留我方身份");
            GameplaySession.Reset();
            GameplayCheckpointStore.Clear(updatedPackage, autoSlot);
        }

        private static void TestModSaveSlotPolicy()
        {
            Assert(ModSaveSlotPolicy.IsModSlot("mod_campaign_story-one")
                    && !ModSaveSlotPolicy.IsModSlot("mod_story-one")
                    && !ModSaveSlotPolicy.IsModSlot("001")
                    && !ModSaveSlotPolicy.IsModSlot("auto")
                    && !ModSaveSlotPolicy.IsModSlot(null),
                "只有 v3 mod_campaign_ 前缀槽可以进入 MOD 隔离策略");
            Assert(ModSaveSlotPolicy.IsolatedAutoSlot("mod_campaign_story-one", "auto")
                    == "mod_campaign_story-one_auto"
                    && ModSaveSlotPolicy.IsolatedAutoSlot("mod_campaign_story-one", "auto_free")
                    == "mod_campaign_story-one_auto_free"
                    && ModSaveSlotPolicy.IsolatedAutoSlot("mod_campaign_story-one", "auto_battle")
                    == "mod_campaign_story-one_auto_battle",
                "三类自动档必须稳定映射到当前 MOD 槽，不能复用原版 auto*");
            Assert(ModSaveSlotPolicy.ObserveOfficialSlot("007", "mod_campaign_story-one") == "007"
                    && ModSaveSlotPolicy.ObserveOfficialSlot("007", "012") == "012",
                "进入 MOD 槽不得覆盖最后原版槽，观察原版槽则必须刷新");
            bool rejected = false;
            try { ModSaveSlotPolicy.IsolatedAutoSlot("001", "auto"); }
            catch (ArgumentException) { rejected = true; }
            Assert(rejected, "官方手动槽不得构造 MOD 自动档名");
            rejected = false;
            try { ModSaveSlotPolicy.IsolatedAutoSlot("mod_campaign_story-one", "quicksave"); }
            catch (ArgumentException) { rejected = true; }
            Assert(rejected, "未知自动槽必须 fail-closed");
            Assert(!ModSaveSlotPolicy.ShouldHijackInGameLoad(true, true, "mod_campaign_alpha")
                    && ModSaveSlotPolicy.ShouldHijackInGameLoad(false, true, "001")
                    && ModSaveSlotPolicy.ShouldHijackInGameLoad(false, false, "mod_campaign_alpha")
                    && !ModSaveSlotPolicy.ShouldHijackInGameLoad(false, false, "001"),
                "只有游戏内 MOD 战役才劫持读取菜单，标题页仍走原版入口");
            Assert(ModSaveSlotPolicy.PreferredInGameCampaignId("alpha", "mod_campaign_beta") == "alpha"
                    && ModSaveSlotPolicy.PreferredInGameCampaignId("", "mod_campaign_beta_auto_free") == "beta",
                "游戏内读取应按当前战役或隔离槽决定显示哪套存档");
            string parsed;
            Assert(CampaignIdentity.TryParseSlot("mod_campaign_story-one_auto_battle", out parsed)
                    && parsed == "story-one",
                "隔离自动槽必须能还原 campaign_id");
        }

        private static bool IsUpperHex(char c)
        {
            return (c >= '0' && c <= '9') || (c >= 'A' && c <= 'F');
        }

        private static string ComputeFileSha256(string path)
        {
            using (var stream = File.OpenRead(path))
            using (var sha = SHA256.Create())
                return string.Concat(sha.ComputeHash(stream).Select(b => b.ToString("X2")));
        }

        private static string ComputeSha256(string text)
        {
            using (var sha = SHA256.Create())
                return string.Concat(sha.ComputeHash(new UTF8Encoding(false).GetBytes(text))
                    .Select(b => b.ToString("X2")));
        }

        private static string ComputePackageContentSha256(
            IEnumerable<(string name, string content)> entries)
        {
            using (var sha = SHA256.Create())
            {
                foreach (var entry in entries.OrderBy(item => item.name, StringComparer.Ordinal))
                {
                    byte[] name = Encoding.UTF8.GetBytes(entry.name);
                    byte[] content = new UTF8Encoding(false).GetBytes(entry.content);
                    Transform(sha, BigEndian((ulong)name.Length, 4));
                    Transform(sha, name);
                    Transform(sha, BigEndian((ulong)content.Length, 8));
                    Transform(sha, content);
                }
                sha.TransformFinalBlock(new byte[0], 0, 0);
                return string.Concat(sha.Hash.Select(b => b.ToString("X2")));
            }
        }

        private static void Transform(HashAlgorithm hash, byte[] bytes)
        {
            hash.TransformBlock(bytes, 0, bytes.Length, bytes, 0);
        }

        private static byte[] BigEndian(ulong value, int length)
        {
            var result = new byte[length];
            for (int index = length - 1; index >= 0; index--)
            {
                result[index] = (byte)(value & 0xFF);
                value >>= 8;
            }
            return result;
        }

        private static void Assert(bool condition, string message)
        {
            if (!condition) throw new Exception("断言失败：" + message);
        }
    }
}
