# 维护者手册

当前工具端由 Rust 编译器、核心库与 egui 编辑器组成；C# `MortalModHost` 保留游戏接入。日常编辑见 [软件使用](software_usage.md)，构建和 CLI 见 [Rust 工具端](rust.md)，验证层次见 [测试矩阵](test_matrix.md)。旧 Python／Qt／PyInstaller 入口已经退役，不作为本手册操作入口。

当前版本为 1.9.7。各版更新说明保存在 GitHub Release。 [GitHub Release](https://github.com/mohui666/lom_modkit/releases/tag/v1.9.7) · [测试矩阵](test_matrix.md)

## 编辑器入口与设置

在仓库根目录执行 `sh scripts/build-macos.sh`，产物为 `out/LoM Modkit Rust.app`；也可用 `cargo run --locked -p lom-editor -- <项目目录>` 启动源码版。应用内含原生 `lom-editor` 与 `lomc`，无需 Python 或 Qt。

当前为 Rust 通用外壳、工程标签栏和三栏布局，主题可在设置中选择。Mac 界面语言在屏幕顶部系统应用菜单的“设置…”中选择，快捷键 `⌘,`；非 Mac 使用窗口内“设置…”或 `Ctrl+,`。四种语言按各自原文显示，选择即时生效，不把项目标为未保存。当前没有 Swift／Liquid Glass 外壳。

同一窗口可打开多个工程，活动标签以边界和顶部强调线区分。各标签保留自己的编辑历史、草稿和当前位置；关闭窗口前逐个处理未保存修改，重启按 `rust/workspace.json` 恢复已打开工程、活动标签和章节／步骤位置。此文件只记录工作区，不替代保存工程或自动恢复副本。步骤复制使用结构化系统剪贴板，可在不同编辑器窗口间粘贴。无素材时使用原来的版本 1 载荷，带素材时使用版本 2，包含能从已选步骤解析出的作品素材、元数据与依赖文件。目标工程先核对同名内容和心系编号，再应用整组改动。

## 错误组件

编辑器统一使用 `rust/lom-editor/src/error_ui.rs`：业务入口用 `error_ui::capture(error)` 保留完整错误链；界面用 `error_ui::show(ui, message)` 显示用户能执行的处理办法，或用 `show_with_actions` 同时提供定位与复制。窗口标题用 `error_ui::title(message)`。内部文件名、调用与退出码保留在复制诊断中，正文不重复堆叠原始错误。不要在业务入口用 `error.to_string()` 截断底层原因；`error_location.rs` 负责解析修改位置和定位字段。

成功状态与错误状态分别处理，不能根据“是否有未保存修改”决定是否展示错误。已知校验样例应得到对应处理办法，不能仅以隐藏技术词或落入通用反馈提示算通过；无法识别的错误仍保留通用反馈与完整诊断。复制、导出脚本须以实际编译结果决定是否允许输出，不依赖提示文字前缀。

文件、下载、组件安装及后台任务的提示集中在 `error_operations.rs`，仍由统一组件调用。此类错误不应因诊断里出现章节文件名而跳到剧情设置；只有能处理该问题的位置才展示定位入口。报告中的失败状态和空错误字段应分别统计，不能把离线断言失败计作完成，也不能把空错误字段计作失败。

## 一键反馈队列

编辑器默认向 `https://toolbox.mahui.site/api/v1/feedback` 提交反馈。构建测试版本时可用环境变量 `LOM_FEEDBACK_URL` 指定另一个 HTTPS 地址。服务器将 `POST /api/v1/feedback` 转发到私有网络上的 `tools/feedback_server.py`，通过 `--database <持久化路径> serve` 启动收件服务。默认监听端口为 `8892`。SQLite 文件应放在服务账户的私有数据目录，进程更新时继续使用同一个文件。

通过 SSH 登录反馈服务器后，在服务部署目录里用 `inbox` 命令查看和处理反馈。待处理、处理中和已解决分别对应 `open`、`in_progress` 和 `resolved`。

```sh
./inbox list --status open
./inbox show '#42'
./inbox status 42 in_progress
./inbox status 42 resolved
```

## 保存、撤销与恢复

项目保存使用“文件 → 保存全部章节”或 `⌘S`（非 Mac 为 `Ctrl+S`）。素材和离线测试的有效草稿一起保存；无效输入会保留并提示，需修正或主动撤销未完成输入。撤销／重做不会绕过这个检查。

编辑器保存时保留原有章节文件名和无关文件。删除已保存素材或撤销已保存章节后，保存只清理有已保存快照证明、且磁盘内容仍匹配的旧文件；外部改动或归属不明的文件会阻止该清理。另存目录与包导出不清理原来源。

已有保存位置的项目默认每 5 分钟自动保存一次，可在设置中关闭或调整间隔；新项目和恢复载入项目需先手动保存。详细限制与外部章节冲突处理见 [保存与恢复](editor_recovery.md)。

未保存修改时，每 30 秒写入本实例的恢复目录：

| 平台 | 恢复目录 |
| --- | --- |
| macOS | `~/Library/Application Support/lom_modkit/rust/recovery/<PID>-<时间戳>/` |
| Windows | `%APPDATA%\lom_modkit\rust\recovery\<PID>-<时间戳>\` |
| 其他桌面平台 | `~/.local/share/lom_modkit/rust/recovery/<PID>-<时间戳>/` |

目录包含 `manifest.json`、`story/*.json`、包内素材及 `session.json`。恢复写入不覆盖原项目；有效但尚在输入中的素材名称等草稿会应用到恢复副本，不改动活动输入。无效素材草稿仍留在编辑器，状态栏说明恢复副本尚未包含它，其他有效项目修改继续保全。

后续恢复写入只清理本实例已登记、当前已移除的章节与素材，避免删除后恢复时重新出现；未知文件不参与这项清理。启动时仅列出带 `session.json` 且所有者不再活跃的恢复目录，可恢复、移除副本或稍后处理。恢复会保留原项目来源、章节路径和目录布局，并标为未保存；请检查后再保存或另存。

这不是旧版 `snapshot.json`／`os.replace` 流程，也不承诺整个目录在多文件写入失败时一次回滚。

## 章节、模板与素材

- 游戏更新后，在装有 UnityPy 和 TypeTreeGeneratorAPI 的维护环境运行 `python tools/refresh_book_catalog.py --game-dir "游戏根目录"`。工具只读访问游戏，按 `ItemDatabase.Books` 中实际注册的编号补齐秘籍和四语名称，保留已有译名。更新后重新构建编辑器。一般的剧情数据提取会沿用这份目录。
- 章节旁“＋”先选择新建或复制，再填写章节名称。标识自动生成；复制保留完整剧情内容及显式跳转目的地。内部标识改名位于“编辑 → 高级”，会同步相关引用。
- “文件 → 新建项目 → 从模板新建”含空项目、线性对白、分支剧情、自定义人物展示、用户内容展示、自由模式剧情六种模板。`user:template.*` 是待替换占位引用，导出前换成真实素材。
- 打开“素材管理 → 作品素材”，再点“导入素材…”；先选类型与文件，再确认可读名称。标识自动生成，取消不会导入，现有内容不会被同名文件静默覆盖。

## 检查、统计与发布

`F6`／“剧情工具 → 检查项目”执行章节校验与编译检查，不等于完整作品体检。事件／任务配置、Manifest 与发布信息还需下面的 Editing／Release 体检。完整 Editing／Release 体检在“发布 → 发布体检与打包”中分别点击“编辑体检”或“发布体检”；当前没有单独的 `Ctrl+F6` Release 快捷键。

「发布」页面还提供统计、打包和包检查；迁移与诊断从「剧情工具」进入：

| 区域 | 操作 |
| --- | --- |
| 统计与配音覆盖 | 汇总节点、引用素材和未使用资源；按章节、人物检查缺少配音的对白 |
| 发布体检与打包 | 展示安全修复建议、可撤销地应用建议、生成发布目录 |
| 包检查与水印检测 | 检查 `.lommod`，只读查看 JSON／Lua、条目大小与摘要；检测图片或视频水印 |
| 迁移与诊断 | 迁移所选 JSON；导出脱敏诊断 ZIP |

统计不能代替编译或发布体检。填写了配音引用不代表该文件有效；引用合法性仍由体检和打包检查。报告可定位到对应章节或步骤。

作品的“生成发布目录”在本地校验 Manifest、执行 Release 体检并生成 `.lommod`、SHA-256 校验文件和作品说明。它不自动安装、启动游戏或上传。校验和只证明字节一致，不是作者签名。视频水印检测保留给旧版媒体，需要可用的 FFmpeg；1.6.0 普通试玩和原生视频均不建立可见或隐藏水印，包身份与存档归属规则仍执行。

纯舞台出图、带缩略图的素材查询、可查询试玩状态和事件前置章节试玩使用 [编辑器操作 CLI](cli_parameters.md#编辑器操作命令)。`preview`／`--smoke-preview` 是离线状态模拟，`render-preview(s)` 实际绘制编辑器舞台，`render-video` 才运行游戏原生画面和音轨。视频默认在独立桌面的专用进程内生成，使用任务独立的 Host、临时包和存档目录；不应改成桌面录屏或用编辑器预览冒充原生视频。

## Windows 游戏接入与 Runtime 回滚

事件／任务作品的基础能力要求包含 Scenario 的 Host 1.1.3，后续字段的最低版本由导出器按使用能力提高。1.6.0 Windows 单 exe 内置配套 `MortalModHost.dll` 与 `NVorbis.dll`；源码构建可指定含这两个文件的目录。`changed:false` 仅表示所选源与已装文件一致，不代表互联网最新版本，也不证明运行中的游戏已加载磁盘上的新版 DLL。

当前源码的一级入口为“游戏与 MOD”。先点“一键定位游戏目录”，或手动选择包含 `Mortal.exe` 的目录，再点击“一键配置游戏”：自动下载匹配架构的官方加载器、配置 Steam 启动、安装随工具分发的 C# 宿主并检查结果。Steam 定位支持其他盘的游戏库；多处安装会列出供选择，定位本身只读游戏文件。已就绪时可点击“重新配置游戏环境”。正式单 exe 启动时优先使用其内置 Host；旧配置目录不会抢先覆盖它。Windows 安装入口在写入前比较 Host 版本，启动同步保留较新 Host，手动安装、试玩、重新配置与游玩包安装拒绝降级，并说明已安装与待安装版本。缺少宿主文件时会明确提示，可在“高级维护”选择同时含 `MortalModHost.dll`、`NVorbis.dll` 的完整目录。Mac 显示平台说明及素材、发布入口，不展示不可用的安装控件。

Runtime 更新在 `BepInEx/plugins/MortalModHost/.runtime_rollback/` 保留已有 DLL 的备份与记录；安装写入失败时尝试恢复原文件。全新安装没有上一版。回滚不应改动游戏程序、Managed、存档或第三方插件。在线配置与“高级维护 → 使用官方离线压缩包配置…”均只接受代码固定版本、架构和摘要匹配的官方压缩包。

游戏升级为 64 位后，使用更新后的编辑器执行：

1. 退出游戏，在该区域选择游戏目录，确认显示 `x64`。
2. 点击“一键配置游戏”，或在“高级维护”选择 [BepInEx 官方 build 692](https://builds.bepinex.dev/projects/bepinex_be) 的对应离线 ZIP。x64 使用 `BepInEx-Unity.Mono-win-x64-6.0.0-be.692+851521c.zip`；旧版 x86 游戏使用对应的 x86 包。安装保留已有配置、插件和 MOD。
3. 配置结束后查看安装检查结果，确认页面显示“配置就绪”。独立的 Steam 修复、宿主更新及回滚入口保留在“高级维护”。修复会选择匹配游戏位数的 Doorstop 和系统 `VERSION.dll`，替换旧 `version.dll`、`version_alt.dll`，备份后移走 `winhttp.dll`，避免同时注入。不能只替换 Host 而保留 32 位代理。

替换的原生 DLL 保存在同目录的 `.lom_bak`；如该备份已存在且内容不同，会另存带摘要的备份，不覆盖早先备份。x64 系统库来自 `System32`（32 位编辑器通过 `Sysnative` 访问）；x86 来自 `SysWOW64` 或经位数确认的 `System32`。写入前校验所有待安装原生 DLL 的 PE 架构，位数错误时不修改配置。

安装检查接受 x86 与 x64；残留的错误位数代理会报告 `loader_architecture_mismatch`，需按上述顺序修复。C# Host 使用 .NET Framework 4.8 / AnyCPU，`.lommod` 的 **3 / 2 / 1** 契约不变。托管 DLL 的 PE 头显示 x86 不等于只能运行在 32 位进程，不能用原生代理检查规则误判 Host。

此次游戏更新还移除了 `CombatStat` 的三个旧字段，因此也需更新 `MortalModHost.dll`。新 Host 对旧版存在的字段继续清零，对现版已移除的字段不再直接引用；详见 [受影响接口核对](../../research/gameplay_api.md#2026-10-17-x64-更新核对)。

安装、离线测试、编辑器界面和游戏实机分别验证，当前结果见 [当前能力](current_capabilities.md)。

## 临时目录与写入错误

Windows 工作文件位于 `%LOCALAPPDATA%\lom_modkit\cache\work`，每次操作使用独立子目录。遇到拒绝访问时，先按报告中的实际路径区分工作目录、游戏目录和被占用 DLL，再检查该路径的权限、只读属性或文件占用。诊断信息会标明读取、暂存、备份或替换失败的位置。

## 原生离线验证入口

仓库通过 `rust-toolchain.toml` 固定为 `nightly-2026-11-14`，常规 Cargo 命令自动使用该工具链。沿用 nightly 默认的编译元数据拆分以减少中间产物；构建脚本从 Cargo 最终产物目录取文件，不依赖内部构建目录布局。有关默认优化见 [Rust 官方说明](https://blog.rust-lang.org/inside-rust/2026/08/18/reducing-target-dir-size-on-nightly/)。发布配置默认使用体积优化级别 `s`，`lom-editor` 和 `lom-host-native` 使用优化级别 `3`。工作区启用 ThinLTO，每个包使用单个代码生成单元，剥离符号并保留 panic 展开行为。

以下均在仓库根目录执行；本次执行结果见 [测试矩阵](test_matrix.md)：

```sh
cargo smoke
sh scripts/test-native.sh --full
dotnet run --project runtime/MortalModHost/test/SmokeTest/SmokeTest.csproj --configuration Release
```

日常只运行 `cargo smoke`，等同于不带参数的 `sh scripts/test-native.sh`。发布前直接运行带 `--full` 的命令，依次执行工作区回归、样例预览、生成、验包和格式检查。最后一条是独立的 C# 离线测试，游戏内交互需另行验证。

## 提交合并请求

在 PR 正文保留一行 `使用模型：`，从会话或 API 记录复制实际参与编写、修改的模型 ID，保留版本和变体。示例为 `使用模型：gpt-6.3-astra`。使用多个模型时用顿号分隔，例如 `使用模型：gpt-6.3-astra、qwen3-coder`。全程人工完成时填写 `使用模型：未使用 AI`。

每个 ID 使用小写字母、数字、连字符和版本号中的点。工具名、系列简称、展示名和括号说明会被拒绝。修改正文会重新触发 `Runtime tests`，检查会读取最新正文，逐个校验 ID 格式。实际选用的型号由提交者核对。请在「验证情况」写明已运行的检查。

## 发布编辑器版本

更新工作区版本、游戏接入组件版本及使用文档后，通过项目既有的合并检查发布。版本正文临时生成，上传后仅保存在对应的 GitHub Release；当前分支和今后的版本都不保留 `RELEASE_NOTES_v*.md`。历史变化直接链接对应的 [GitHub Releases](https://github.com/mohui666/lom_modkit/releases)。

Windows 发布入口为 `scripts/build-windows.ps1`。准备同版本的 `MortalModHost.dll` 与 `NVorbis.dll`，用 `-RuntimeDirectory` 指向包含两者的目录，原生提取器由 `lom-assets` 构建，不再需要 UnityPy 或 PyInstaller。构建脚本先准备 CLI、提取器、音频解码器、视频编码器、同版 Host 和固定加载器，再把压缩组件嵌入 editor；默认发布产物为 `out/windows/lom-editor.exe`，`out/windows/lom_modkit/` 是构建用目录。`-Archive` 才额外生成用于自行分发的压缩包；GitHub 正式发布仅上传 `lom-editor.exe`。

视频编码器由 `scripts/build-video-encoder.ps1` 使用固定 FFmpeg 9.0.2 与 x264 源码构建，默认复用 `out/video-encoder-9.0.2-minimal`。仅启用导出所需组件，保留原画质参数、汇编优化和线程；源码、对象缓存与编码器作为可复用构建依赖，不按编辑器分支复制。内置 `LICENSE`、`LICENSE.x264` 和来源说明随编码器一起打包，具体工具路径与入口见 [Rust 构建](rust.md)。

构建脚本不读取版本 notes。发布标题使用 `<版本>：<一句话概括>`；正文包含简短概述、连续编号的用户可见更新及必要升级说明，不写验证或已知限制栏目。技术验证和实际边界留在测试矩阵与相关技术文档。通过被 Git 忽略的临时文件准备正文，创建／更新 GitHub Release 后移除临时正文。

- 发布附件只提供 `lom-editor.exe`，skill、接口文档和示例通过 `--cli sdk` 导出。1.5.0 更新器只选择 exe，从 GitHub 正式发布信息读取版本、说明、文件大小与 SHA256，下载并校验后，使用新版 exe 自身作为安装助手，等待旧进程退出再替换。CLI 与 Host 仅存在于内置组件中。

更新器优先尝试 `https://toolbox.mahui.site/downloads/lom-modkit`。构建时可通过 `LOM_RELEASE_MIRROR` 指定其他 HTTPS 下载根地址。同步正式发布的附件到 `<下载根地址>/v<版本>/lom-editor.exe`，并用 GitHub Release 的大小和 SHA256 核对远端文件。更新器以 GitHub 发布信息确定版本。国内源连接、传输或校验失败时，会自动重新下载该版本的 GitHub 附件。

下载站可导入 [Caddy 路由片段](../../tools/release_mirror.caddy)，向 `lom_modkit_downloads` 传入发布文件目录。目录内的 `v<版本>/lom-editor.exe` 按版本保留，缺少指定附件时跳转到 GitHub 的同版本。完成附件同步与校验后再更新 `latest.json`。

1.4.19 起可通过内置更新升级，也可退出编辑器后替换 exe；作品和素材格式继续兼容。GitHub 自动生成的源码归档不是用户需要下载的程序附件。

先上传到发布草稿，确认 exe 大小与摘要后公开正式版本。内置更新读取 GitHub 发布信息及 exe 附件；Windows 配套组件始终随 exe 内置和更新。原版资源只从用户自己的游戏安装读取，不随 exe 分发。为兼容 1.4.19 更新器，发布页保持单附件。

发布成功并核对远端附件大小与摘要后，清理本次可再生成的构建产物、临时正文和重复组件缓存，保留最终 exe 与必要验证记录。清理范围和 Windows 路径检查按根目录 `AGENTS.md` 执行，不删除用户工程、素材、存档或共享工具链缓存。

## 旧媒体检测

从 1.6.0 起，普通试玩和视频导出均已停止嵌入画面水印。作品身份、包指纹和存档归属仍由 Host 校验。旧截图和视频可以使用下列命令检测。转码、缩放或裁切可能导致漏检，检出旧标记也无法证明作者身份。

### 截图检测

```powershell
cargo build --locked --release -p lomc
target/release/lomc detect-watermark screenshot.png
target/release/lomc detect-watermark screenshot.jpg --json
```

退出码：检出 `0`，未检出 `2`，输入/依赖错误 `1`。JSON 含 `detected`、
`confidence`、`mod_hash`、`checksum_status`、`ecc_status`。会试常见缩放。
`detected=true` 只说明恢复出公开格式载体，不能证明作者。

### 视频检测

需要 PATH 里的 FFmpeg。定时抽帧后做亮度相关累积，再走截图检测器：

```powershell
target/release/lomc detect-watermark-video capture.mp4 --json
```

支持 MP4/MKV/MOV/WebM/AVI/M4V，输入上限 16 GiB。额外字段：
`frames_sampled`、`sample_interval_seconds`、`method`。


### 旧协议回归

28 字节 big-endian payload，嵌入时 MSB-first：

| Offset | 长度 | 字段 |
|---:|---:|---|
| 0 | 4 | magic `LOMW`（`4C4F4D57`） |
| 4 | 1 | protocol version `01` |
| 5 | 1 | algorithm version `01`–`FF` |
| 6 | 1 | flags，v1 必须 `00` |
| 7 | 1 | reserved，v1 必须 `00` |
| 8 | 16 | Mod ID 的 SHA-256 前 16 字节 |
| 24 | 4 | 对 0–23 的 IEEE CRC-32 |

```text
SHA-256( ASCII("lom_modkit:watermark:mod-id:v1") || 00 || ASCII(mod_id) )[0:16]
```

Mod ID 必须符合 `[a-z0-9_-]{1,64}`。黄金向量 `demo_mod`：

```text
mod_id_hash = 720435D441F942141A10BE8AA833C874
payload     = 4C4F4D5701010000720435D441F942141A10BE8AA833C8741C08EE6D
```

Rust `lom_core::watermark` 与 C# `ProvenanceWatermarkProtocol` 必须通过相同黄金向量。
未知 protocol 拒绝；非零 flags/reserved 拒绝。
