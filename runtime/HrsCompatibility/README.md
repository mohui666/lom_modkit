# HRS 1.3.2 独立兼容测试

此组件仅供独立的 Windows 游戏副本测试。它复用 [Binarizer 的 MIT 许可 ModSupport 源码](https://github.com/Binarizer/Plugin-DD2/tree/075e72253edb83212c132ef551b47e33d25009c6/ModSupport)，替换原插件入口，保留 HRS 要求的插件 ID 和配置文件。必须与 Binarizer-MIT.txt 一起保留。

1. 准备独立游戏副本、BepInEx 6、咖啡伴侣 3.10.0、MortalModHost 和可信的 HRS 1.3.2 本地安装文件。保留 Mods/HaRyeongSeoEnhanced、HRS 的 11 个插件、NAudio、HRS 配套的 BepInEx/core/Unity.Addressables.dll。不要覆盖游戏 Managed 中的程序集。
2. 仅在测试副本中，将旧 FunctionalPlugin_Binarizer.dll 移出插件目录。确认 BepInEx/config/binarizer.plugin.mortal.cfg 中 Mod Support 部分的 Mod Name 仅为 HaRyeongSeoEnhanced。将 LoM.HrsCompatibility.dll 放在 BepInEx/plugins，使用游戏副本目录作为工作目录启动。
3. 在标题画面检查 BepInEx/LogOutput.log。开发时可运行 Test-Startup.ps1 -GameRoot <副本目录>。加上 -RequireCoffeeCoordination 可核对六个协调入口，其他冲突仍会显示。此检查仅覆盖启动，不能验证战斗、存档或结局。
4. 测试完成后退出游戏。恢复原配置和原插件前先移走兼容组件。不要在正式存档上测试。

兼容组件只分发 HRS 的剧情脚本。原版脚本及 MOD_ 开头的 Host 脚本交给原有流程。HRS 的数据表、插件和剧情补丁仍在游戏进程中生效。旧版控制台、导出快捷键和自定义存档页未注册。HRS 仍为外部依赖，不能直接把 DLL 放入 .lommod。

开发构建时将上述仓库检出到指定提交，在此目录运行 Build.ps1 -GameRoot <副本目录> -SourceRoot <Plugin-DD2目录>。构建只写入本项目的 bin、obj，不会自动部署。
