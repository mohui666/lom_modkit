# Python API 接口参考

本文对应 1.9.7 配套 SDK；完整教程见 [对象创作指南](https://github.com/mohui666/lom_modkit/blob/v1.9.7/docs/chs/ai_cli.md)，SDK 中对应本地 `README.md`，命令参数见 [CLI 参数](cli_parameters.md)。Python 3.10+，只用标准库。SDK 必须从使用中的 exe 导出，不能复用已退役的旧 Python 编辑器模块。Windows 正式发布只提供该内置组件 exe，不另发 SDK 安装包。

[增量编辑与本地接口](developer_api.md)说明如何预览差异、按节点 ID 修改字段、检查工程版本、对比或合并作品。SDK 同时提供可安装的 `lom-modkit.vsix`，在 VS Code 的扩展菜单选择「从 VSIX 安装」，再配置本机编辑器路径。

```powershell
.\lom-editor.exe --cli sdk -o .\authoring --json
```

脚本在 authoring 目录运行，或把该目录加入 sys.path。`from lom_modkit import ...`。

## 节点与章节

| 接口 | 参数与返回 |
| --- | --- |
| `Say/Show/CharacterTitle/Choice/...(*, id=None, **fields)` | 所有支持的节点均有构造函数，type 按下划线转首字母大写；必填字段、类型、枚举与 `schema nodes` 完全对应，未知字段报错 |
| `NODE_TYPES[type](...)` | 按原始 type 动态构造同一种对象 |
| `Node.from_dict(node)` | 从现有节点对象构造，执行同样的参数检查 |
| `node.to_dict()` | 返回独立 JSON 对象 |
| `node.replace(**fields)` | 返回重新检查过的新节点 |
| `node.action()` | 生成 Parallel 子动作，删除流程 id；不允许 goto 或不支持的动作类型 |
| `Option(*, text, goto, remember=None)` | 选项对象。可给需要记住的选项设置作品内唯一的 `echo_` 编号，例如 `echo_letter`。省略时保留旧选项格式 |
| `Chapter(*, id, title, nodes, start=None, **metadata)` | 默认 start 为首节点 ID；检查节点 ID、重复 ID 与入口。localization、mood、_editor 等沿用章节字段 |

所有顶层节点必须有 id；Parallel 子动作不填 id。Python 关键字字段用尾下划线：`Move(from_="M", to="R", character="player")`。章节 ID 允许短横线，节点 ID 只用字母、数字、下划线。不要从 UI 百分比猜存储单位，查 schema 和格式文档。

```python
chapter = Chapter(id="main", title="开场", nodes=[
    Say(id="s", mode="narrative", text="夜雨停了。"),
    End(id="e", next_script="chapter2"),
])
```

### 选项、称呼与演出参数

`Say(address=..., cues=...)` 接受称呼规则字典和触发点列表。可用 `text.index("听")` 取第一个“听”的原文位置。`Dice(modifiers=[...])` 按实际状态逐项加减，明细非空时取代旧的 `bonus`。`Cg(kind="march", action="show", key="Home", key2="K2", waypoints=["J3"], auto_route=True)` 按 Home → A1 → J3 → K1 → K2 行军。

`Combat(character="user:demo.lamp", win="won", lose="lost", enemy_width=125, enemy_height=115, enemy_scale=95, background_width=110, background_height=110)` 把对手放入拓宽的区域，背景宽高各放大 10%。目标步骤和人物素材须已在工程中定义。构造函数核对字段和类型，跨节点引用与数值范围由 Rust 在构建和导出时检查。

完整送信示例见[对象创作指南](https://github.com/mohui666/lom_modkit/blob/v1.9.7/docs/chs/ai_cli.md#从一个选择写到下一句称呼)，导出 SDK 后也能在本地 `README.md` 中找到。

## 可选演出助手

`NodeIds` 和 `Staging` 只生成既有节点对象，不会自动把节点插入章节；底层 `Say`、`Show`、`Parallel` 等接口保持原样。

| 接口 | 行为 |
| --- | --- |
| `NodeIds(existing=())` | 接受已有节点、节点字典或 ID 字符串的序列，避开已用编号；`ids("say")` 依次返回 say1、say2 等，`ids.reserve("opening")` 保留手写编号 |
| `Staging(ids=None)` | 共享一个可选 ID 池；不提供时创建独立池，每章应使用自己的池 |
| `stage.enter(character, position, id=None, **fields)` | 返回 Show，默认等待登场完成，并记录作者明确填写的 Show 参数 |
| `stage.exit(character, id=None, **fields)` | 返回 Hide，默认等待退场完成；支持 fadeDuration 等原节点字段 |
| `stage.together(*actions, id=None)` | 返回 Parallel，复制 2～32 个动作；不改原动作，带 goto 或不支持并行的节点会报错 |
| `stage.remember(show)` | 只记录一个 Show 对象／字典，供后续恢复，不新增节点 |
| `stage.restore(character, id=None, **fields)` | 根据上次 enter／remember 的 Show 参数返回新 Show，可覆盖 moveDuration 等字段；不继承 goto、备注或 wait_after；没有记录时明确报错 |

```python
from lom_modkit import NodeIds, Staging, Chapter, Move, Shock, Mood, End

ids = NodeIds()
stage = Staging(ids)
chapter = Chapter(id="main", title="登场与归位", nodes=[
    stage.enter("player", "L", portrait="normal", facing="right", fadeDuration=0.25),
    Move(id=ids("move"), character="player", from_="L", to="R", duration=0.4),
    stage.together(Shock(character="player", duration=0.2),
                   Mood(enabled=True, character="player", icon="shock")),
    stage.restore("player", moveDuration=0.4),
    stage.exit("player", fadeDuration=0.2),
    End(id=ids("end")),
])
```

恢复依据是作者记录的 Show 声明，包括站位、立绘、方向和大小，不读取游戏当前状态，也不会因中途的 Move 自动更新记录。位置只是舞台锚点；半身或全身取决于实际素材，助手不根据锚点猜测裁切。已有章节可用 `NodeIds(chapter.nodes)` 避开其编号，其他手写节点仍可与这些助手混用。

## 开发项目

`Project(..., development_library=[...])` 接受同一作品内编号唯一的 `DevelopmentProject` 对象。可在多章调用 `unlock(id=..., goto=...)`。独立步骤继续用 `Develop`，必填 `key/name/template/money/points/sect`。库引用仅填 `key` 和 `library=True` 及通用流程字段。

```python
from lom_modkit import Chapter, DevelopmentProject, End, Project
blade = DevelopmentProject(
    key="rain_blade", name="听雨短剑", template="new_Melee",
    levels=[{"points": 5, "stats": [{"key": "dexterity", "delta": 1}]}],
    notify=True, unlock_text="获得听雨短剑图纸", enabled=True,
)
chapter = Chapter(id="main", title="图纸", nodes=[blade.unlock(id="learn"), End(id="done")])
work = Project(id="demo", name="听雨", chapters=[chapter], development_library=[blade])
```

`enabled=False` 只在游戏锻造或炼丹的候选列表中隐藏该项目。项目仍可被编辑和引用，剧情正常解锁，等级、点数和 C# 回调不受影响。示例 `development_example.py` 可直接运行，扩展源码和回调说明在 SDK 的 `development-csharp/` 目录。

下列操作相互独立。编译时会运行工程的构建脚本，只处理可信工程。安装前退出游戏，使用 1.8.9 或更新的 Host。

```python
from lom_modkit import CLI
cli = CLI("C:/Tools/lom-editor.exe")
ext, game = "example.rain", "D:/Games/LegendOfMortal"
folder = cli.csharp_export(ext, "plugins")["project"]
built = cli.csharp_build(ext, folder, game)
installed = cli.csharp_install(ext, folder, game, sha256=built["sha256"])
```

第一次安装无需覆盖参数。若明确要替换同名旧 DLL，给 `csharp_install` 传 `replace=True`。绑定示例时给 `DevelopmentProject` 传入 `extension="example.rain", args="double"`。显示开关不会禁用插件。

## 工程与执行

```python
Project(*, id, name, chapters, author="作者", version="1.0.0", entry=None,
        mode="story", target=None, scenario=None, assets=None, manifest=None)
```

entry 默认首章；mode=story/addon/sandbox/vanilla_patch，最后一种需要 target。manifest 用于补充现有作品字段，显式参数优先。新作品由 Rust 生成独立 campaign_id。

| 接口 | 行为 |
| --- | --- |
| `Project.open(cli, path)` | 原生读取目录、JSON、Lua、MOD；保留身份、资源与原来源 |
| `project.stories` / `.manifest` / `.recipe` | 可修改的章节映射、作品配置、完整工程请求 |
| `project.write(path)` / `.to_dict()` | 写请求 JSON／返回请求对象；请求不是供编辑器打开的最终工程 |
| `CLI(executable)` | 接受 lom-editor.exe 或独立 lomc；自动为编辑器入口加 --cli |
| `cli.build(project, output)` | 体检并编译章节，通过后保存本地工程并重开，返回 `checks` 和 `issues` |
| `cli.export(project_path, output)` | 编译并导出 .lommod |
| `cli.prepare_event_playtest(project, event_id, output, **options)` | 生成保留真实条件的隔离事件测试包；不启动游戏，options 见 CLI 事件试玩 |
| `cli.playtest_event(project, event_id, game, **options)` | 发布真实事件试玩，返回 request_id；原版入口默认从前置章播放，不自动跳过选项或轮询 |
| `cli.run(command, *args)` | 调用命令，自动加 --json；返回 JSON 对象 |
| `cli.operation(command, **request)` | 调用编辑器扩展操作，路径转绝对值；见 CLI 参数文档 |
| `cli.open_editor(project, output=None, script=None, node=None)` | 可选导入为新工程，再打开真实界面并定位；返回 pid |
| `cli.render_preview(project, script, node, output, **options)` | 转发 render-preview；可传 library、width、height、time，输出一张离线预览 PNG |
| `cli.render_previews(project, frames, output, **options)` | 转发 render-previews；frames 为 script/node 与可选 time 的字典列表，output 为输出目录 |
| `cli.render_video(project, game, output, **options)` | 同步生成游戏原生 MP4；默认后台独立渲染，不弹出游戏窗口。指定片段使用 scope=segment、script、node 和 end_node。options 还支持尺寸、帧率、自动播放速度、预设选项与 background=False 前台模式。直接运行 CLI 可实时读取 stderr 进度，SDK 方法等待最终结果 |
| `cli.playtest_status(game, request_id)` | 查询一次指定试玩请求状态，不自行轮询 |
| `cli.query_assets(**options)` | 转发 asset-query；可传 library/project/game、kind/query/id/portrait、limit/offset、thumbnail_size/cache_dir/position |

`Project.open` 的 recipe 通常依靠 source 保留资源，没有 assets 键也正常。删除章节、scenario 或资源后另存新目录。不要更换旧作品的 campaign_id。assets 可传路径映射，也可传下面的素材对象列表。

预览、素材查询和试玩状态便利方法需要配套编辑器的 `--cli` 操作入口；独立 `lomc` 只提供核心命令。`operation` 仍可调用完整协议；project/game/runtime/output/library/cache_dir/video/reuse_from 路径会先转为绝对路径，其他选项按原字段传递。

`query_assets` 返回缩略图、实际画布、透明边界和有出处的锚点／裁切资料；未知半身／全身标注仍需看图，不拿舞台锚点当脚底。`render_preview(s)` 的 `rendering_performed` 表示实际绘制编辑器舞台，缺失素材单独报告，`visual_review_performed=false` 不代表人工看过。`preview`／`--smoke-preview` 的模拟状态数不能当成已生成或检查的图片数。

`playtest` 用 `cli.operation("playtest", project=..., script=..., game=...)`，返回 request_id 后再按需调用一次 `playtest_status`。sent／game_started 不表示目标脚本已进入；chapter_entered／node_entered 来自实际 Host Lua／节点证据，restart_required 需退出游戏后重发。`playtest_event` 对 story_entry 默认实际播放原版前置章，沿真实调度确认所测事件 ID、event_entered 和 event_node_entered；准备章不算成功，event_not_triggered 表示已到原版目标却未进入所测事件。SDK 不自动轮询，所有状态都不代替连续画面验收。

`render_video` 默认游戏自动播放速度，选项预设从 0 编号。未指定或预设项因条件未解锁时，选首个可用项。每次经过的实际选择见[成片索引](cli_parameters.md#游戏原生视频)中的 `visits[].selected_option`。后台 Worker 用任务独立的 Host、临时包与存档，结束后退出。它取游戏原生合成帧和音轨，普通试玩与视频均关闭可见、隐藏水印；包身份和存档归属仍校验。CPU／GPU 与音轨生成会实际执行，SDK 方法等到成片落盘才返回，实时进度需直接读取 CLI stderr。

### 编辑器外观

使用 `CLI("lom-editor.exe")` 调用本机编辑器的外观管理功能。相对路径以 Python 进程的工作目录为准。完整字段见 [外观、配色与贴图](cli_parameters.md#外观配色与贴图)。

```python
from lom_modkit import CLI

cli = CLI("lom-editor.exe")
print(cli.appearance("schema"))
print(cli.appearance("targets", query="设置")["targets"])
theme = cli.appearance("create", name="松间灯火", base="mist",
    colors=[{"target":"preview", "slot":"background", "color":"#E5EFEB"}],
    stickers=[{"op":"add", "path":"lantern.gif", "target":"chapters", "layer":"back"}])
cli.appearance("edit", id=theme["id"], stickers=[{"op":"set", "index":0, "opacity":170}])
cli.appearance("apply", id=theme["id"])
cli.appearance("export", id=theme["id"], output="松间灯火.lomtheme")
```

### 指定战斗结果与回看视频

`cli.operation("prepare-playtest", project="作品", script="combat_demo", node="combat1", simulate_result="lose", output="战败试玩.lommod")` 只生成隔离包。结果可选 `win`、`lose`，或已编排僵持分支时的 `draw`。省略时按正常战斗处理。

```python
visit = cli.operation("video-seek", video="雨夜.mp4", seconds=83)
cli.operation("video-note", video="雨夜.mp4", seconds=83, text="核对停顿")
```

保留成片旁的 `.lomvideo.json`。时间单位为秒，帧号从 0 开始。同一步出现多次时可改用 `script="main", node="rain", occurrence=2` 定位第二次。调用 `cli.render_video` 时可传 `reuse_from="雨夜.mp4"` 并使用不同的输出文件名。是否能复用由录制环境、内容和实际路线决定。

## 事件与任务

| 构造函数 | 关键字参数 |
| --- | --- |
| `Condition` | source、key、op、value；来源 time/stat/affinity/flag/game_flag/variable/task；task 用状态 ID 和 eq/ne，其他来源用 Int32 和 eq/ne/lt/le/gt/ge |
| `All(*条件)` / `Any(*条件)` / `Not(条件)` | 组合条件；空 All 为真，空 Any 为假 |
| `Task` | id、name、states、initial、transitions=() |
| `TaskTransition` | from_、to、when |
| `VariableChange` | op=set/add、Int32 value |
| `Outcome` | tasks={任务ID:状态}、variables={变量ID:VariableChange}、actions=[OutcomeAction] |
| `OutcomeAction` | type=stat/affinity/game_flag 时 key/op/value；flag 仅 key；talent 用 key/value=±1；item 用 key/kind/op/value；time 用 year/month/stage |
| `WeightModifier` | when、add |
| `Event` | id、name、script、trigger 必填；trigger=start/auto/position/story_entry；position/when/outcomes 可选；story_entry 必填 target，可选 from_（序列化为 from）；其他触发不能填 target/from_；once=True、enabled=True、check=stage、priority=0、chance=100、weight=1；可选 pool/weight_modifiers |
| `Scenario` | events、tasks=()、entry_event=None |

每个事件 outcomes 必须有 completed；不提供 outcomes 时自动生成。sandbox 必须且只能有一个 start 事件，与 entry_event、manifest.entry 对应；开场启用、chance=100、无条件。addon 不设置开场事件。Scenario 检查任务／状态引用，工程跨章结果由 Rust 完整检查。

## 翻译、素材与路线测试

| 构造函数 | 参数 |
| --- | --- |
| `Translation` | locale、texts={本地化路径:译文} |
| `Localization` | default_locale=chs、fallback_locale=默认语言、translations=[Translation]；也接受语言到译文表的映射 |
| `ImageAsset` | id、name、main=本地图片 |
| `AudioAsset` | id、name、main、audio_kind=music/sound/env，可选 character |
| `CharacterAsset` | id、name、main、portraits={表情ID:本地图片}，可设置 scale、extends、portrait_layouts 等。独立人物可用 `lover_id=9` 绑定心系，允许 9～98 内未占用的整数，不能同时扩展原版人物 |
| `CharacterAsset.from_folder` | id、name、folder、prefix=""，以及人物 metadata；读取当前目录中的 PNG、JPEG 和 GIF，前缀筛选后生成独立表情 |
| `Asset` | type/id/name/main，额外 files={文件名:本地路径} 与类型字段；支持全部七种内容类型，包括 item/martial/support/skill |
| `ChoiceStep` | node、option（0 基下标） |
| `RouteTest` | name、story，choices=()、reaches_node=()、reaches_ending=True、flags/variables/initial_flags/initial_variables |

素材对象的 `.ref` 是 user:namespace.name，供节点引用；`Project(assets=[...])` 自动生成内嵌 content.json 与资源路径映射。高级 metadata 及嵌套玩法字段沿用 [用户内容](https://github.com/mohui666/lom_modkit/blob/v1.9.7/docs/chs/user_content.md)，Rust 负责语义校验。翻译路径用 `cli.run("texts", chapter_path)` 查询；默认语言不重复放入 translations。

```python
chapter = Chapter(..., _editor={"tests":[
    RouteTest(name="问路", story="main", choices=[ChoiceStep(node="choose", option=0)],
              reaches_node=["finish"], flags={"asked":True})
]})
```

同一 choice 的多条动作按顺序消费。原始测试配置使用 assert，未知 expect 或拼错字段会被拒绝。战斗、骰子和 scenario 调度不由离线路线引擎执行；unsupported 不是通过。

## 报错与验证边界

```python
from lom_modkit import CLIError
try:
    cli.build(project, output)
except CLIError as error:
    for issue in error.result.get("issues", []):
        print(issue["story_id"], issue["node_id"], issue["message"])
    for message in error.result.get("errors", []):
        print(message)
    raise
```

构造参数问题抛 TypeError/ValueError，文件缺失抛 FileNotFoundError；Rust 命令失败抛 CLIError，含 result 和 returncode。不要捕获后仍声称成功。build 不自动执行游戏；open_editor 会开窗口，playtest/playtest_event/render_video/capture-effects 会执行明确的游戏操作。

复杂可运行示例和一键重跑方法见 [创作指南](https://github.com/mohui666/lom_modkit/blob/v1.9.7/docs/chs/ai_cli.md#复杂样例与重跑)，SDK 根目录也提供 `complex_story.py` 和本地 `README.md`。

画外音使用 `Say(id="voice", mode="offscreen", text="救命！", speaker_name="？？？")`，不需要人物或立绘。临时高亮使用 `Dim(character="player", dimmed=False, mode="until_dialogue")`；解除持续亮暗使用 `Dim(character="player", dimmed=False, mode="auto")`。这些选项需要 Host 1.5.1，SDK 应由配套编辑器重新导出。
