# 开发项目 C# 扩展

旧版示例若指定了固定 Host 版本，升级后会被 BepInEx 拒绝加载。请保留已有回调，只将 `Project.cs` 的 Host 依赖改为下列范围，然后重新编译并替换扩展 DLL。

```csharp
[BepInDependency("com.mohui666.mortalmodhost", ">=1.8.9")]
```

1. 安装 .NET SDK，退出游戏，用编辑器更新游戏 Host 到 1.8.9 或更高版本。
2. 在开发项目填入扩展编号 `example.rain`，参数填 `double`。同一编号可供多个项目使用，按 `p.ModId` 和 `p.ProjectId` 区分作品和项目。
3. 在本目录运行 `dotnet build Development.csproj -c Release`。自定义游戏位置时附加 `"-p:GameRoot=D:\Games\LegendOfMortal"`，换成实际路径。
4. 将 `bin/Release/net48/LoM.Development.example.rain.dll` 单独放入游戏的 `BepInEx/plugins`，重启游戏。发布时将编译好的插件和安装说明与作品分开提供。插件有本机代码执行权限，仅安装可信的插件。

也可以用 `lom-editor.exe --cli csharp-build build.json --json` 编译。请求内容如下，路径相对请求文件解析，示例将请求放在本目录。

```json
{"extension":"example.rain","project":".","game":"D:/Games/LegendOfMortal"}
```

退出游戏后，用 `lom-editor.exe --cli csharp-install build.json --json` 安装。请求可附上编译返回的 `sha256`，确认更新同名插件时再加 `"replace":true`。在「素材管理 → 开发项目 → C# 扩展」设置编号和参数。游戏列表的显示开关不会取消绑定。请保留已编辑的源文件。

## 示例行为

`double` 会将每次投入的开发点数翻倍，`locked` 会阻止开发，其他参数保持默认。改动参数后重新导出并安装作品。扩展缺失时，该项目无法通过开发条件。插件卸载前应先移除作品对它的引用。

## 回调

在 `Project.cs` 修改规则。只读参数 `Arguments` 可以传自定义文本，由插件解释。每个项目拥有自己的游戏对象 `Item`，`Player` 提供当前玩家状态。不要缓存上一局的玩家或项目引用。

- `OnCreated` 在创建和读档重建时执行，适合配置项目。原型模式下图标和部分游戏资源由多个对象共享，请先克隆再修改。
- `OnUnlocked` 只在首次解锁时执行。读档后由 `OnRestored` 接收已恢复的等级和点数。
- `CanDevelop` 可反复调用，只返回是否允许开发。游戏仍检查门派和前置等级。
- `OnSelected` 在游戏切换当前开发项目时触发，也可能由临时换装触发。
- `AdjustPoints` 接收游戏传入的点数，返回实际投入值。原版一次投入最多升一级。
- `OnLevelUp` 在表单配置的属性增减之后执行。满级重置后再升级会再次触发。

扩展编号由字母、数字、下划线和点组成，建议使用作者和项目的组合。修改编号时一起修改编辑器、Project.cs 和 Development.csproj 中对应的名称。更换插件请退出游戏后再操作。
