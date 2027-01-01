# 活侠传 Mod 包格式（v3 契约）

1.9.8 沿用 v3。决斗节点 `combat` 的 `character` 指定敌方，可选字段 `player_character` 指定我方。省略、空字符串或 `player` 保留原版赵活流程和旧版 Lua 输出。其他有效人物会将作品所需最低 Host 提升到至少 1.9.1。

物品的「用途」与说明合并保存在 [`description`](user_content.md#修改行囊里的物品用途)。编辑器的暂存、禁用和复测备注保存在 `_editor` 中。详见[开发者工具](developer.md)与[增量编辑协议](developer_api.md)。

> 语言：简体中文（本文） · [繁體中文](../cht/README.md) · [日本語](../ja/README.md) · [한국어](../ko/README.md)

**所有组件（编辑器 / 编译器 / 运行时插件）以本文档为准。** 改动需同步更新本文档。

本版使用 **package_format=3 / story_schema=2 / content_schema=1**。包可包含 GIF 文件及原版人物扩展资料，并按实际使用的字段和素材设置最低 Host 版本。

Host 1.6.9 支持 `story:<原版剧情人物 ID>` 作为好感目标，例如 `story:special830`。使用原有好感增减、检定和事件字段，数值按作品及存档槽记录，初始值为 0，范围为 0～100。导出会提高最低 Host 版本。原版人物 ID 与 `user:` 独立人物 ID 沿用各自已有的好感来源。

2026-10-24 工作区扩展：Host ≥1.1.3 支持 `play_mode=addon/sandbox` 与独立的 `scenario.json`。事件、任务和结果动作使用[事件与任务配置](events_and_tasks.md)契约，旧作品继续兼容。

Host 1.5.10 增加 `scenario.events[].trigger="story_entry"`：必填 `target` 为原版目标章节 ID，可选 `from` 限制来源章节。两者使用原版章节 ID 的既有安全规则，不能指向 `MOD_` 注册名；其他事件类型不能填写这两个字段。时间条件继续使用 `all/any/not` 与 `time.year/month/stage`，普通结束后继续进入原目标章节。导出使用该入口的作品会自动提高最低 Host 版本，包格式及故事格式保持 v3／2，旧事件模式工程继续兼容。
文中规则的官方接口实证见 [research/gameplay_api.md](../../research/gameplay_api.md)，正文不复制完整反编译源码。

## 1. 包结构

`.lommod` 文件 = zip 压缩包，内部结构：

```
manifest.json          # 必填，包元信息
story/<id>.json        # 必填≥1，剧情源文件（编辑器可编辑的源格式）
lua/<id>.lua           # 必填≥1，编译产物（运行时只读这里）；每个 story/<id>.json 对应一个
texts.json             # 必填，已读文本表：{MOD_<modid>_<scriptid>_<nodeid>: 文本}（say 节点文本）
localization.json      # 可选，Story 内容语言元数据（schema/default/fallback/locales）
lua/<locale>/<id>.lua  # 本地化包必填，完整的 locale 专用编译产物
texts/<locale>.json    # 本地化包必填，locale 专用已读文本表
story-lua.sha256       # package_format=3 必填，Story/Lua 成对 SHA-256
package-content.sha256 # 必填，压缩无关的逻辑包内容 SHA-256
asset-aliases.json     # 可选，用户媒体共享索引（Host ≥1.8.5）
assets/                # 可选，自定义资源
                       #   图片：结局插图 / 人物介绍图 PNG/JPG
                       #   用户音频：assets/user/audio/<content_id>/
                       #   自定义角色：assets/user/character/<content_id>/
```

- `<id>` 规则：`[a-zA-Z0-9_\-]{1,64}`，包内唯一，即"剧情脚本 id"。
- 导出（打包）时必须重新编译：story/*.json → lua/*.lua，二者同名。
- `story-lua.sha256` 使用 `lom-story-lua-sha256-v1`：每行以 TAB 记录 Story 路径/原始字节 SHA-256 与对应默认或 locale Lua 路径/原始字节 SHA-256。Runtime 对 v3 包强制逐项核对；v1/v2 包缺少稳定战役身份，1.0.1 不再导入或加载，必须明确设置 `campaign_id` 后重新导出。
- 与本机原版匹配的整章结构化导入可以导出为原版差量。清单的 `vanilla_deltas` 列出章节 ID，`story/<id>.json` 的 `vanilla_delta` 记录格式版本、目标章节、原版 Lua 的 SHA-256 和节点改动。该章节的 Lua 文件只保存对应的差量引用。原版代码、未改节点和原版台词从本机游戏还原，Lua 和已读文本也在本地生成。Host 1.6.24 起支持。
- 差量清单的 `vanilla_delta_text_order=1` 让默认台词表和各语言台词表沿用完整包的章节顺序。同一个文本键出现多次时，按章节 ID 排序后位置靠后的章节提供最终文本。运行时从差量重建文本，并以 ZIP 中保留的文本为准。初始差量包可以直接打开并重新导出。
- 原版差量包必含有效的 `texts.json`。含本地化的差量包还必须提供 `localization.json`、每章四种语言的 Lua 和对应台词表。各语言台词表的键应与包内 `texts.json` 一致。缺失或损坏时整包拒绝加载，提示出错的条目。
- 运行时执行 `lua/`，同时读取清单、文本、可选本地化与素材，并校验 Story／Lua 配对完整性记录。Story 也用于原版来源分类缓存。编辑器回读、再编辑时由 Rust 复编译检查源码与 Lua 的一致性。玩家机器需要相应版本的《活侠传》和 Host。
- 包中保留 GIF 原文件。按 `画布宽 × 画布高 × 4 × 帧数` 估算完整 RGBA 帧序列字节数。单张 GIF 的估算值超过 256 MiB 时，导出会把最低 Host 版本提高到 1.8.0，较小的 GIF 仍可使用 1.6.11。其他功能对 Host 有更高要求时取较高版本。
- 导出会逐帧验证像素数据，长动画按需解码。单个画布及解码器分配限制各为 256 MiB，按完整画布计算的总解码量最多 32 GiB，帧数最多 1,000,000。总解码量用于限制处理工作量，不代表播放时常驻的内存。
- texts.json 由打包时自动生成：收集每个 story 的全部 **say** 节点文本，key 与 lua 里 `GetStoryText` 的 key 一一对应；运行时注册进 LeanLocalization（见 §4/§6）。**death 文本不进 texts.json**：由 codegen 发射 `mod_set_death_text(<标题>, <文本>)` 两参 lua_str 字面量（见 §3.1/§6）。
- 运行时从读取包的同一个文件句柄计算 `.lommod` **全部原始字节**的 SHA-256。重新压缩或修改字节会改变包指纹，改文件名或逐字节复制会保留包指纹。
- 编辑器和 Host 按 ZIP 声明长度逐块读取并校验条目。工程、作品包和素材可使用机器内存、磁盘及文件格式容纳的大小。
- 本地可编辑工程按需读取素材。另存时逐个复制素材，普通保存和后续恢复副本复用未改文件。导出只纳入作品引用或格式要求的素材。
- 打包器按包内规范路径排序条目，JSON 使用稳定键顺序，Lua 编译顺序固定，并把 ZIP 时间戳固定为 1980-01-01、权限固定为普通只读元数据；同一 lom_modkit/Rust/ZIP 工具链下，相同项目连续导出的 `.lommod` 应逐字节一致。不同 Rust 或 ZIP 实现的压缩字节可能不同，因此**不宣称跨工具链 reproducible build**。

- 读取已发布的 v3 包时，源码／Lua 校验识别当前及明确支持的历史生成结果，包括旧压暗／大图调用、大图隐藏淡出、震动等待、并行震动和旧 `stat_set.update` 输出。每条历史路径仍按包内结构化源码复编译、逐字节比较，不改写 `raw` 或放行任意 Lua；只重算完整性摘要不能使无关脚本合法。重新导出统一使用当前生成器，原工程与原包保持可编辑。
- `package-content.sha256` 是 `lom-entry-sha256-v1` 记录：对除它自身外的全部条目按名称排序，以「名称长度 + UTF-8 名称 + 内容长度 + 原始内容」计算 SHA-256。它不依赖 ZIP 时间戳、权限或压缩结果，可由 `lomc.package_content_hash(path)` 复算；它是构建一致性校验，不是签名或官方认证，也不替代 Runtime 对整包原始字节计算的 Host 指纹。
- 编辑器「发布 → 包检查与水印检测 → 检查 .lommod 包」以只读方式展示 Manifest、Story、Lua、Texts、资源、用户内容、大小和逐条目 SHA-256，同时检查版本兼容、格式错误、逻辑内容哈希及资源引用/打包差异。检查器不解包到磁盘、不执行 Lua，也不登记共享内容库。

### 共享素材（可选）

智能压缩导出可在 v3 包根目录写入 `asset-aliases.json`。每一行映射为 `[逻辑路径, 实体路径]`，例如 `[["assets/user/image/demo.b/b.png","assets/user/image/demo.a/a.png"]]`。存在映射时要求 `min_host_version` 至少为 `1.8.5`。清单中更早的已测试 Host 版本会从导出副本移除。普通导出仍直接写入每个文件。

索引是非空 JSON 数组。两端均须为 `assets/user/<类型>/<内容 ID>/<文件名>` 下扩展名相同的 PNG、JPG、JPEG、GIF、WAV 或 OGG。实体必须在 ZIP 内，禁止链式引用、覆盖实体路径、路径穿越、同名或大小写冲突。编辑器与配套 Host 不再限制包内文件数和共享索引大小。旧 Host 仍可能拒绝超过 2048 项或索引大于 1 MiB 的作品。包内容摘要覆盖索引和实际条目，Story 与 Lua 仍按原规则校验。Host 在内存共享字节，编辑器打开时还原各自独立的可编辑路径。

### 1.1 Story 内容本地化（可选）

Story 本地化与编辑器界面语言是两套独立机制。支持 `chs`、`cht`、`ja`、`ko`。未启用本地化的旧 Story 及其 `lua/<id>.lua`、`texts.json` 契约保持不变，不要求迁移。

启用后，节点字段中的作者文本仍是默认语言原文；每个 Story 可增加：

```json
"localization": {
  "default_locale": "chs",
  "fallback_locale": "cht",
  "translations": {
    "cht": {"story.title": "章節標題", "say1.text": "你好呀"},
    "ja": {"story.title": "章タイトル", "say1.text": "こんにちは"}
  }
}
```

翻译键是编译器生成的稳定路径：`story.title`、`<node>.text/title/name/desc`、`<choice>.options.<index>.text`、`<dice>.options.<index>.band_texts.<index>`（人物介绍正文使用 `<intro>.text`）。ID、跳转、资源引用与 raw Lua 不可翻译。未知 locale、未知路径、空译文会在校验时拒绝。

打包器为四种受支持语言生成完整 Lua 与 texts 变体。解析顺序是「当前游戏语言 → fallback_locale → 默认语言原文」。运行时在 LeanLocalization 刷新时重新选择缓存的脚本与文本，不重新扫描或解压 Mod。`localization.json`/语言资源损坏时整组本地化资源被忽略并告警，旧的默认 Lua 仍可运行。

编辑器的「剧情本地化」窗口按目标语言显示互斥覆盖率：总文本数 = 已翻译 + 使用回退 + 缺失；可只显示缺失项。这里的“缺失”表示目标语言和指定回退语言都没有译文，运行时最终会显示默认语言原文。统计完全来自当前 Story 数据，不调用或暗中接入机器翻译。

## 2. manifest.json

```json
{
  "format": 3,
  "package_format": 3,
  "story_schema": 2,
  "content_schema": 1,
  "min_host_version": "1.0.0",
  "tested_host_version": "1.1.0",
  "tested_game_version": "1.2.3",
  "id": "showcase3",
  "campaign_id": "demo_campaign",
  "name": "示例 Mod",
  "version": "1.1.0",
  "author": "somebody",
  "description": "一句话简介",
  "entry": "main",
  "campaign": {
    "new_game": true,
    "disable_official_events": true,
    "triggers": [
      {"type": "position", "position": "Center", "script": "train", "when_flag_set": "SOME_FLAG"}
    ]
  }
}
```

- `package_format`：`.lommod` 容器与 manifest 契约版本，当前固定为 `3`。v3 强制 `story-lua.sha256`、`package-content.sha256` 和稳定 `campaign_id`；独立作品要求 `campaign.new_game=true`，`play_mode=addon` 为 false；v1/v2 一律拒绝。
- `story_schema`：包内 `story/*.json` 源格式版本，当前固定 `2`。
- `content_schema`：包内 `assets/user/*/*/content.json` 格式版本，当前固定 `1`。
- `format`：兼容拼写，值必须与 `package_format` 同为 `3`。未知、旧版或互相冲突的声明都会被拒绝。
- v1/v2 manifest 和 Story 的 Combat/Battle 语义无法安全推断，也没有稳定 `campaign_id`，Editor 不会自动迁移或从 `id` 猜测。旧项目须由作者选择长期不变的战役 ID、重新配置相关节点并用 1.0.1 或更高版本重新导出。
- `id`：mod 包唯一 id（`[a-z0-9_\-]{1,64}`），作为 Lua 注册名前缀；它不是存档身份。
- `campaign_id`：战役唯一且跨包版本稳定的 id（同样匹配 `[a-z0-9_\-]{1,64}`），唯一用于生成 `mod_campaign_<campaign_id>` 存档命名空间。同一战役更新时不得改变，也不会回退为 `id`。
- `entry`：入口剧情脚本 id（`[A-Za-z0-9_\-]{1,64}`），必须存在；`lua/` 下所有脚本 id 同样由运行时复验。
- `min_host_version`（可选 SemVer）：硬门槛。当前 MortalModHost 低于它时，在注册脚本前明确拒载。
- `tested_host_version`（可选 SemVer）：作者最后测试的 Host 版本；当前 Host 更高时警告但继续加载。编辑器新导出默认填入随附 Runtime 版本。
- `game_version`（可选版本标识）：硬门槛，必须与 Unity 运行时真实 `Application.version` 精确一致，否则拒载。
- `tested_game_version`（可选版本标识）：作者测试的游戏版本；与 `Application.version` 不同时警告但继续加载。它与 Steam build id 不是同一字段，当前值可从 Host 启动日志查看。
- 四个兼容性字段仍可选；`min_host_version` 不得高于 `tested_host_version`，同时填写 `game_version` 与 `tested_game_version` 时二者不得矛盾。
- `name`、`version`、`author`、`description` 都是**作者自报元数据**，不能声明官方身份。运行时展示前会单行化、限长，并移除控制字符、双向覆盖/零宽格式字符与富文本尖括号。
- 未定义 `official`、`verified`、`signature`、`sha256` 等信任字段；手工向 manifest 添加这些字段不会影响 Host 计算的包指纹，也不会显示为官方内容。
- `campaign`（可选）：战役模式。
  - `new_game`：独立作品为 true，附加剧情（`play_mode=addon`）为 false。选择 MOD 只切换到该战役的存档页，不直接开局；只有明确点击“开始新战役”才使用当前选中的 `mod_campaign_<campaign_id>` / `_sNNN` 隔离槽开新游戏，并把首个脚本替换为本包 `entry`。
  - `disable_official_events`（可选，bool，缺省 false）：true 时本战役**禁用原版剧情事件**——返回 Free 时不自动启动无地点主线/支线，地图位置只保留本 mod 触发器（未命中则该位置默认活动不可用，需 mod 自带兜底触发器）。
  - `triggers`：自由模式触发器数组。`type="position"`：点击地图位置 `position`（PositionType 枚举 id：Mall/Center/Alchemy/Forge/BackMountain/Room1/Door/Study/Kitchen/Room2/Secret）时，该位置默认活动脚本替换为 `script`（同包脚本 id）。可选条件全部命中才生效（多条件 AND；**数组顺序=优先级**，运行时取第一个全部命中的触发器）：
    - `when_flag_set` / `when_flag_clear`：剧情 flag（即 `flag` 节点 AddStory 的 key，存档持久化）已设置/未设置。
    - `when_month`：整数 1~12，仅该月份生效。
    - `when_stage`：整数 1~3（旬：上/中/下），仅该旬生效。
    - `when_affinity`：`{"character": <人物 id>, "min": <整数>}`，好感度 ≥ min。
    - 也可以不写在清单里，而是在 story 中用 `free_trigger` 节点登记：打包时自动汇总进这里（清单里手写的排在前面，其次按文件名序 → 节点顺序；详见 §3.1）。
  - 默认官方主线/支线优先；`disable_official_events` 或 F7 临时开关生效时跳过官方任务判定，优先匹配 mod 触发器。
  - **触发器按战役隔离**：有活跃 mod 战役时只匹配当前战役 mod 的触发器；无战役时全部 mod 参与匹配、先加载者优先（加载顺序=文件名序）。
  - 触发器示例（练武场：好感事件 > 下旬晚练 > 默认闲逛）：

```json
"campaign": {
  "new_game": true,
  "disable_official_events": true,
  "triggers": [
    {"type": "position", "position": "Center", "script": "train_affinity", "when_affinity": {"character": "brother4", "min": 3}},
    {"type": "position", "position": "Center", "script": "train_dusk", "when_stage": 3},
    {"type": "position", "position": "Center", "script": "train_any"}
  ]
}
```

### 原版章节补丁（Host ≥1.4.9）

`manifest.vanilla_overrides` 为原版资源脚本名到本包章节 ID 的映射，例如 `{"ch1_1":"patch_intro"}`，由打包器从 Story 自动生成。同一作品不能重复声明同一原版章节（资源名按大小写不敏感比较）。原版＋MOD 模式仅匹配附加作品，战役仅匹配当前作品，纯原版模式不接管；多个同时启用的补丁命中同章时按包加载顺序选第一个并提示冲突。

Story 的 `vanilla_patch` 包含 `target` 与 `edits`。每项修改含 `find`（原调用片段）、`occurrence`（从 1 起的匹配次数）、`kind`（`say`/`option`）；可选 `text` 修改文字，`before`/`after` 添加原句前后的对白。`before_condition`/`after_condition` 使用 `source`（`mod`/`condition`/`flag_value`）、`flag`、`op`、`value`、`invert`；判断语义与普通旗标检定相同。`text` 缺省时保留原调用。选项只修改文字，不改变分支索引。

补丁章保留一个 `end` 作为 v3 编辑文档入口占位，不混入普通节点。编译器生成加载本机原章及应用修改的调用，新增文字进入本包 `texts.json`。原始章节和完整语言表只在编辑器内存读取，不写入 Story、素材或导出包。所有修改先在同一份原文中定位，重叠或无法定位时停止并报错，不猜测替代位置；未修改字节、局部作用域与原版流程保持原值。仅包含原版补丁的附加作品允许 `scenario.json` 的事件列表为空。

整章导入使用 `vanilla_import`，其中 `schema=1`、`target` 和有序 `origins` 保存原生语句及对应基准节点。每个原始节点的 `_editor.vanilla_origin` 为来源序号，复制步骤移除该序号。来源代码在原 Lua 作用域中执行，改写和新增节点复用普通编译器。`say.inherit_dialog=true` 沿用原生发言人与对白选项，`end.resume_original=true` 接回本段后续原版步骤。新增跳转限于同一逻辑段或紧邻的原生逻辑入口，新增 Combat/Battle 切场景续接会校验报错。

新整章导入使用 `vanilla_import.schema=2`，需 Host ≥1.4.11。`origins[].operations` 保存已解析的原版表达式和调用，节点字段保存当前编辑值。来源 `code` 用于原文校验。`native_action.operations` 是调用、赋值或返回的结构化数组。表达式包含字面值、名称、局部变量引用、成员、索引、列表、调用及运算。局部变量具有独立符号，嵌套分支中的同名变量保持各自作用域。`native_branch.condition` 保存条件表达式，`success/failure` 按节点 ID 指向成立和不成立的步骤。普通步骤可以省略 `goto`，按当前列表顺序过渡到下一步。插入时，编辑器重接相关跳转，沿用原有节点 ID。执行使用步骤分发表，章节长度不增加 Lua 局部函数数量。

`end.resume_node` 可在 schema 2 的 `resume_original=true` 时指定返回步骤，用于在分支尾插入内容后继续该分支原本的后继。普通剧情不使用此字段。旧散装 MOD 导入设置 `vanilla_import.external=true`，表示来源为玩家文件，始终按 MOD 内容标记。旧 schema 1 的原生作用域执行仍可读取和编译。

从游戏导入的结构化整章可插入一对一决斗（`combat`），通过 `win` 和 `lose` 指定续接步骤。Host 在同一次演出中保存局部值、普通 Lua 表、对白绑定和可重建的原版舞台，切换场景后从结果分支开始执行。战前已指定的原版后续章节也会保留。决斗及恢复期间暂停游戏进度存档，读档会放弃未完成的续接。导出这类作品要求 Host 1.6.21。旧式逻辑块、外部 Lua、任意 Lua 和战役（`battle`）继续受保护。遇到无法重建的场景对象或全局赋值时会在进战前报告。临时特效、音频和动画可在续接步骤重新设置。

决斗续接会保存实际经过的原生步骤直接写入的 `flowcharts.common` 特效参数。支持 `flash` 的 `FlashName`、`FlashDuration`，`shake` 的 `ShakeDuration`，以及 `shock` / `vshock` 的 `ShockPosition`、`ShockDuration`。以进战时的值为准，恢复时只写回参数，不重新播放特效。预检对从入口可达且后续能进入决斗的其他不支持写入逐步报告 `duel_untracked_write`。旧包需重新导出才能更新生成的 Lua。

Host 从包内 Story 构建来源缓存，每次加载作品后首次进入该章时与本机原文逐字核对一次，后续进入和节点切换查询缓存。未变原版节点与改写／新增节点分别分类，持续性演出、数值和流程改动、原版步骤删除／重排或原生逻辑改写按既有规则影响后续来源。1.6.0 不再按来源显示或嵌入画面水印；来源会话和包归属仍由 Host 管理，整章导入原文包含在作品包中。

## 3. story/*.json — 剧情脚本格式

```json
{
  "story_schema": 2,
  "id": "main",
  "title": "显示给玩家的标题",
  "mood": false,
  "start": "n1",
  "nodes": [ ... ]
}
```

- 章节的 `_editor.chapter_group` 保存编辑器分组，步骤的 `_editor.note` 保存节点备注。两者随源码保存，编译器保留现有演出行为。
- `mood`（可选，bool，默认 false）：心情气泡开关。false=每次 show 节点末尾与每次 say 节点前后发射 `mod_hide_mood()`（隐藏官方圆形情绪面板）；true=保留官方心情气泡。
- `nodes` 为节点数组；默认按数组顺序依次执行（隐式 goto 下一个节点）。
- 每个节点有唯一 `id`；任何节点可显式写 `"goto": "<nodeId>"` 覆盖顺序流。
- `choice` / `branch` / `dice` 的分支必须用 `goto` 指到目标节点 id。
- 多个前驱汇入同一节点（汇合点）合法。

### 3.1 节点类型（全量 77 种）

此表是当前全部合法节点。`combat` / `battle` 使用稳定的运行时内部基线，不向作者暴露场景预设；战斗能力只调用已反编译核验的原版接口，`mod_quest` 则是明确不接触原版 Mission ID 的宿主状态机。

**演出类**

演出动作可选 `wait_after`（非负秒数，默认 0），动作本身完成／启动后追加停留。`show`、`hide`、`rotate`、`focus`、`dim` 另可选 `wait_for_completion`（布尔，旧数据缺省 false）；组内会统一等待完成，不重复等待。新建登场／退场的编辑器默认值为 true。`cg kind=big` 可选 `color`（整数 0 白底、1 黑底、2 透明，默认 0），发射已确认的 `ShowBigPicture(key, color)`。

| type | 字段 | 说明 |
| --- | --- | --- |
| `parallel` | `actions`：2～32 个演出动作对象（含 `type` 及对应节点的字段，不含 `id/goto`） | 预载官方人物后，同一帧启动各动作；等待全部完成再走父节点的后继。具体范围与冲突规则见 §3.4。 |
| `render_priority` | 必填 `target`；按目标填写 `character`／`slot`／`name`／`tag`，可选 `order`、`enabled`、`wait_after` | 调整舞台对象遮挡顺序；具体范围和重置规则见“舞台渲染优先级”，要求 Host 1.5.12。 |
| `music` | `name`；可选 `op`("play"默认/"stop"/"fadeout")，fadeout 时 `seconds`(默认2) | 官方名继续 `PlayMusic` / `StopMusic` / `FadeOutMusic(seconds)` 后 **`wait(seconds)`**。`name` 以 `user:` 开头时是用户内容引用（§8），由运行时从**当前包** `assets/user/` 解析播放。禁止本机绝对路径 |
| `sound` | 播放时指定 `name`，淡出时可用空字符串。淡出需显式指定 `kind` 为 `sound` 或 `env`，`op` 为 `fadeout`，`seconds` 默认 1 | 普通音效调用 `mod_sound_fadeout(seconds)`，环境音沿用 `FadeOutEnvSound(seconds)`，两者均等待对应时长。播放时 `user:` 的 `audio_kind` 必须匹配声道 |
| `develop` | 库引用填 `key` 和 `library=true`。独立配置填 `key`、`name`、`template`、`points`、`money`、`sect`，可选 `description`。Host 1.8.9 新增 `icon`、`levels`、`reset_max`、`from_project`、`required_level`、`refund_percent`、`notify`、`unlock_text`、`extension`、`args` | 导出生成 `manifest.development_projects`。执行 `mod_unlock_develop(key)` 后按作品和项目编号保存进度。点数与门派规模为正整数，每点银两为非负整数。详见[自定义开发](#开发项目参数) |
| `scene` | `view` | 切换**原版官方背景**：先清除自定义背景，再 `runblock(flowcharts.view,"out")`；其余原版预载与切换行为不变。`view="out"` 只淡出；`"black"/"white"` 为纯色 |
| `background` | `action`(`set`/`show`/`replace`/`fadein`/`fadeout`/`clear`)；显示类必填 `image`(`user:` 图片)，可选 `fade`(默认0.5) | 使用当前包 `assets/user/image/` 的图片覆盖为舞台背景。`set/clear` 立即执行；其余动作按 `fade` 淡入/淡出并等待。换章、`goto_scene`、官方 `scene`、场景切换与热重载都会清理，不修改原版 View 资源 |
| `custom_cg` | `action`(`show`/`hide`)；show 必填 `image`(`user:` 图片)；可选 `fade`(默认0.5)、`scale`(正数百分比，默认100)、`x/y`(-100~100，默认0) | 在人物层前显示全屏 CG，保持图片比例；`scale` 为自动适配后的百分比，1.4.3 起无 10～300 范围限制，支持小数。`x` 正向右、`y` 正向上。show 替换上一张，hide 淡出并销毁；换章、换场景、换包自动清理 |
| `overlay` | 必填 `action`(`show`/`hide`) 与 `slot`；show 必填 `image`；可选 `position`(九宫格)、`scale`(正数百分比)、`x/y`(-100~100，默认0)、`opacity`(0~100)、`layer`(`back`/`front`)、`fade` | 多槽位前景/道具/插图/遮罩；同槽 show 替换、hide 独立清理。前后层相对人物分离，F5 可恢复，换章/换场景/换包统一清理。1.4.3 起 scale 无 10～300 限制。1.4.4 起 x/y 在九宫格的 ±32% 舞台锚点上叠加舞台宽高百分比，右/上为正，保持图片比例 |
| `show` | `character`, `position`；可选 `portrait`(默认normal), `facing`(默认right), `fadeDuration`(0), `moveDuration`(0), `appearance`, `initial_x`, `initial_y` | 加载并显示人物。初始偏移以站位为基准，正值向右、向上，单轴省略时为 0，需要 Host ≥1.5.10。`appearance` 仅用于 `player`，值为 `game`/`original`/`beautified`，需要 Host ≥1.1.2。story.mood 为 false 时追加 `mod_hide_mood()`。[赵活外观](software_usage.md#赵活外观与立绘预览) |
| `portrait` | `character`, `portrait`；可选 `fade_out`（默认0.5）、`fade_in`（默认1.5）、`brighten`（布尔值，默认不改变明暗）、`wait_after` | 独立人物换表情，不显示对白。人物必须已登场；先淡出旧表情、换图、再淡入，等待两段完成。时长为非负秒数，0立即完成。保留站位、朝向、偏移和旋转。`brighten=true` 在新表情淡入前通过 `mod_char_dim_mode(character,false,"until_dialogue")` 点亮人物，下一句对白恢复自动明暗；省略或 false 保持旧明暗行为。支持官方和用户人物，也可放进同时执行组。基础换表情需 Host ≥1.3.6；变亮选项需 Host ≥1.5.1，导出时自动提升最低版本 |
| `mood` | `enabled`（bool 必填）；可选 `character`, `icon`, `offset_x`, `offset_y`, `wait_after` | 不指定人物时控制全场自动气泡（Host ≥1.3.6）。指定已登场的人物时，`enabled=true` 按 `icon` 独立显示气泡，不改变立绘；false 仅隐藏该人物。`icon` 默认 `auto`（恢复跟随表情），可选 `shock/silent/angry2/nervous1/laugh1/shy/nervous3/nervous4/nervous2`。单人设置独立于自动开关，离场、换章或关闭全场时清除；压暗时隐藏，解除压暗后恢复。`wait_after` 为设置气泡后追加的非负停留秒数，默认 0；连续气泡步骤可据此编排转换。原版人物需 Host ≥1.4.1，自定义人物需 Host ≥1.4.2 |
| `move` | `character`, `from`, `to`；可选 `duration`(默认1) | 移动并 `wait(duration)`。Host 1.6.3 起延续人物已有的纵向偏移，重新登场时重置 |
| `face` | `character`, `facing` | 转向 |
| `hide` | `character`；可选 `fadeDuration`(默认0) | 隐藏人物 |
| `hide_all` | 可选 `fadeDuration`、`wait_after`（非负秒数，均默认0） | 所有官方和自定义人物同时退场，立即清除人物气泡。零时长调用 `mod_char_hide_all()`，兼容 Host ≥1.4.11；正时长调用 `mod_char_hide_all(fadeDuration)` 并等待淡出，需 Host ≥1.4.15，再执行动作后停留 |
| `focus` | `character` | `characters.Focus` |
| `offset` | `character`, `x`, `y`, `duration`；可选 `absolute`(bool，默认false)、`scale`(正数百分比) | 人物偏移与等比缩放。x/y 为 1920×1080 舞台单位，右/上为正，支持小数；absolute=true 从当前站位锚点定位，否则累加当前位置。scale=100 为素材默认体型，省略则保留当前缩放。填写 absolute 或 scale 时走 `mod_character_layout` 并等待 duration，需 Host ≥1.4.4；显式重新登场恢复默认体型。未填新字段时，官方角色仍走 `runwait(characters.MoveOffsetCoroutine(id,x,y,t))`，用户角色仍走 `mod_char_offset` |
| `say` | `text`；可选 `character`, `portrait`, `mode`("character"默认/"think"/"narrative"/"center"/"center2"/"offscreen")，可选 `mood_icon`, `mood_character`, `voice`，`font_size`(0~200整数，默认0)，`text_align`（`default`/`left`） | `mood_icon` 仅作用于本句，结束后恢复此前气泡及偏移，需 Host ≥1.4.10。省略时沿用现有气泡，取值同单人 `mood.icon`，另有 `hide` 临时隐藏。`mood_character` 默认使用发言人，旁白或沿用原版发言人时可显式指定已登场人物。本句 `auto` 跟随人物表情。字号调节只影响本句正文，0使用游戏默认，原文与已读 key 保留。`text_align=left` 仅对 narrative/center/center2 的本句正文靠左对齐并保留 5% 左右留白，保留原垂直对齐，在下句开始前或清舞台时恢复原布局；其他模式忽略。默认沿用游戏布局。需 Host ≥1.3.6。对话/内心独白(带os_mask)/旁白/居中旁白。**已读机制**：文本不裸进 Lua，发射 `say(luamanager.GetStoryText("MOD_<modid>_<scriptid>_<nodeid>"))`（无 modid 时兜底 "MOD"），文本本体进 texts.json 由运行时注册。**`voice`**（可选）：用户音频引用，如 `user:mohui.line_01`；进入本句前 `mod_play_voice`（先停上一句），`say()` 返回后 `mod_stop_voice`。语音走独立通道，`sound` / `StopMusic` 不停它。禁止绝对路径与官方音效名 |
| `choice` | `options`: `[{"text","goto"}]`（2~4 项）；可选 `dialog`(默认"Options"，皮肤见 §3.3) | 选项菜单 `choose()`，普通选项支持逐项[解锁条件](#选项解锁条件) |
| `shock` | `character`；可选 `duration`(默认0.5) | 人物震动并等待该时长。单独的官方角色步骤沿用 common `shock`，同时执行组内使用 Host 独立人物震动；`user:` 角色也走独立立绘，结束后恢复位置。1.5.20 起支持同组不同原版人物分别震动。 |
| `mask` | `show`(bool) | 手动控制独白遮罩 `os_mask.Show`。同一章节内，独白结束后仍保留手动开启的遮罩，直到执行关闭遮罩的步骤。 |
| `intro` | 可选 `intro_source`（默认 `official`，另可选 `character` 或 `custom`）。official 填原版人物 ID，character 填有介绍卡的自定义人物引用，两者均使用 `character` 字段；custom 必填 `name`,`text`，可选 `title`,`image`（`user:` 图片引用或包内 `assets/` 下的 PNG/JPEG/GIF）、`image_scale`(正数百分比，默认100)、`image_x`/`image_y`(-30~30，默认0) | official 调用原版 `runwait(intropanel.Show(character))`；custom 调用 `mod_prepare_character_intro(title,name,text,image,scale,x,y)`。1.4.3 起 image_scale 无 40～160 限制；x 正数向右、y 正数向上，无图时隐藏头像区域 |
| `effect` | `name`；可选 `x/y`、横纵倍数 `a/b`(默认1)、实例 `c`(1复用，其他值叠加)、`play`(bool默认true)；1.4.5 新增 `space`(`world`/`screen`)、`rotation`(默认0度)、`speed`(默认1，≥0)、`stop_after`(≥0秒)、`clear/restart`(bool默认false)、`tag`(字符串) | 详见下方特效控制。新建步骤默认为 screen、50/50；缺省 space 的旧数据保持 world、0/0。位置／缩放／角度支持有限小数，a/b 允许负数与0；所有数值须可表示为 Unity float。后台停止不等待，`wait_after` 控制步骤停留。新字段需 Host ≥1.4.5 |
| `transition` | `phase`("in"/"out")；可选 `dir`(默认"lr"，lr/rl/tb/bt) | 黑场转场 `runwait(transitionblack.TransitionIn/Out(dir))`。**必须成对使用**：TransitionIn 隐藏剧情 UI 并盖满黑幕，TransitionOut 才恢复；有 in 无 out 时编译器警告（画面会一直黑屏） |
| `camera` | `name`, `active`(bool)，可选 `duration`、`exclude_characters` | 镜头滤镜，如 stage-memory/stage-dream/stage-fire/stage-blurdim；`stage-gray-100` 是游戏自带的黑白（全灰度）滤镜。`duration` 为非负渐入／渐出秒数，0 或省略为立即切换；`exclude_characters` 是「滤镜后渲染的人物（保持原彩）」ID 数组，支持原版与 `user:` 人物。所选人物及气泡在场景后处理之后、对白和黑幕之前绘制，其他舞台人物继续在滤镜前渲染；对应滤镜淡出结束后恢复原顺序。扩展字段需要 Host 1.5.10 |
| `block` | `flowchart`("view"/"common"), `name`；可选 `vars`: `[{"name","value"}]` | 通用 flowchart 块调用：`getvar` 逐个赋值后 `runblock(fc, name)`。覆盖 out_white/shake/flash/vshock 等 |
| `cg` | `action`("show"/"hide"), `kind`("picture"/"item"/"big"/"map"/"march"/"family"/"title")；可选 `key`, `key2`, `n1`, `n2` | mainui 图片/地图/家谱/标题：`ShowPicture(key)`/`HidePicture`/`ShowItemPicture`/`ShowBigPicture`/`ShowMap(key,key2)`/`ShowFamilyTree(key,key2,n1,n2)`/`DisplayTitle(key)` 等。picture/item/event/big 的 `key=user:...` 可引用本包 image/item/martial 的主图；自定义 picture/item 及 item/martial 图标复用需要 Host 1.5.13。大图支持 `background_only=true`（仅显示底色，无需 key）；可选 `fade_in` 为每段淡入秒数（默认1），纯底色只执行第一段，图片为底色与图片两段；自定义图片大图与底色扩展需要 Host 1.5.9。 |
| `dim` | `character` 或 `all=true`，`dimmed`(bool 必填)，`mode`(可选) | `manual` 持续保持亮暗，`until_dialogue` 保持到下一句对白，`auto` 立即恢复自动。旧作品省略 `mode` 时仍持续保持，新步骤默认 `until_dialogue`。临时和恢复自动需要 Host 1.5.1。`all=true` 对执行此步时已登场的原版与自定义人物生效，需要 Host 1.6.14。 |
| `message` | `text`（必填非空，多行合法） | 系统提示 `mainui.DisplayMessageText(text)` 显示**原文**（DisplayMessage 走本地化 key 解析，用 Text 版避免自定文本被当 key 查空） |
| `rotate` | `character`, `angle`(int 必填，默认 180), `duration`(float 必填，默认 1，>0) | 人物旋转到绝对 Z 角度，保留正负方向与圈数；0→355 为逆时针 355°，0→360 为整圈，355→360 为继续 5°。官方角色走 `characters.Rotate(key, angle, duration)`，Host 包装其原版旋转入口；`user:` 角色走 `mod_char_rotate` 后等待相同时长。大角度修正需要 Host 1.5.2，Lua 接口与旧包格式不变 |
| `dayenv` | `day_type`（int 必填，1=白天 / 2=晚上） | 日夜环境 `luamanager.SetGameDayEnvironment(day_type)`。**字段名 day_type**：避免与节点通用键 "type" 冲突 |

**数值/状态类**

| type | 字段 | 说明 |
| --- | --- | --- |
| `stat` | `key`, `delta`；可选 `waitDisplay`(默认true), `display`(默认1), `mode`(默认"") | 主角属性增减 `statmodifymanager.Player(key, delta, mode, display)` |
| `stat_set` | `key`, `value`；可选 `update`(bool默认false) | 绝对设置 `SetPlayer(key, value)`；update=true 用 `UpdateSetPlayerStat`（title 等用） |
| `character_title` | `character`、称号 `action`（`keep` / `set` / `hide` / `reset`）；可选姓名 `name_action`（`keep` / `set` / `reset`，缺省 keep）；对应设置操作必填 `title` / `name`（单行，最多 80 个 UTF-16 字符）；可选 `wait_after` | 编辑器显示“修改姓名与称号”，赵活 `player`、原版人物和 `user:` 人物共用此节点，无需先登场。姓名、称号独立保持、设置或恢复，称号还可隐藏；只改姓名时令 `action=keep`。作用于后续人物对白名牌，跨章持续生效并随当前作品存档保存；赵活恢复称号后继续按原版“称号”数值属性显示。称号功能需 Host 1.5.4，新增姓名操作需 1.5.5，打包自动提高最低版本。原 1.5.4 称号节点无姓名字段时继续保留原效果和 Lua 输出 |
| `character_profile` | `character`、`op`（meet/forget/unlock_biography/lock_biography），页操作另填 `page` | 操作本包独立自定义人物的认识状态或传记页，保存到作品隔离存档；页码、等级与资料规则见 §8，要求 Host 1.5.10。 |
| `affinity` | `character`, `delta`；可选 `show_message` | 人物好感度 `statmodifymanager.Character(character, delta, display)`；1.5.10 起支持本包独立 `user:` 人物，正负值分别升降，保存在作品隔离槽，范围 0～100 |
| `talent` | `talent`, `level`(±1) | 原版天赋 `statmodifymanager.AddTalent(id, level)`；独立自定义天赋使用 `user:` 引用并调用 `mod_talent(id, level)`，需要 Host 1.5.8 |
| `item` | `kind`("book"/"misc"/"special"/"consumable"), `item`, `count`(默认1)；可选 `remove`(bool默认false) | 原版物品走 `AddBook/AddMisc/AddSpecial(id,count)`，原版 remove 仅 book/misc。1.4 的 `user:` 内容走 `mod_item(kind,id,count)`；consumable 仅允许用户消耗品 |
| `use_item` | `item`，必须是本包 `user:` 养成消耗品引用 | `mod_use_item(item)`；实际应用属性效果并扣除一件；决斗专用药由决斗道具入口使用 |
| `flag` | `flag` | mod 剧情 flag：`statmodifymanager.AddStory(flag)` + `modflags[flag]=true` |
| `custom_flag` | `key`、`op`、`value` | 本次连续剧情的整数旗标，未设置时按 0 判断。Host 1.9.4 起，战役或决斗后直接返回同一包预定的章节时保留其值。名称允许中文，1 至 64 个字符，禁止首尾空白和控制字符。`set` 赋值，`add` 增减，超出 Int32 范围时停在边界。 |
| `custom_flag_check` | `key`、`op`、`value`、`success`、`failure` | 按 `>=`、`>`、`<=`、`<`、`==` 比较整数。条件成立走 success，否则走 failure。与原版旗标、剧情标记、事件变量分开，读写 Host 的本次剧情表 `modvars`，不写存档。 |
| `game_flag` | `flag`, `value`；可选 `op`("set"默认/"add") | 官方任务 flag：`SetFlag(id, 状态)` / `AddFlag(id, ±增量)`。**id 必须是游戏已有 FlagData**（14_属性与Flag 表），否则游戏静默忽略 |
| `enemy` | `op`("team"=向心力/"level"=门派规模/"people"=门派人数/"id"=选择当前敌对门派), `enemy`(战役门派 id), `value`(变化量，id 操作不需要), `display`(仅 team/people 使用，默认1) | 修改 **Battle 多人战役**使用的门派状态 `ModifyEnemyTeam/Level/People/Id`；不配置 Combat 一对一决斗敌人 |
| `battle_skill` | `op`("set"/"active"/"reset"), `key`(reset 不需要), `index`(set 用, 默认2), `active`(active 用, 默认1) | 战场技能 `SetPlayerBattleSkill/SetBattleSkillActive/ResetBattleSkill` |
| `combat` | 必填 `character`, `background`, `win`, `lose`；可选对手 HP/气力/六维/评语/`talents`/行动概率；可选 `player_*` 与 `player_talents` 覆盖本场赵活 | 对手与赵活都只写本场 `CombatStat`。对手只填 `max_health` / `max_stamina` 时会以该最大值满血/满气开场；填写 `health` / `stamina` 才覆盖初始值。赵活未填的字段仍走官方 `SetPlayerStat` 从 `GameStat` 抄值。`player_*` 不写 `SaveSystem`/`PlayerStatManagerData`，战后赵活存档属性自然恢复。`talents`/`player_talents` 为官方 CombatSkill |
| `battle` | 必填 `win`, `lose`；可选 `title`、`friend_health` / `enemy_health`、`friend_factions` / `enemy_factions`（`{id,people}`）、`friend_characters` / `enemy_characters` | 各方总人数 = 各阵营 people + 具名角色，至少 1。阵营必须是已有 `BattleLevel.NameKey` 的 id。具名角色仅限可生成的官方人物。标题写 `ReadyPanel._enemyNameText`；血量克隆 `HealthData`，不改官方资产。旧 `friend_people` / 单数 `friend_faction` 拒绝 |

决斗和战役节点的可选 `music` 使用原版曲目 ID（例如 `危險_002`），或本包中类型为音乐的 `user:` 音频。留空使用关卡音乐。选择曲目后由 Host 在进场时播放，战役开打后继续使用所选曲目。决斗胜利曲沿用原版。使用此字段导出的包要求 Host 1.6.8。

决斗可选 `round_dialogues`，每条包含正整数 `round`、发言方 `speaker` 及 `text`。`speaker` 为 `player` 或 `enemy` 时由交战方发言。选择 `player_guest` 或 `enemy_guest` 时需填写 `character`（官方人物 ID 或本包 `user:` 角色），使用对应一侧的第三人对白框。对白在对应回合后按列表顺序播放，可用 `<节点 ID>.round_dialogues.<从 0 开始的序号>.text` 翻译。设置正整数 `round_limit` 后，台词回合必须在结束回合以内。双方完成该回合且仍存活时，播完该回合台词后跳到可选的同章 `draw` 目标。省略 `draw` 时走 `win`。回合设置需要 Host 1.6.14，第三人对白需要 Host 1.6.16，僵持分支需要 Host 1.6.27。

| `battle_result` | `win`, `lose`；可选 `kind`("any"/"combat"/"battle"，默认 any)，`any` 或 `combat` 可选 `draw` | 读取 Host 按完整包指纹和剧情 id 绑定的最后结果。决斗的限回合僵持使用 `draw`，需要 Host 1.6.27。无匹配结果或缺少对应目标时报错。终止节点，不允许额外 goto |
| `reward` | `entries`(1~32)：`kind`=stat/affinity/talent/item/flag，`key`，非 flag 用 `amount`，item 另用 `category`=book/misc/special | 编译期展开为现有 `Player` / `Character` / `AddTalent` / `AddBook|Misc|Special` / `AddStory` 与 `modflags`，不发明奖励存档系统 |
| `result_screen` | `title`（非空）、`entries`（同 reward）；可选 `text` | 先用原版 `mainui.DisplayMessageText` 显示作者填写的标题与说明，再按顺序执行 `reward` 的现有原子接口；这是作者友好的组合节点，不创建自定义结算 UI |
| `custom_shop` | `items`(1~64)：`category`=book/misc/special、`item`(原版物品 id)、`count`(1~9999，默认1)，可选 `condition:{source,key,invert?}`；节点可选 `discount`(0/1，默认0) | Host 临时替换 `ShopDatabase` 三类库存并打开原版 `ShopPanel`，关闭或故障时恢复原库存。source=mod 读取本章 `modflags`，source=condition 调原版 `checkpointmanager.Condition`。discount=1 使用原版统一 50% 折扣；原版没有公开逐商品价格接口，`price` 字段会被拒绝 |
| `stat_check` | `key`, `op`(>=/>/<=/</==), `value`, `success`, `failure` | 读取 `LuaManager.GetStatData(key,1)` 后二分；属性目录包含现版 54 项，心上人使用 `key="lover"` 按编号 `==` 检定，防御使用 `combat-defence` |
| `affinity_check` | `character`, `op`, `value`, `success`, `failure` | 原版读取 `Relationships.Get(type).Value`；1.5.10 起本包 `user:` 人物读取作品隔离槽中的自定义好感 |
| `item_check` | `category`=book/misc/special, `item`, `success`, `failure`；可选 `invert` | Host 只读调用原版 `ItemDatabase.HasItem`；未知 id 运行时 fail-closed |
| `talent_check` | `talent`, `op`, `value`, `success`, `failure` | Host 只读读取原版 `PlayerStatManagerData.Talents.Get(id).Level` |
| `flag_check` | `source`=mod/condition/flag_value, `flag`, `success`, `failure`；布尔来源可选 `invert`，flag_value 必填 `op/value` | 分别读取 `modflags`、`checkpointmanager.Condition` 或 `tonumber(luamanager.GetFlagData)`；二分节点不允许额外 goto |
| `activity` | `kind`=training/study/forge/alchemy/custom，`stat`,`op`,`value`,`success`,`failure`；可选 `message`,`time`=none/round/month、成功/失败奖励表 | 编译期组合现有系统提示、`GetStatData` 检定、`NextRound/NextMonth` 与 `reward` 原子接口，不引入新活动引擎 |
| `mod_quest` | `quest`(安全 id), `op`=start/update/complete/fail；可选 `message` | 操作 Host 自有任务状态机，按包 id 和完整 SHA-256 隔离，不调用 `MissionManager`，不占用官方 Mission ID。同一轮跨章节及往返 Story/Free 时保留，重启或新开战役后清空。编辑器每次成功发起新的 F5 试玩时会清空试玩槽的任务。测试更新或结算时，请从开始任务的步骤跑起。 |
| `quest_check` | `quest`,`state`=inactive/active/completed/failed,`success`,`failure` | 读取同包任务状态并二分；未知任务为 inactive，非法状态迁移在运行时拒绝 |
| `persistent_var` | `key`(安全 id), `op`=set/add, `value`(Int32) | 设置或增减当前 MOD 隔离手动槽的 Host sidecar 整数变量。只允许 `SaveSystem.CurrentSlot` 属于当前 `campaign_id` 的 `mod_campaign_<campaign_id>` / `_sNNN` 命名空间；修改先留在内存，原版手动/自动存档成功返回后原子写入，不修改 GameSave schema |
| `persistent_check` | `key`,`op`(>=/>/<=/</==),`value`(Int32),`success`,`failure` | 读取同一隔离手动槽 sidecar 后二分；缺失变量为 0。普通存档槽、F5 试玩槽、其他 MOD 槽一律拒绝访问 |
| `mission` | `name`, `key` | 任务操作 `statmodifymanager.Mission(name, key)`：`Mission("Main","M0001")` 推进主线 / `Mission("S2200","clear")` 清支线 |
| `time` | `op`("set"/"round"/"month"/"mission")；set 用 `year,month,stage`；mission 用 `name,year,month,stage` | 时间 `SetGameTime/NextRound/NextMonth/SetMissionTime` |
| `autosave` | 可选 `kind`("story"默认/"free"/"prologue")；可选 `save_button`(0/1，单独控制存档按钮) | `AutoSave()/AutoFreeSave()/PrologueSave(mode)`；`save_button` 单独 emit `ToggleSaveButton(n)` |

1.4 的玩法内容沿用 `content_schema:1`，新增 `item`、`martial`、`support`、`skill` 类型，详细字段见[用户内容库](user_content.md#自定义物品功法援助与招式)。`item`、`item_check`、奖励的物品 ID 可引用本包 `user:` 内容：book 对应 martial，misc/special/consumable 对应同类别 item。事件结果的 item 动作也可使用 `key=user:...`。`custom_shop` 仅允许 book/misc/special，明确拒绝原版界面不展示的 consumable。类别不符、缺失定义或非法引用会拒绝打包。

在「决斗 → 决斗效果」分别添加我方 `player_effects` 和对手 `enemy_effects`。可按名称或 ID 搜索原版增益和减益，例如 `"player_effects":["S905","S907"],"enemy_effects":["D101"]`。每方最多 16 个不同的效果，同一效果可分配给双方。天赋初始化后按列表顺序添加，跳过该方已有的同键状态。持续回合和触发条件沿用原版，效果仅用于本场，不会解锁天赋。支援在援助栏选择。非空列表需要 Host 1.7.2，仍使用 v3 包格式。

`combat` 可选 `player_supports`、`enemy_supports` 字符串列表，各最多 16 项且不重复。列表可混填原版支援 ID（例如 `C011_1`）与本包 `user:` support 引用。`player_skills`、`enemy_skills` 各最多 8 项且不重复，使用本包 `user:` skill 引用。自定义援助和招式需要 Host 1.4.0，原版支援需要 Host 1.6.16。导出时按实际内容设置最低版本。

`combat.background` 保留 `center`、`backmountain` 等既有场景 ID，也接受决斗专用清单 `editor_data.combat_backgrounds` 中的 `combat:<Sprite.name>`，如 `combat:back_combat_backmountain_1`。当前收录 28 项；这些 ID 不可用于 `scene.view`，也不是 `user:` 图片或可自行填写的 Addressables 路径。Host 按原版 `CombatLevel.BackImage` 的精确 Sprite 引用加载，图片不打入作品包。只有使用专用 ID 的导出包自动提高最低 Host 要求到 **1.6.2**，旧背景的最低要求不因此改变。

官方决斗人物按 `EnemyStat.Name` 与冻结的剧情 normal 立绘／`AvatarAddressKey` 关联消除同名形态歧义；例如 `girl5` 和入魔外观不再因共用名称而冲突。运行时克隆身份与动画配置，清空原版关卡的事件、胜负及条件结果旗标，保留本场作者数值；不要求选择固定 CL 或固定血量预设。

**流程类**

> 原版术语：`Combat` 是一对一决斗，`Battle` 是带门派人数、阵型与战场技能的多人战役；两套关卡编号不能混用。

| type | 字段 | 说明 |
| --- | --- | --- |
| `branch` | `cases`(≥1)；可选 `source`("mod"默认/"game"/"stat"/"flag_value"/"condition")。键字段：source=stat 时用 `stat`（属性 id，editor_data stats 清单），其余来源用 `flag`（非空） | 条件分支，五来源：mod=按 modflags 是否已设；game=官方检查点 `checkpointmanager.Switch(flag)`；stat=主角属性 `luamanager.GetStatData(stat, 1)`；flag_value=官方任务旗标 `tonumber(luamanager.GetFlagData(flag))`；condition=官方条件检查点 `checkpointmanager.Condition(flag)`（bool）。case 结构按来源：mod/condition 用 `[{"value","goto"}]`（value 仅 1/2：mod=已设/未设，condition=真/假）；game 用 `[{"value","goto"}]`（任意整数）；stat/flag_value 用 `[{"op","value","goto"}]`（op 缺省 ">="，允许 >=/>/<=/</==）。未命中一律 else 落顺序下一节点（末节点且未覆盖全部取值 → LomcError；mod/condition 两 case 齐则覆盖） |
| `branch`（多条件） | `source:"multiple"`、`conditions`（至少一条）、`success`、`failure`，可选 `match:"all"`（默认）或 `"any"` | 每条条件可从同样的五种来源选择。`mod`／`condition` 条件填 `flag`，用 `invert:true` 检查不成立。`game`／`flag_value` 条件填 `flag`，`stat` 条件填 `stat`，这三种还需填整数 `value`，可选 `op`（`game` 默认 `==`，其余默认 `>=`）。按列表顺序判定，得到结果就跳往成立或不成立节点。 |
| `dice` | 必填 `max`(1～9999)、`header`、`bands`(2～4 条)；可选 `bonus`、`bonus_name`、`bonus_status`。除最后一档外每档必填递增的 `upper`，且须位于 bonus～max+bonus-1 的可达总点数内；每档必填 `text`,`goto` | 不再选择 `CH_*` 官方检查点。Host 生成 0～max 的随机点数并加上明细合计或固定 bonus，按从低到高的 upper 匹配结果；最后一档接收剩余点数。界面继续复用原版 `DiceMenuDialog`，各档文字和跳转均由作者直接设置 |
| `legend_text` | `text`（非空、多行，每步最多 5000 个 UTF-16 字符单位） | 执行时将正文记入本局传奇。以 MOD、章节、步骤去重，保留首次记录的正文和解锁顺序。结局保存传奇后，在讲经堂的传奇档位阅读或导出。导出含此节点的作品要求 Host 1.6.22。 |
| `goto_scene` | `scene`("Free"/"Title"/"Combat"/"Battle"/"GameOver"/"End"/"Story"/"DemoEnd")；可选 `key`(Combat=战斗id/Battle=战役id/GameOver=死亡画面id/End=结局标识), `next`, `title`, `desc`(均为 str，仅 End/GameOver 用), `image`(str，**仅 End 用**：`user:命名空间.图片ID` 或 `assets/ending.png` 这样的旧版包内路径) | 普通场景仍为 `luamanager.ChangeScene(scene,key,next)`。**End 特例按原版汗青书流程**：缓存自定义标题/正文/插图 → `runwait(endgamepanel.Open("__MORTAL_MOD_END__"))` → 玩家确认 → 黑幕 → Title；运行时 patch 真正的 `EndGamePanel`，完整复用官方版式；`image` 写入左页 `_picImage`，留空时借原版结局 20047 的 Picture 占位；图片缺失/损坏只警告并回退占位。End/GameOver 的 next 无效（原版按钮固定为读档/标题），旧值忽略并警告（旧兼容值 Story 按 Title 处理、不警告）。只有不带自定义内容且给官方 key 时才直接打开官方结局条目（按原版解锁/记录并给警告）。mod 专属 End key 若无 title/desc/image、mod 专属 GameOver key 若无 title/desc，直接校验失败，避免空白卡 |
| `panel` | `panel`("martial"/"weapon"/"poison"/"cg"/"cgvideo"/"shop"/"newshop"/"credit"/"endgame")；可选 `key`(cg/cgvideo/endgame 的 id), `discount`(shop 用, 默认0), `mode`(martial 用, 默认0) | 打开系统面板，除 newshop 外均 `runwait`：`martialpanel.Open(mode)`/`weaponupgradepanel.Open()`/`poisonupgradepanel.Open()`/`cgpanel.Open(key)`/`cgvideopanel.Open(key,0)`/`shoppanel.Open(discount)`/`shoppanel.NewShop()`/`creditpanel.Open()`/`endgamepanel.Open(key)` |
| `wait` | `seconds` | `wait(seconds)` |
| `end` | 可选 `next_script` | 有：`SetNextScript("MOD_<modid>_<id>")`+`Init()` 链到同包脚本；无：`ChangeScene("Free","","")` 回自由模式 |
| `free_trigger` | `position`(地图位置 id：Center/Mall/Alchemy/Forge/BackMountain/Room1/Room2/Door/Study/Kitchen/Secret)、`script`(同包脚本 id)；可选 `when_month`(`any` 或 `"1"`~`"12"`)、`when_stage`(`any`/`"1"`/`"2"`/`"3"`)、`when_flag_set`、`when_flag_clear`、`when_affinity`(人物 id，留空=不判定)、`when_affinity_min`、`note`(只给自己看的备注) | **声明型节点**：本身不产生任何运行时指令，只登记一条自由模式触发器；打包时自动汇总进 `manifest.campaign.triggers`（清单里手写的排在前面，其次按「文件名序 → 节点顺序」）。因此它可以放在 `end` 之后而不影响收尾校验——判「末节点能否收尾」时会跳过声明型节点。打包器在顶层 `node_free_triggers` 保存本次生成项的快照；再次导入导出时先移除旧生成项，再按当前节点登记，因此修改或删除节点会同步生效。手写清单项保留原优先级；请勿手改该快照。好感度下限必须为 Int32 整数。放在剧情中间时按普通节点顺延到下一个节点 |
| `death` | 新建时跨章节自动分配未使用的专用编号，从 `900001` 起，可手动改成 ≥900000 的数字。原版死亡画面使用 `goto_scene` → `GameOver`。`text`（必填非空，多行合法）、`death_id`（必填）；可选 `title`（str，缺省「勝敗乃兵家常事」）、旧字段 `next` | **死亡文本**：黑屏过渡（view="black"）→ `mod_set_death_text(title, text)`（两参 lua_str 字面量，**不进 texts.json / 已读系统**）→ `luamanager.ChangeScene("GameOver", death_id, "Title")` 进**官方 GameOver 死亡画面**（黑底红字 + 读档/标题按钮，见 §6）；原版不读取自定义 next，旧值忽略并警告。`death_id` 必须是 ≥900000 的 mod 专属数字 id（否则 LomcError，见「死亡/结局 id 约定」）。终止节点（自带流转，不允许显式 goto，可作末节点收尾） |
| `raw` | `code` | 原生 Lua 逃逸口：原样插入代码（多行合法）。**机制兜底**：任何节点表达不了的官方机制用它 |
| `native_action` | `operations`，可选 `wait_after` | 普通章节可执行已登记的原版调用与赋值，也可从章节返回。结构化整章使用同一节点承载原版操作，编译时保留原作用域和来源。 |
| `native_branch` | `condition`、`success`、`failure` | 普通章节和结构化原版整章均可使用表达式分支。成立和不成立分别指向本章的实际节点 ID。 |

`say` 可选整数 `text_speed`。1～200 指定本句逐字显示的速度（字/秒），省略或为 0 时使用游戏速度。指定速度的作品要求 Host 1.6.17。

`say` 可选布尔值 `auto_continue`。设为 `true` 时按本句文字显示进度自动执行下一步，并在句末停止本句剩余的配音。正文中的显式停顿仍按原版标签执行。该开关需要 Host 1.6.18。

`say` 可选数值 `auto_wait_seconds`，范围 0～60 秒，支持小数。「显示完自动接续」或游戏全局自动播放时，从本句文字显示完毕起停留指定秒数。全局自动播放会继续等配音结束。省略或设为 0 时沿用默认节奏，正值需要 Host 1.6.19。

### 3.2 常用取值（以 data/editor_data.json 为权威清单，schema 2 起带中文名）

- 站位 position：`SL L1 L2 M R1 R2 RM2 SR …`（共 36 个，S=屏外 L=左 M=中 R=右 B=后 C=央）
- 表情 portrait：`normal nervous1..3 angry1 angry2 laugh1 gloomy2 …`（按人物配置，缺失时游戏回退第一张立绘）
- say mode：`character` 对话 / `think` 内心独白 / `narrative` 旁白 / `center` 明体居中旁白 / `center2` 行书居中旁白 / `offscreen` 无立绘画外音
- stat key：`mental(心相) money(银两) disposition behaviour karma fame talking team …`（31 个）

#### 选项解锁条件

普通选项可以在每行加入 `conditions` 和可选的 `match`。每行 1～16 条，默认 `all`，也可以设为 `any`。未满足条件时原位置灰，原选项序号、翻译键、跳转及 `remember` 保持不变。至少留一项不写这两个字段，选项原文和译文均不要用 `~` 开头。此功能不适用于 `Talk`。

```json
{"type":"choice","id":"ask","options":[
  {"text":"陪夏侯兰去雪山","goto":"snow","match":"all","conditions":[
    {"type":"stat_check","key":"lover","op":"==","value":5},
    {"type":"custom_flag_check","key":"约定","op":">=","value":1}
  ]},
  {"text":"独自下山","goto":"leave"}
]}
```

每条条件只填写检定的输入字段和 `type`。可用 `stat_check`、`affinity_check`、`custom_flag_check`、`flag_check`、`item_check`、`talent_check`、`persistent_check`、`quest_check`。禁止填写跳转、节点 ID 或脚本。心上人用 `lover` 与 0～99 的心系编号作相等比较。详见[编辑器操作](author_tools.md#给选项加解锁条件)。

### 3.3 选项菜单皮肤（choice.dialog）

`Options` 是默认的普通菜单，包含 2–4 项，每项填写 `text` 和 `goto`。`Talk` 使用原版「休憩」议题面板，包含 1–31 项，可填写 `menu_title`。每项另可填写 `kind`（默认 `event`）、`action` 和 `contribution`（默认 0）。议题中至少有一项零消耗。Host 通过 `BreakOptionButton` 显示原版四列，选中自定义议题后按配置扣点，再进入对应分支。面板标题和议题名称通过 `texts.json` 注册。

原版章节补丁可在 `vanilla_patch.menus` 保存议题编辑。每个位置使用 `find`、`occurrence` 和 `skin`，可填写 `title`、`rows` 和 `additions`。`rows` 按原版序号保存待匹配的 `original`、可选新标题 `text` 和隐藏标记 `hidden`。`additions` 中每项填写 `text`、`kind`、`action`、`contribution` 和同包目标章节 `script`。支持安装游戏内识别到的 `Talk`、`Meet`、`Door`、`SectionFree01` 和 `SectionFree02` 议题列表。原版条件、选中后的分支和扣点继续由对应的原版脚本处理。

自定义议题面板的 `menu_appearance` 与原版补丁中每个面板的 `appearance` 可分别设置 `background`、`character` 和 `portrait`。背景接受原版 View ID 或作品图片引用，人物接受原版 ID 或作品人物引用，表情留空使用默认值。配置只在面板打开期间生效，关闭即清理。

议题面板要求 Host 1.6.15，导出时自动声明最低版本。原版面板沿用自身的按钮容量。当前显示内容装不下或修改后没有可选项时，Host 会记录原因并显示原版列表。

### 3.4 同时执行组（parallel）

```json
{
  "id": "leave_together",
  "type": "parallel",
  "actions": [
    {"type": "hide", "character": "player", "fadeDuration": 0.5},
    {"type": "hide", "character": "brother1", "fadeDuration": 0.8}
  ]
}
```

父节点仍是唯一的流程节点：上述两人一起开始退场，整组等 0.8 秒，而非依次等待 1.3 秒，再继续父节点的 `goto` 或下一步。动作对象复用原有字段校验，不另写动作 ID、跳转或执行顺序分支。允许 2～32 个动作，不允许嵌套组。

支持 `show/portrait/hide/move/face/focus/offset/rotate/dim/shock/mood`、`scene/background/custom_cg/overlay`、`effect/camera/transition/mask/dayenv`、`music/sound/wait`。对白、选项、检定、战斗、跨场景跳转、面板、原生 Lua 等需要独占流程的节点放在组外。组内赵活 `show` 可选择 `appearance`（跟随游戏、普通、美颜）；生成器先设置外观、完成该配置的人物与表情预加载，再一起启动组内动作，沿用现有 Host 外观接口。

同一人物的位移、旋转、转向、气泡可以放在同组，组合控制需要 Host 1.5.15。位置、角度、朝向、大小、明暗和前后顺序分别判断冲突；例如位移与偏移共用位置，两个旋转共用角度，仍须先后执行。登场、退场、换表情会重新布置立绘，不能与该人物的其他变换同组。重复气泡，以及全场气泡开关与单人气泡也须拆开。背景、前景槽、同名滤镜不得重复控制；特效按非空 tag 分通道，同名不同 tag 可同时播放，同 tag 冲突，空 tag 的同名停止与任意同名播放冲突。官方背景切换与黑幕转场共享剧情界面，不能放在同组；Host 1.5.20 起不同原版人物可同组独立震动，同一人物的位置冲突仍须拆开。音乐切换可能影响环境音，因此同组不再另加环境音控制。冲突会报出具体子动作序号、类型和控制属性。

编译器先预载组内官方人物及所需表情，再在当前 Host 的 Lua 协程内调度各分支，每帧推进一轮。各动作保留原来的 `wait/runwait`，登场、退场、聚焦、压暗和原版旋转补上必要的完成等待。官方背景仍按原版异步加载／流图切换，不保证图片与人物在同一帧完成加载；需要“揭幕时全部就位”时，先盖黑幕，在组外切好背景，再布置人物，最后揭幕。

音乐、普通音效、循环特效只等待启动，不等待曲目或循环结束；可加一个 `wait` 动作决定整组最短停留时间。子动作错误会中止整组并交给 Host 既有故障处理，不会继续后面的剧情。没有新建线程或分离的 Lua 后台任务。

组内用户人物、图片和声音纳入素材检查、打包与未使用素材统计；选取步骤时显示全部子动作结束后的状态，播放时按各自时长预览人物移动、淡入淡出、偏移和旋转。黑幕遮挡状态会保留到后续背景和人物就位步骤，直到揭幕；转场节奏仅作编辑器示意，未读取游戏场景中配置的时长。F5 的预览前置状态也保留人物、背景与黑幕。预览不代替真实动画时序验收。3／2／1 包契约不变；旧包按明确支持的历史输出校验，重新导出使用当前生成器。

### 3.5 演出、选择和检定的可选字段

仍使用包格式 3、Story 2、内容格式 1。导出器根据实际使用的参数推算最低 Host 版本。决斗布局、心系绑定、加减明细、选项伏笔、词上演出和自动称呼需要 Host 1.7.0。旧工程可以继续使用旧字段。完整操作见[创作工具](author_tools.md)，数据例子见[全节点样例](../../samples/showcase3/source.json)。

#### 决斗的两个图层

| 步骤 | 字段 | 单位与含义 |
| --- | --- | --- |
| `combat` 自定义对手 | `enemy_width`、`enemy_height` | 原待机显示区域宽高的百分比，按较紧的一边等比适配各帧 |
| `combat` 自定义对手 | `enemy_scale` | 适配后再等比缩放图片 |
| `combat` 自定义对手 | `enemy_x`、`enemy_y` | 原显示区域宽高的百分比，正值向右、向上 |
| `combat` 场景 | `background_width`、`background_height` | 场景背景原宽高的百分比，可独立拉伸 |
| `combat` 场景 | `background_x`、`background_y` | 背景原宽高的百分比，正值向右、向上 |

尺寸和缩放为 10～400 的整数，默认 100。偏移为 −200～200 的整数，默认 0。移除对应字段即可重置。自定义人物可在人物素材 `content.json` 绑定 `lover_id`，使用方法见[人物数据](user_content.md#自定义角色数据格式)。

#### 直接参数骰子

`dice.modifiers` 最多 8 项。非空时替代 `bonus`，空列表或未设置时保留原加值。使用旧 `check/options` 的节点要先转换成 `max/header/bands`。每项的 `name` 为 1～24 个 UTF-16 单元，可选 `status` 最长 32 个单元，`value` 为 −9999～9999 的整数。来源 `fixed` 直接计入。`stat`、`talent`、`affinity` 另需 `key`、`op` 和整数 `threshold`，支持 `>=`、`>`、`<=`、`<`、`==`、`~=`。每项用投骰时的状态独立判断一次。

后三种来源可以用 `multiplier` 替代 `value`，两者只能填一个。倍率为 −9999～9999 的数，最多两位小数。满足条件时，当前值乘以倍率，舍去小数部分并限制在 ±9999 点内。未满足时计 0。属性取 `LuaManager.GetStatData(key, 1)`，天赋取当前等级，原版好感取 `RelationshipStat.Value` 点数，作品好感取当前作品存档中的点数。例：好感 55 点、门槛 ≥50、倍率 −0.5，贡献 −27 点。旧工程保留固定加减值。

```json
{
  "id": "cross", "type": "dice", "header": "赶得上吗？", "max": 99,
  "modifiers": [
    {"source": "stat", "key": "mental", "op": ">=", "threshold": 50, "name": "心相", "value": 5},
    {"source": "fixed", "name": "夜路", "value": -2}
  ],
  "bands": [
    {"upper": 49, "text": "错过", "goto": "late"},
    {"text": "赶上", "goto": "arrive"}
  ]
}
```

原始点数包括 0 和 `max`，每档上限 `upper` 包括该点，末档省略上限。例中净加值为 3 时，原始点数 46 判为错过，47 判为赶上。作者的试算值和目标概率不会写入包。

#### 一次选择与往后的称呼

- `choice.options[i].remember` 取形如 `echo_letter` 的作品内唯一标识，选中时在跳转前将同名存档变量置为 1。不同选项即使指向同一步，也可以分别记录。`persistent_check` 可用 `>= 1` 检查这次选择。使用过的标识应随选项保留，改编号会影响旧存档。
- `say.address` 包含组名 `name`、默认称呼 `fallback`、可选好感对象 `character` 和 1～24 条 `rules`。每行有 `text`，另需至少一个条件。`min` 表示好感下限，`choice` 检查伏笔，`key` 与 `value` 成对检查存档变量下限。同一行的条件都满足时命中，从上到下取第一行，替换正文中的 `【当前称呼】`。译文也要保留该占位符。
- `say.cues` 可含 1～32 个触发点。`at` 为原始正文从零开始的 Unicode 标量序号，`word` 为该处的原文。位置在称呼替换之前计数，不能落在控制标签或自动称呼内部。`pause` 需要 `duration`，`sound` 需要 `name`，`portrait` 需要 `character`、`portrait`，`shock` 需要 `character`、`duration`。时长取 0.01～60 秒。改稿后位置和原词不符须重新选取。
- 可翻译 `步骤.address.fallback`、`步骤.address.rules.序号.text`、`步骤.cues.序号.word` 及 `步骤.modifiers.序号.name/status`。译文中的演出词必须能唯一定位，可增加相邻字消除歧义。未翻译的原句保留精确位置，支持重复词。
- `cg` 的 `kind="march"` 使用 `action="show"`，`key` 和 `key2` 分别为起点和终点，可选 `waypoints` 字符串数组按顺序指定途经点。点位来自游戏 StoryMap，包含[原剧情使用的点位](../../data/ref/march_routes.json)及 C、J1、K3，可以自由组合，允许折返，相邻点不能相同。可选 `auto_route=true` 按已知路段双向寻路（C 仅支持直达），在每对指定点之间补齐最少路段，等长时按点位代码排序。省略或关闭时直接连接指定点，兼容旧版单段输出。到达终点一秒后自动收图。使用多段路线需新版编辑器，Host 接口不变。

### 3.6 人物曲线与音乐过渡（Host ≥1.8.0）

单步和 `parallel.actions` 中使用相同的可选字段。包格式、剧情格式、内容格式仍为 3、2、1。写入任意移动曲线字段或正数 `crossfade` 时，导出会将最低 Host 版本提高到至少 1.8.0。省略这些字段的旧工程沿用原有编译路径。

| 步骤 | 字段 | 含义 |
| --- | --- | --- |
| `move`、`offset` | `curve` | `linear` 匀速（默认）、`ease_in` 加速、`ease_out` 减速、`smooth` 两端缓动、`brake` 前 84% 时间到位并保持 |
| `move`、`offset` | `arc_x`、`arc_y` | 相对直线路径中点的位移。1920×1080 舞台单位，右上为正。X 范围 −3840 至 3840，Y 范围 −2160 至 2160，缺省为 0 |
| `music` | `crossfade` | 0 至 60 秒，仅适用于播放所选曲目。0 表示普通切歌，正数表示在后续剧情进行时完成过渡 |

移动进度经过曲线映射后记为 `p`，额外位移等于 `4p(1−p) × (arc_x, arc_y)`。起点、终点和总时长保持不变。时长为 0 时立即到位。原版音乐之间共用音量，前半段淡出、后半段淡入。含自定义曲目的过渡允许两个独立声源重叠。

`_editor.dialogue_takes` 保存备用台词和可选的配音引用。导出时保留候选引用的工程音频。正式对白仍由步骤的 `text`、`voice` 等字段决定。收藏保存在编辑器本机目录，插入后使用普通演出步骤。操作见[剧情修订、排演与校对](story_editing.md)。

## 4. story.json → Lua 编译约定（lomc 实现）

- 每个节点编译为一个 Lua 函数；文件头前向声明 `local node_n1, node_n2, ...`，然后 `node_nX = function() ... end`；流转尾调用 `return node_<goto>()`；顶层 `return node_<start>()`。
- 文本转义：`\`→`\\`，`"`→`\"`，换行→`\n`，`\r`→`\r`。
- 每个脚本开头 emit `modflags = modflags or {}`（全局表，Story 场景会话内持续，链式脚本共享；不存档），紧跟一行 `mod_set_mood(true|false)`（story 顶层 mood 声明，默认 false；见 §6）。
- `flag` 节点双 emit：`AddStory` + `modflags[flag]=true`。
- **分支兜底**：choice 外任何多路结构不允许静默落空——未命中 case 时 else 落顺序下一节点；无法兜底（branch 为末节点且未覆盖全部返回值）视为校验错误。
- 节点 id 字符集 `[a-zA-Z0-9_]+`（脚本 id 允许 `-`）。
- story 顶层 `title` 可选。
- **已读 key 规则**：所有 say（character/think/narrative/center/center2）节点的文本一律发射 `say(luamanager.GetStoryText(key))`，key = `MOD_<modid>_<scriptid>_<nodeid>`；modid 来自 manifest（打包时），独立 build/编辑器预览缺省时用 "MOD" 兜底。**death 文本不走已读 key**：发射 `mod_set_death_text(<标题字面量>, <文本字面量>)`（标题缺省/空串用「勝敗乃兵家常事」），文本不进 texts.json。
- **结局与死亡卡片**。使用 `scene=End` 并填写 title、desc 或 image 时，编译器先生成 `mod_set_ending_text(...)`，再走原版汗青书流程。image 指定左页插图，`user:` 图片要求 Host 1.6.22。`scene=GameOver` 带 title 或 desc 时生成 `mod_set_death_text(<title>, <desc>)`，death 节点生成 `mod_set_death_text(<title>, <text>)`。Host 继续支持旧包的单参调用。
- **mood 规则**：story.mood=false 时另在 show 节点末尾（Focus 后）与 say 节点 say(...) 前后各发射一次 `mod_hide_mood()`；true 时不发射。
- **death 发射**：见 §3.1 death 行（runblock out → ViewName="black" → runblock view → `mod_set_death_text(title, text)` → ChangeScene("GameOver", death_id, next)）。
- 最后一个节点不是 `end`/`death`/`goto_scene`/`raw` 且无 goto → 校验错误。
- `choice`/`branch`/`dice`/`end`/`death`/`goto_scene` 写显式 `goto` → 校验错误。
- `say` 的 narrative/center/center2 模式给 character 允许但忽略。
- `raw` 节点内容原样插入（编译器不做语法检查）；其后流转照常（顺序/goto）。
- **非致命警告**：以 `-- lomc 警告：` 注释形式插在 Lua 头部（如 transition 有 in 无 out）；`lomc check` 同步打印到 stderr。

### 特效控制（Host 1.4.5）

`space="screen"` 时 x/y 是画面百分比，左上 0/0、中心 50/50、右下 100/100，允许屏外；运行时用当前场景舞台相机的视口射线与世界 z=0 平面求交。`world` 时直接使用世界坐标，右／上为正；默认参考舞台为 19.2×10.8。编辑器切换模式按参考舞台换算，特效图像来自本机游戏实际渲染的帧缓存。

原版特效缓存不属于 `.lommod`。编辑器经固定隔离 F5 开发包生成本地帧，包含原版播放段和停止余粒段，以预乘 RGBA 保留普通透明与加色混合；缺少缓存不会使用自绘特效替代。录制窗口固定为参考舞台，视窗外粒子不能通过平移恢复，尾段采样相位也不等同任意停止时刻；精确演出用游戏验证。

`rotation` 叠加在实例原始 Z 朝向上；`speed` 乘各子粒子原始 simulationSpeed，0 定格。`stop_after` 是独立于步骤的后台游戏秒数，省略时不限时；0 立即停止。编译器用 -1 表示省略，作品 JSON 不填负值。`wait_after` 仍单独追加步骤等待。重播或再次复用会取消上一次定时，不会被旧计时器误停。

复用实例（c=1）按非空 tag、否则 name 匹配；同一标记换 name 会替换旧复用实例。独立叠加（c≠1）每次新建，不被后来的复用接管。`play=false` 时非空 tag 匹配该组全部实例，空 tag 匹配同 name 全部实例；`clear=true` 清空现有粒子，否则停止发射并自然消散。`restart=true` 在复用时清空并从头播放。实例仅属于本 Host 的当前作品，清舞台时清理，不接管原版脚本创建的特效。

一章含任一新字段（space/rotation/speed/stop_after/clear/restart/tag，包括 parallel 子动作）时，该章全部 effect 都编译为下列固定 14 参数回调；最低 Host 自动升至 1.4.5。完全未使用新字段的章节继续输出原来的 `effects.SetupEffect`，字节行为保持兼容；旧 `d` 在缺少 play 时沿用，只有 d=1 表示播放。

```lua
-- name,x,y,a,b,c,play,space,rotation,speed,stop_after,clear,restart,tag
mod_effect("Glow_001", 25, 50, 1.5, 0.8, 1, true, "screen", 30, 0.5, 3, true, true, "left")
-- 立即继续后续步骤；另一节点可按标记停止这组，不影响右侧同名特效
mod_effect("Glow_001", 50, 50, 1, 1, 1, false, "screen", 0, 1, -1, true, false, "left")
```

关键 API 范式：

```lua
-- show
runwait(characters.LoadCharacterAsset("player"))
stage.show{character=characters.Get("player"), portrait=characters.GetPortrait("player", "normal"), fromPosition="RM2", toPosition="RM2", facing="right", fadeDuration=0, moveDuration=0, useDefaultSettings=false}
characters.Focus("player")
-- say (character 模式)
setsaydialog(saydialogs.character)
sayoptions.waitforinput = true
sayoptions.fadewhendone  = true
stage.showPortrait(characters.Get("player"), characters.GetPortrait("player", "nervous1"))
setcharacter(characters.Get("player"), characters.GetPortrait("player", "nervous1"))
characters.Focus("player")
mod_hide_mood()
say(luamanager.GetStoryText("MOD_showcase3_main_n7"))
mod_hide_mood()
-- say (think) 使用 setsaydialog(saydialogs.think)，在 say 前调用 os_mask.SetLastPosition() 和 os_mask.Show(true)。连续独白换句、等待和条件跳转期间保持遮罩。进入其他演出或结束章节时关闭自动遮罩。
-- say (narrative/center/center2)：setsaydialog(saydialogs.narrative|saydialogs.center|saydialogs.center2); sayoptions 两行同上; setcharacter(narrative); say(GetStoryText(...))（任何 say 前都设 sayoptions）
-- choice（含皮肤）
setmenudialog(menudialogs.Options)
local option1 = {}
option1[1] = "选项一"
option1[2] = "选项二"
local choice1 = choose(option1)
menudialogs.Options.SetActive(false)
if choice1 == 1 then return node_a() elseif choice1 == 2 then return node_b() end
-- scene
runblock(flowcharts.view, "out")
getvar(flowcharts.view, "ViewName").value = "center"
runblock(flowcharts.view, "view")
-- shock
getvar(flowcharts.common, "ShockPosition").value = characters.Get("brother4").State.holder.gameObject
getvar(flowcharts.common, "ShockDuration").value = 0.5
runblock(flowcharts.common, "shock")
-- 旧 effect / transition / camera（c=1 复用，循环特效需后续同名停止）
effects.SetupEffect("Hit_001", 10, -5, 1, 1, 1, 1)
effects.SetupEffect("Glow_001", -4.5, 0, 1, 1, 1, 0)
runwait(transitionblack.TransitionIn("lr"))
maincamera.ActiveVolume("stage-memory", 1)
-- dim / message / rotate / dayenv
stage.SetDimmed(characters.Get("trainee1"), true)
mainui.DisplayMessageText("【系统提示】欢迎来到全功能展示！")
characters.Rotate("player", 180, 1)  -- 参数序：angle 在前、duration 在后
luamanager.SetGameDayEnvironment(1)  -- 1=白天 / 2=晚上
-- stat / affinity / talent / item / flag / game_flag / enemy / mission
statmodifymanager.Player("mental", -5, "", 1)
wait(statmodifymanager.GetDisplayTime("mental"))
statmodifymanager.Character("brother4", 1, 1)
statmodifymanager.AddTalent("1010", 1)
statmodifymanager.AddMisc("2001", 50)
statmodifymanager.AddStory("SOME_FLAG_ID")
modflags["SOME_FLAG_ID"] = true
statmodifymanager.SetFlag("M0001_00", 1)
statmodifymanager.ModifyEnemyTeam("400", -10, 1)
statmodifymanager.Mission("Main", "M0001")
-- branch（source="mod"）
if modflags["SOME_FLAG_ID"] then return node_a() else return node_b() end
-- branch（source="game"，else 兜底）
local branch1 = checkpointmanager.Switch("S0003_01_001")
if branch1 == 1 then return node_a() elseif branch1 == 2 then return node_b() else return node_next() end
-- branch（source="stat"：主角属性数值比较，op 缺省 >=）
local branch1 = luamanager.GetStatData("mental", 1)
if branch1 >= 50 then return node_a() else return node_next() end
-- branch（source="flag_value"：官方任务旗标数值比较）
local branch1 = tonumber(luamanager.GetFlagData("50019"))
if branch1 >= 1 then return node_a() else return node_next() end
-- branch（source="condition"：官方条件检查点，value 1=真 2=假）
if checkpointmanager.Condition("S0030_01_001") then return node_a() else return node_b() end
-- dice（check 必须带官方元数据；band_texts 可选逐带覆写）
setmenudialog(menudialogs.Dice)
local dice_rand1 = math.random(99)
dicemenudialog.SetRandom(99, dice_rand1)
local dice_result1 = checkpointmanager.Dice("S0205_01_001", dice_rand1)
local dice_opts1 = {}
dice_opts1[1] = "O_S0205_01_001|<40"        -- 缺省：官方结果带文本
dice_opts1[2] = "O_S0205_01_002|>=40"
-- band_texts 存在时：dice_opts1[i] = "<作者文本>|<官方cond>"（作者文本为字面量，GetStoryText 查不到时原样显示）
dicemenudialog.Setup(dice_result1.ResultCount, dice_result1.Result, dice_result1.Header, dice_result1.Additions)
runwait(dicemenudialog.ExecuteRoll(dice_opts1, 1, "S0205_01_001"))
local dice_sel1 = dicemenudialog.ResultSelection
-- 分支按带质量：最差带→失败，最优带→大成功（2带→成功）
if dice_sel1 == 1 then return node_fail() else return node_ok() end
-- goto_scene（GameOver 的 key 用 mod 专属 id：9+官方 id，如 910021）
luamanager.ChangeScene("Combat", "5102_01", "Story")
-- 自定义 End：官方汗青书 EndGamePanel；留空 image 时游戏内借用原版 20047 插图占位
mod_set_ending_text("武林传奇", "你的名字，从今往后便是传说。")
luamanager.SetEnableActions(0)
runwait(endgamepanel.Open("__MORTAL_MOD_END__"))
luamanager.SetEnableActions(1)
runwait(transitionblack.TransitionIn("lr"))
luamanager.ChangeScene("Title", "", "")
-- 自定义左页插图（scene=End 且带 image 时发射三参）
mod_set_ending_text("武林传奇", "你的名字，从今往后便是传说。", "assets/ending.png")
-- panel（除 newshop 外 runwait）
runwait(martialpanel.Open(0))
runwait(shoppanel.Open(10))
shoppanel.NewShop()
runwait(endgamepanel.Open("20003"))
-- autosave / time / battle_skill / block
luamanager.AutoSave()
luamanager.SetGameTime(1, 4, 1)
luamanager.SetPlayerBattleSkill("special3", 2)
runblock(flowcharts.common, "flash")
-- end（链式 / 回自由模式）
luamanager.SetNextScript("MOD_<modid>_<scriptid>")
luamanager.Init()
luamanager.ChangeScene("Free", "", "")
-- death（黑屏过渡 → mod_set_death_text(title, text) → 官方 GameOver 死亡画面）
runblock(flowcharts.view, "out")
getvar(flowcharts.view, "ViewName").value = "black"
runblock(flowcharts.view, "view")
mod_set_death_text("勝敗乃兵家常事", "你坠入山崖，万事休矣。")
luamanager.ChangeScene("GameOver", "910021", "Title")
```

## 5. data/editor_data.json — 编辑器数据契约（schema 3）

`items_book` 收录原版 `ItemDatabase.Books` 注册的秘籍，包含未在剧情里直接发放的书籍。发放和持有检定共用此目录，编号按字符串保存。例如《破金策》使用 `"8002"`，与同编号的天赋分属不同类别。

由 `tools/extract_editor_data.py` 生成。schema 2 起 `characters`/`stats`/`positions`/`views`/`music`/`sounds`/`env_sounds`/`free_positions` 均为 `{id, name}` 对象数组（characters 另有 portraits，并在原版有资料时带 `title` 与 `intro`）。人物介绍字段严格对应原版 `CharacterIntroPanel` 读取的 `CharacterTitle/<id>` 与 `CharacterIntro0/<id>`；`sounds` 与 `env_sounds` 分别从原版脚本的 `PlaySound` / `PlayEnvSound` 调用提取。schema 3 新增 `dice_meta`（骰子检查点元数据：`{check: {max, bands: [{text, cond}]}}`，bands 按官方展示顺序）与 `death_ids`/`ending_ids` 富化对象数组（name 取自 `data/ref/death_ending_ids.json`，见下方「死亡/结局 id 约定」）。**dice_meta 仅含故事场景检查点**：旅行系统检查点（Travel_*）在故事场景的 CheckPointManager 查不到会崩，提取时已剔除；`dice_checks` 是全名清单，保留全部调用点（含旅行）：

```json
{
  "schema": 3,
  "characters": [{"id": "brother4", "name": "唐惟元", "title": "四师兄", "intro": "本名惟元……", "portraits": ["normal", "nervous1"]}],
  "views": [{"id": "center", "name": "校場_白天"}],
  "music": [{"id": "普通_001", "name": "普通_001"}],
  "sounds": [{"id": "巴掌_001", "name": "巴掌_001"}],
  "env_sounds": [{"id": "雨天_001", "name": "雨天_001"}],
  "positions": [{"id": "RM2", "name": "右中2"}],
  "stats": [{"id": "mental", "name": "心相"}],
  "free_positions": [{"id": "Center", "name": "练功场"}],
  "modes": ["character", "think", "narrative", "center", "center2", "offscreen"],
  "menu_dialogs": ["Options", "Talk", "Meet", "Center", "..."],
  "effects": [{"id": "Hit_001", "name": "Hit_001"}],
  "dice_checks": ["S0205_01_001", "Travel_601_101_001"],
  "dice_meta": {"S0205_01_001": {"max": 99, "bands": [{"text": "O_S0205_01_001", "cond": "<40"}, {"text": "O_S0205_01_002", "cond": ">=40"}]}},
  "combat_ids": ["5102_01"],
  "battle_ids": ["A0001_01"],
  "death_ids": [{"id": "10021", "name": "乱战中被践踏而死"}],
  "ending_ids": [{"id": "20003", "name": "唐门叛徒"}],
  "game_flags": [{"id": "M0001_00", "name": "…"}],
  "talents": [{"id": "1010", "name": "…"}],
  "items_book": [{"id": "6002", "name": "…"}],
  "items_misc": [{"id": "2001", "name": "…"}],
  "items_special": [{"id": "2001", "name": "…"}],
  "messages": [{"id": "M_Add_Misc_2002", "name": "…"}],
  "affinity_characters": ["brother4"]
}
```

### 死亡/结局 id 约定（mod 专属区间）

官方 GameOver/EndGamePanel 会用 id 查 LibrarySystem 并可能执行 LibraryItemData.Add()（解锁/记录官方结局）。自定义 End 固定用不存在的内部 key，不查询/写入官方结局；只有"无自定义内容、直接打开官方 End key"会按原版记录。

- **mod 死亡/结局 id = `9<官方id>`**（900000 区段）：官方死亡 10021 → mod 910021；官方结局 20003 → mod 920003。与官方 1xxxx（死亡）/2xxxx（结局）/4xxxx（后日谈）全区间不撞。
- 自造 GameOver id 查不到官方条目 → 无副作用，文本由插件注入；自造 End id 只作 mod 内标识，真正显示走固定内部 key。
- `death` 节点的 `death_id` 校验 ≥900000 整数。空白的自造 GameOver/End 卡会被编译器拒绝；无自定义内容直接使用官方 key 时给出非致命存档污染警告。
- 权威参考：`data/ref/death_ending_ids.json`：`death` 106 个（10000~10104、11000）、`ending` 54 个（20000~20053）、`epilogue` 4 个（40000~40003）。提取器用其标题富化 editor_data 的 death_ids/ending_ids；编辑器 death_id 输入框列出前 5 个官方参考。

## 6. 运行时插件行为（MortalModHost）

1. 启动扫描 `BepInEx/plugins/MortalModHost/mods/*.lommod`，限制物理包大小、ZIP 条目数/单项/总解压大小，复验 id 与脚本 id，并从同一文件句柄计算 SHA-256；先过滤不兼容包，再注册 `MOD_<modid>_<scriptid>` → lua 文本。`campaign_id`、mod id 与注册名冲突统一按整包处理，保留先成功注册者；被拒绝的包不占用任何标识，菜单只展示完整注册的包。
2. Harmony prefix `LuaManager.ExecuteLuaScript()`：注册名命中时用 mod lua 执行并跳过原方法。
3. 入口：Free 自由场景保留“活侠MOD”按钮与 F8 菜单；Title 标题场景在原版“开始游戏”上方显示同风格“开始 MOD 战役”。点击后临时复用原版读档面板：先选择战役，再显示该战役的 001～020 手动栏位和三类自动档；选择不会直接启动。关闭后重建原版 001～020 槽。
   - **完整存档隔离**：每个 `campaign_id` 独占原版风格的 001～020 手动栏位，001 为 `mod_campaign_<campaign_id>`，002～020 为 `_sNNN`；空栏位可新建，已有栏位可覆盖和读取。Story/Free/Battle 自动槽分别追加 `_auto`、`_auto_free`、`_auto_battle`。旧 `mod_<id>` 不探测，原版继续游戏和最近存档不会指向 MOD。
4. **战役**：选择战役只显示其存档页；明确点击"开始新战役"→ 使用当前 MOD 的 001 栏位 `SetSlot("mod_campaign_<campaign_id>")` 或 002～020 的 `_sNNN` 槽（全新 v3 命名空间，不探测旧 `mod_<id>`）→ 官方 `NewGameData()` → postfix 把首个剧情脚本替换为该 mod 的 entry → LoadStory。三类自动槽依次为 `_auto`、`_auto_free`、`_auto_battle`。
5. **原版剧情抑制与位置触发器**：`disable_official_events` 或 F7 生效时，`UpdateCheckMissions` 内暂时隐藏主线触发状态，`HasAnyMissionTrigger` 返回 false，避免返回 Free 时自动启动官方主线/支线；地点点击 postfix `FreePositionData.GetExecuteScript` 优先匹配 manifest.triggers，无 mod 命中时抑制官方地点默认脚本。
6. **兜底**：Story 场景请求的 MOD_ 脚本未注册、包身份/指纹缺失、Lua 编译/运行失败时，不执行或立即停止 `LuaEnvironment` 协程，绕过任务判定直接 `SceneController.LoadFree()` 防软锁。若场景正在切换则保持安全遮罩，待可安全转场时重试，禁止并发启动第二条转场协程。
7. mod 不修改官方脚本与文本表；mod 的 flag 进 StoryKeyList，存档兼容。
8. **texts.json 注册**：加载 .lommod 时把 texts.json 的 key→文本注册进 LeanLocalization（`Story/`+key）；`GetStoryText` 按 key 查已读系统：已读→黄色+可快进，未读→正常色+记入已读，查不到返回 key 本身。
9. **mod_hide_mood**：注册全局 Lua 函数 `mod_hide_mood()`（无参），隐藏全场角色圆形情绪面板（CharacterMoodPanel）；编译器按 story.mood 开关在 show/say 处发射（见 §4）。
10. **mod_set_mood**：注册全局 Lua 函数 `mod_set_mood(bool)`，按脚本头部声明硬控官方心情面板开关（ShowMood），每个 mod 脚本入口发射一次，链式脚本逐脚本切换生效。
11. **UpdateTranslations 防 wipe**：官方文本刷新会清掉插件注册的 mod 文本，必须 hook 并在刷新后重放 texts.json 注册（加载时缓存全部注册项），保证 mod key 永不失效。
12. **人物介绍卡**：官方人物保持原始 `CharacterIntroPanel.Show(key)` 行为；自定义人物在特殊 key 上由 Harmony 接管，复用官方面板版式，写入自定义称号/姓名/正文。手填介绍卡（`intro_source="custom"`）的 `image` 可留空、选择图片素材（如 `user:showcase.lantern_overlay`）或填写包内 `assets/` 图片路径。工程保留素材引用，编译时按素材的 `files.main` 生成包内路径。图片从当前 `.lommod` 的 `assets/` 解码放入独立安全布局：默认中心屏幕 `(31%,50%)`，最大宽/高屏幕 `(30%,62%)`，保持比例；`image_scale` 在自动适配尺寸上缩放，`image_x/image_y` 按屏幕百分比微调。关闭时销毁临时纹理并完整恢复原版控件；无图时隐藏头像区域，不修改官方本地化表或关系数据。
13. **结局/死亡卡片绘制**：注册两个全局 Lua 函数（见 §3.1/§4）：
    - `mod_set_death_text(title, desc)`：缓存死亡标题/描述；Harmony postfix `GameOverController` 把两段文本写入官方 `_titleText`/`_descTextPrefab` 控制器，官方布局显示在死亡画面中央。单参调用按旧契约当 desc、标题留空（旧包兼容）。
    - `mod_set_ending_text(title, desc[, image])` 缓存结局标题、描述与插图。图片解析到当前作品内的图片素材或旧版包内路径。Harmony 包装 `EndGamePanel.Open`，在首次渐显前写入 `_titleText/_descText` 和左页 `_picImage`。缺省图片使用结局 20047 的 Picture 占位。本局已有自定义传奇条目时，自定义结局会启用原版保存传奇界面，其中玩家可选空档位或已有的 MOD 传奇档位。
    - `mod_record_legend_text(chapter, node, text)` 把正文快照写入本局剧情键列表。原版 `StorySave` 存储这些键，讲经堂通过 `LeanLocalizationResolver.GetString` 读取正文并按原顺序导出。保存后的正文也可在作品更新后按原样阅读。
    - 新编译器的自定义 End 不再进入简化 `EndGameController` 场景；旧包仍保留原 End 场景覆盖兼容。GameOver 自造 id 无文字与 End 自造 id 无内容均在编译期阻止。
14. **编辑器单次试玩协议**：编辑器生成固定临时包 `__lom_modkit_preview.lommod`（manifest id `lom_modkit_preview`），再原子发布插件目录的 `preview-request.json`。Host 每 0.35 秒检查，在标题、自由场景或现有开发演出可安全进入时消费请求；固定临时包以外的正式作品不参与自动清理。普通 F5、视频和旧事件请求继续使用 format=1，新的跟踪事件用 format=2，二者不是 `.lommod` 包格式。可选 request_id 关联真实状态，普通 F5 会清除上一请求的跟踪关联，不能把后续任意 Lua／节点串成旧请求成功。具体字段和确认边界见 §6.1。
15. **mod 新战役发放 2 点命运**：官方新游戏初始带命运点，mod 隔离存档初始为 0，骰子「逆天」流程（`DiceMenuDialog.CheckRevolution` 要求 命运>0）在 mod 战役中不可用；NewGameData postfix 在替换首脚本后给 mod 战役 `GameStatType.命運` 加 2 点。官方新游戏不受影响。
16. **mod 剧情放开骰子范围修改**：官方「修改范围」按钮要求二周目且持有成就 30016；mod 剧情中（`CurrentStoryScript` 以 `MOD_` 开头）`get_NewGamePlus` prefix 返 true，且 `CheckRevolution` 原返 true 时直接激活 `_rangeButton`（不在 mod 里解锁官方成就 30016，避免污染官方存档）。官方剧情完全不受影响。
17. **用户音频**：`LuaManager.PlayMusic/PlaySound/PlayEnvSound` 参数以 `user:` 开头时由插件接管，从**当前演出 Mod 包**的 `UserContents` 解析（`assets/user/audio/<id>/content.json` + 主文件），普通播放解码后使用 Windows `waveOut`；官方名字放行给原版 Wwise。原生视频期间，作品音频改送同一视频帧时钟的离线混音，不另建 waveOut 播放线程，再与捕获的原生 Wwise 音轨合成。运行时不读取编辑器共享 repository，两包仅解析各自内容。格式为 `.ogg`／`.wav`。自定义 fadeout 淡出输出音量并保留节点等待；切到自定义音乐会先停官方 Wwise 音乐。
18. **对白语音**：注册 `mod_play_voice(ref)` / `mod_stop_voice()`。`mod_play_voice` 先停当前语音再播（不循环，走独立 `_voice` 通道）。`sound` 节点、自定义音效、`StopMusic` 都不碰这条通道。剧情中断、切官方脚本、重载 Mod 时 `StopEverything()` 会停语音。无 `voice` 的旧 Lua 不会调用这两个函数，行为不变。
19. **离场清台**：脚本开头、`end` / `goto_scene` / `death` 发射 `mod_hide_all()`，立刻隐藏官方台上人物并清掉自定义立绘。换背景 `scene` 不自动退场。切到下一章（`end.next_script`）时下一章开场也会再清一次，避免上一幕角色带到下一章。
20. **自定义角色立绘朝向与体型**：原版立绘朝左。默认 `art_facing=left`，节点 `facing=left` 不翻、`right` 水平翻转。原图朝右时标为 `right`。`scale` 默认 100；1.4.3 起为任意可表示的正数百分比，支持小数，按完整站位矩形等比适配并从舞台锚点缩放（不代表可见脚底）。
21. **游戏内 Mod 菜单多语言**：菜单文案（`src/I18n.cs` 内嵌 chs/cht/ja/ko 四语言目录）跟随游戏当前语言——反射读 LeanLocalization `CurrentLanguage` 并模糊匹配语言名；官方游戏本身没有日语选项，日语目录实际不会触发；检测失败一律回退 chs。详见 `i18n.md`。
22. **作品身份会话与水印策略**：Host 先验证实际包身份、指纹和脚本注册，再建立所属作品会话。1.6.0 普通试玩与视频统一停用可见、隐藏画面水印，不建立标签、IMGUI 固定章、来源纹理或独立水印 guardian，不订阅水印画布／相机维护回调，也不加载神经水印模型。逐帧会话完整性、跨包嵌套限制与存档归属继续执行；MOD 接入原版脚本仍保持原包会话，仅到真实 Title／Free 边界解除。原版整章来源缓存仍区分未改与改写步骤，但不改变画面显隐。旧载体协议与截图／视频检测器仅为旧版媒体保留，不能将未检出解释为没有 MOD 内容。演出中关闭 Host 总开关仍先关闭菜单／热键，补丁与身份会话到安全边界后卸载。
23. **F5 Runtime Trace v1**：只对编辑器固定的 `lom_modkit_preview` / `__lom_modkit_preview.lommod` 开发包启用。记录 `mod_enter`、`story_enter`、`node_enter`、`choice`、`condition_result`、`goto`、`end`、`death`、`runtime_error`；普通玩家加载的正式 Mod 默认不记录。Trace 使用 256 条内存 ring buffer，满后丢弃最旧条目，不写入存档且不会无限增长。新编译器只增加 `if mod_trace_node then ... end` 可选钩子，旧 Runtime 没有该函数时仍按原流程运行。
24. **F5 Runtime Debugger v1**：开发 trace 激活后显示独立 IMGUI 调试窗，列出当前 Mod/Story/Node、`modvars`、`modflags`、可见自定义角色、当前自定义音乐/语音及最近 24 条 trace；F10 可隐藏/重新显示。正式 `.lommod` 不激活该窗口。变量与 Flag 由节点入口处的真实 Lua table 快照取得；尚未使用 `modvars` 的旧剧情会明确显示为空，不伪造状态。
25. **Pause / Step / Continue**：F5 调试窗的「暂停」只设置“下一节点前暂停”，不会把正在显示的官方对话/面板冻结在半个 API 调用中。节点第一行的可选 trace 回调通过 MoonSharp `YieldRequest` 在节点体执行前挂起；「单步」放行当前节点，并在再下一节点体之前重新挂起；「继续」清除请求。宿主协程在暂停期间不调用 `Resume()`。该控制器仅在固定 F5 包激活，正式 Mod 即使包含相同可选节点钩子也始终直接返回，不改变执行路径。
26. **F5 Hot Reload v1**：开发演出仍在 Story 场景且固定试玩包身份会话活动时再次按 F5，宿主停止旧开发 `LuaEnvironment`，丢弃 MoonSharp Interpreter（含变量、Flag 和回调），释放人物／图片／音频及旧包引用，在原版读取遮罩协程结束后的安全时机重新载入。来源身份在重载期间保持，仅允许 Host 把固定 F5 包更新为新指纹；随后重新扫描并从本次选中节点开始，不恢复旧 Lua 指令指针。Trace 保留 256 条有界历史和 hot_reload 分隔事件，但清除旧变量、Flag 与暂停状态。到达 Title／Free 后开发 Trace 与身份会话结束；再次 F5 是新试玩。普通正式包行为不受此开发入口影响。

27. **结构化 Runtime 错误**：所有导致 Mod 演出 fail-closed 中止的故障写入单条 `[mod-runtime-error]` JSON 日志，字段固定为 `mod_id`、`mod_name`、`version`、`story`、`node`、`category`、`error`、`recent_trace`（另含 UTC 时间）。正式 Mod 只保留最多 32 条节点/跳转级轻量 breadcrumb，不记录变量值；错误快照最多附 16 条，每条和错误正文均有长度上限。F5 的 256 条完整开发 trace 规则不变。异常格式化、trace 快照、JSON 序列化或日志 sink 自身再次失败时逐层吞掉并生成最小兜底报告，不能遮蔽原始错误或阻止安全返回 Free；最后一份报告保留在内存中供诊断包读取。

### 6.1 临时试玩、执行证据与原生视频

临时请求协议不写入作者的 Story 或正式包格式：

| 协议 | 规则 |
| --- | --- |
| `format=1` | 兼容普通 F5、旧边界事件测试和 `video_render_id` 视频请求；不接受 `source_script/event_script/event_node`，避免把新语义静默降成旧行为 |
| `format=2` | 必须为固定开发包的 `fresh_campaign` 跟踪事件，包含有效 `request_id` 与成对的 `event_script/event_node`；旧 Host 拒绝此版本，游戏需退出后加载配套 Host |
| `request_id` | 32 位小写十六进制，仅属于固定开发包，不与 `video_render_id` 同用；脚本／节点 ID 继续经过既有安全标识检查 |
| `source_script` | 仅原版入口事件可填；必须有 target 且当前 Resources 中实际存在该原版起点。Host 核对 event_script 与所测事件配置一致 |

`playtest-event` 对 story_entry 默认前置模式：建立测试状态后只调用 `SetNextScript(source_script)`＋`Init()`，实际播放该原版章，让真实选项、条件和后续跳转触发事件；不虚构来源，不强送 target，也不额外清理原版残留 UI。显式 boundary 保留 `SetCurrentStoryScript(from)` 后直达 target 的旧检查范围。原版流程可改变时间／旗标，测试不会自动满足条件或改写事件概率、优先级。

`playtest-status` 一次读取与该 request_id 对应的原子状态文件。sent／game_started 只说明发布、进程或收件，chapter_entered／node_entered 来自实际 Lua／节点执行；restart_required、failed 保留处理原因。事件另有 predecessor_entered、original_target_entered、event_not_triggered，布尔字段 event_selected／event_entered／event_node_entered 分别表示所测事件 ID 获选、其 Lua 开始和目标节点执行；临时准备章或另一个同脚本事件不能冒充成功。游戏退出后仍可读取历史观察，所有字段均不代表画面人工验收。

原生视频是单独的可取消任务：从固定临时包沿预设选项和自动播放时长推进，抓取游戏最终合成帧以及 Wwise／自定义作品音轨，输出 H.264／AAC MP4。默认后台 Worker 使用独立桌面、临时 Host 和专用 profile，四类 SaveSystem 路径均隔离；结束后退出并移除该 Worker 的临时组件，不重写作者工程或常规存档。GPU 回读与编码写入均有界、按序复用缓冲；慢编码限制上游，不丢帧。战斗、商店和当前需要人工处理的面板会明确中止，不伪造完成。完整入口、输出和阶段含义见 [CLI 参数](cli_parameters.md)。

Windows F5 联调沿用 `playtest-status` 下的试玩请求 ID。编辑器写入 `<id>.live.json`，Host 通过 `<id>.live-result.json` 回报。双方核对请求、访问序号、章节和步骤，编辑器用每次发送的 `nonce` 区分回执。只接受已经写完并等待输入的当前对白。切换步骤、关闭或超时会恢复临时显示。该通道不写包、不改存档。视频后台进程不接收联调命令。

## 7. Rust authoring API

`add_choice` 的每个选项可继续写作 `["选项文字", "目标步骤"]`，也可写成 `{"text":"亲自送信","goto":"reply","remember":"echo_letter"}`。`add_say` 接受上述 `address` 和 `cues`。


`lom-core::story_api` 和 `lomc author/edit` 提供受控剧情编辑，未知字段和错误类型会被拒绝。当前节点对象 SDK 用 `lom-editor.exe --cli sdk -o 新目录` 导出，Python 3.10+ 标准库构造 Chapter／Project、素材、事件、任务与全部节点，交给同一个 Rust 编译器校验和导出。退役的是旧 Python 编辑器／编译器入口，不是当前配套 SDK。`NodeIds`／`Staging` 只是可选节点生成助手，素材图片查询、纯舞台图、试玩状态与原生视频使用编辑器操作 CLI。完整接口见 [CLI 和对象 API](ai_cli.md)。

## 8. 用户内容（User Content）

开发环境仓库在 `%APPDATA%/lom_modkit/repository/`，**不是**运行时依赖。剧情只保存稳定引用：

```text
user:<namespace>.<content_id>     例如 user:mohui.boss_theme
```

官方 ID（`普通_001`、`brother4`）保持原样，不改成 `official:`。

包内结构（打包剧情实际引用的内容，以及填写状态页传记的独立人物）：

```text
assets/user/audio/mohui.boss_theme/content.json
assets/user/audio/mohui.boss_theme/boss_theme.ogg
assets/user/image/mohui.moon_bg/content.json
assets/user/image/mohui.moon_bg/moon.jpg
```

`content.json` schema 1：

```json
{
  "schema": 1,
  "content_schema": 1,
  "id": "mohui.boss_theme",
  "type": "audio",
  "name": "决战曲",
  "audio_kind": "music",
  "files": { "main": "boss_theme.ogg" }
}
```

对白语音仍是 `type=audio`，可另加可选管理字段 `character`（`user:mohui.luoxue` 或官方人物 id，如 `player`）。没有该字段的旧音频继续合法。`character` 不改变 `say.voice` 播放协议，也不导致未引用音频被打包。

人物 `content.json` 还可选：`title`（对话短称号）、`scale`（正数体型百分比，默认 100）、`art_facing`（原图朝向 `left` 默认 / `right`）、`extends`（原版人物 ID，Host ≥1.4.3）。设置 `extends` 时仅增补或覆盖明确列出的表情，不隐式添加 normal，剧情仍引用原版 ID；每个人物同包最多一份扩展，随当前包隔离并在离开时清理。详见[原版人物补绘](user_content.md#为原版人物增加表情)。

Host 1.5.10 支持人物可选 `avatar`（同目录头像文件名）、`initial_affinity`（0～100，默认 0）和 `biography`（可换行的状态页传记文本）。独立人物的姓名、称号、立绘、当前好感等级和传记显示在原版「状态」人物页，按当前作品及存档隔离。填写非空 `biography` 的独立人物即使未在剧情中登场，也会随包收集。`intro` 继续表示剧情介绍卡，和状态页传记独立保存。自定义人物好感变化使用既有 `affinity`／`affinity_check` 的 `character: "user:命名空间.人物"`；原版人物扩展可用 `avatar` 覆盖本包好感提示小头像。

独立人物另可设置 `initially_known`（布尔，默认false）及 `biography_pages`（0～4个 `{ "text":"正文", "unlock_level":0 }`，等级为0～10整数，按数组顺序编号1～4）。未认识时显示黑色剪影且资料不公开；认识后按当前好感等级开放各页。旧 `biography` 在没有非空分页时继续作为0级单页使用；两种非空文稿并存时保留可编辑原稿，导出明确要求合并。填写这些资料的独立人物会随包收集。

Host 1.6.10 起，带 `extends` 的原版人物扩展也可使用 `biography` 或 `biography_pages`。已有原版好感的角色使用原版数值和认识状态，填入的页面显示在原有条目。采用作品好感的剧情人物使用 `story:` 目标。可选 `social_thumbnail` 指定同目录的人际页缩略图文件名，对独立人物和原版扩展均生效，要求 Host 1.6.10。

`character_profile` 节点可操作本包独立自定义人物和配置资料的作品好感人物。`character` 使用 `user:` 或 `story:` 引用，`op` 为 `meet`／`forget`／`unlock_biography`／`lock_biography`。认识与隐藏不填写 `page`；页操作必须填写已配置的1～4页码整数。手动页状态覆盖等级条件，认识与隐藏不改好感或清除已有解锁，状态存入所属作品的隔离存档。独立人物的资料操作要求 Host 1.5.10，作品好感人物的资料操作要求 Host 1.6.10。

- `type`：`audio` / `character` / `image`。`image` 是背景、CG、Overlay 共用的统一图片内容，不建立三个独立仓库。
- `background.image` 只保存 `user:` 稳定引用；编辑器提供缩略图、缺失诊断与 F5 舞台重建，发布包只收集实际引用的图片。
- `audio_kind`：`music` / `sound` / `env`。
- `character`（仅音频、可选）：用户角色引用或官方人物 id；省略表示旁白/系统/未关联。
- 内容 ID：`[a-z][a-z0-9_]{0,31}.[a-z0-9][a-z0-9_]{0,47}`，禁止 `..`、`/`、`\`、`:`。
- 缺失、类型不匹配、metadata 损坏、文件不存在或扩展名不支持：pack 直接失败，不得 silently skip。
- Rust 侧唯一解析入口：`rust/lom-core/src/content.rs`。C# 侧契约实现：`ContentRef.cs` + `ModLoader`。

使用说明见 `user_content.md`。

### 独立自定义天赋（Host 1.5.8）

`type=talent` 的素材只填写 `name`、`description`，不需要图片，`files.main` 可为空。天赋使用包内独立 ID，不覆盖任何原版天赋，暂时没有属性或战斗效果；不接受 `effects`、`bonuses`、`combat_skill`、`battle_skill`。

```json
{"content_schema":1,"id":"demo.awakening","type":"talent","name":"万木逢春","description":"自定义描述，可换行。","files":{"main":""}}
```

文件保存于 `assets/user/talent/demo.awakening/content.json`。`talent`、`talent_check`、天赋奖励和事件结果使用 `user:demo.awakening`；`level=1` 觉醒，`level=-1` 移除。拥有状态随当前 MOD 隔离存档保存，名称与描述来自所属包。人物属性和决斗详情显示独立条目，决斗详情只追加 UI，不把空效果交给原版战斗初始化。导出使用该素材的包会自动要求 Host 1.5.8。旧原版天赋节点的生成结果保持不变。

### 功法升级天赋（Host 1.5.11）

`type=martial` 的每个 `levels[]` 可选 `talents`，最多32个 `{ "talent":"原版ID或user:命名空间.名称", "level":1 }`，`level` 只允许 `1`／`-1`，同一级内不能重复。省略保持旧属性加成行为。自定义天赋依赖自动收集进包；导出要求 Host 1.5.11。Host 通过自建 `MartialStatReference` 的天赋引用及 `MartialModifyStat` 加入该级 `LevelUpStat`，沿原版 `Book.Learn/DirectLevelUp` 执行，不修改官方功法定义或增加读档奖励。

### 1.4.2 自定义人物气泡

`mood.character` 可以引用 `user:命名空间.人物`，人物需已登场。`icon` 使用既有九种样式或 `auto`，`enabled=false` 隐藏该人物。人物内容的 `mood_x`／`mood_y` 为原图横向／从原图底边向上的百分比，默认 50／90。使用自定义人物气泡的作品自动要求 Host 1.4.2。包格式继续为 v3。

指定人物时可填写 `offset_x`（−1920～1920）和 `offset_y`（−1080～1080），单位为参考像素，默认 0。偏移跟随人物翻转与旋转，正 y 向上。`auto` 加非零偏移表示保留自动表情匹配并调整位置；全场自动开关仍生效。单人气泡偏移要求 Host 1.4.2。

### 书页事件图（1.4.2）

`cg` 支持 `kind="event"`。显示时 `key` 可为原版事件插图键或 `user:image` 引用，图片保持比例适配左侧图框。`event_title` 修改右侧题字，省略或留空使用“事件”。`event_text` 可选，使用底部旁白文本框，等待点击继续。`action="hide"` 关闭书页。这两个文字字段参与章节本地化，导出自动要求 Host 1.4.2。

显示自定义事件图时可选 `image_x`、`image_y`，范围为 −100～100，缺省为 0。单位是左页图框宽度、高度的百分比，正值向右、向上。超出图框的图片部分裁切。使用非零偏移时，导出自动要求 Host 1.6.12。

显示书页时可填 `fade_in`（非负秒数），整张书页、图像和题字一起淡入，完成后才显示 `event_text` 或继续流程。省略或 0 保留旧版立即显示的调用；正值自动要求 Host 1.4.19，使用独立能力入口 `mod_event_picture_show_fade`，旧 Host 明确提示同步组件。旧包不增加默认淡入，也不放宽源码／脚本一致性检查。

隐藏书页时可填 `fade_out`（非负秒数）：从当前透明度淡出整张书页，结束后释放图像并继续剧情。省略或 0 仍立即关闭，正值需要 Host 1.5.15。

Host 1.5.19 起，大图 `cg(kind="big", action="hide")` 也可填 `fade_out`：非负秒数，0 立即隐藏，省略沿用原版默认时长。适用于原版图片、自定义图片与纯底色，预览同步使用该时长。旧包中曾被忽略的该字段仍可打开和编辑，重新导出才采用新行为。事件图淡入／淡出与游戏时间同步，快进和暂停不会再与节点等待错位。

原版色纸可在图片选择器搜索“色纸”或“折纸”，引用为 `item:misc:7002`，供 picture/item/event/big 使用，导出要求 Host 1.5.19。它读取游戏物品自己的图标；作品不包含原版图片。显式非零 `say.font_size` 按作者字号显示；省略或 0 采用该对白框原始默认字号，两种情况均关闭原版按字数自动缩放。字号覆盖仅在同一对白框的下一句开始、清空或销毁时恢复，单纯隐藏人物不提前恢复仍在淡出的正文。

Host 1.5.15 支持在人物 `show` 和 `cg` 的 picture/item/event/big 显示步骤填写 `scale`（正数百分比，默认100）。人物按舞台锚点缩放；图片按原图框中心缩放，事件书页的框与题字尺寸保持不变。再次显示时省略该字段恢复100%，后续移动与换表情保留人物大小。编辑器的“查看大图”、100%、滚轮缩放和拖动只调整查看比例；剧情大小通过步骤的“人物大小／图片大小”设置。

### 系统提示开关（1.4.9）

`stat`、`stat_set`、`affinity`、`item`、`talent`、`reward`、`result_screen`、`activity`、`enemy`、`use_item` 可填可选布尔字段 `show_message`。关闭后照常变更，跳过自动提示和该步骤的提示等待；手动 `wait_after`、对白及作者填写的结算／活动文字保留。物品开启提示时按实际数量变化显示原版获得／失去消息，官方和用户物品均支持。新物品回调及静默回调要求 Host 1.4.9，打包自动提高最低版本。

未填写时保留旧提示行为；`stat.display`、`enemy.display` 和 `stat_set.update` 继续支持，新字段优先。`stat_set` 显示变化后仍调用实际设置接口，修复旧 `update=true` 只提示不写值的问题；旧 v3 包可继续导入，重新导出后生效。心上人仍以数值编号保存，编辑器提供人名选择，不改变原版属性上下限。

### 无立绘画外音（Host 1.5.1）

Host 1.7.2 保留画外音署名直至对白框淡出或下一句更新说话人。旧包沿用原有回调，无需重新导出。

`say` 的 `mode: "offscreen"` 使用对话框显示声音，不加载、聚焦或复用人物立绘。`speaker_name` 可填写显示姓名，省略或空白时显示“？？？”。支持普通对白已有的字号、语音和明确指定人物的本句气泡；下一句对白恢复自己的姓名。

对话和独白省略 `portrait` 或填空字符串时，沿用该人物当前立绘。明确保存 `portrait: "normal"` 会切换到该人物的普通表情。旁白和中央文本可同时指定 `character` 和 `portrait`，在保留旁白对白框的同时切换指定的舞台人物表情。旧工程保存的 `portrait` 照原值读取。

角色目录中的“？？？”仍指对应的具体原版人物；无立绘声音请使用画外音模式。

### 舞台渲染优先级（Host 1.5.12）

`render_priority` 调整舞台对象的前后遮挡，数值越大越靠前；`order` 为 −10000～10000 的整数，默认 0。同值保留舞台原有顺序，人物仍可按原方式移动、聚焦。`enabled: false` 恢复目标的默认顺序。规则适用于当前及后续同目标对象，隐藏后重显仍有效，清空舞台、换章或离开剧情场景时重置；F5 从中途试玩会恢复这些规则。

| `target` | 目标字段 | 范围 |
| --- | --- | --- |
| `character` | `character` | 原版或用户人物 |
| `background` | 无 | 自定义舞台背景 |
| `custom_cg` | 无 | 自定义全屏 CG |
| `overlay` | `slot` | 指定槽位的前景／插图 |
| `effect` | `name` 或 `tag` | 指定名称或标记的特效实例 |

特效填写 `tag` 时按标记匹配，优先于名称；同名多份特效可用不同标记分别排序，后执行的匹配规则生效。取消该标记的优先级会恢复默认，而不是回退到先前的名称规则。对白、书页、系统面板和黑幕沿用原版 UI 层级。滤镜排除人物保持在滤镜之后的独立通道，通道内仍可排序。

```json
{"id":"priority","type":"render_priority","target":"overlay","slot":"main","order":20,"enabled":true}
```

编译调用 `mod_render_priority(target, key, tag, order, enabled)`，打包自动要求 Host 1.5.12。同章特效统一使用 Host 实例管理，保证在排序步骤之前出现的特效也可调整。未使用此节点的旧章仍保留原 Lua 输出。

## HRS 1.3.2 只读指令扩展

v3 工程的 `hrs_module` 保存固定版本及按类别排列的指令目录。配套的 `assets/native/hrs-1.3.2.bin` 随工程和包原样保存。常规剧情沿用原有 Story/Lua 配对校验。安装器仅接受程序内登记的完整模块摘要，逐项核对目录及作品标识，包内自报的摘要不能授权新代码。此扩展不提供通用 DLL 或 Lua 加载入口。

专属组件通过 Windows 管理器安装，包含 LoM.HrsCompatibility、HRS 专属插件及运行时依赖。旧加载器不可与兼容组件同时启用。停用时只移除与登记版本一致的文件，出现本地修改或额外文件时停止。HRS 的插件与静态数据随游戏进程生效。兼容组件复用 [MIT 许可的 ModSupport 接口](https://github.com/Binarizer/Plugin-DD2/tree/075e72253edb83212c132ef551b47e33d25009c6/ModSupport)。

### 4.17 只读剧情模块

v3 的可选 `hhg_module` 对应固定附加包 `hahuran_gongdong_417`，保留 768 章原作脚本索引。原始脚本按名称排序序列化到 `assets/native/hhg-417.bin`，编辑器和 Host 各自校验预置摘要。修改脚本后重算普通包摘要仍不能载入。常规追加剧情继续执行 Story/Lua 一致性检查。仅支持本次核对的原作版本，旧 Host 不会注册此模块。与 HRS 同装后仅在内存中合并校验通过的补丁，磁盘文件不变。

## 开发项目参数

自 1.8.9 起，作品可在 `manifest.development_library` 中按编号保存开发项目。编号由 1～48 位英文字母、数字或下划线组成。每项包含独立模式的配置字段，省略 `key/id/type/goto/_editor`。步骤用 `{"type":"develop","id":"learn","key":"rain_blade","library":true}` 引用。同一编号不得同时定义在步骤和库中。导出时重新生成 `development_projects`，手工修改此运行时表不会改变定义。

`enabled` 默认为 `true`。设为 `false` 只在游戏的锻造和炼丹候选列表隐藏该项目。解锁、进度、前置关系、扩展回调和编辑器内的选择列表都不受影响。已装备时仍可以切回基础项目。DLL 独立安装，作品包不会执行自带的 C# 代码。

`template` 支持原版编号或 `new_Melee`、`new_Cloth`、`new_Knife`、`new_Ball`、`new_Trap`、`new_Medi`、`new_Poison`。全新类别使用独立的游戏项目。可选 `icon` 引用 `user:` 图片。每条 `levels` 记录含正整数 `points`，可选 `stats` 数组中的每条增减含游戏属性 `key` 和整数 `delta`。`reset_max` 控制是否在满级后重置。`from_project` 仅允许同类且不得循环依赖。`required_level` 指切换前的项目最低等级。`refund_percent` 为切出本项目时返还的点数百分比，0～100，缺省沿用游戏算法。

```json
{"type":"develop","id":"learn","key":"rain_blade","name":"听雨短剑","template":"new_Melee","points":10,"money":20,"sect":1,"notify":true,"unlock_text":"获得听雨短剑图纸","levels":[{"points":10,"stats":[{"key":"dexterity","delta":1}]},{"points":20,"stats":[{"key":"dexterity","delta":2}]}]}
```

`extension` 是另行安装的 [C# 扩展](../../samples/development-csharp/README.md) 注册编号，`args` 是原样传递的字符串。运行时不解析包内 DLL 或 C# 源码作为开发扩展。相同项目编号在不同节点须使用相同定义。读档按当前等级上限校正旧进度，不重新发放升级属性。
