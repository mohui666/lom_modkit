# lom_modkit 文档

当前发布版为 **1.9.8**，编辑器和编译器使用 Rust，C# Host 提供游戏接入并内置 Rust 计算组件。仓库维护当前操作与接口文档，历史更新正文保留在 GitHub Release。 [国内入口（跳转 GitHub）](https://toolbox.mahui.site/downloads/lom-modkit/v1.9.8/lom-editor.exe) · [GitHub Release](https://github.com/mohui666/lom_modkit/releases/tag/v1.9.8)

**人物介绍卡选图。** 资料来源选「本步骤手写资料」，在「人物图片」里选择已导入的图片。旧工程若曾提示图片必须位于 `assets/`，保留原选择，重新导出即可。[操作示例](chs/software_usage.md#人物介绍卡选图)

**长章节编辑。** 改稿后用[画面预览和流程图](chs/software_usage.md#长章节编辑与预览)核对路线。需要更换图形后端时，见 [Windows 启动参数](chs/windows_quick_start.md#选择渲染后端)。开发者可按[性能复测说明](chs/rust.md#编辑器性能复测)复现实测。

**连续旋转时，让人物转完再做下一个动作。** 新建旋转步骤默认启用「等待动作完成」。旧工程如果出现预览能转、进游戏只动一下的情况，逐个选中原版人物的旋转步骤，点「等旋转完成再继续」，再从第一段旋转前按 F5 试玩。[旋转设置](chs/software_usage.md#人物旋转预览)

**在大地图上排路线。** 在「图片/标题显示 → 大地图行军」里点「在地图上点选路线」，依次选唐门、江陵、襄阳。开启自动寻路后，可在途中经过的六道峡插入骰子检定，让成功和失败接到不同剧情。[行军与途中检定](chs/author_tools.md#在大地图上排路线和插入掷骰事件)

**跨章判断自定义旗标。** 战役或决斗结束后，直接回到同一作品预定的章节会保留战前的旗标。测试时从写入前按一次 F5，连续玩到判断处。重新 F5 只还原所选章的路线。请将游戏 Host 更新至 1.9.8。[旗标设置与排查](chs/software_usage.md#自定义旗标) · [原版剧情续接与 Binarizer](chs/events_and_tasks.md#原版剧情续接与整章覆盖)

**让原版剧情接上作品章节。** 在「设置下一章节」或「结束剧情」中打开[章节跳转设置](chs/software_usage.md#原版剧情编辑与路线图)，选择作品章节和「立即跳转」。遇到卡住或菜单无响应时，从「帮助」[导出最近两小时的脱敏日志](chs/software_usage.md#导出最近的编辑器日志)。

在「决斗（一对一）」中可以分别选择双方人物。[打开第三章选角示例](../samples/showcase3/README.md#决斗双方选角)。自选我方人物需要 Host 1.9.1。

[开发者工具总览](chs/developer.md)介绍了各项工具的入口。按 `Ctrl + Shift + D` 展开工具区，或从「开发者」菜单进入[编剧与批改](chs/dev_authoring.md)、[实机调试](chs/dev_debugger.md)、[素材与演出](chs/dev_media.md)、[路线与测试](chs/developer.md#按工作查找)和[增量编辑与本地接口](chs/developer_api.md)。[物品用途](chs/user_content.md#修改行囊里的物品用途)在作品素材页修改。

按 `Ctrl + Alt + T` 打开[外观设计](chs/software_usage.md#自定义外观)，为面板、控件调色，布置图片和 GIF，或通过 [CLI](chs/cli_parameters.md#外观配色与贴图) 批量管理主题。

在「素材管理 → 开发项目」[新建锻造和炼丹项目](chs/software_usage.md#自定义开发与音效淡出)，设置等级、解锁提示与游戏列表可见性。需要额外逻辑时可接入 [C# 扩展](../samples/development-csharp/README.md)。

退出游戏，在「游戏与 MOD → 游戏配置」点击「更新游戏 Host」，确认 Host 与所用编辑器版本一致 后重启。旧作品可以继续打开。

[智能压缩导出](chs/software_usage.md#智能压缩导出) · [重复素材与引用](chs/user_content.md#跨工程复制与素材核对) · [共享素材格式](chs/mod_format.md#共享素材可选)

[发放与检定秘籍](chs/software_usage.md#发放与检定秘籍) · [决斗前的特效与续接](chs/software_usage.md#决斗前的特效与续接) · [连续试玩](chs/software_usage.md#连续试玩) · [直达 MOD 剧情](chs/software_usage.md#直达-mod-剧情) · [剧情修订、排演与校对](chs/story_editing.md) · [整段导入动态 CG](chs/user_content.md#整段导入动态-cg)

[给选项加解锁条件](chs/author_tools.md#给选项加解锁条件) · [选择预览路线](chs/software_usage.md#选择预览路线) · [文本生成 MOD](chs/software_usage.md#文本生成-mod) · [小说示例](../samples/text-mod/山门来信.txt) · [界面主题与预览进度条](chs/software_usage.md#界面主题与预览进度条) · [自定义旗标与开门分支](chs/software_usage.md#自定义旗标) · [检查遮罩和短时演出](chs/software_usage.md#检查遮罩和短时演出) · [编辑原版对白](chs/author_tools.md#居中旁白换字体) · [切换背景预览](chs/author_tools.md#人物背景图片和声音) · [决斗效果与脚本援助](chs/author_tools.md#决斗效果与脚本援助) · [预览字号](chs/software_usage.md#预览字号) · [死亡画面编号](chs/author_tools.md#死亡画面编号) · [差量包契约](chs/mod_format.md#1-包结构)

## 开始使用

遇到跳转失效、保存冲突或文件损坏时，先看[报错后修改哪里](chs/software_usage.md#报错后修改哪里)。使用 AI 辅助制作时，可从 [LLM Kit 指南](chs/ai_cli.md)了解如何查询人物关系和检查音效。

| 文档 | 内容 |
| --- | --- |
| [Windows 快速开始](chs/windows_quick_start.md) | 安装、升级、配置游戏和提取素材 |
| [软件使用](chs/software_usage.md) | 章节编辑、F5 试玩、预览和导出 |
| [剧情修订、排演与校对](chs/story_editing.md) | 逐句改稿、原作衔接、演出录制和视频对照 |
| [创作工具](chs/author_tools.md) | [居中字体](chs/author_tools.md#居中旁白换字体)、演出、检定、改稿、原版插入、试玩与视频 |
| [组合援助](chs/user_content.md#脚本援助host-172) | 套用共舞、设置独立概率、合并常驻援助与自定义效果 |
| [游戏更新后读档报错](chs/windows_quick_start.md#升级到本版) | 核对游戏实际加载的 Host，处理 UpdateCheckMissions 报错 |
| [原版剧情编辑与路线图](chs/software_usage.md#原版剧情编辑与路线图) | 整章导入、条件插入、游戏标记与定位 |
| [原版指令库](chs/software_usage.md#原版指令库) | 分类浏览、搜索指令、拆分已导入的整章 |
| [议题面板](chs/software_usage.md#议题面板) | 自定义议题、修改原版议题、替换背景和立绘 |
| [游戏内 F8 工坊](chs/software_usage.md#游戏内-mod-工坊与开发工具) | 独立工具语言、原版事件目录、开发跳转与操作记录 |
| [决斗背景](chs/software_usage.md#查找官方背景) | 后山等专用背景、缩略图与 Host 版本要求 |
| [Mac 编辑器](chs/macos.md) | 源码构建、启动与素材设置 |
| [当前能力与边界](chs/current_capabilities.md) | 功能范围、Host 需求和本版验证范围 |

## 创作专题

| 文档 | 内容 |
| --- | --- |
| [用户内容](chs/user_content.md) | 导入 GIF、音频、角色及设置传记和人际页缩略图 |
| [生成视频](chs/software_usage.md#生成视频) | 按起止步骤录制指定演出片段，导出 MP4 |
| [原版特效与音效常用组合](chs/effect_sound_combinations.md) | 按打击、格挡、暗器、内力和环境选择现成搭配 |
| [事件与任务](chs/events_and_tasks.md) | 触发条件、重复事件、任务状态、结果动作和[旧战役触发器](chs/events_and_tasks.md#旧战役的自由模式触发器) |
| [自定义玩法与存档](chs/custom_gameplay.md) | 物品、消耗品、招式、三种玩法与独立存档 |
| [多语言](chs/i18n.md) | 界面、资源名称与作品翻译 |
| [自动恢复](chs/editor_recovery.md) | 恢复位置、流程和保存边界 |
| [人物立绘](chs/software_usage.md#赵活外观与立绘预览) | 预览站位、表情和赵活外观 |
| [Showcase 样例](../samples/showcase3/README.md) | 全节点样例与生成入口 |

## AI 与脚本制作

使用 `lom-editor.exe --cli sdk -o sdk --json` 导出配套 Python 包、skill、文档和示例。

| 文档 | 内容 |
| --- | --- |
| [Python 对象 API 与 CLI](chs/ai_cli.md) | 推荐的全节点构造函数接口、批量创作、异常诊断及底层 CLI |
| [Python 接口参考](chs/python_api.md) | 节点、工程、演出助手、素材查询与画面导出 |
| [CLI 命令参数](chs/cli_parameters.md) | 目录筛选、输出摘要、素材、舞台图、原生视频与试玩状态 |
| [AI 剧本制作 skill](../skills/lom-modkit-authoring/SKILL.md) | 给 AI 的接口发现、生成与验收工作流 |

## 契约与开发

| 文档 | 内容 |
| --- | --- |
| [Mod 格式 v3](chs/mod_format.md) | 包结构、字段、节点和运行时约定 |
| [反编译接口](chs/decompiled_api.md) | 查询当前游戏类型和已用入口 |
| [Gameplay API 笔记](../research/gameplay_api.md) | 已确认签名与使用边界 |
| [接口片段](../research/gameplay_api_contract.json) | 与 API 笔记配合查阅 |

包／剧情／内容契约为 **3 / 2 / 1**。编辑表单见 [authoring.json](../rust/lom-editor/data/authoring.json)，字段校验见 [schema.json](../rust/lom-core/data/schema.json)。游戏功能的修改规则见 [AGENTS.md](../AGENTS.md)。

## 构建与维护

| 文档 | 内容 |
| --- | --- |
| [Rust 工具端](chs/rust.md) | 构建、模块和 CLI |
| [维护者手册](chs/maintainers.md) | 保存、模板、体检、Runtime 安装、回滚与发布 |
| [测试入口](chs/test_matrix.md) | 验证命令、依赖条件和层次 |
| [Runtime 说明](../runtime/MortalModHost/README.md) | C# Host 行为、构建与测试 |
| [Windows 测试包](../tools/windows_test_kit/README.md) | 可编辑测试项目与人工检查清单 |

## 其他语言与版本历史

[繁體中文](cht/README.md) · [日本語](ja/README.md) · [한국어](ko/README.md)。当前操作和契约以简体中文指南为准，各语言索引标注译文适用范围。

仓库不保留逐版本 note；各版本的更新正文和附件统一从 [GitHub Releases](https://github.com/mohui666/lom_modkit/releases) 查阅。
