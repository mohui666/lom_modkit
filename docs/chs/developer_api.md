# 增量编辑与本地接口

1.9.0 提供两类入口。编辑磁盘工程时使用 `dev-project`，修改编辑器中尚未保存的内容时使用 `EditorSession`。两个入口都按章节和步骤 ID 定位。不要混用它们的版本号。

## CLI 和 Python

```powershell
.\lom-editor.exe --cli sdk -o .\my-sdk --json
.\lom-editor.exe --cli dev-project .\request.json --json
```

也可使用 `lomc dev-project request.json --json`。请求文件使用 UTF-8，相对路径以该文件所在目录为准。工程输入可为目录、受支持的章节 JSON 或 `.lommod`。读取旧工程时，格式转换只在内存里进行。查询修订号、检查、比较、合并预览和补丁预览都保留源文件。首次可以这样查询版本。

```json
{"action":"revision","project":"my-mod"}
```

预览修改只需指定字段和新值。若要写入，请把上次查询得到的 `revision` 填入 `expected_revision`，再添加 `"output":"my-mod-edited"`。输出是新工程目录，源文件会保留。示例使用 samples/custom-flags 中的步骤编号。

```json
{
  "action":"patch",
  "project":"my-mod",
  "edits":[
    {"story":"main","node":"intro","path":"/text","value":"台上又多了一封信。"},
    {"story":"main","node":"pick","path":"/options/0/text","value":"取走钥匙"}
  ]
}
```

`path` 是相对指定步骤的 JSON Pointer。`/options/0/text` 表示第一个选项的文字。删除可选字段时省略 `value` 并写 `"remove":true`。章节级可修改 `/title`、`/start`、`/description` 或 `/localization`。请用专用工具编辑 ID、类型、原版脚本、停用内容和来源记录。变更作为一批检查，有任一错误时不会输出半份工程。

| action | 输入 | 输出 |
|---|---|---|
| `revision` | `project` | 含作品内容和素材字节的版本摘要 |
| `patch` | `project`、`edits` | `comparison.changes` 改动前后值与字段路径 |
| `checks` | `project` | `plan.findings` 和 `plan.cases`，含条件见证值与边界预期 |
| `diff` | `project` 旧版、`other` 新版 | 改动及 `comparison.risks` 存档风险 |
| `merge` | `project` 我的版本、`base` 共同原版、`other` 对方版本 | 自动合并结果的差异和 `comparison.conflicts`，未解决时不写入 |
| `reproduce` | `project`、`script`、`node`，可选 `route` | 提取路线、截断出口、素材数和复测提示 |

`merge` 可提供 `resolve` 对象，键必须原样使用冲突报告中的路径，值从 `ours`、`theirs`、`base` 选一个。章节结构冲突按整组顺序选择。`reproduce.route` 为本章入口到目标的步骤 ID 数组，按实际经过顺序填写。省略时采用章内最短路线。

写入仅支持 `patch`、`merge`、`reproduce`，三者均要求检查输入版本。合并时先去掉 `output` 预览，处理全部冲突，确认更改后将这次返回的 `candidate_revision` 原样传回并指定 `output`。如果其他参与方的改动影响结果，需要重新预览。临时存放改变了入口或连线且两侧编辑冲突时，整章选择版本。步骤类型、启用状态冲突时，整步选择版本。`output_revision` 对应实际回读结果。复现副本每次生成独立作品身份。

从导出的 SDK 目录运行以下 Python 示例。命令会在当前工程旁边生成一个独立的副本。再次运行时需要换一个未用过的目录。

```python
from pathlib import Path
from lom_modkit import CLI

cli = CLI(Path("../lom-editor.exe"))
source = Path("../my-mod")
version = cli.developer(source)["revision"]
edits = [{"story": "main", "node": "intro", "path": "/text", "value": "信到了。"}]
preview = cli.patch(source, edits, expected_revision=version)
print(preview["comparison"]["changes"])
result = cli.patch(source, edits, expected_revision=version, output="../my-mod-edited")
print(result["output"], result["output_revision"])
```

## 编辑器当前标签页

打开「开发者 → 源码与自动化 → 本地接口」，点「启用本机接口」，再点「复制连接信息」。复制的 JSON 包含端口与临时密钥。只提供给信任的本机程序，不要写入工程、命令行、日志或任务配置。切换标签页、关闭工程、停用接口时连接信息失效。收起面板时仍可使用。

```python
from getpass import getpass
from lom_modkit import EditorSession

editor = EditorSession(getpass("粘贴本机连接信息 "))
current = editor.selection()
print(current["story"], current["selected"])
print(editor.preview()["state"])
if current["node"]["type"] == "say":
    request = [{"story": current["story"], "node": current["id"],
                "path": "/text", "value": "听，门外有人。"}]
    print(editor.propose(request, revision=current["revision"]))
print(editor.status())
```

脚本的 `propose` 只提交待审的修改。回到「本地接口」查看差异，点击“应用修改，可撤销”或“丢弃提议”。需要撤销时按 Ctrl+Z。请求校验期间仍可编辑，发生版本变化后请重新读取 `selection` 并提交。当前标签页一次处理一份提议。

### 其他工具直接连接

只监听 IPv4 回环地址 `127.0.0.1` 的随机端口，使用 TCP。每次连接发送一行 UTF-8 JSON，以换行符结束，读取一行结果后关闭。每个请求带 `token` 和 `method`。请求上限 1 MiB，响应上限 4 MiB。本机提议最多 1000 项。失败返回 `ok=false` 和 `error`。没有接受提议、运行命令、自动保存或启动游戏的外部方法。

| method | 额外输入 | 返回内容 |
|---|---|---|
| `selection` | 无 | `revision`、`story`、`id`、`selected`、`node` 和是否有表单草稿 |
| `preview` | 无 | 当前步骤的离线舞台状态。`rendering_performed=false`。需要图片时用 `render-preview` 命令。 |
| `status` | 无 | `playtest` 试玩状态，`proposal` 提议状态，以及已核对的改动数或错误 |
| `propose` | `revision`、`edits` | 收到后返回 `checking` 和 `applied=false`。检查通过后为 `pending`，另有 `failed`、`applied` 和 `rejected`。 |

## VS Code

SDK 根目录含 `lom-modkit.vsix` 和 `vscode.md`。安装后在命令面板运行“LoM Modkit 选择编辑器程序”。使用可信工作区，打开带 `manifest.json` 的工程目录。在 `story/*.json` 内用 Ctrl+Space 补全，F12 定位，右键检查或打开相同步骤。保存时检查磁盘上的文件，可关闭 `lomModkit.validateOnSave`。
