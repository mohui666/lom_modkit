# 测试入口与验证边界

本版变化见 [1.7.11 GitHub Release](https://github.com/mohui666/lom_modkit/releases/tag/v1.7.11)。本页记录测试入口、观察结果和覆盖范围。

## 剧情修订与排演

用[剧情修订、排演与校对](story_editing.md)中的入口操作。先在开发目录执行 `cargo test --locked -p lom-core --test performance` 和 `cargo test --locked -p lom-editor --bin lom-editor workspace::desk::`。前者检查旧包、生成的 Lua、移动曲线、音乐过渡和备用配音的导出，后者检查剧本改动、界面操作和撤销。

1. 打开一句对白，进入「演出节奏录制」。在浅色和深色主题下检查按钮、数字框、选择框和分隔线。悬停「开始录制」应显示手形，点击它和「从头重播」正中间的空白应保持停止。录制时按 P 添加表情，停止并应用后，撤销一次应恢复原稿。Esc 返回剧情。
2. 为同一句的两个版本分别绑定工程配音。导出并重开，试听原稿和候选。候选缺失原有触发词时仍能试听，应保留演出点并阻止直接采用。调整触发词、交换两版、再次导出，核对两份录音都能播放，正式脚本只引用当前版本。
3. 在原版插入段中改变站位和音乐。检查各出口的不同状态，补入还原步骤，再撤销。未保存的工程内容不能随检查或关闭而改变。
4. Windows 实机使用配套 Host 和隔离的试玩工程。F5 到目标句，等待文字显示完整，预览改词与换表情，放弃修改后核对游戏的画面和输入。再录制两段时长不同、带 `.lomvideo.json` 的成片，检查共同步骤、反复经过同一步、缺失步骤及片尾的对齐。用内嵌组件的 Windows 编辑器检查视频，普通调试构建没有编码器。

## 选项解锁

打开全节点样例第一章，切换 `lin_lover` 的心上人，再查看 `courier_choice`。「替林灯送信」随判定变灰或恢复，「请驿卒转交」始终可选。`cargo test --locked -p lom-core --test choice_unlock` 覆盖条件组合、旧包导出回读和脚本归属。编辑器测试 `choice_unlock_picker` 覆盖添加条件及恢复始终可选。游戏内按钮和存档需另行实测。

## 预览路线

在原版导入章节中对比直接汇合与包含场景、人物、音乐的分支。停在汇合后的同一步切换内层分支，核对上游选线与画面，检查改对白、拖动布局、返回后重选和恢复自动。选线不能改动工程。播放时核对原版条件暂停选线，回环处仍可改选出口。

## 文本生成 MOD

运行 `cargo test --locked -p lom-core --test text_mod` 和 `cargo test --locked -p lom-editor --bin lom-editor text_mod_dialog`。用《山门来信》核对混排对白、逐行纠正和两个选项的去向。三个章节的场景应为外堡夜晚，试读应显示替换提示。再用《借一场雨》检查导出、回读、修改和重导出，确认新作品使用独立存档编号且不覆盖已有文件。

## 界面主题与预览定位

分别用紧凑、卡片和旧布局打开同一工程，核对已选色卡和重启后的主题。新布局下点击进度条首尾、连续拖动并切章，核对选中步骤与预览是否一致。单步章节不应跳到越界位置。

## 舞台画面和动态效果

1. 对比手动遮罩开启、等待、关闭和普通对白。连续独白中途经过判断与等待应保持遮罩，离开独白时只解除自动遮罩。另检查拆分后的原版显隐指令。
2. 依次导出闪光、视频黑幕、图片渐变的开始、中间、结束和下一步。确认动态效果正常收尾，遮罩只压暗舞台，正文仍清晰。
3. 检查昼夜切换、人物聚焦与隐藏、系统提示、地图和家谱参数，行军结束后下一步不重复显示路线。游戏面板和运行时条件另做实机验证。

## 自定义旗标

1. 设置「拜访次数」为 1，增减 −1 后跨章判断是否等于 0。再从判断章单独开始，验证未设置的值也按 0 处理。检查同名原版旗标和剧情标记各自独立。
2. 在窄面板中按对白搜索目标并交换去向，确认原文与目标步骤不变。中途试玩时核对本章实际经过的设置，舞台快照不应携带旗标操作。
3. 旧包打开、增加两个旗标步骤、保存、导出并重开。合并两份含同名旗标的工程，确认导入的读写步骤使用同一新名称。

## 独立指令和场景背景

1. 用 1.7.4 保存一个含 12 条原版指令的步骤。分别打开工程和包，核对顺序、原编号、分支、末步等待和去向。修改居中字体及一句对白，另存后导出重开，原文件保持不变。
2. 用含旧版多指令步骤的双章工程，只编辑另一章，连续两次原地保存并重开。再用其他窗口修改旧章节，确认保存会拒绝覆盖且本窗口仍保留编辑。将旧章节恢复到原内容后重试，应能保存。
3. 在背景列表滚动到中段，开启「同景对照」和「仅预览（需应用）」，选择缺少缩略图的背景。关闭预览后检查滚动位置与原背景，重新打开后点选应直接生效。人物表情仍可悬停预览。

## 对白、组合援助与任务刷新

1. 使用当前全节点样例（11 章、282 步、76 种节点）检查表单、编译、重开与源码匹配。旧版 1.6.26、1.7.2、1.7.4 工程和包分别测试打开、编辑、另存和重开，重新计算完整性字段的无关 Lua 仍应拒绝。
2. 在「对白」切换明体、行书、明体，查看自动接续时的叠字及下一句的字号。打开旧包，确认各条原版指令独立成步，切换字体只修改选中的「选择对话框」。
3. 用「套用共舞…」依次测试取消和确认。检查迴避 +30 持续生效、扰乱独立判定、下一场加成清除。另用原版常驻援助及自定义状态组合确认单图标行为。短局的随机次数不能代替概率边界单元测试。
4. 在游戏 1.0.6001.5 的隔离存档中核对战役手动、自动读档与剧情返回自由场景的任务刷新。旧版无参接口由 Host 离线用例覆盖。

## 创作、重开与性能回归

先生成[全节点样例](../../samples/showcase3/README.md)。本次样例包含 11 章、282 步、76 种节点。按[创作工具](author_tools.md)里的送信、决斗和拆章练习分别核对编辑器与导出包。

```powershell
cargo run --locked -p lomc --example build_showcase3 -- out/showcase3-native
cargo run --locked -p lomc -- inspect out/showcase3-native/showcase3.lommod --json
cargo test --locked --workspace -- --test-threads=1
```

- **兼容性。** 用 1.6.27 的目录和作品包打开、编辑、保存、导出并重开。再检查 1.6.28 预览版工程。分别只改 `enemy_height` 或 `background_width`，核对未改层的参数、素材和原件。给不相关的 Lua 重算摘要后，读取器仍应拒绝。使用新字段导出的包应标明至少需要 Host 1.7.0。
- **分支。** 分别走送信和驿卒路线，观察称呼和下一章的回信。测试战后衔接时把模拟记录与正常玩法分开。覆盖图只统计实际到达的位置，静态推算的路线不能当成已覆盖的结局。
- **整段 CG。** 用 1920×1080、144 帧 GIF 和大于 8 MiB 的 4K PNG 测试导入、保存、重开和导出。检查包内原文件与最低 Host 版本，在游戏中检查动图后半段、循环和静图切换。
- **条件选项。** 预设第 1 项，先锁定、取得所需物品后返回并解锁。检查成片依次走第 2 和第 1 项，索引分别记录 1 和 0，预设保持 0。另测多项锁定、无预设、改条件后重录、指定终点不可达。
- **视频任务文件。** Windows 上独占测试任务的 `status.json`，分别覆盖一次轮询、多个更新和整个收尾阶段。检查可正常出片，取消和真实错误也能传回。另测显式覆盖时锁住旧 MP4 或配套索引，两份原文件都应保留。
- **视频。** 用同一个 MP4 和同目录的 `.lomvideo.json` 核对帧、步骤与执行次数。在一个步骤添加备注、另存改动、对照新旧片段，检查接缝两侧的画面和声音。

### 重测编辑器耗时

```powershell
cargo test --locked --release -p lom-editor --bin lom-editor -- --ignored --nocapture --test-threads=1 profile_whole_editor_edits release_editor_stress_profile chapter_performance_matrix release_editor_history_memory_pressure profile_overlapping_playtest_routes
```

`profile_whole_editor_edits` 在 1580 × 960 的测试视口里生成每隔 13 步带选项的章节，选中末句。打开视图并预热后，连续改写末句 36 次。每次计入替换步骤与一次完整的编辑器界面更新。首开、显卡显示、游戏启动与游戏帧率另计。

测试 MOD 列表时，把 `LOM_MOD_SCAN_BENCH` 指向放有样例包的隔离游戏目录，使用 `profile_mod_refresh` 对比同步和后台扫描。核对列表内容和重复标识，记录包数、缓存状态和耗时。

## 旧工程与原版章节回归

- 用 1.6.26 生成的限回合决斗工程和包，检查直接重导的 Story 和 Lua。再增加僵持目标，保存、导出、重开。替换为无关 Lua 后，即使重新计算摘要也应拒绝。
- 用 1.7.2 的作品改居中字体与组合援助，核对重开后的设置和原文件。用 1.7.4 的多指令步骤测试自动拆分，再修改另一章保存。保留真实的外部修改冲突保护。
- 用原版整章分别走正常入口与中途 F5，核对前导、分支和跨章状态。分别记录决斗与战役胜败后的衔接，注明结算来自手动操作还是测试驱动。

## 验证层次

| 层次 | 当前入口 | 覆盖与限制 |
| --- | --- | --- |
| Rust 格式 | `cargo fmt --all -- --check` | 源码格式，不证明运行正确 |
| Rust workspace | `cargo test --locked --workspace`；发行配置另加 `--release` | 编译、包格式、受控创作 API、内容管理、编辑状态、表单、保存／恢复、模态与语言等单元／集成回归 |
| 样例预览 | `cargo run --locked -p lom-editor -- --smoke-preview samples/showcase3` | 逐节点校验、编译与预览状态模拟；明确返回未渲染，preview_states 不代表图片数 |
| 舞台出图 | 编辑器 `--cli render-preview`／`render-previews` | 实际绘制纯编辑器舞台和对照图，报告缺失素材；不运行游戏、不继承原版前置章 UI，也不等于人工看图 |
| 跟踪试玩 | `playtest`／`playtest-event` 后查询 `playtest-status` | 区分请求、Host 收件、Lua／节点和事件入口证据；状态查询成功不代表画面验收 |
| 样例生成与包检查 | `lomc` 的 `build_showcase3` example 和 `inspect` | 源 JSON 校验、76 类型覆盖、打包、包内源码与 Lua 一致性 |
| Mac 应用构建 | `sh scripts/build-macos.sh` | 原生程序、应用资源、签名检查与内置预览烟测；GUI 仍需另外打开检查 |
| C# 离线回归 | `dotnet run --project runtime/MortalModHost/test/SmokeTest/SmokeTest.csproj --configuration Release` | 使用离线测试工程；不启动 Unity，也不验证真实游戏生命周期 |
| Windows 原生工具 | `scripts/build-windows.ps1 -NoArchive` | 使用正式 Host DLL 构建；构建、自动化与实际 UI 结果分开记录 |
| Windows 单 exe | 发布版 `lom-editor.exe --standalone-smoke <项目> <游戏目录> <空输出目录>` | 使用内嵌组件完成项目导出重开、完整游玩包导出及 13 项音频播放／停止／取消；组件缓存必须与旧安装隔离 |
| 游戏原生视频 | `render-video` 或编辑器“生成视频” | 原生画面、音轨、预设分支及后台隔离需实测；不能用 PNG 预览或请求已发送代替成片检查 |
| Rust 资源读取 | `lom-assets` 与 `vanilla_routes` 定向测试；本机游戏对照另行显式执行 | 合成音频包与路线 fixture 不含官方素材；全量游戏图片、动画、剧情及 45 分支对照不进入仓库，不等于游戏运行验收 |
| 游戏实机 | [Showcase 手动流程](../../samples/showcase3/README.md#游戏手动检查) | 按具体场景记录结果，本版范围见当前能力 |

受控 API 对照测试内部的旧版案例不能再加到 Rust 测试总数上重复计数；不同阶段重跑、预览状态、C# 冒烟、构建与 UI 操作也分别记录。旧 JSON／Lua fixture 是历史对照数据，当前测试不启动已退役的 Python 编辑器或编译器。

## 常用命令

日常在仓库根目录执行 `cargo smoke` 或 `sh scripts/test-native.sh`，两者等价。只运行编辑器的四项 `smoke_` 测试，检查所有节点表单只读渲染、旧工程跨章保存、黑白转场保留自定义背景、旧包编辑导出重开及替换 Lua 拒绝。涉及其他功能时按改动补跑对应测试。

完整验证使用 `sh scripts/test-native.sh --full`，其中工作区回归已包含上述四项。也可单独执行以下步骤。

```sh
cargo fmt --all -- --check
cargo test --locked --workspace --release
cargo run --locked -p lom-editor -- --smoke-preview samples/showcase3
cargo run --locked -p lomc --example build_showcase3 -- out/showcase3-check
cargo run --locked -p lomc -- inspect out/showcase3-check/showcase3.lommod --json
sh scripts/build-macos.sh
```

完整脚本每次在 `out/` 下创建独立目录。手动生成时也应使用新路径，避免覆盖既有工程。

## 需要外部依赖的案例

用 `cargo test --locked --workspace -- --list --ignored` 查看当前忽略清单。下列用例按需准备依赖后单独执行。

- 官方加载器 ZIP 安装测试：需 `LOM_BEPINEX_ARCHIVES` 指向固定版本的官方归档，仅写临时合成安装目录。

- `ffmpeg_real_video_extraction`：需 `LOM_FFMPEG` 指定可执行程序，并显式选择该 ignored 测试。
- 历史截图水印语料测试：需 `LOM_WATERMARK_CORPUS` 指向事先生成的外部语料。
- 公开版本的实际更新下载测试，需要网络和已发布附件。

手工性能测试使用合成大项目，单独运行并记录面板耗时。缺少依赖、默认忽略与实际失败分别记录。

## GUI 与 CI

当前 [CI 配置](../../.github/workflows/ci.yml) 仅保留 Ubuntu 上的 `Runtime tests`，运行 C# 离线测试。Rust 格式、测试、预览与样例生成按上面的本地命令验证。macOS CI 任务已移除；CI 不承担 Windows 或游戏实机验证，也不替代本机窗口的视觉检查。

维护者操作与恢复目录说明见 [维护者手册](maintainers.md)。
