# LoM Modkit 剧情开发

这款扩展在本机调用与工程配套的 LoM 编辑器。无需额外安装 Node 或 Python。

1. 在 VS Code 的扩展视图中选择“从 VSIX 安装”，打开 SDK 内的 lom-modkit.vsix。
2. 在命令面板运行“LoM Modkit 选择编辑器程序”，选择 lom-editor.exe。macOS 选择应用包中的 lom-editor。
3. 打开带有 manifest.json 的可信工程目录，编辑 story 下的章节 JSON。

## 按字段补全

先填步骤的 `type`，把光标放到字段名或值的位置，按 **Ctrl+Space**。在已有字符串内选中候选会替换当前值。补全新字段时会提供对应的空值模板，并跳过同一对象中已有的字段。

- **属性与天赋**　在 `stat`、`stat_set`、`stat_check` 的 `key` 中选 `mental` 或 `lover` 等属性。在 `talent` 和 `talent_check` 中补全 `talent` 可同时查找原版及作品天赋。
- **物品**　发放物品先填 `kind`，物品判定和商店条目先填 `category`，再补全 `item`。例如在全节点示例的 `story/gameplay.json` 中，`item_check1` 的 `misc` 分类可选 `user:showcase.courier_token`。功法在 `book` 下，`use_item` 只列剧情可用的消耗品。
- **角色与表情**　先填写 `character`，再补全 `portrait`。为原版角色新增的表情归在原版角色名下。剧情好感用 `story:` 前缀，作品自建人物用 `user:` 前缀。
- **平行演出与分支**　每条动作、对白演出点和选项条件都按自身的 `type` 补全。音乐、普通音效和环境音分开列出。多条件分支和骰子修正先填 `source`，奖励条目先填 `kind`，再选择对应的属性、好感对象、物品或旗标。

用 **F12** 可从 `goto`、`next_script` 或素材字段里的 `user:` 引用跳转到定义。右键菜单可检查工程，也可在原生编辑器中打开当前步骤。

## 检查和刷新

首次补全会读取本机编译器的字段定义和资源目录。新建素材后保存对应的 `content.json`，再回到章节中补全。扩展只索引工程 JSON 元数据，不读取图片或音频内容。

保存后会调用编辑器检查磁盘上的工程，错误和警告显示在“问题”面板。关闭 `lomModkit.validateOnSave` 可改为手动检查。更换编辑器路径后会重新读取字段定义，在原路径升级程序后可重新加载 VS Code 窗口。

只在受信任的本地工作区启用。可执行文件路径使用用户设置。修改在 VS Code 中保存到原 JSON，跨编辑器工作时请先确认没有未保存的修改。
