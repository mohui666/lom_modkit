# 制作与验收

按需查以下小节。工具相对路径从技能目录起算。

## 作者供稿

先沿每条路线读完整场。区分台词、心声、叙述、选项和演出提示，别把说话人标签或括号内的制作要求写进字幕。原文有意的复读、犹豫和留白也保留。建议在制作脚本里让发言节点直接引用作者原句，另记原段落与节点 ID 的对应，不必额外交付对照表。没有明确说话人的关键句，先看问答、称呼与前一动作能否确定，仍影响剧情时集中向作者确认。

例如查 `ch4_3_5_1` 的 `D_4_3_5_1_110`。前一句是小梅慌张，郁竹移动、等动作完成、换表情说话，再移动，接回小梅的回应。前文解释为何要靠近，后一句决定是否真的扶起。照搬站位或只看“扶”字都会漏掉拒绝。移用的是判断方法，按作者这一场的空间和人物重新安排。

重开产物后按实际跳转和选项分别收集发言人、对白模式、正文和选项。将为排版而拆开的句子按原段拼回，逐字比对，留意首尾空白、标点、漏句、重复和串线。选项文字与目标一起查。没有走过的线路明确标出，文件顺序不能代替播放顺序。

## 查场次

`scripts/story_context.py` 使用内置 Steam 27412509 统计，覆盖 417 个发言角色 ID。中文名合并同名形态，准确 ID 分开查。多人取同章交集，按各人发言数中最少的那一项降序，优先找双方都有话的场面。次数含内心独白。

`--chapter` 配合 `--editor`、`--game` 调用 `extract-story`。可省略角色查看全章匹配，或指定一个或多个发言人。`--term` 匹配文字或编号，`--limit` 限命中数，`--around` 控制相邻发言，`--stage` 列出其间部分表情、移动、等待、音频和分支调用。星号标记命中。需要判断选项及跳转时，查原始 `source`、`translations` 和 `extract-routes`。相邻行可能隔着互斥分支。游戏更新时以本机原场为准，缺游戏时只用索引和已核对的资料，说明未现场核对。

## 接口与生成

- 执行 `lom-editor.exe --cli sdk -o 新目录 --json`。读 SDK 的 `python_api.md`、`cli_parameters.md`，完整示例见 `README.md`。源码仓库对应 `docs/chs/` 下的同名参考和 `ai_cli.md`。别混用其他版本的 SDK。
- 用 `--cli schema nodes` 查字段，`--cli schema catalog --filter 关键词` 查官方资源，`--cli automation-schema` 查操作。`-o 文件 --summary` 将完整结果落盘，只在终端留摘要。不要猜 ID、枚举或游戏方法，不打包提取的原文与官方素材。
- 一个可重跑的 Python 文件组织 `Project(chapters=[...])` 和多份 `Chapter`。先登场再发言或移动，跨章用 `End(next_script=...)`。并行子动作用 `.action()`，不带 id/goto。`NodeIds` 可生成编号，`Staging.restore` 只复用 `enter` 或 `remember` 记录的 Show 参数，移动后不会自动更新。
- 不用的可选参数直接省略。旁白若显式传 `character=None` 或 `portrait=None`，构造器会按字符串字段报错。
- 事件任务按 `Scenario/Event/Task`、条件和结果对象建模。译文用 `texts` 查路径，保留 ID。自有素材用资产对象的 `.ref`，演出字段不放本地绝对路径。
- 旧作品先 `Project.open(cli, path)`，保留 source、campaign_id、元数据和资源。recipe 省略 assets 仍从 source 读取。增删内容另存新目录。不要手改 Lua 或重算校验绕过源码归属检查。
- `cli.build(project, 新目录)` 后检查体检、编译与重开。用 `cli.export(...)` 导出时再核对包。`CLIError.result` 的 issues/errors 可按 story_id、node_id 定位。勿以伪造初始旗标消除警告。

## 自定义开发项目

- 1.8.9 起用 `schema project`、`schema nodes` 和 SDK 的 `development_example.py`。复用项目时在 `manifest.development_library` 存定义，用 `DevelopmentProject.unlock(id=...)` 或 `Develop(key=..., library=True)` 引用。旧独立配置保留原字段。不要直接改生成表 `development_projects`。
- `enabled=false` 只隐藏游戏锻造和炼丹列表中的项目。保留编辑器选择、剧情解锁、前置关系、进度和扩展参数。验证前置项目同类、等级可达、图标为作品内 `user:` 图片。改完跑预检、导出和重开。解锁提示只在首次生效。
- `csharp-export` 生成独立源码。`csharp-build` 会执行受信任工程的构建脚本，`csharp-install` 会写入游戏目录，按用户要求分别执行。核对编号和摘要，退出游戏后安装。作品包不包含 DLL。C# 编译成功不代表游戏已执行回调。

## 站位与时间

`cli.query_assets(...)` 看实际立绘，`cli.render_preview(...)` 或 `render_previews(...)` 看舞台图和连续帧。检查脸、衣袖、缩放、朝向和遮挡。锚点不等于身体边界。递物和搀扶要先靠近，若素材无法表现接触就用文字或取景交代。换表情保留站位。跨路线汇合前分别看人物、背景、遮罩、称呼和旗标。

区分动作时长、等待完成和结果停留。按节点语义用 `wait_for_completion` 或等待步骤，已等完成不再重复等全程。`wait_after` 只在需要看清结果或迟疑时加。并行只放同时发生的动作，检查最晚完成者和下一句衔接，算入阅读时间。按目标自动播放速度看连续过渡，舞台 PNG 不能证明节奏或声音正确。

选背景时看图中实际的时间和空间。白天的书斋调暗后，窗外仍可能阳光明亮。夜戏优先查同地点的夜景，再检查门窗、灯火、立绘亮度是否一致。

## 音频复查

`scripts/review_audio.py` 读单章 JSON，检查独立音效、并行动作、对白字间声音和配乐、环境声重启。`review_after` 标记三步内同音效，`review_restart` 标记同一声道再次播放同一曲目。看 `path` 定位，结合延迟、台词触发字和声源判断。普通短音效不支持 `fadeout`，环境声按 `kind="env"` 处理。

默认按源文件顺序粗筛，只列标记点。加 `--all` 列出全部声音事件，加 `--route start say1 move1 say2 end` 传实际经过的完整节点序列，可重复。工具不推算跳转、原版指令、声道时长或听感。优先试听可疑点，保留有动机的连响，避免跨分支误删。

声音先找实际声源和会因此改变反应的人。门外的响动可早于来人，普通换表情不必配声。逐个静音比较可疑点，检查动作、字间音效、并行节点是否在强调同一拍。保留必要提示、作者明确指定的声音和已有的配乐转换。试听尾音是否压住下一句、分支重入是否重启同曲、环境声是否跨景滞留。

## 路线与实机

- `RouteTest/ChoiceStep` 写入 `_editor.tests`，选项从 0 开始，同一 choice 的动作按顺序消费，预期写 assert。检查分支、循环出口和结局，unsupported 单列。原版提前返回等复杂流程另核对导出逻辑。编辑器读取用 `--smoke-preview`，界面定位用 `cli.open_editor(..., script=章节, node=步骤)`。
- `story_entry` 用 `Event(..., target=目标, from_=来源)`。`prepare-event-playtest` 只准备包。获准实机后，`playtest-event` 的 predecessor 从前置章开始，boundary 只到边界。用 `cli.playtest_status(game, request_id)` 区分请求、接收和节点进入。单章预览无法验证原版遗留界面，检查原版前置、MOD 入口、原版续接的连续画面。
- 仅在作者要求时执行试玩、`capture-effects` 或 `cli.render_video(project, game, output, **options)`。原生视频会启动独立游戏进程并使用 GPU，按实际导出结果验收。
