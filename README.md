# 活侠传剧情编辑器

用可视化步骤制作《活侠传》MOD，支持多章节、人物演出、分支、事件任务和自定义素材，也支持 Python 批量制作。

**Windows x64 · [下载 1.9.8](https://github.com/mohui666/lom_modkit/releases/download/v1.9.8/lom-editor.exe) · [更新内容](https://github.com/mohui666/lom_modkit/releases/tag/v1.9.8)**

**人物介绍卡选图。** 资料来源选「本步骤手写资料」，在「人物图片」里选择已导入的图片。旧工程若曾提示图片必须位于 `assets/`，保留原选择，重新导出即可。[操作示例](docs/chs/software_usage.md#人物介绍卡选图)

**编辑长章节。** 连续改对白、撤销或切换预览路线时，编辑器会复用未改动的步骤。右侧「流程图」可在分支概览与完整流程之间切换，图片在后台载入。默认使用 Glow，Windows 也可[切换到 wgpu](docs/chs/windows_quick_start.md#选择渲染后端)。

**连续旋转时，让人物转完再做下一个动作。** 新建旋转步骤默认启用「等待动作完成」。旧工程如果出现预览能转、进游戏只动一下的情况，逐个选中原版人物的旋转步骤，点「等旋转完成再继续」，再从第一段旋转前按 F5 试玩。[旋转设置](docs/chs/software_usage.md#人物旋转预览)

**在大地图上排路线。** 在「图片/标题显示 → 大地图行军」里点「在地图上点选路线」，依次选唐门、江陵、襄阳。开启自动寻路后，可在途中经过的六道峡插入骰子检定，让成功和失败接到不同剧情。[行军与途中检定](docs/chs/author_tools.md#在大地图上排路线和插入掷骰事件)

**战役和决斗后可继续判断自定义旗标。** 战斗结束后直接回到同一作品预定的章节，战前设置的旗标仍然有效，包括作品覆盖的原版章节。请退出游戏，在「游戏与 MOD → 游戏配置」更新 Host 至 1.9.8，再启动游戏。已有 v3 作品无需重新导出。[跨章试玩方法](docs/chs/software_usage.md#自定义旗标) · [原版剧情续接与 Binarizer](docs/chs/events_and_tasks.md#原版剧情续接与整章覆盖)

**让原版剧情接上作品章节。** 在「设置下一章节」或「结束剧情」中打开[章节跳转设置](docs/chs/software_usage.md#原版剧情编辑与路线图)，选择作品章节和「立即跳转」。遇到卡住或菜单无响应时，从「帮助」[导出最近两小时的脱敏日志](docs/chs/software_usage.md#导出最近的编辑器日志)。

**决斗可分别选择我方与敌方角色。** 在「决斗（一对一）」中设置双方，可让两人使用同一角色。留空我方仍操作赵活。[查看选角示例](samples/showcase3/README.md#决斗双方选角)

按 `Ctrl + Shift + D` 打开[开发者工具](docs/chs/developer.md)，在底部进行[编剧与批改](docs/chs/dev_authoring.md)、[实机调试](docs/chs/dev_debugger.md)、[素材与演出](docs/chs/dev_media.md)、路线测试、合并与[外部工具协作](docs/chs/developer_api.md)。

自定义物品的[用途](docs/chs/user_content.md#修改行囊里的物品用途)在「素材管理 → 作品素材 → 物品属性」填写。选择物品即可核对行囊文字，留空可隐藏。

按 `Ctrl + Alt + T` 打开[外观设计](docs/chs/software_usage.md#自定义外观)，为面板、控件调色，布置图片和 GIF，或通过 [CLI](docs/chs/cli_parameters.md#外观配色与贴图) 批量管理主题。

在「素材管理 → 开发项目」[新建锻造和炼丹项目](docs/chs/software_usage.md#自定义开发与音效淡出)，设置等级、解锁提示与游戏列表可见性。需要额外逻辑时可接入 [C# 扩展](samples/development-csharp/README.md)。

使用 1.9.8 进行实机调试前，退出游戏，在「游戏与 MOD → 游戏配置」点击「更新游戏 Host」，确认 Host 为 1.9.8 后重启。旧工程和 v3 作品可继续打开。

在「导出作品」中打开[智能压缩导出](docs/chs/software_usage.md#智能压缩导出)，可选无损、均衡或极限，先查看压缩前后的实际大小，再另存为新的 `.lommod`。原工程和素材保持不变。共享重复素材时，玩家需要 Host 1.8.5 或更高版本。

秘籍目录已补齐到 102 本。在「物品」步骤选择「秘籍」，即可找到《破金策》《醉拳》等此前缺少的 11 本书。详见[发放与检定秘籍](docs/chs/software_usage.md#发放与检定秘籍)。

想直接玩附加剧情，在游戏标题画面选择「启程 → 原版＋MOD → [直达 MOD 剧情](docs/chs/software_usage.md#直达-mod-剧情)」，搜索作品、章节或事件，在空存档中开局。

支持《活侠传》1.0.6001.5。按 F5 试玩，在游戏里试改一句对白、表情和站位，确认后写回工程。打开[剧情工具](docs/chs/story_editing.md)，还可以分栏校对修订稿、查原作台词、录制演出节奏和对照两版成片。

在「选项分支」里点「[＋ 解锁条件](docs/chs/author_tools.md#给选项加解锁条件)」，选择心上人、好感或旗标。条件不满足时，选项变灰且不可选。

[整段导入动态 CG](docs/chs/user_content.md#整段导入动态-cg) · [录制与实机修改](docs/chs/story_editing.md#排一次演出) · [生成视频](docs/chs/software_usage.md#生成视频)

在「剧情编辑 → 画面预览 → [预览路线](docs/chs/software_usage.md#选择预览路线)」切换分支，停在同一句对白上对比不同路线的背景、人物和演出。

[文本生成 MOD](docs/chs/software_usage.md#文本生成-mod) · [挑选主题和定位步骤](docs/chs/software_usage.md#界面主题与预览进度条) · [报错后修改哪里](docs/chs/software_usage.md#报错后修改哪里) · [使用 LLM Kit 辅助制作](docs/chs/ai_cli.md)

[练习包源码](samples/custom-flags/README.md) · [用旗标做开门分支](docs/chs/software_usage.md#自定义旗标) · [检查舞台效果](docs/chs/software_usage.md#检查遮罩和短时演出) · [选择背景](docs/chs/author_tools.md#人物背景图片和声音) · [切换居中字体](docs/chs/author_tools.md#居中旁白换字体) · [用表单做共舞](docs/chs/user_content.md#脚本援助host-172) · [更新游戏 Host](docs/chs/windows_quick_start.md#升级到本版)

[国内入口（跳转 GitHub）](https://toolbox.mahui.site/downloads/lom-modkit/v1.9.8/lom-editor.exe) · [GitHub 下载](https://github.com/mohui666/lom_modkit/releases/download/v1.9.8/lom-editor.exe) · [更新内容](https://github.com/mohui666/lom_modkit/releases/tag/v1.9.8) · [全部文档](docs/README.md)

[繁體中文](README.cht.md) · [日本語](README.ja.md) · [한국어](README.ko.md)

## 开始使用

1. 下载 `lom-editor.exe`，双击打开，配套组件已内置。
2. 退出游戏，在“游戏与 MOD”中定位游戏目录，点击“一键配置游戏”。
3. 在“素材管理 → 游戏预览素材”提取原版素材。
4. 新建作品、添加剧情，预览并检查后导出 MOD 或完整游玩包。

可通过“检查更新 → 更新并重启”升级，也可退出编辑器后手动替换 exe。已有作品、素材和存档身份保留。

升级后先退出游戏，在「游戏与 MOD」点击「更新游戏 Host」同步到编辑器对应版本，再重启游戏。原版差量包需要匹配的游戏章节和 Host 1.6.24。

| 要做什么 | 从这里开始 |
| --- | --- |
| 安装、更新、配置游戏 | [Windows 快速开始](docs/chs/windows_quick_start.md) |
| 粘贴原文，离线生成可编辑 MOD | [文本生成 MOD](docs/chs/software_usage.md#文本生成-mod) · [小说混排](samples/text-mod/山门来信.txt) · [双结局示例](samples/text-mod/借一场雨.txt) |
| 编写剧情、预览和导出 | [软件使用教程](docs/chs/software_usage.md) |
| 改稿、决斗构图、分支试玩与视频校对 | [创作工具与送信支线练习](docs/chs/author_tools.md) |
| 添加屏幕闪光、渐变遮罩等原版演出 | [原版指令库](docs/chs/software_usage.md#原版指令库) |
| 导入 GIF、立绘和音频 | [素材使用](docs/chs/user_content.md#怎么导入) |
| 设置人物传记和人际页缩略图 | [人物资料](docs/chs/user_content.md#好感头像与人物传记) |
| 录制一段剧情 | [生成视频](docs/chs/software_usage.md#生成视频) |
| 设置事件和任务 | [事件与任务](docs/chs/events_and_tasks.md) |
| 新建或修改休憩议题、替换背景和人物 | [议题面板](docs/chs/software_usage.md#议题面板) |
| 在游戏内查原版对白、事件、死亡 CG 和跳转测试 | [F8 MOD 工坊](docs/chs/software_usage.md#游戏内-mod-工坊与开发工具) |
| 设置决斗背景、回合对白和僵持分支 | [决斗设置](docs/chs/software_usage.md#决斗combat) |
| 查看完整步骤示例 | [全节点样例](samples/showcase3/README.md) |
| 查询功能和限制 | [当前能力](docs/chs/current_capabilities.md) |

## 用 AI 或 Python 制作

从 exe 导出 Python 接口、AI skill、文档和示例。制作技能内含人物关系、活侠传文笔、原场检索与音效复查工具。复制时保留整个 `skill/lom-modkit-authoring/` 目录。

```powershell
.\lom-editor.exe --cli sdk -o sdk --json
```

使用 Python 接口需要 Python 3.10+，无需第三方 Python 包。普通编辑器用户无需安装 Python。

[制作流程](docs/chs/ai_cli.md) · [Python 接口](docs/chs/python_api.md) · [CLI 参数](docs/chs/cli_parameters.md) · [AI Skill](skills/lom-modkit-authoring/SKILL.md)

## 仓库目录

| 目录 | 内容 |
| --- | --- |
| `rust/` | 编辑器、编译器、命令行和资源提取器源码 |
| `runtime/` | C# 游戏接入组件 Host |
| `python/` | Python 创作接口和测试 |
| `editor/` | 图标、翻译、内置帮助和加载器资源 |
| `data/` | 编辑器使用的数据与资源索引 |
| `samples/` | 可编辑样例和制作脚本 |
| `docs/` | 使用教程、接口与开发文档 |
| `skills/` | AI 制作指引 |
| `scripts/`、`tools/` | 构建和维护工具 |
| `research/` | 已核对的游戏接口笔记 |

本地的 `out/`、`target/`、缓存、提取的游戏素材和反编译源码均不提交到仓库。

## 开发

```sh
cargo run --locked -p lom-editor
```

[仓库规则](AGENTS.md) · [构建与维护](docs/chs/maintainers.md) · [格式契约](docs/chs/mod_format.md) · [游戏接口核对](docs/chs/decompiled_api.md) · [macOS 构建](docs/chs/macos.md)

## 许可

采用 [MIT 许可](LICENSE)，属于粉丝自制工具，与游戏开发商无关。原版素材从使用者自己的游戏中提取。[第三方组件](runtime/MortalModHost/THIRD_PARTY_NOTICES.md) · [旧媒体来源检测](docs/chs/maintainers.md#旧媒体检测)
