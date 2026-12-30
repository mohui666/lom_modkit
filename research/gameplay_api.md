# Gameplay API 实证矩阵

## 2026-12-29 战役与决斗返回剧情

Windows `release_1.0.6001.5` 定向复核 `Mortal.Story.LuaManager.ChangeScene(string, string, string)`、`SetCurrentStoryScript(string)`、`Init()`、`ExecuteLuaScript()` 和 `Fungus.LuaEnvironment.InitEnvironment()`。在独立副本运行整章覆盖时，原版战役先设置返回章节，再从 Story 请求 Battle，下一场景为 Story。返回后的 LuaEnvironment 实例已更换。普通章节在同一 Story 场景内调用 Init 时沿用当前实例。

Host 在已有的 ChangeScene 前缀中核对当前场景、加载状态和调用者，只为返回 Story 的 Battle 或 Combat 暂存自定义整数旗标。续接时按实际 ScriptName 核对原定章节，再由覆盖表确定脚本归属。原版脚本、读档、新游戏和退出均不继承这份临时状态。

与 Binarizer 1.0.0 联用时，`LuaManager.ExecuteLuaScript()` 的 Host 前缀启动协程，首段同步执行可能已将 ScriptName 改为下章。此时 `Mortal.HookCustomStory.LuaScriptRedirect(ref LuaManager)` 仍处于本次调用中。按本次调用记录 Host 是否接管，待下次 Init 再独立判断。实测可避免提前在 MOD 环境里执行未覆盖的原版后续章节。

## 2026-12-28 单挑的我方选角

在 Windows 安装版 `release_1.0.6001.5` 定向复核以下 `Mortal.Combat` 接口，并用独立副本验证。仅普通单挑使用 `player_character`。未配置、空白或 `player` 仍用原主角流程，旧版赵活的 `player_max_health` 仍是额外基础值。

| 现场接口 | Host 用法 |
| --- | --- |
| `CombatManager.LoadCombatLevelAsset()`、`SetPlayerStat()`、`CombatActionController.SetStat(CombatStat)`、`Setup(CombatActionController)` | 加载顺序为设置对手，设置我方，随后用各自的 `CharacterPrefab` 创建角色。切换我方时，用一次性 NPC 数据副本调用原我方的 `SetStat`，跳过从赵活读取存档属性和天赋的步骤。双方即使选择同一人物也各有独立的 `CombatStat` 和天赋列表。 |
| `CombatStat.Reset()`、`CombatStatController.SetStat(CombatStat)`、`CombatActionController.InitSkill()` | 切换人物时我方用 `player_*` 和 `player_talents` 配置，默认值与自定义对手相同。生命、气的上限和初始值直接设在副本上。初始化技能后保留 `CombatStatItem` 修正。 |
| `CombatCharacterController.Setup(CombatActionController, CombatActionController, CombatStat)`、`CombatEnemyController.SetData()` | 加载协程只请求敌方的 `SetData`。我方换成 NPC 时，在同一初始化阶段补调我方加载器。分别保留两人的 Story 姓名与 normal 地址，用对应人物解析四帧、缺图回退及详情头像。 |
| `CombatActionController.MoveToOrigin()`、`CombatCharacterController.RightPosition`、`RightDirection` | 回位读 `_originPosition`，站位读 `_rightPosition`。在本场实例上校正回位点、入场偏移及朝向，角色外层负责水平转向。原生 NPC 的方向 getter 固定朝左，只有承接我方操作的 NPC 需改为朝右。 |
| `CombatCharacterController.CreateIndexWeaponVFX(int)`、`WeaponPoint`、`HitPoint` | 该版本的 NPC 发射器固定向左。按索引读取本次出手的 `_weaponEffectItem` 中的 `CombatVFXItem.Prefab`，复用其 `ParticleSystemRenderer.sharedMaterial` 绘制从我方武器点到敌方命中点的轨迹。不能假定场景已加载主角飞刀图片。实测左侧 NPC 暗器命中右侧备揍目标，伤害和耗气仍由原版处理。 |
| `CombatManager.GetEnemyAction()`、`CombatManager.GameOver(bool)`、`CombatManager.OnDisable()` | 对手仍走 `IsAutoAction`、`AutoAction` 或 `GetActionByStat`。面板、胜负和回合上限仍使用原阵营。场景退出时清理本场创建的属性和图像实例。 |

## 2026-12-26 属性条件默认值与静默奖励

定向复核安装版的 `Mortal.Core.GameStatType`，心相（心理衛生）的 `StringValue` 为 `mental`。`Mortal.Story.LuaManager.GetStatData(string,int)` 与 `Mortal.Story.StatModifyManager.Player(string,int,string,int)` 均按这个字符串查找属性。分支表单和全节点样例使用同一编号，旧工程保留作者填写的键。

## 2026-12-26 短剧情返回与读取遮罩

定向复核当前安装的 `Mortal.Story.LuaManager.Init()`、`ChangeScene(string name, string key, string nextScene)` 和 `Mortal.Core.SceneController.UnloadLoading()`。`Init` 启动异步卸载后立即执行 Lua。`ChangeScene` 仅检查 `IsPrepare`、`IsLoading`，返回自由场景前还会更新任务并选择 `LoadStory()` 或 `LoadFree()`。卸载协程完成时才清空 `_currentLoadingScene`。

实机用「获得物品 → 结束」复现了两个不同场景实例同时叫 `Loading1`。前一次卸载清空名称后，第二次加载的遮罩仍覆盖已进入的 Free。`ScenarioReturnPatch` 限定在 Host 正在推进的 MOD Lua，沿用原 `ChangeScene` 入口，在结算事件前保留请求。只有 Story 已就绪、旧遮罩未卸完的同步返回才延后。卸载完成后重新走原入口，保留任务调度和存档语义。换场或取消试玩时放弃旧请求。连续短章的 `Init()` 也要等旧遮罩退出。等待超出 30 秒即报告 `lua_transition_timeout`，保留原版卸载协程，待场景就绪再安全退出。

隔离副本实测两轮连续返回，另在探针中把 Story 的原版卸载延后 31.2 秒验证超时分支。独立行囊检查通过 `Mortal.Free.FreeManager.PlayerStatus(bool)` 进入状态页，依次由原版行囊、杂物、物品按钮触发 `Mortal.Core.ItemStatPanel.OnItemSelected(IGameItem)`，比对实际标题、图标、数量和包含用途的说明。

## 2026-12-26 隔离 F5 的断点、选项与状态观察

对当前安装定向复核 `Fungus.MenuDialog.AddOption(string,bool,LuaEnvironment,Closure)` 和 `Mortal.Core.CustomMenuDialog` 的同签名重写。重写可能不显示不可选按钮，基类可能再次接收同一闭包。Host 只在带请求编号的 F5 中登记选项闭包，以 `MenuDialog.CallLuaClosure(LuaEnvironment,Closure)` 实际接收的对象确认零基序号。两个选项指向同一步时仍可区分，未知回调保留为未知。暂停沿用现有 `mod_trace_node` 与 `RuntimeDebugControl.BeforeNode` 的执行前协程让出点。

监视复核 `PlayerStatManagerData.GameTime` 和 `GameTime.Year/Month/Stage`（`MonthStageType` 1 上旬、2 中旬、3 下旬），`PlayerStatData.Get`、`GameStat.Value/FinalValue`、`LuaManager.GetStatData(string,int)`、`MissionManagerData.GetFlag`、`FlagData.State`、`ItemDatabase.GetItem`、`ItemData.CurrentCount` 和 `SaveSystem.CurrentSlot`。本次仅写隔离试玩槽，经已存在的 `StatModifyManager.SetPlayer/SetCharacter/SetFlag` 和 Host 的物品、任务桥接修改。日期和天赋只读。加速仅向当前 `Fungus.Writer` 对应的 `DialogInput.SetNextLineFlag()` 发送推进，在剧情暂停和选项激活时停止。界面拾取在作者主动点击后以图形范围匹配已记录实例。

## 2026-12-21 附加剧情直达与整章检定

定向核对已安装的 `Mortal.Core.SaveSystem.NewGameData()`，它会初始化角色、任务、物品、日期并将默认序章写入当前槽。直达沿用附加玩法的空槽选择和依赖记录，在初始化后调用 `PlayerStatManagerData.SetStoryScript/SetStartScript` 和 `SaveSystem.SaveGameData()`，再 `SceneController.LoadStory()`。补丁保留原版章节名，由原有注册表决定生效的覆盖。附加事件仅播放对应脚本，不建立待结算事件。

`Mortal.Story.LuaManager.ScriptName` 读取 `PlayerStatManagerData.CurrentStoryScript`。整章导入通过 `SetCurrentStoryScript` 恢复原版章节名。自定义检定需核对当前包、已验证的导入来源和正在执行的章节。`DiceMenuDialog.ExecuteRoll` 在 `Roll` 内再次调用 `CheckPointManager.Dice(string,int)`，本次检定状态一直保留到读取结果。切章、重试或异常中止时清理。隔离副本实测覆盖补丁投骰、分支对白、返回 Free、跨玩法 F5 和附加事件存档重读。

## 2026-12-19 Windows 剧情联调与演出

本次定向核对 Windows 已安装游戏的 Story、Core 与 Fungus 接口。在隔离试玩副本中验证了对白暂停、恢复、移动和音乐过渡。

- `Fungus.Writer.IsWaitingForInput` 和 `HasWordsRemaining` 区分已经写完、正在等输入的一句。`Fungus.SayDialog.StoryTextObject` 指向本次显示的文字。`StoryManager.IsStoryPause` 的 setter 为非公开方法，配合 `SetEnableActions(bool)`、当前 `DialogInput.enabled` 与 `Time.timeScale` 短时冻结这句。恢复时归还联调前的输入和暂停状态。
- `CharacterPlaceholder.Get` 取得当前 `StoryCharacterController`。先查 `State.onScreen`，再用 `LoadCharacterPortrait`、`GetPortrait` 选择表情。只改当前 `State.portraitImage.overrideSprite` 和 `State.holder` 的位置，保留之前的显示值供恢复。
- `Fungus.Stage.GetActiveStage()` 和 `Stage.GetPosition(string)` 取得站位。移动沿用角色所在变换的坐标系，额外弧度在开始和结束时归零。
- `LuaManager.PlayMusic(string)` 处理原版音乐名。`SoundManager.FadeOutMusic(int, int)` 与 `FadeInMusic(int, int)` 作用于同一 `BackgroundMusic` 音量，两首原曲采用分段淡变。自定义曲目在各自的 PCM 流上调节增益。

## 2026-12-16 Windows Build 27412509（release_1.0.6001.5）

本次定向核对已安装的 Core、Story、Combat 和 Fungus 类型。历史接口片段未包含新签名。

- `Mortal.Core.MissionManagerData.UpdateCheckMissions(bool fromLoad = false)` 取代无参入口。`TitleManager.LoadGame/ContinueGame` 在 `SaveSystem.LoadGameData/AutoLoadGameData` 后传 true，Story 读档跳过新旬旗标和时间刷新。`Mortal.Story.LuaManager.ChangeScene` 正常切换时传默认 false。Host 的启动自检、Harmony 任务抑制和四个调用点共用精确签名选择，旧版才用无参入口。
- `Mortal.Story.SayDialogPlaceholder.center/center2` 返回两个独立的 `Fungus.SayDialog`。实机简中正文分别为 SourceHanSerifTC-Bold 45、DFXingShuSC24-W5 50，行距 0.8、1。`DoSay/UpdateAlpha` 在自动接续时可能留下仍在淡出的上一框。只在 MOD 的两个居中框互换时调用 `SetActive(false)` 收起已经完成且应淡出的上一框，不清空正在书写或等待输入的正文。
- `Mortal.Combat.CombatStatController.DodgeAddition` 的 `CombatStatItem.AddModify/RemoveModify` 以键区分加成，`DodgeRate` 在加总后限制到 0～100%。`CombatActionController.AddEffect` 创建一个援助 UI。`CombatStateEffectScriptable.Init` 引用原有单元，因此合并前逐实例克隆模板和单元。`CombatStateEffect.SetUI` 绑定父图标，各子效果按原入口处理 Init、行动、结果、受击、回合结束和移除。
- `CombatStateEffectDatabase.GetByKey` 中 `C567` 是常驻援助，`B_Stat_009.Init/Remove` 以效果键加减迴避，`C_Attack_009.ApplyAfterResult` 处理追击。`D016` 是扰乱。自定义效果从所属包的 DataTable 会话副本取得，按 `CombatActionController.AddStateEffect` 的初始化顺序交给 `AddEffect`，不注册到原版数据库。

## 2026-12-13 决斗构图、心系、骰子和对白

针对 Windows Build 27232455（`release_1.0.6001.4`），先核对本页和历史接口片段，再用 ILSpy 定向读取本机安装的相关类型。本节记录调用点和本次观测。历史 `gameplay_api_contract.json` 保留其原始日期，未用程序集摘要推断兼容性。

| 功能 | 实际读取或调用的接口 | 处理方式 |
| --- | --- | --- |
| 自定义对手 | `Mortal.Combat.CombatEnemyController.SetData()`、`CombatManager.LoadCombatLevelAsset()`、`CombatManager.OnDisable()` | 原版设置完成后读取各 `SpriteRenderer.bounds`。攻击、受击和蓄力的父变换或图片尺寸可能不同。以同一待机区域等比适配各帧，再将每张图中心对齐。沿用每场的关卡实例，退出时恢复。 |
| 背景 | `CombatManager.LoadCombatLevelAsset()` 的 `_backSprite` 和 `_backImage` | 原版同时使用场景渲染器和 UI 图片。按各自原尺寸、位置处理这两个实例，恢复各自的变换。保留素材 Sprite 和相机。 |
| 心系 | `Mortal.Core.PropertyStatPanel.OnPanelOpen/ShowHoverObject(bool)/UpdateData`、`LoverInfoPanel.UpdateStatus()`、`GameStat.FinalValue`、`SpriteCollectionData.GetByKey(string)` | 属性页悬停通过 `_loverInfo` 读数值与头像。对本机预置键 0～8、99 保留原逻辑。在可用的 MOD 槽且原版未提供图片时，按本槽可用作品解析 9～98。未绑定或跨包同号时隐藏空 Image，显示说明。换回原版时恢复颜色、比例和启用状态。 |
| 人际资料 | `SocialStatPanel.OnPanelOpen/UpdateInfo/CharacterButtonOnActive/CharacterInfoOnActive`、`SocialCharacterInfoToggle.SetInteractable/RaiseActiveEvent(bool)` | 人际选项卡和属性页心系是两条不同路径。首次进入人物选择可读页，保留锁定状态和作者定义的页次。 |
| 骰子 | `Mortal.Story.CheckPointManager.Dice(string,int)`、`DiceMenuDialog.Setup/UpdateAddition/UpdateSelection`、`RollStatAddition.Setup(string,string,int,int)` | 只对本次 MOD 检定使用计算得到的总点数和明细。每个参与项传入显示名、状态、值和正负号。按闭区间上限选档。多项检定仅调整这次创建的行实例的 `_nameText`、`_statusText`、`_signImage` 和 `_valueText`。保留正负图标、`RollStatAddition.ResetValue/Clear` 的计数动画和原版按钮。 |
| 大地图 | `Mortal.Story.StoryMainUI.ShowMap(string,string)/HideMap()`、`StoryMap.Show(string,string)/Hide()` | 复用原版移动、到达和淡出协程。从当前剧情调用梳理 61 条有向路线。场景有多个 StoryMap，用含 Home 的 Points 区分大地图与家谱。36 个可调用点中，J1 与 J2、K3 与 K2 按地图连线补充，C 只允许手动直达。地名按点位对象名称和唐门标注核对，G、I、J 仅有场景标记，未列在 Points。本机复核 `Mortal.Story.StoryMap.Show(string,string)` 分别按名称查找两点，无点对限制。每段默认淡入 0.5 秒并移动 1 秒。编译时按已知点位逐个检查，连续调用 ShowMap 后只在终点调用 HideMap。隔离存档对照 `MissionManagerData.Main`、`_subMissions.List`、`_isTriggerSubMission`、`_triggerSubMissionKey` 和 `FlagsCollection` 内的 `FlagData.State`，本次去程和跳过返程均保持不变。 |
| 词上演出与视频标记 | `Fungus.SayDialog.DoSay/StoryTextObject`、`Writer.Write/ProcessTokens`、`TextTagParser.Tokenize`、`WriterSignals.OnTextTagToken` | `Write` 清空旧文本后将本句 token 交到 `ProcessTokens`。按该次 Writer 的实际文本和 token 身份触发，停顿使用 `TokenType.Wait`。重录时同时观察实际显示时机，避免在步骤刚进入时拼回旧字幕。 |
| 试玩与反馈 | `Mortal.Story.StoryManager.Menu(bool)/IsStoryPause`、`Fungus.MenuDialog.ActiveMenuDialog/CachedButtons/DisplayedOptionsCount/IsActive` | 记录 Host 实际进入的脚本、步骤和选择路径。定位标记及反馈浮窗只释放自己取得的暂停。预设选项按可见且可交互的按钮触发。 |
| 舞台与插入 | `Mortal.Story.CharacterPlaceholder.Get(string)`、`Fungus.Character.State`、`PortraitState.onScreen/holder/portrait`、`Stage.GetActiveStage/CharactersOnStage`、`Mortal.Story.FlowchartPlaceholder.LoadView/ShowView`、`ViewFlowchartController.ShowView` | 按在场状态及 holder 对照换装前后的位置、朝向、缩放和明暗。舞台恢复只发出演出步骤，数值和旗标继续由本来的剧情逻辑管理。 |
| 读档验证 | `Mortal.Core.SaveSystem.GetUserFolder/GetSaveDataFile/GetLegendDataFile/GetBackupDataFile/SaveGameData/LoadGameData`、`PlayerStatManagerData.SetStoryScript/SetStartScript`、`SceneController.LoadStory()` | 本机探针校验四类路径都在隔离 profile 内，再在该槽保存和读档。重新进入下一章核对选项伏笔和称呼。测试跳章和正式作品的自然衔接分别验证。 |

## 2026-11-24 原版剧情检索

原版章节索引从 `LuaManager.ExecuteLuaScript` 使用的 Story 资源目录读取章节。旗标名称来自 `MissionManagerData.FlagsCollection` 中的 `FlagData.DevNote`，与脚本中 `StatModifyManager.SetFlag/AddFlag` 和 `LuaManager.GetFlagData` 的字面 ID 关联。任务保留 `MissionCheckData.StartScript` 和配置备注。检定索引只读取 `CheckPointManager.Condition/Switch/Dice/Position` 的调用位置，战斗索引使用 `LuaManager.ChangeScene` 的场景和关卡参数。结局标题来自 `LibrarySystem.EndGame`。检索和构建索引不会调用原版任务检查或检定求值，也不会写入旗标。

## 2026-11-19 原版剧情检索、开发跳转和移动高度

实时核对 `LuaManager.ExecuteLuaScript` 从 `Story/ChineseTraditional/<ScriptName>` 加载本机 Lua。检索调用 `LeanLocalizationResolver.GetStoryText(string)`，用当前游戏语言读取 `Story/<key>`。演出入口 `LuaManager.GetStoryText` 还会设置已读颜色并写日志，检索不调用该入口。`GameOverController.Start` 按场景键查 `LibrarySystem.Dead`，用 `LibraryItemData.GetTitleKey/GetDescKey` 读标题和描述，另会记录解锁。检索只读夺命谱条目、原版脚本的 `ChangeScene("GameOver", id, next)` 和 `StoryMainUI.ShowPicture/ShowBigPicture` 资源键。本机夺命谱条目的 `LibraryItemData.Picture` 均为空。

日期应用复用 `PlayerStatManagerData.SetGameTime/ResetActionCount/SetNewRound`。日期加地点先执行原版 `MissionManagerData.UpdateCheckMissions/HasAnyMissionTrigger`，进入自由场景且 `FreeManager.EnableHotKey` 就绪后，按 `PositionController._position` 找到地点并调用 `OnPositionClick()`。直达章节通过 `SetStoryScript/SetStartScript/LoadStory` 进入原版资源的正式脚本名，实际 `SetNextScript` 仍提供前后章关系。

`StoryCharacterController.MoveOffset/MoveOffsetCoroutine` 将持有器作为当前 `State.position`。`PortraitController.SetupPortrait` 使用起始站位重新摆放持有器，`DoMoveTween` 移到目标站位。Host 对编辑器既有的人物移动 `PortraitController.Show(Table)` 调用保留持有器相对站位的纵向差，随后用 `LTDescr.setTo(Vector3)` 调整原版移动补间终点。

人物登场偏移继续使用现有布局入口。同一次 Lua 步骤中，`PortraitController.Show(Table)` 同步设定站位并令 `State.onScreen=true`。紧接的 `mod_character_layout` 以站位为基准直接设置该实例的 `holder.anchoredPosition`，保留淡入。`DoMoveTween(PortraitOptions)` 在时长为零时也会创建位移补间，因此使用具备位移取消逻辑的 Host 1.5.10 或更新版本。

## 2026-11-16 开发工具界面与条件说明

实时核对 `MissionCheckData`、`MissionData`、`ConditionResultItem`、`StatCompareItem`、`StatGroupVariable`、`StatValueReference`、`StatCompareType`、`LogicOperatorType` 与 `FlagData`。任务 `_desc` 为原始开发备注，没有本地化显示属性。条件显示按真实比较枚举转为数学符号，保留 AND/OR 分组；常数只从单元素组的 `_constant/_negative` 与 `_groupType` 读取，旗标采用其真实资源名称和 `FlagData.DevNote`，另保留变量组原名供对照。`StatValueReference.GetValue()` 可抽取随机值或执行条件，`StatGroupVariable.GetResult()` 会调用它们，因此界面不调用这些求值入口。多语言仅影响 Host 工具文案与显示投影，不改变 `I18n.StoryLocale`、任务键或脚本标识。

独立存档路径的真实游戏检查包含六种比较符号、常数实际值与负号、布尔常数组、旗标备注与原始命名、随机状态不变、条件不求值、四语言切换与配置落盘、简繁搜索同源、保留日期草稿及正常任务检查。最终轮 55 项断言通过，未记录游戏异常，另记录一次隔离启动的 Steam 初始化错误；窗口鼠标控制工具仍处于此前 Esc 停止状态，未将自动断言视为完整物理鼠标验收。

## 2026-11-16 养成界面开发跳转

本次实时定向反编译安装游戏的 `PlayerStatManagerData.SetGameTime/ResetActionCount/SetNewRound`、`LuaManager.SetGameTime/ChangeScene/SetNextScript/Init`、`MissionManagerData.UpdateCheckMissions/HasAnyMissionTrigger`、`FreeManager.Awake/Start/UpdateGameTimeStatus`、`SceneController.LoadStory/LoadFree` 与 `SaveSystem.SetSlot/NewGameData/LoadGameData`。日期 setter 只替换当前日期；Lua 包装还重置行动并标记新旬，最后仅刷新 Story 日期文字。任务检查会处理新旬旗标并可能推进任务，不能作为只读历史查询；`FreeManager.UpdateGameTimeStatus` 本身只等待一帧。

养成 F8 开发操作先显式绑定当前玩法与存档槽，仅原版＋MOD或允许原版事件的固定编辑器临时战役可用。改日期复用 setter、重置行动与新旬标志，再按原 `ChangeScene("Free")` 顺序只运行一次任务检查和触发判定，沿既有自动事件优先级载入 Story/Free，不强制指定事件。跳章节验证当前原版资源后使用 `SetStoryScript/SetStartScript/LoadStory` 从正文开头载入，不伪造来源、不补齐任务历史。未主动保存；原自动保存和槽归属规则照常。开发请求使用 format 3、developer_mode=true，并保留隔离事件测试的完整目标与跟踪字段；旧 format 1/2 不获得该权限。

事件测试准备章可能在 `LuaManager.Init()` 启动的 `SceneController.UnloadLoading()` 完成前请求 `ChangeScene("Free")`。下一次 `LoadLoadingScene()` 写入同一个 `Loading1` 名称，前次卸载结束又清空 `_currentLoadingScene`，使新场景上方残留读取遮罩。Host 只延后当前隔离事件测试准备章的结束请求，等待 Story 和 `_currentLoadingScene` 就绪后调用原 `ChangeScene` 完成事件结算和调度。实机用同一隔离测试进入四月上旬养成，随后跳到四月中旬，原版剧情 `S8400_01` 正常显示。

## 2026-11-16 严格固定字号

本次实时定向读取 `Fungus.SayDialog.DoSay/StoryTextObject/Clear/OnDestroy`、`Fungus.Writer.UpdateOpenMarkup/ConcatenateString`、`TextTagParser.Tokenize`、`Mortal.Core.CharacterSayDialog.DoSay`、`CustomSayDialog.DoSay` 与当前 `UnityEngine.UI.Text.GetGenerationSettings`。Writer 对已显示字符添加 `<size>`，尚未显示的部分使用隐藏颜色；正文逐字增长时，开启的 best-fit 会重复改变整体比例。直接关闭 best-fit 则让旧版长句原有的最终适配消失，表现为原有 40 号长文变大。

用户明确要求字号完全不随字数自动缩小，因此 Host 不做句首全文适配，也不重写已发布编译器的 `{size=...}` token。`SayDialog.DoSay` 进入 MOD 正文前关闭当前 Text 实例的 best-fit，显式 1～200 直接采用作者字号；没有字号 wrapper 的 0／默认采用控件原始字号，同样关闭 best-fit。长文超出文本框仍保持字号。旧剧情需要缩小时由作者明确执行编辑器批量换算，不在播放中自动修改源值、Lua、原版资源或姓名。

实时定向复核 `SayDialog.DoSay`、`CharacterSayDialog.DoSay`、`CustomSayDialog.DoSay`、`Writer.Write/ProcessTokens/DoWords`：正文流程不重新启用 best-fit；两个具名对白子类只在基础调用前更新行距。`SayDialog.Clear` 清空正文并停止该实例协程，`OnDestroy` 移除实例；下一句或所属对白 `Clear/OnDestroy` 恢复临时覆盖的正文原值，人物退场不提前恢复。作者在正文中主动写入的 size 标签仍由原版 Writer 处理，不属于自动缩放。

实机逐帧确认某些对白实例 `closeOtherDialogs=false`，新旁白开始时旧角色对白仍可见。原来的单一静态槽在另一个实例 `DoSay` 时恢复旧 Text，导致 1280×720 下旧角色正文首字从约 28 px 降到 21 px。状态现按 Text 实例分别持有，仅同一实例的下一句、`Clear/OnDestroy` 释放；Host 真正卸载时统一恢复。另一个对白开始、换角色或退场不释放旧框的状态。

## 2026-11-15 固定字号与人物退场

实时定向核对当前 `Fungus.SayDialog.DoSay/Clear/OnDestroy/StoryTextObject`、`Mortal.Core.CharacterSayDialog.DoSay`、`CustomSayDialog.DoSay` 与 `TextLineSpacingPanel.UpdateLineSpacing`。`SayDialog.Clear()` 清空正文并停止自身协程；`OnDestroy()` 移除该对白实例。两个具名对白子类在进入正文前更新行距，再委托基础 `DoSay`，行距方法不修改字号或 best-fit。

本项目 `CustomCharacterRuntime.HideAllOnStage()` 的人物清理发生时，官方对白仍可能在淡出；此前 `ClearAll()` 同时恢复 Text 的字号及 best-fit，造成可见正文提前缩字。固定字号现在只在下一句 `DoSay` 开始、所属 `SayDialog.Clear()` 或 `OnDestroy()` 时释放，不再由人物清理释放。只改活动对白实例，不改官方资源；字号 0 的游戏默认规则不变。

## 2026-11-15 原版前置章节事件试玩入口

本次实时定向反编译安装游戏的 `Mortal.Story.LuaManager.SetCurrentStoryScript/SetNextScript/Init/ExecuteLuaScript`：`SetNextScript` 经 `SetCurrentStoryScript` 更新当前剧情，`Init` 初始化 Lua 环境后调用 `ExecuteLuaScript`，后者加载 `Story/ChineseTraditional/<ScriptName>` 并交给原版 LuaEnvironment 执行。前置模式只调用 `SetNextScript(source_script)`、`Init()` 播放作者指定的原版起点，随后由真实 `SetNextScript` 和既有 `StoryEntryRuntime` 进入事件；不设置虚构来源、不强制目标、不额外清理边界画面。旧边界测试仍设置 `from` 后直达 `target`，二者范围明确分开。只在原版脚本实际放行执行、所测事件 ID 实际获选和对应 MOD 脚本／节点执行时记录各自状态。此处记录接口依据，构建与离线验证不等于原版连续衔接的实机画面验证。

## 2026-11-14 图片淡出、字号与重复试玩

本次只读实时核对当前 `Mortal.Story.StoryPicture.Show/Hide/Awake`、`StoryMainUI.ShowBigPicture/HideBigPicture`、`Mortal.Core.ItemDatabase.Miscs`、`ItemData.Image`、`Fungus.SayDialog.DoSay/StoryTextObject`、`Mortal.Core.CharacterSayDialog.DoSay`、`CustomSayDialog.DoSay`、`TextLineSpacingPanel.UpdateLineSpacing`、`Mortal.Story.StoryManager.SkipDialog` 与 `Mortal.Core.SceneController.StartLoadScene/UnloadLoading`。快进把 `Time.timeScale` 设为 10，事件图补间因此与 Lua 等待一起使用游戏时间；暂停时一起停止。大图隐藏时只临时覆盖当前实例的 `_fadeoutDuration`，原版 `Hide()` 仍负责资源释放，结束后恢复实例时长；自建大图使用同样的作者时长。

`Misc7002_色紙` 的 `ItemData.Image` 指向 `item_paper_001` Sprite（312×300）；当前 Addressables 没有它的 `pic_` 别名。工具引用 `item:misc:7002` 通过 `ItemDatabase.Miscs.Get("7002").Image` 读取原图，预览提取同一序列化图片引用，不注册虚构的 Addressables 地址、不销毁或修改官方 Sprite。显式字号在 `SayDialog.DoSay` 进入正文前关闭实例 Text 的 best-fit，下一句或清舞台恢复原字号和开关，沿用已发布编译器的 `{size=...}` 输出。

`LuaManager.Init` 启动的 `UnloadLoading` 协程尚未结束时，F5 清理不能先停止 LuaManager 的协程；目标场景已激活也可能仍有 `_currentLoadingScene`。试玩请求在清理旧演出之前等待现有完整场景就绪判断，再重新载入 Story。

本次补漏沿实时 `ItemDatabase.Books/Miscs/Special` 持有的 `ItemDataCollection.Get(id).Image` 核对，补入 138 个无 `pic_` 别名的物品图标引用，并补列 `book_0000`。共享 Sprite 的物品共用预览 PNG。游戏只读解析 139 个 `item:` 图标引用均成功；另有 6 条原版物品记录本来没有图片，不生成虚构图标。实时 `StoryParticleDataCollection.GetData` 与 `StoryEffectsController.SetupEffect` 确认原版 124 个特效键，28 项漏列已补入；Addressables 项按 `StoryParticleData.UseAddressable/Addressable` 加载，124 项均检查到根 ParticleSystem。

当前 `UnityEngine.ImageConversion.LoadImage(Texture2D, byte[], bool markNonReadable)` 的第三参数可释放 CPU 端像素副本。仅作者自有立绘、事件图使用 `true`，不改官方 Texture/Sprite；渲染和 Sprite.Create 已在游戏压测中执行。事件图只缓存最近一张作者图片，隐藏保留、切换作者图片或清舞台/会话时释放，避免同图反复解码。

## 2026-11-19 月会议题旗标

实时复核 `FlagData.GetNameKey/ResetData` 与 `StatModifyManager.SetFlag(string,int)`，读取当前安装的 12 个 `Meeting_Option_*` 旗标、月会议题文本和直接写入位置。原版旗标的默认值均为 0，关联剧情用 `SetFlag(id, 1)` 记录开发完成、事件触发或议题选择。飞石帮的反攻、送礼道歉和拜访共用同一个旗标。编辑器目录按实际用途显示名称及 0／1 提示。

## 2026-11-13 补齐原版注册旗标目录

本次实时只读核对当前 Windows 游戏 `MissionManagerData.FlagsCollection/GetFlag(string)`、`FlagCollectionData.List/Get(string)`、`FlagData.DevNote/ResetData()`。`GetFlag` 按任务管理器持有的集合查找，目录生成因此改为沿这些真实集合引用读取全部 1068 个旗标，补入旧目录未收录的 310 个编号，包括 `M00032`（崆峒留学·瑞笙参战）。883 项有原始开发备注，52 项有可明确解析的数值说明；没有备注或数值含义不明确时保持未知，不猜测。常规目录重建保留这份已核对的完整集合，不再只留下旧 Lua 字面调用出现的编号。未改写官方资产、游戏文件或存档；这是接口与资源核对，不是本次实机读写验证。

## 物品用途文字（1.9.0）

在本机 `Mortal.Core.dll` 定向核对 `Mortal.Core.ItemStatPanel.OnItemSelected(IGameItem item)`。行囊通过 `item.GetDescKey()` 获取本地化说明后写入说明文本。`Misc.GetDescKey()` 和 `SpecialItem.GetDescKey()` 分别使用 `Misc/Desc/` 和 `Special/Desc/` 加物品 ID。Host 在 `CustomGameplayRuntime.EnsurePackage` 注册作品的 `description`。编辑器将用途作为该说明的独立段落，不修改游戏类型、检查条件或物品效果。

## 2026-11-12 原版旗标用途目录（1.5.12）

本次定向读取当前 `Mortal.Core.FlagData`：`DevNote` 返回 `_devNote`，`ResetData()` 将 `State` 设为 `_default`，`GetNameKey()` 返回 `Flag/Name/` 加对象名。编辑器只读当前安装的 `globalgamemanagers.assets` 中既有目录的 FlagData，不更改 ScriptableObject、游戏文件或存档。

758 个可选 ID 保持不变，其中 610 个有开发备注；沿用原有 42 个正式本地化名称，再补充缺少名称的用途。46 项包含可明确解析的取值说明，22 项备注标明暂存／重复使用；751 项可关联到脚本直接读写它的章节。数值选项仅作编辑提示，不新增取值限制，也不把默认 0 推断为「未触发」。重复且冲突的取值说明保留原备注，不生成选项。

刷新入口 `tools/refresh_game_flag_catalog.py --game-dir <游戏目录>`，使用已有 UnityPy 环境。读取调用沿用已确认的 `StatModifyManager.SetFlag/AddFlag` 与 `LuaManager.GetFlagData`，只记录章节 ID，不提交原版 Lua 或资源。`extract_editor_data.py` 保留这些用途、取值与引用元数据。此次不修改 Host 的旗标读写或条件判断。

## 2026-11-12 舞台渲染优先级（1.5.12）

本次实时读取 `Fungus.PortraitController.SetupPortrait(PortraitOptions)`、`Mortal.Story.StoryCharacterController.Focus()`、`StoryEffectsController.SetupEffect(string,float,float,float,float,int,int)`、`Fungus.Stage.PortraitCanvas` 和 `StoryTransitionBlack.TransitionIn/TransitionOut`。人物以运行时 `State.holder` 为坐标根，聚焦只调整兄弟顺序；特效从原版控制器的非唯一实例列表取得本次新建实例，不接管原版缓存资产。

本机 Story 舞台使用 StageCamera、layer 18、排序层 0、画布顺序 3；对白与黑幕由 UICamera 渲染。新增实例画布使用舞台相机层，并按相对顺序排序。画布随人物实例存活，关闭或清空优先级时恢复继承排序，避免同帧清空／重显碰到 Unity 延迟销毁中的组件。粒子保留实例内排序层与顺序的相对关系；需要统一渲染队列时只克隆实例材质，恢复时释放，不修改官方素材。滤镜排除人物仍在 UICamera 的独立通道内排序。

独立测试作品与独立存档的实机检查通过 23 项，画面像素确认原版人物、背景、CG、槽位插图和 `Hit_001` 粒子可按优先级互相遮挡；另覆盖名称／标记隔离、关闭排序后的默认画面、材质与粒子原排序恢复、原彩人物通道、黑幕覆盖以及同帧清空再显示。未逐一验收游戏全部特效素材。

## 2026-11-12 旗标目录修正（1.5.12）

本次实时读取当前游戏 `MissionManagerData.GetFlag/SetFlag`、`FlagsCollection`、`FlagData.State` 与 `StatModifyManager.SetFlag/AddStory`，并在独立 BepInEx 根目录与独立存档路径中实测。旧目录的760个原版数值旗标中，`50019`、`TC00002` 不在实际旗标表内；它们来自旧剧情脚本中的字面调用。原版 `GetFlag` 返回 null，`SetFlag` 不写入；Host 条件读取明确报未定义，不将其当作0或允许 NOT 条件通过。

本地修正从新选项和目录生成器中排除这两个编号，样例改用已实测的 `A00001`。旧工程保留原编号，可编辑并显示修正提示，不自动替换或改变原始 Lua。实机已验证有效数值旗标、剧情记录、组合条件、同周期从未满足变为满足的地点事件，以及返回自由场景后的自动事件；正式存档未参与测试。

## 2026-11-12 功法天赋与事件测试接口

本次实时读取当前游戏 `Mortal.Core.Book.Learn/DirectLevelUp/MartialLevelUpStatModify`、`MartialLevelData.LevelUpStat`、`MartialModifyStat.Apply` 和 `MartialStatReference.GetValue/AddValue/GetNameKey`：`MartialLevelupStatType.天賦` 使用 `_talent` 引用，`AddValue` 调用 `PlayerTalentData.AddLevel`。Host 只往自建功法的升级条目加入自建引用；独立天赋先于功法注册，原版天赋保持游戏对象归属，旧功法没有新字段时不添加条目。

本次另实时读取 `LuaManager.SetGameTime/SetCurrentStoryScript` 与 `StatModifyManager.SetPlayer/SetCharacter/SetFlag`，事件测试复用既有结果动作建立独立测试状态，再走真实调度。原版入口测试通过 `SetCurrentStoryScript(from)`、`SetNextScript(target)`、`Init()` 进入指定章，不执行前置章节，也不绕过事件条件。以上为接口与构建依据，本轮尚未进行游戏实机验证。

## 2026-11-11 人物页与滤镜性能复核

本次重新读取安装目录的 `Mortal.Core.CommonPanel.Show` 与 `SocialStatPanel.OnPanelOpen/InitToggleButtons`：关闭面板会停用 GameObject，打开时原版会逐行 `InitData`，因此同一作品／隔离槽可以保留 Host 自建行，仅刷新当前数值；作品对象或槽变化仍重新建立归属。状态轮询合并好感、认识及手动页掩码的读取，不改变 sidecar 格式或原版资源。现场确认 `UnityEngine.Component.GetComponentsInChildren<T>(bool,List<T>)` 与 `GetComponentsInParent<T>(bool,List<T>)` 存在，滤镜镜像改用复用列表和四角缓冲，最后一个分层结束后停用自身 LateUpdate，再次设置分层时恢复。

隔离游戏进程中的同场景方法计时：100个自定义人物的稳定轮询中位数由1.0144ms降至0.1176ms，p95由1.0497ms降至0.1215ms；重复打开的 Host 准备部分由15.4931ms降至0.1756ms，p95由16.2189ms降至0.2546ms。数字是本机 CPU 方法计时，不代表整个游戏帧率、GPU耗时或首次载图速度。当前 Mono 没有提供所用的逐线程分配计数接口，未据此声称零内存分配。

优化后人物资料35项实机回归通过，新增原生人物页重复打开仍复用同一自定义行的断言；另完成位移、滤镜、好感和状态页123项实机检查及回忆／黑白两组截图像素对照，隔离存读档、页面锁定与原版资源保持不变。人物资料测试完成后仍出现前文所述原版退出期 `FlowchartPlaceholder.OnDestroy` 空引用，未将其隐藏或计作运行零错误。

## 2026-11-11 原版章节进入事件与铁拳巷拜访续接

本次实时读取 `Mortal.Story.LuaManager.SetNextScript/SetCurrentStoryScript/Init/ExecuteLuaScript`：前两者写入 `PlayerStatManagerData.CurrentStoryScript`；`Init()` 初始化 Lua、启动卸载读取场景协程后立即调用 `ExecuteLuaScript()`，后者加载本机 `Story/ChineseTraditional/<ScriptName>` 的 `TextAsset`。Host 在该既有入口、原版章节正文执行前匹配 `story_entry.target` 与可选 `from`；来源记录自实际 `SetNextScript` 调用，省略来源时允许任意入口。只有存在匹配的新事件才进入该调度；旧包仅为防止跨包进行中事件嵌套而读取 Pending，不参与新入口的任务转换、Select 或 Store。

本次重新核对了安装游戏的 `Mortal.Story.LuaManager.Init`、`SetNextScript` 和 `ExecuteLuaScript`。`Init` 在同一次调用里执行 `ExecuteLuaScript`，MOD 新章会随即替换共用的 Lua 回调。Host 在推进该 `LuaManager` 的 MOD 协程期间暂存换章调用，等当前帧的 Lua 收尾返回后，下一帧调用原版 `Init`。

当前游戏崆峒地图是 Story 菜单，非唐门 `PositionType`：原版 `section_01_free_start_02` 的第6项、键 `O_Section_01_Free_Start_02_005`，本机实际显示「铁拳巷」，先调用 `StatModifyManager.Player("action",-1,"",1)`，再 `SetNextScript("section_01_free_03")`、`Init()`。目标章自行加载人物及 `section_001_fist` 背景、写 view 流图的 `ViewName`，然后继续其官方支线或活动菜单。章内 `CheckPointManager.Position("Section_01_03")` 只属于选择锻造后的活动，不是地图拜访入口。

事件的原版 target/from、travel、temp1～3 与原保存入口／保存按钮状态放在现有 `ScenarioState` 的可选 `story_return` 中，仍沿本包命名空间的 `StoryKeyList` 记录保存。现场读取 `PlayerStatManagerData.Save/Load` 确认 `GameSave.StartStoryScript` 是原版读档执行入口；捕获原保存入口后，进入事件同时通过 `PlayerStatManagerData.SetStartScript` 将当前保存入口指向 MOD 注册名，不改变来源已设置的保存按钮开关。这样即使来源已允许保存、事件没有再次调用 `ToggleSaveButton(1)`，直接保存也会重开进行中的 MOD 事件。续接通过 `SetStartScript`、`LuaManager.SetCurrentTravelScript/SetTempScript` 与 `StoryManager.ToggleSaveButton` 恢复原寄存器。MOD 正常 end 请求 Free 时，Host 在当前 Story 中结算事件并直接 `SetNextScript(originalTarget)`、`Init()`，单次跳过自身匹配；不再次执行地图点击或扣点。它是原章节开始前的插入，不是任意 Lua 调用栈、局部变量或上章舞台画面的暂停快照；目标应使用原版能自行初始化的章节入口，本次铁拳入口符合该条件。

本轮独立 Host／测试存档的26项最小实机断言全部通过（含2项小头像检查）：原生崆峒菜单实际点击铁拳巷，早于条件的日期继续原版；受控错误来源经真实 setter/Init 不拦截；条件满足后先播放事件，实际 `SaveGameData/LoadGameData` 从磁盘恢复进行中记录，再加载未修改的原版目标正文，行动力只扣一次、结果只结算一次、旅行与暂存寄存器及原保存入口／按钮恢复。新增保存边界从实际原版菜单已允许保存的状态受控切入，事件内不调用 `ToggleSaveButton(1)`，直接保存后调用生产 `Plugin.LoadCampaign`，经 `LoadGameData/SceneController.LoadCurrentScene` 创建新的 LuaManager，确实重开 MOD 事件；结束后原目标完成其人物与背景加载，第二次结果只结算一次，原保存入口与启用状态恢复。已视读新场景续接后的铁拳门背景与原生人物。普通头像在原生小提示中完整可见，alpha 达到0.952后截图；临时探针没有改写动画透明度。此前快速自动退出曾出现原版 `FlowchartPlaceholder.OnDestroy` 空引用或尚在异步加载时的 AssetBundle 卸载错误；最终等待原版背景实载后完成的26项轮次日志未再出现这些异常，不将此前退出期日志当成功能通过证据。

## 2026-11-11 紧邻登场／转身的人物位移

现场读取 `Fungus.PortraitController.DoMoveTween` 与 `Mortal.Story.StoryCharacterController.MoveOffset/MoveOffsetCoroutine`：原版登场／转身通过 LeanTween 写 holder，即使时长为零仍可能留到下一帧；位移使用 DOTween，因此会被前一个位置补间覆盖。Host 只在 MOD 演出中取消目标 holder 上已有的 `TweenAction.MOVE`，保留透明度、旋转和其他人物；绝对布局与普通位移切换时停止同一人物上一段 Host 布局协程。原 Lua 输出保持不变。

本轮独立配置及测试存档中完成29项实机检查：官方和自定义人物各重复紧邻登场的零时长位移、转身后位移、连续累加、绝对缩放后普通位移、移动中独立气泡，以及原版 void `MoveOffset` 入口。读取实际 holder 位置、缩放与可见气泡，全部通过。

## 2026-11-11 滤镜渐变与原彩人物层

黑白滤镜：本次从当前 `level2` 的 StoryCamera 实例序列化数组读取13项映射，确认精确键 `stage-gray-100` 指向 `Gray 100 Volume`，其 `Gray100Profile` 含 `ColorAdjustments`，`saturation.overrideState=true`、值为 -100。实时读取当前 URP 的 `Volume.sharedProfile`、`VolumeProfile`、`ColorAdjustments` 和 `ClampedFloatParameter` 接口及字段顺序后复核该数值。普通编辑节点只是补上遗漏的官方预设选项，继续通过 `StoryCamera.ActiveVolume`／`FadeVolume` 启停或渐变；不创建同名自定义键，不改官方 Profile。二维预览按滤镜权重混合亮度灰度，指定人物继续沿已验证的后处理后渲染层保留原彩。

新增黑白域16项隔离实机检查通过，覆盖原版 Profile 与 -100 饱和度、渐入／渐出、指定人物后绘制、全员灰度、关闭恢复及清场。实际1920×1080截图中，滤镜前的赵活衣服区域平均色差（max RGB−min RGB）约33降至0.042，天空约81降至0；后绘制的林灯仍约31.7，取消后绘制时林灯降至0.049。关闭滤镜后所采样区域恢复基准帧RGB。实际画面同时核对了赵活与气泡黑白、林灯及其气泡彩色，官方共享 Profile 保持原引用与参数。

本次实时读取当前 `Mortal.Story.StoryCamera.ActiveVolume(string,int)`、`FadeVolume(string,int,float)`；后者取消对应 Volume 的旧补间，以 `Volume.weight` 渐变，淡出完成后禁用 Volume。新 `camera.duration` 复用该入口，生成 Lua 等待填入时长；省略或 0 且未设置分层时仍输出旧的 `ActiveVolume` 调用。仅使用过扩展控制的滤镜会在后续立即开关时复位权重，避免关闭渐变后重新启用仍保持零权重。

只读检查本机 `level2` 的画布与相机引用，并在真实 Story 场景读回相机栈：BackCamera → StageCamera → UICamera → TopCamera。舞台滤镜 Volume 位于层18，StageCamera 的 `volumeLayerMask` 为262144；后续 UICamera 为32（层5）、TopCamera 为524288（层19），均不包含舞台滤镜层。各相机的 `renderPostProcessing` 都开启，单看该总开关不能判断是否应用舞台滤镜。人物对白、旁白与 MainUI 使用 UICamera（同 UI 排序层，order 0），TopPanel 使用 TopCamera（order 99）。

`camera.exclude_characters` 在 UICamera 上建立 order -1 的独立运行时画布，镜像指定人物及气泡的 Image、屏幕四角、表情、颜色与透明度；原 holder 留在舞台，继续原版移动、旋转和压暗。当前原版 SayDialog 在对白之间停用 GameObject，因此读取其序列化画布必须使用 `GetComponentInParent<Canvas>(true)`，不激活对白对象。镜像期间每帧保持原 Image 停用，避免自定义换表情重新启用原图后双重绘制。对应滤镜淡出完成后恢复原 Image，清舞台和离场清理克隆。未修改官方素材、相机配置或人物资产。编辑器模拟渐变权重，将原彩人物绘制于场景滤镜和前景后、对白与黑幕前；模糊、暗角仍是二维近似。

已通过 Host 编译、真实发布版 1.5.9 滤镜包的打开→编辑新字段→保存／导出→重开，以及重算完整性记录后的无关 Lua 替换拒绝测试。本轮在独立 Host 与测试存档中完成滤镜域30项实机检查，覆盖渐入／渐出逐帧权重、相机栈 Volume 选择、官方和自定义人物及气泡的原彩层、位移与换表情、对白层序、淡出恢复23张原 Image、旧节点重新启用、再次分层和清场。满权重帧与正常基准帧的像素比较中，天空／地面蓝通道平均变化约75／73级，两个原彩人物衣物不透明内部区域各通道平均变化均低于3.4级；结合实际画面核对，确认场景黄化、人物保留原彩。该结果只覆盖本轮所用场景、滤镜和人物组合。

## 2026-11-24 原版剧情人物的作品好感

复核安装版 `StatModifyManager.Character(string,int,int)`、`SetCharacter(string,int)` 与 `RelationshipStatType`。梁有诗的剧情 ID 是 `special830`，不在原生好感枚举内。Host 通过原来的两个修改入口分派 `story:` 好感引用，沿用作品与存档槽归属，通过 `StoryCharacterConfig.Get(string)`、`StoryCharacterData.PortraitResourceList` 和立绘地址取得通知图像，再调用 `RelationshipModifyMessagePanel.DisplayRelationshipModification(Sprite,int)`。原版 Stat 的值和资源继续由游戏管理。作品好感与独立人物提示均按实际增减量显示。

隔离实机使用游戏 release_1.0.6001.2 从原版整章选中的第 356 步进入。原版提示实例完成梁有诗增减与独立人物增加的淡入。现场确认 `PlayerStatManagerData.Relationships.Get(RelationshipStatType.夏靈犀)` 返回带图标的原生好感数据，选择器增加 `special825`。

## 2026-11-11 好感头像与自定义人物好感

现场只读反编译当前 `Mortal.Story.StatModifyManager.Character(string,int,int)`、`SetCharacter(string,int)`、`Mortal.Core.RelationshipStat`、`RelationshipStatType`、`PlayerAvatarPanel.OnEnable()`、`RelationshipModifyMessagePanel.DisplayRelationshipModification(Sprite,int)` 与 `RelationshipStatModification.Setup(Sprite,int)`，并读取 `StoryMainUI.DisplayRelationshipModification(RelationshipStat,int)`。原版小好感提示通过 `RelationshipStat.Icon` 显示头像，`AddValue` 将原版好感限制在 0～100；`PlayerAvatarPanel.OnEnable()` 则选择状态面板的全身图，两者用途不同。

Host 在好感展示入口克隆当前 `RelationshipStat`，只替换克隆的图标，原版资源不变。本轮游戏实际读取赵活的 `Icon=null`；`HeadIcon=icon_head_player`（66×172）与另一个通知用 `icon_player`（101×100）都不是用户所需的普通表情，因此不作为该修复的替代图。现场读取 `StoryCharacterController.LoadPortraitSync(string)`，确认它按 `StoryCharacterData.PortraitResourceList` 中 `Mapping.Value=="normal"` 的 `AddressKey` 调用 `Addressables.LoadAssetAsync<Sprite>().WaitForCompletion()`。本机实际地址为 `Assets/__Project/Images/Characters/Player_主角/normal.png`。`PlayerNormalAvatarRuntime` 复用相同地址入口，创建普通表情头部的正方形 Sprite；官方 texture 保持原引用，不改像素。测量来自 GPU 读回图，创建 Sprite 时转换纵坐标；当前实际 crop 为 `(254,818,485,485)`，通知继续使用原版 60×60 的 Simple Image 和 preserveAspect。只销毁新建 Sprite，并释放自己持有的 Addressables handle，绝不销毁官方 texture。最终已在真实小好感提示中视读确认完整普通表情头部，等待实际 alpha 达到0.952后拍摄；GPU 导出图片及尺寸断言未用来代替渲染验收。

人物扩展的可选 `avatar` 使用本包图片。`StatModifyManager.Character/SetCharacter` 只对合法且属于当前作品的独立 `user:` 人物转到现有隔离 sidecar；默认值来自素材 `initial_affinity`，升降与原版相同保持 0～100，提示复用原版 `RelationshipModifyMessagePanel`。检定、事件与触发条件按所属包读取同一数据。26 项好感／演出接口实机检查覆盖自定义真实图片头像、25→33→27 的升降提示、0／100 上下限、检定双分支、实际 `SaveGameData/LoadGameData`、清除内存后从 sidecar 读回 27，以及独立的剧情介绍卡文字、姓名与图片。隔离直启未初始化 Steam，临时验证探针仅将 `SystemSettings.IsRunningOnSteamDeck()` 固定为 false 选择本机 PC 布局；生产 Host 未改 Steam 入口，面板、头像及存读档均执行原版入口。

## 2026-11-11 状态页人物传记与好感等级

本次实时读取 `PlayerStatusPanel.OnPanelOpen/SetSocialButtonActive`、`SocialStatPanel.OnPanelOpen/CharacterButtonOnActive/UpdateInfo/CharacterInfoOnActive`、`SocialCharacterButton.InitData/ToggleActive/RaiseActiveEvent`、`SocialCharacterInfoToggle.SetInteractable/RaiseActiveEvent` 与 `RelationshipStat.Active/SetActive/Level`。实际入口为游戏「状态 → 人际」，不是剧情介绍卡。资料使用 `_nameText/_titleText/_avatarImage/_introText/_levelText/_progressBar`；原版等级为好感值整数除10，进度为余数除10，100时填满。当前原版固定四页，正常门槛为0／4／7／10级，并有 Prologue 原版限制；Host 不改原版规则和资源。

自定义人物的 `initially_known` 缺省 false；`biography_pages` 为0～4页，每页独立填写原样 `text` 与0～10整数 `unlock_level`。顺序就是页码，不去重、不删除空稿。旧 `biography` 映射为门槛0的单页，与剧情 `intro` 独立，仍需先认识才能阅读；非空白旧正文与非空新分页并存时报冲突，空白旧稿不阻止新页，并与编辑器保持相同判定。`mod_character_profile(character,op,page)` 对当前包独立的 `user:` 人物执行 meet／forget（page=0）或 unlock_biography／lock_biography（page=1～4且须已配置）。登场、对白与好感改变不会自动认识人物。手动解锁越过等级门槛，手动锁定覆盖等级；forget 只隐藏身份与资料，不清除好感和已存的解锁／锁定。认识和页决定沿现有 MOD／隔离槽 sidecar 保存，旧 sidecar 缺少这些可选字段时使用素材默认值。

`CustomSocialRuntime` 在原版 GridLayoutGroup 人物列表追加克隆按钮，每个按钮引用 Host 自建的 `RelationshipStat`，不注册或改写官方集合／资产。选中自有对象时才接管详情和文字入口；原版对象继续原版逻辑。允许的作品由当前 MOD 玩法及隔离槽确定，Free 场景中无需当前演出的 `ModOverlay.CurrentPackage`。原版按钮顺序保持，新作品和人物分别按 `package.Id`、`content.Id` 的 Ordinal 顺序追加；切换作品／槽或回到纯原版时撤销对应自定义按钮与详情。人物的实际好感与名字／称号继续读取所属作品的隔离 sidecar。

未知人物只把自有 `RelationshipStat.Active` 置为 false，通过原版 `SocialCharacterButton.InitData` 禁用该行，克隆行图标染黑保留素材透明轮廓；即使受控调用详情入口，姓名、等级与正文也显示问号，头像黑化，全部页不可读。认识后恢复彩色、姓名和实际好感，配置页保持可见并通过原版 `SocialCharacterInfoToggle.SetInteractable` 锁定未开放页。原版 `SocialStatPanel.UpdateInfo` 不重设头像 color，因此每个资料面板仅记录本实例原始头像颜色和四个页签 active 状态，在切回原版人物或清除自定义时恢复，再执行原版逻辑，防止忘记人物后的黑色或单页隐藏状态污染原版资料。

此前单页实现完成19项状态页实机检查：实际进入 Free 后主动清空演出包指针，仍可通过原版状态页选中林灯，显示独立传记、姓名、称号与立绘；27好感显示2级和0.7进度，打开页面时改为37立即显示3级，保存、改为82、清除内存后加载恢复37。该单页历史证据与本次分级解锁及旧剧情介绍卡验收分开，不代替新接口的验证。

本次认识／分页新接口完成34项隔离实机检查：真实编译的新节点覆盖登场仍未知、黑剪影／禁用行／详情问号、meet、39→40的等级门槛、低于10级手动开第4页、强制锁住已达等级的第2页、forget 与再次 meet 保留原好感和页决定。实际保存后用后续节点改变活状态，再按原版读档入口的 `SetSlot` → `LoadGameData` 恢复；另外调用生产 `Plugin.LoadCampaign` 经 `LoadCurrentScene` 重建 Story，在新人物页中核对好感40、第4页开放、第2页强制锁定及正文与磁盘一致。两份真实包的同内容 ID 不串状态，纯原版模式移除自定义行。另以单页自定义人物 forget 黑化后切回真实原版人物，确认正常头像颜色；使用原版数据的自有实例克隆核对较高等级页签的界面基线恢复，官方资源保持不变。已视读未知、手动解锁、生产重载和切回原版的实际截图。完成34项后自动退出仍出现原版 `FlowchartPlaceholder.OnDestroy` 的空引用栈，未吞掉或计为运行零错误。

存档验证边界：当前 `LoadSlotPanel.OnTitleClick`、`RecentSaveSlotPanel.OnTitleClick` 均先 `SaveSystem.SetSlot` 再加载，`AutoSaveSlotPanel` 也先绑定所属手动槽；MOD 菜单和同槽手动重读进入现有 `ModSaveBrowser`／`Plugin.LoadCampaign`，同样先 SetSlot。Story／Free 的已核对输入监听没有独立 QuickLoad 分支。本次确认的是正式手动加载与生产场景重建；直接只调用低层 `LoadGameData()` 而绕过既有槽绑定不会自动清除 sidecar 缓存，未把该受控低层调用称为正式读档成功，也未据此扩建新的重载系统。

## 2026-11-09 自定义大图与无图片底色

现场只读核对当前 `Mortal.Story.StoryMainUI.ShowBigPicture(string,int)/HideBigPicture()`、`_bigPicture/_bigPictureBackground` 和 `StoryPicture.Show/Hide/Awake/OnDestroy/ReleaseHandle`。原版 `Show` 将图片 alpha 先置零，随后根 CanvasGroup 淡入底色，再将图片淡入并移动 `_moveOffset`；`Hide` 使用 `_fadeoutDuration`。Host 在 `StoryMainUI` 的两个入口包装自定义路径，克隆当前大图实例；背景-only 不发起资源加载、不显示默认占位图，自定义图片从所属作品 image 素材解析。新增 `mod_big_picture_configure` 只为紧接的一次显示配置淡入时长。普通原版大图未使用扩展字段时保留原 Lua 和原入口；隐藏按当前活动实例处理，切场景清除克隆。本轮隔离测试存档实机 11 项检查通过：纯白底色淡入且不加载图片、克隆与原版图片实例分离、白底保持与隐藏、自定义图片先底色后图片的两段淡入、保持原始图片像素尺寸并按框适配、自定义图片隐藏清理，以及回到原版大图入口显示。日志无运行错误；测试后退出游戏并移除临时验证插件。

## 2026-11-09 独立自定义天赋与杂物目录

本次现场读取当前安装的 `Mortal.Core.PlayerTalentData`（`GetIdKey/GetDescKey`、`Setup/AddLevel` 及 `_id/_displayLevel/_lowLevelTalent`）、`PlayerTalentDataCollection.Get/Set/Reset`、`CollectionData<T>.List` 和 `PlayerStatManagerData.Talents/Save/Load`。Host 自建无 Combat/Battle 标记的 `PlayerTalentData`，以包归属运行时 ID 注册进自有集合；不覆盖原版天赋对象或资源。集合 getter、`Get/Reset` 转到自有集合，原版 `Load` 的 `Set` 恢复级别，`Save` 后追加自定义 `TalentSave`，沿用隔离存档的原生记录。

觉醒复用 `Mortal.Story.StatModifyManager.AddTalent(string,int)` → `StoryMainUI.DisplayTalentMessage` → `GameMessagePanel.DisplayTalentMessage`；名称／描述注册到独立 `PlayerTalent/Name|Desc/<runtime id>`。现场读取的 `PropertyStatPanel` 从 `Talents.List` 生成 `PlayerSkillTextPanel`。`CombatCharacterStatusUI.UpdateSkill` 原本仅展示存在战斗效果的天赋，故在该 UI 入口后追加 `CombatSkillTextPanel.Setup(data,level)` 条目，详情继续使用其 `OnItemSelected` 的 Desc key。未往 `CombatStat.TalentItems` 加空效果；`CombatActionController.InitSkill` 仍只初始化原版战斗天赋。本轮在隔离测试存档实机完成 22 项检查：新天赋授予与移除、原版名称及集合不变、人物和决斗原版 UI 的名称与描述、三种茶各取得一件、真实文件保存、清空运行时定义后从磁盘读档恢复。决斗效果初始化列表不含新天赋，展示前后效果列表不变；游戏窗口另行核对了人物与决斗详情。临时验证插件已在退出游戏后移除。

杂物接口现场核对 `ItemData.Id`、`Misc.GetNameKey()` 返回 `Misc/Name/<Id>`。当前游戏 `globalgamemanagers.assets` 的 `ItemDatabase/MiscCollection` 与 `Misc` 定义包含 3001/3002/3003；名称表分别为纳溪梅岭、蒙顶露芽、峨嵋雪芽。旧提取器只从剧情 `AddMisc` 收集 ID，漏掉库存型道具；本次将已有名称表纳入杂物目录，19 项补至 43 项。未将游戏资源或反编译代码写入仓库。

## 2026-11-09 独立姓名与同立绘双人对话

本次重新读取当前游戏的 `CharacterSayDialog.SetCharacterName(string, Color)` 和 `Fungus.SayDialog.NameText` 属性、`SetCharacter(Character)`。原版在设置姓名时按逗号拆分姓名与称号；自定义姓名在原版入口之后写入实例 `NameText`，避免姓名中的逗号改变称号，不修改官方 Character 或 ScriptableObject。姓名与称号以人物引用分别保存在当前作品的隔离存档 sidecar 中，两个操作互不重置。

本轮隔离游戏完成 24 句检查：赵活、唐门女弟子和两个使用相同图片的独立自定义人物，覆盖姓名设置／恢复、仅改称号、画外音后恢复、跨章及实际保存后清除内存再读取。两份相同立绘的自定义人物有不同的 Actor 和 RectTransform，左右站位独立，交替对白未串名、串称号。复用同一个人物引用仍表示同一个角色；改名不创建第二个角色。旧版 1.5.4 真实发布包的称号节点输出保持不变，编辑加入姓名后保存、导出、重开通过，替换无关 Lua 仍被拒绝。

## 2026-11-09 人物称号与自定义轮盘文字

本次实时反编译确认 `CharacterSayDialog.SetCharacterName(string, Color)` 写入实例的 `_titleText`；赵活的 `{title}` 从 `GameStatType.稱號` 取得原版称号文字。Host 在此入口之后写入当前 MOD 存档的文字覆盖，自定义人物使用相同入口与自己的素材默认称号；`SayDialog.SetCharacter(Character)` 区分原版与自定义发言人，不修改官方人物资产或称号数值。

`DiceHeader.Setup(string)` 和 `DiceMenuDialog.UpdateAddition()` 将标题、加点名称与状态传给 `LeanLocalizationResolver.GetString(string)`，后者对未注册的作者原文不提供原样返回。Host 仅在自定义 MOD 轮盘的这两个渲染入口内，将本次配置的对应文字作为原文返回；`RollStatAddition.Setup` 继续使用原版正负分组和数值显示。旧包无需重导出即可使用修正。

本轮隔离游戏验证已检查赵活、大师兄和自定义人物的设置、隐藏、恢复、跨章显示；实际保存后清除称号内存，再读取的称号仍一致，原版数值称号未变。自定义轮盘的标题、正负加点名称与状态已从游戏实际 UI Text 读回核对。

## 2026-11-15 原生剧情视频

2026-11-15 原生视频生成再次核对当前安装 DLL：`LuaManager.Init()` 先启动 `SceneController.UnloadLoading()`，再执行脚本，因此视频入口先等读取遮罩卸载完成才推进 Lua。画面使用 `ScreenCapture.CaptureScreenshotIntoRenderTexture(RenderTexture)`，读取最终合成画面并保留游戏原生 UI。1.6.0 普通试玩及视频均关闭可见、隐藏画面水印，包身份会话与存档归属检查继续执行。`StoryManager.AutoDialog(bool)` 开启原有 MOD 智能自动播放；`MenuDialog.CachedButtons` 保留隐藏项的位置，预设序号按原选项下标检查可见、可交互后调用该原生按钮的 `onClick`。

当前 Wwise 2021.1.14 的 `AkSoundEngine.SetOfflineRendering(bool)`、`SetOfflineRenderingFrameTime(float)` 配合游戏现有每帧 `RenderAudio()` 推进原生混音。`StartDeviceCapture(ulong)` / `UpdateCaptureSampleCount(ulong)` / `GetCaptureSamples(ulong,float[],uint)` / `StopDeviceCapture(ulong)` 直接读取主输出设备；计数包含所有声道的 float 标量，读取消费完整原生块，停止回调后排空尾块。隔离游戏实测获得 48 kHz 双声道 PCM，与引擎文件捕获的声音逐样本相关系数约 0.99999993。自定义作品音频沿用已有解码器和音量，以同一帧时钟混音。取消时只停止开发演出的 LuaEnvironment，保留 LuaManager 的原生场景协程，并恢复帧率、窗口与音频设置。当前不自动执行战斗、商店及其他需要人工操作的面板。

视频路径复用帧、PCM 与等待对象缓冲；终局卡的控制器及阅读时长只在内容就绪时计算一次。编码转换／混音各用 1 个滤镜线程，画面编码最多使用 4 个线程（不足 8 个逻辑处理器时最多使用一半），保留 CRF 18 与原生帧序。Ryzen 9 7940HX、RTX 4060 Laptop、窗口模式下，同一 1080p／30 FPS 短样例在进入生成阶段后约 6.1 秒完成 10.9 秒内容，不含启动游戏；此为单机短片结果，不代表其他工程或设备的速度保证。

## 2026-11-09 MOD 智能自动播放

本次重新只读反编译当前 `StoryManager.StartAutoDialogue`、`SetDialogNextLineFlag`、`Menu/Log/OnPanelOpen/OnPanelClose`、`Fungus.Writer.Write/DoWaitForInput` 与 `DialogInput.SetNextLineFlag/Update`。原自动协程每 8 秒请求继续，快进每帧请求；手动提交与自动共用 StoryManager 入口。Host 标记原自动协程 MoveNext 的调用栈，仅在 MOD 包演出且非快进时阻止该协程的固定翻句；手动及原版剧情照常执行。MOD Writer 到达实际等待输入状态后按当前可见页计时，通过原 DialogInput 请求继续，保留选项拦截和原输入监听器。暂停读取原 StoryManager、Writer 与菜单状态。个人速度写 BepInEx 配置，不改变 Lua、工程或包格式。

实际以游戏自动 Toggle 的事件开启自动，独立 BepInEx 配置和 `test-saves` 路径中完成 11 句定向回归：标准 2 字约 1.22 秒、10 字约 1.27 秒、40 字约 5.02 秒（均为显示完成到下一句）；3 秒 WAV 自然播完后再留约 0.31 秒。菜单和日志各暂停 1 秒，阅读剩余时间保留；手动提交、快进、选项等待、后续恢复及三档速度通过。原版范围另核对相同输入入口在无 MOD 包时仍放行，不宣称完成原版整章回归。语音等待同时修正本机 waveOut 双缓冲自然耗尽时未结束播放状态的问题，循环音频仍继续补充缓冲。

## 2026-11-09 人物大角度旋转

现场只读反编译当前安装游戏的 `CharacterPlaceholder.Rotate(string,float,float)` 与 `StoryCharacterController.Rotate(float,float)`、`RestoreRotation()`、`ResetRotation()`：Rotate 先保存 `_rotationAngle`，再把角度转为 `Quaternion.Euler` 交给 `DORotateQuaternion`；RestoreRotation 使用保存的角度，ResetRotation 将角度归零。四元数目标不能保存圈数。Host 仅在作品运行时包装 `StoryCharacterController.Rotate`，保留原字段和恢复／重置入口，按未取模的数值角度插值，写入运行时 holder 的 world rotation；自定义人物同样保留数值角度并写入自己的 local rotation。清舞台、重置、恢复及销毁人物时停止相应动画，不改官方资产或生成 Lua。

## 2026-11-08 书页事件图淡入

重新读取当前安装游戏的 `Mortal.Story.StoryPicture.Show(string)`：原版通过 `_canvasGroup.DOFade` 与图像淡入展示书页。Host 仍只克隆 `StoryMainUI._picture` 的实例，新增淡入操作只改变克隆根节点的 `CanvasGroup.alpha`，不修改官方实例、预制体或序列化时长。正数 `cg.fade_in` 调用独立的 `mod_event_picture_show_fade` 能力入口并等待完成，再显示可选旁白；省略或 0 保留旧的两参数显示调用。清理或替换书页时停止旧协程。旧 Host 在缺少新入口时得到明确的更新提示。

隔离配置与测试存档中的本次游戏实测覆盖原版图、自定义图的 1.2 秒淡入，逐帧观察到书页实例透明度单调上升到 1；省略与 0 的旧调用保持透明度 1，隐藏后实例与协程均清除。另用实际发布的 1.4.14 编译器制作无淡入字段的书页包，验证打开后添加淡入、编辑、保存／导出、重开和原包不变；任意替换脚本或用旧立即显示脚本替换新淡入脚本后重算完整性记录仍被拒绝。

## 2026-11-08 并行动作气泡与随机音效试听

本次重新读取当前游戏 `StoryStageController.Show/Hide/SetDimmed`、`CharacterMoodPanel.Show/Hide`、`Fungus.PortraitController.CleanPortraitOptions/Show`。后者在未提供 portrait 时沿用 `character.State.portrait`；位移并不要求重新指定表情。编辑器「人物立绘」页现从当前章节路线读取这个人物的已选表情，而不是对没有 portrait 字段的移动／位移步骤显示 normal。

同时执行组允许已登场人物的独立气泡设置与动画组合；登场、退场仍与气泡互斥，两项人物动画仍保留原冲突检查。当前 `release_1.0.6001.0` 的隔离试玩分别运行 player 与自定义人物的震动、移动、位移＋shock 气泡，共六组：每组在运动期间记录到可见气泡和非零位移，表情分别保持 angry1 / happy。仅在独立 BepInEx 目录和测试存档中运行，没有替换安装目录的 Host 或玩家存档。

原版普通音效此前拒绝的 10 项多源事件，当前银行实际使用单次触发的随机容器，并非同时播放全部媒体。试听读取 Wwise v140 的 Event → Play Action → Random Container → Sound 及父混音器配置，按实际分支权重选择并保留音量、音高；不把 XML 媒体清单当播放列表。与独立银行解析结果逐分支核对并解码通过 45 个分支；完整 Windows 包的提取、解码、播放器退出及临时缓存清理回归亦通过。单次试听不复刻游戏全局的随机历史、实时状态、总线效果或混音；不支持的配置明确提示游戏内确认。布局参考 [wwiser parser](https://github.com/bnnm/wwiser/blob/master/wwiser/parser/wparser.py)，生产包只增加本项目的窄解析器，不附带 wwiser 或官方银行、媒体。

## 2026-11-08 人物震动等待与调试器

只读复核当前安装的 `Fungus.ShakePosition.DoTween`、`Fungus.iTweenCommand.OnEnter`、`Fungus.Block.Execute`，并读取 Story 场景 common 流图的 `shock` 块配置：ShakePosition 的 `waitUntilFinished=false`，因此 `runblock` 返回不代表震动结束。原版脚本同样以 `ShockPosition` 指向人物 holder、以 `ShockDuration` 设置时长。生成器保留这些入口，随后显式等待所填时长，避免后续人物登场／换立绘覆盖震动。

本次在 `release_1.0.6001.0` 隔离配置及测试存档目录中实际运行原版 player 和自定义人物的 0.5／1 秒震动。修正前，原版震动步骤已返回，位移出现在后续等待步骤；修正后，两种人物在震动步骤内均记录到非零位移，后续等待步骤中恢复稳定。该观察不扩展为全部人物及第三方 MOD 组合兼容结论。调试器默认关闭，打开时自建透明 UGUI 命中区只覆盖调试窗口矩形；不调用 `StoryMainUI.Hide` 或更改游戏 CanvasGroup 显示状态。

## 2026-11-07 人物震动预览

现场只读反编译当前游戏 `Fungus.ShakePosition.DoTween()`，确认其读取 `_amount.Value`、`_duration.Value`、`_targetObject.Value`，调用 `iTween.ShakePosition` 并回调完成。现有官方人物生成代码设置 common 流图的 `ShockPosition`／`ShockDuration`，运行 `shock` 块；自定义人物仍使用 Host `CustomCharacterRuntime.Shock`／`ShakeImage` 的衰减位移。本次只补编辑器播放时遗漏的临时位移和 0.5 秒默认计时，不修改上述游戏执行逻辑。预览为衰减动画示意，不声称逐帧等同官方随机抖动。

## 2026-11-22 决斗与战役配乐

现场复核 `release_1.0.6001.2`。`Mortal.Combat.CombatManager.LoadCombatLevelAsset()` 和 `Mortal.Battle.GameLevelManager.Setup()` 分别以本场 `MusicData.Key` 调用 `SoundManager.PlayMusic(string)`。Host 替换这两个协程中各自的进场调用。原版曲目在 Story 中经 `LuaManager._musicData` 的 `MusicDataCollection.GetKey(string)` 解析，并随现有战斗上下文保留。自定义音乐从战斗会话归属的 MOD 包播放。配乐生效后跳过 `GameLevelManager.ChangeMusic()` 的模板二次换曲。`SceneController.LoadNextScene()` 直接进入 `StartLoadScene`，Host 在这个出口停止自定义配乐。普通 `LoadNewScene` 继续使用既有的音频清理。

2026-12-08 现场复核 `Mortal.Story.LuaManager.PlayMusic(string)`、`Mortal.Core.MusicDataCollection.GetKey(string)`、`MusicData.Key` 及 `SoundManager.ResetMusic()`、`SoundManager.PlayMusic(string)`。战役和决斗场景的 `戰役_002`、`戰鬥_002` 分别绑定 `Battle2`、`Combat2`，未加入剧情音乐集合。剧情播放这两首使用原版重置与播放入口，决斗及战役配置仍通过原有进场换曲入口提交同一 Wwise 键。试听用同一映射从本机音频包提取。发行版试听片段与本机音频匹配结果为 `Battle2`《最崎岖的路》、`Combat2`《千里不留行》、`Cool1`《龙卷疯》、`Serious3`《斩破昙天》。

新版 `ToggleCanvasGroup` 通过 `GameUIDisplay.OnChanged` 更新界面，F11 键由检查过 `Keyboard.current` 的 `SceneController.Update()` 处理。后台录制仅在旧 `ToggleCanvasGroup.Update()` 存在时挂载该方法的键盘检查。

## 2026-11-07 原版音频试听

2026-11-13 再次只读核对当前 `Mortal.Story.LuaManager.PlayMusic/PlaySound/PlayEnvSound`、`FadeOutMusic/FadeOutEnvSound` 与 `Mortal.Core.SoundManager` 的对应入口：音乐／环境音经各自集合取键；淡出秒数转成毫秒；`SoundManager.StopMusic()` 提交全部停止事件，并清空当前音乐和环境音记录。编辑器连续预览据此维护音乐、环境音及一次性音效，音乐停止节点清空全部预览通道；读取仍复用已有按需提取／解码组件。预览暂停、循环和混音在编辑器内处理，不调用游戏接口，不改官方资源；高级 Lua、原生调用和复杂 Wwise 运行时混音不在此次预览覆盖范围。

同日复核当前 `Mortal.Core.SoundDataCollection.GetKey(string)` 与 `Mortal.Story.LuaManager.PlaySound(string)`：按 `_list` 中资产名精确查找，找不到时返回空键并只记录警告。现场读取 Story 场景集合确认旧脚本清单中的 `Sword_001`、`Sword_Fight_001`、`重度掉落_001`、`防禦_002` 均不在集合中；从新增音效选项剔除，保留旧工程原引用，不猜测替代音效。该资源缺失独立于工程新旧；当前清单的 37 首音乐、8 项环境音均能解析到单媒体事件，普通音效另有 10 项多源事件，仍明确提示游戏中确认。

随后用完整 Windows 包的读取组件与解码器逐项验证：37 首音乐、76 项普通音效、8 项环境音均提取并解码成有效非空 WAV；其余 10 项普通音效按现有多源限制返回明确提示。编辑器无窗口控件点击回归覆盖省略可选 `op/kind` 的旧格式剧情 JSON 与已有 v3 样例包：音效查找失败后关闭提示，原有官方／作品音频及新建音乐、音效仍可启动试听，已有节点和资源保持不变。这里不代表已验证反馈者的原工程，也不代表游戏内播放或人工听音验收。

本次现场只读反编译确认 `LuaManager.PlayMusic/PlaySound/PlayEnvSound(string)` 分别经 `MusicDataCollection`、`SoundDataCollection`、`EnvSoundDataCollection.GetKey(string)` 按资产名取 `Key`；这些条目继承的 `CollectionData<T>._list` 为序列化引用列表，`MusicData/SoundData/EnvSoundData` 的 `_key` 为字符串。`SoundManager.PlayMusic/PlaySound/PlayEnvSound(string)` 分别向 Wwise 提交 `Music_`、`Sound_`、`Env_` 加该 Key 的事件名。试听只读取当前安装的对应集合和 `SoundbanksInfo.xml` 的事件媒体引用，并从 BNK 索引读取单个 WEM，用外置 vgmstream r2168 解码；不调用游戏播放接口、不修改官方资产。多源事件不任意挑一段替代运行时混音，明确提示实机确认。

## 2026-11-06 数值写入与系统提示

重新只读核对 `Mortal.Story.StatModifyManager`：`UpdateSetPlayerStat(string,int)` 仅按目标值计算变化量，调用 `StoryMainUI.DisplayStatModification`；真正写入需调用 `SetPlayer(string,int)`，由 `PlayerStatData.Set` 转到 `GameStat.SetValue`。生成器显示变化后始终执行写入。`LoverInfoPanel.UpdateStatus` 按 `FinalValue` 读取 `PlayerInfo/Lover/<编号>`；本机简体语言表确认 0～8 与 99 的名称。

实时核对 `Mortal.Core.GameStat.SetValue/AddValue/FinalValue`、`PlayerStatManagerData.Load` 与 `GameStatUtils.GetGameStatLevel`。MOD 模式下，当前玩家符合条件的能力值继续调用原版写入、事件和存档流程，100 的写入与计算界限允许超出。等级索引按原量表最高档处理。上限补丁不写入官方资产的 `Max` 字段。

姓名显示使用已核对的 `Fungus.SayDialog.NameText`、`Mortal.Core.CharacterSayDialog.SetCharacterName`、`Mortal.Core.SocialStatPanel.UpdateInfo`、`Mortal.Combat.CombatStatUI.Setup` 和 `CombatCharacterStatusUI.OnPanelOpen`。传统 Text 控件缺字时选择系统字体。TMP 行书姓名在 `TMP_Text.GetTextElement` 缺字时依次查找源字体、游戏内的 `DFXingShuStd-W5`、`Bakudai-Medium` 和系统字体。动态字体通过 `TMP_FontAsset.CreateFontAsset` 生成独立资产，跳过保留编码但轮廓已裁掉的空字形。系统字库通过 `FontEngine.LoadFontFace(string, int)` 读取本机字体文件。

`ItemDatabase.AddItem` / `ItemData.AddCount` 只更新数量。新物品回调沿用现有官方／用户物品 ID 解析，比较实际变更前后数量，有变更且启用提示时调用 `StoryMainUI.DisplayItemMessage(type,"add"|"remove",id)`。静默同步回调仅阻止 `GameMessagePanel.DisplayMessage`、`StatModifyMessagePanel.DisplayStatModification` 和 `RelationshipModifyMessagePanel.DisplayRelationshipModification` 创建提示物件，保留上层数据操作与记录，异常退出立即恢复。回调不包含 Lua 等待。

## 2026-11-05 原版章节补丁入口

2026-11-06 再次只读核对当前 `LuaManager.SetCurrentStoryScript(string)` 与 `Fungus.LuaEnvironment.LoadLuaFunction/RunLuaFunction`。整章导入复用这些入口，来源核对读取同一路径的 `TextAsset.text`，每个包的每章首次核对后缓存结果。原生代码保留局部作用域，可编辑片段用局部函数执行，插入对白后恢复原生 `setcharacter`、`setsaydialog` 参数和 `sayoptions`。

同日实机测试发现，无参数 `Action` 绑定在游戏 Mono 环境中被 MoonSharp 识别为 userdata，原版步骤结束调用 `mod_vanilla_source_continue` 时中断。改为显式 `CallbackFunction` 并返回 `DynValue.Nil` 后，第一章开场、原版数值旗标条件的命中与跳过路径均通过，原文／新增对白／原文的标记切换正常。离线协程与语法检查另行通过，完整章节和全部战斗分支尚未实测。

当前本机 `Lua/fungus` 的 `M.sayoptions` 为 Lua 表，`M.setcharacter/setsaydialog/setmenudialog` 为同步设置入口。`Mortal.Core.NormalOptionButton.UpdateContent` 经 `LeanLocalizationResolver.GetStoryText` 解析选项，找不到翻译时返回原字符串，整章转换后的原文选项修改可直接使用文字。

只读反编译当前安装的 `Mortal.Story.LuaManager.ExecuteLuaScript()`：脚本名来自 `PlayerStatManagerData.CurrentStoryScript`，加载路径固定为 `Story/ChineseTraditional/<ScriptName>`，资源为 `TextAsset`，通过 `LuaEnvironment.LoadLuaFunction` 与协程执行。Host 在既有入口按当前启用作品匹配原版章节，保持游戏中的原脚本名和触发流程；补丁只包含定位片段与替换内容，运行时读取本机资源，不改写官方资产。直接试玩补丁时，在编译成功后调用已核对的 `LuaManager.SetCurrentStoryScript(string)` 恢复原版章节标识，该入口只设置当前脚本并记录演出日志，不切换场景。

旗标插入复用现有 `CheckPointManager.Condition(string)`（转给条件表的 `GetResult`）及 `LuaManager.GetFlagData(string)`（读取 `MissionManagerData.GetFlag(name).State.ToString()`），不重写旗标判断规则。新增文字使用本 MOD 的已读文字键注册，不覆盖原版语言键；原句未改时保留原 `GetStoryText` 调用。

编辑器从本机 `ResourceManager.m_Container` 的原版路径读取章节，用 `TextAsset.m_Name` 保留实际脚本名大小写。对白显示按 `Lean.Localization.LeanLanguageCSV` 已反编译的 `Language`、序列化 `Entries`（`Name`/`Text`）读取简体文字，不按重名 TextAsset 的顺序或汉字猜测语言。这里只记录接口依据；离线解释器验证不等于游戏实机验证。

### 章节标记与任务入口时间线

本次只读核对 `LuaManager.ScriptName/GetStoryText(string)`、`PlayerStatManagerData.GameTime`、`MissionManagerData.Main/_subMissions`、`MissionData._missions` 和 `MissionCheckData`。标记在 `GetStoryText` 的后置钩子记录最后的文字键；显式快捷键写出当前章节、文字和 `GameTime.Year/Month/Stage`，不调用存档、任务或旗标写接口。`GameTime` 重载了相等运算，判空使用 `ReferenceEquals`。

入口索引读取 `MissionCheckData.StartScript/Key/Position` 和 `_active/_desc/_dayCheck/_timeCheckType/_specificTime/_minTime/_maxTime/_periodStage`；时间类型 1／2／3 分别为指定日期／区间／每月某旬，未指定时明确显示时间不定。时间线定位方式参考[咖啡伴侣 StoryAtlas](https://github.com/kevinnie2003/LOMAssistant/blob/main/LOMAssistant.Features.Story/StoryAtlas.cs)，本功能只读取任务入口，不实现存档回溯或修改原版任务数据。

`StatModifyManager.Mission(string,string)` 调用 `MissionManagerData.SetKey`；后者仅对保留名称 `main` 忽略大小写，其余名称由 `SubMissionsData.Get` 精确匹配。路线索引按相同规则关联脚本中的任务推进与时间线入口，保留任务键和支线名称的大小写。

## 2026-11-06 来源标记刷新

只读核对当前安装的 `Fungus.SayDialog.Awake/OnDestroy`，它们维护受保护静态表 `activeSayDialogs`。Host 从该表读取全部实例，并继续检查可变的 `ActiveSayDialog` 和已绑定对白框，替代每个渲染回调的全场景查找。

当前 `UnityEngine.UI.Graphic.color/material` 等属性在值改变时自行标记重绘；`SetAllDirty()` 还会注册布局、材质和顶点重建。来源标记保留各渲染阶段的检查与修复，取消无变化时的强制全量重建及重复重新挂父节点。

## 2026-11-05 原版粒子帧捕获接口

针对原版预览，重新只读核对当前游戏 Unity／URP 的 `UniversalRenderPipeline.RenderSingleCamera(ScriptableRenderContext,Camera)`、`RenderPipelineManager.endFrameRendering`、`UniversalAdditionalCameraData.SetRenderer`、`Camera.CopyFrom`、`RenderTexture`、`Texture2D.ReadPixels` 与 `ParticleSystem.Simulate`。当前使用 URP，不能只凭 `Camera.Render` 存在就认定它支持本场景；新捕获相机使用 Base 类型，并匹配源相机实际 renderer index，CopyFrom 不复制 URP 附加数据。仅给自建粒子实例分配捕获层，不改变原场景相机或官方资源。

当前 Gamma 工程中，`EventBubbleMat_Alpha_001` 的 RGB 混合为 SrcAlpha／OneMinusSrcAlpha，`GlowMat_Add_001` 为 SrcAlpha／One，但两者实际 shader pass 都只写 RGB；直接透明 RenderTexture 的 alpha 不足以区分普通透明与加色。捕获用浮点目标分别渲染黑／白背景，推导原 RGB 和透射率，再写预乘 RGBA；这样可保留加色 RGB>0、A=0，也不会把普通透明误当加色。Blood 使用的 shader 则写 RGBA，不能统一猜材质规则。这些为本轮实际 shader／材质及 API 依据，缓存生成结果另行记录。

全目录实测发现原编辑器清单混入 `驚訝_001`：当前共享资源中该对象的脚本类型是 `Mortal.Core.SoundData`，真实音效键为 `Surprised1`，没有 Prefab；原版 StoryParticleConfig 的 124 个唯一特效键中没有此项。仅从 effects 选择目录剔除，保留音效目录，本工具原有可用特效目录为 96 项，不把音效名猜改为特效别名。

手动 `ParticleSystem.Simulate` 后系统保持暂停，`IsAlive` 不能单独用来判断捕获自然结束。本轮实机核对后，尾段在原 StopEmitting 后以全部活动子系统真实 particleCount 归零结束；非循环播放同时核对实例 particle.time、持续发射区间或最后 burst，避免在延迟与间歇期提前结束。编辑定位使用实际已录制帧中像素总量最高的一帧 `preview_time`，正常播放保留原版起始空帧与时序，不合成图形或寿命。

同日读取当前 `Texture2D.GetRawTextureData<T>()`：它返回纹理 CPU 存储的 `NativeArray<T>` 视图。捕获在每次 ReadPixels 后局部读取 float Color、直接写输出 Color32，保留双浮点透明度恢复，省去每帧约 7.91 MiB 显式数组分配。输出仅用于 CPU 的 EncodeToPNG，不再 Apply 上传 GPU；不释放或跨纹理内存变更持有这些视图。预览入口改成按需提取当前所缺特效，多批缓存合并复用，全目录仍为可选操作。

实际游戏完整捕获 96 项共 4661 PNG，96 项均有非空画面且代表帧对应实际播放帧。换成 raw 视图后重捕 Blood、Glow、EventBubble、Rain、Hit、Sword_Fight，255 帧解码 RGBA 与此前逐像素一致，包含 Glow 的 RGB>0/A=0 加色数据。实际按需两批分别约 3.53 秒／1 项、15.74 秒／5 项，完整缓存复读约 0.96 秒；首次冷启游戏单项约 16.19 秒。该测量包含任务编排开销，不作为受控 GPU／PNG 性能基准。编辑器自身导出画面另确认原版事件气泡和加色辉光可见。

## 2026-11-05 特效实例与画面坐标

定向只读反编译当前 Windows 游戏的 `Mortal.Story.StoryEffectsController.SetupEffect(string,float,float,float,float,float,float)` 及 `Fungus.LuaBindings.AddBindings`。SetupEffect 返回 void，x/y 是世界位置，a/b 为 localScale；unique=1 复用原缓存，其余值新建，play=1 播放，其余值 Stop。旧的非唯一停止实际会新建对象再停止，不能据此停止前一个叠加实例。当前 `_nonUniqueInstances` 为 `List<GameObject>`，Addressables 分支也在 Instantiate 前同步 WaitForCompletion。Lua 的 effects 全局来自实际绑定组件，Host 据此取得当前控制器。

Host 1.4.5 的 `mod_effect` 始终经原 SetupEffect(unique=0,play=1) 创建自己的新实例，再登记原列表追加的对象。复用、叠加、tag 与后台停止均只管理这些实例，不改 `_dicEffect` 或粒子资产；清舞台时仅移除并销毁登记对象。逐子 ParticleSystem 保存初始 `MainModule.simulationSpeed` 后乘作者倍率，旋转叠加初始 localRotation；Stop 使用实际提供的 `Stop(bool,ParticleSystemStopBehavior)`，支持保留余粒或 StopEmittingAndClear。

只读核对当前 level2：StageCamera 为正交相机、orthographicSize≈5.4、全视口、cullingMask=262144（层18），位于 MainCamera 下，默认相机世界 z=-10。z=0 平面在16:9下宽19.2、高10.8。新 screen 坐标按控制器所在场景可渲染实例的 StageCamera，以 ViewportPointToRay 与 z=0 平面求交，允许屏外；不把默认宽高硬编码为运行时映射。编辑器仅用默认舞台做示意换算，不能还原原版 Unity 粒子材质与全部随机行为。本条是本轮接口和资源依据，离线测试与实机结果分开记录。

同日用 Host 1.4.5 在独立试玩战役实际观察两组 Glow 的 25%／75% 位置、单组停止、速度 0 定格及恢复、两个叠加实例按标记一起清空、按名称清除，以及重播越过旧 2 秒计时点后仍继续。结束返回 Free 后清场，日志未出现 Error／Exception／mod-runtime-error。此为本轮定向结果，没有逐个验收 96 种特效或镜头与分辨率组合。

## 2026-11-05 立绘预览的透明画布

只读核对当前安装游戏的 `UnityEngine.UI.Image.GetDrawingDimensions`：原版按 `activeSprite.rect` 计算比例，并通过 `DataUtility.GetPadding` 保留裁切留白。UnityPy 的 `Sprite.image` 返回已按纹理裁切并处理旋转的图，不能直接视为完整立绘画布。提取人物预览时采用实际 Atlas（指针或 tag）或 `m_RD` 的 `textureRectOffset`，把图放回 `m_Rect` 的透明画布后再缩略。

本地读取 `special4`、`girl1` 的 normal/laugh1 四张当前 Sprite，在内存处理后，两组分别得到相同的缩略尺寸和透明边界：638×1024 / (91,375,637,1024)，764×1024 / (46,355,708,1024)。未导出原版图片、未启动游戏；此结果验证这两组素材的边距恢复，不代表用户尚未指明的具体人物已逐一验收。旧 PNG 没有原画布信息，需要重新提取；不对 normal 应用统一缩小倍率。

## 2026-11-05 预览拖拽布局的实例变换接口

针对 Host 1.4.4 新布局字段，重新只读反编译当前 Windows 安装的 `CharacterPlaceholder.Get/MoveOffsetCoroutine`、`StoryCharacterController.MoveOffsetCoroutine`、`PortraitController.SetupPortrait/SetRectTransform/Show`、`PortraitState` 与 `PortraitOptions`。原版相对偏移累加 `State.holder.anchoredPosition`，完成后将 `State.position` 改为 holder；后续绝对偏移不能再把这个字段当作原始站位。Host 在 `SetupPortrait(PortraitOptions)` 记录实际目标槽位，新的 `mod_character_layout` 从该槽计算绝对位置或从当前位置累加，并以自有协程移动当前实例的 holder，完成后沿用 `State.position=holder` 语义。旧相对偏移仍调用原版 `MoveOffsetCoroutine`，不改变其行为。

`SetupPortrait` 每次复制站位矩形并将 holder.localScale 重置为 ±1，因此 Host 在该入口后恢复作者的额外倍率，保留水平翻转；100% 表示素材默认体型。倍率即时生效，duration 只控制位移。显式 show 后的 `mod_character_layout_reset` 恢复 100%，换表情、转身和移动不重置倍率；移动仍按原版目标槽清除旧偏移。自定义人物使用已有 `Actor.Slot` 与独立倍率，转身按倍率重新组合正负号。清舞台时停止本模块自己的协程并清除实例状态，不修改官方 ScriptableObject 或站位资产。

补查 `CharacterMoodPanel.Show(string,float)`：原版用 `scaleX==1` 选择左向气泡，其余值选右向；对采用额外倍率的原版人物，仅在这个实例的气泡调用中把朝向值归一为 ±1，保留 holder 的实际大小。插图沿用 Host 自建 Canvas 子物件的 `anchoredPosition`，在原 position 锚点上叠加舞台宽高百分比 x/y；旧七参数调用仍以零偏移运行。本条为接口和实现依据，构建、离线冒烟与游戏实际运行分开记录。

同日用 Host 1.4.4 在独立测试战役中实际观察了编辑器拖动结果：夏灵犀额外缩放约 149.1%、用户人物约 70.6%，人物偏移和插图新位置／比例正确显示；转身、原版换表情后保持布局，显式重新登场恢复素材默认大小。正常结束后返回 Free，人物与插图清除；该次日志未出现 Error、Exception 或布局调用失败。此为定向实机结果，不代表复杂动画、全部人物及分辨率组合均已覆盖。

## 2026-11-05 原版人物补绘与站位尺寸

定向只读反编译当前 Windows 游戏的 `CharacterPlaceholder.LoadCharacterPortrait/GetPortrait`、`StoryCharacterController.LoadPortrait/LoadPortraitSync/GetPortraitName/AddPortraitObject`、`Fungus.Character.Portraits`、`PortraitController.SetupPortrait/CreatePortraitObject/SetRectTransform` 和 `PortraitState.SetPortraitImageBySprite`。新增补绘拦截原版表情加载与名字解析，将包内 Sprite 放进当前人物实例的 `Portraits` 与 `State.allPortraits`，保留官方表情键及原始配置；只给自建 Image 应用缩放，退出包时移除。没有修改 `StoryCharacterData` 或 Addressables 资产。

使用现有 UnityPy 环境只读核对当前 `level2`，M/L1/R1 的站位矩形均为 1920×1080，pivot=(0.5,0)、anchor=(0.5,1)。原版按完整矩形配合 Image.preserveAspect 居中等比适配。自定义人物去除旧的 56% 屏高及槽位尺寸过滤，沿同一矩形适配，Canvas 尺寸变化后保留偏移重算。此为接口与资源依据，构建和离线测试不等于游戏实机验收。

同日使用 Host 1.4.3 在实际游戏中定向检查，覆盖 3840×2160 与 1280×720：同一夏灵犀 PNG 在原版 L1 与用户人物 R1 的 100% 显示等高；新增 `special825/tired`、`sleep` 可切换，原版对白姓名保留，切回 `normal` 还原官方立绘。另完成用户人物 280.5%／25.5% 缩放、隐藏后重登，以及全屏切窗口后继续对白检查，结束后恢复原分辨率。这些为本轮实际观察，不扩展为全部人物、分辨率或第三方 MOD 组合的兼容结论。

## 1.4 开发：自定义玩法与独立存档入口

2026-11-03 定向读取当前 Windows 安装的 `Mortal.Core.dll` 与 `Mortal.Combat.dll`，确认以下入口。这里只记录接口依据，游戏执行结果以本轮实际验证为准。

- `Book.Learn` / `DirectLevelUp` 读取 `MartialLevelData` 的条件、点数和升级加成；`ItemDatabase.Save/Load` 保存并还原书籍数量、修炼等级和点数。Host 克隆数据库、集合及其中的 `ItemData/Book`，新功法使用本场实例，不改官方定义。`BookLevelStatConvertData.GetValue`、`BookDataCollection.GetMaxLevelCount` 与 `MartialStatReference.GetValue` 持有序列化原定义引用，需在会话中映射到克隆后的进度。
- `CombatActionController.AddEffect` 对 `CombatStateType.Support` 创建原版援助栏；`CombatSupportStateUI.Setup` 显示图标和次数。`CombatStateEffectUnitScriptable` 提供 `ApplyBeforeAction`、`ApplyAfterAction`、`TriggerAfterAttacked`，由 Host 自有子类实现配置的援助效果，不修改官方效果资产。
- `Consumables` 只有 `ItemEffect[] Effects`，没有原生 `Use`；`ItemStatPanel.UpdateData/OnItemSelected` 只展示书籍、杂物、贵重品。Host 在杂物列表补自有消耗品，并提供使用按钮；属性效果调用 `PlayerStatData.Add`。决斗恢复使用 `CombatActionController.ModifyHealth/ModifyStamina`；以 `CombatManager.Action(無動作)` 完整推进本回合，保留原版休息回气，不捏造行动枚举。
- 当前 `ItemDatabase.Save/Load` 没有序列化 `Consumables`。Host 仅将自有道具数量编码进 `PlayerStatManagerData.StoryKeyList` 的原生 `StorySave` 通路，并在原生加载后恢复数量；不修改 `GameSave` 格式。
- `CombatManager.Action/ActionRoundHandle/ActionCost` 与 `CombatActionButton` 是自创招式的执行和选招入口；基础威力接 `SetCurrentDamageResult`，耗气接 `GetActionCost`，命中接 `GetAttackHitRate/GetWeaponHitRate`，保留原生互拼、克制及防御换算。绝招对嘴炮时会改读 `GetTalkUltimateHitRate`；绝招互拼耗气可能乘原版比例，不能把编辑值宣称为所有情形的最终结果。
- `CombatPlayerController`、`CombatPlayerRootController`、`CombatEnemyController` 的 `Attack/Weapon/Ultimate` 是实际角色演出协程。自有 PNG 序列帧替换本次演出，在指定帧调用 `TakeDamage/HandleDamage`。播放时隐藏角色子树的精灵和模型渲染器，结束逐项恢复原 `Renderer.enabled` 与 Idle；PNG 沿用精灵分支的坐标与图层，不能使用 MaxModel 模型分支的渲染空间。源帧统一朝左，通过 `_sourceAction` 与 `CombatManager.GetActionController(我方)` 比较来决定我方水平翻转，避免取到未激活精灵的错误朝向。`CanUseAnyAction` 原判断为 false 时，仅补充真正可用的自创招式或可操作玩家的恢复药，不绕过死亡、眩晕或自动行动。
- `TitleManager._startButton` 的持久点击事件调用 `CommonPanel.Show(bool, bool)`，目标是 `TitleManager._slotPanel`。Host 在这一处接入玩法选择，保留原版按钮和导航。纯原版通过 `TitleManager.OpenSlot/NewGame/LoadGame/ContinueGame` 进入；MOD 入口直接调用 `SaveSystem` 并选择自己的隔离槽。
- `MenuPanel.LoadButtonClick`、`SaveButtonClick` 和 `Mortal.Battle.PausePanel.LoadButtonClick` 是游戏内存读档入口。MOD 模式打开当前进度所属的独立页；原版模式不接管。继续使用 `SaveSystem.GetSaveData/GetAutoSaveData/SaveGameData/AutoLoadGameData`，不改变原版 GameSave 格式。

独立 UI 的原版＋MOD 栏位使用 `mod_addon_default`，纯 MOD 保留 `mod_campaign_<campaign_id>`；Universe 最近原版槽保护继续有效。新自定义玩法最低要求 Host 1.4.0。

从原版进度进入附加剧情时，`SaveSystem.GetSaveData(string)` 读取手动档，`GetAutoSaveData(string).GameSave` 读取自动档的同一进度对象。当前安装的 `SaveSystem.GetSaveDataFile(string)` 按用户目录和栏位名解析路径，`ExecuteSaveData(string, object)` 写入原版序列化格式。Host 先写临时文件，再移入空的附加模式栏位，随后沿用 `SetSlot`、`LoadGameData` 和 `SceneController.LoadCurrentScene` 恢复日期、旗标和场景。导入的原版战斗进度在依赖记录中保留该快照的时间标记，供重读时区分原版战斗与需要 Gameplay 上下文的 MOD 战斗。

下方既有矩阵来自 Phase 49 的接口核对；`gameplay_api_contract.json` 保留当时的记录，不能把历史程序集摘要作为现版兼容证明。游戏更新后按根目录 `AGENTS.md` 只读反编译受影响类型与方法，不运行基于程序集哈希的复验。

本页和 `gameplay_api_contract.json` 是我们自己整理的接口摘要，可以进仓库。
用 `ilspycmd` 从游戏 DLL 转出的整份 `.cs` **不要上传**（见根目录 `AGENTS.md`、`.gitignore` 里的 `docs/research/decompiled/`）。

## 2026-11-01 完整属性目录核对

本机现版 `Mortal.Core.GameStatType` 的 54 个 `StringValue` 与 `globalgamemanagers.assets` 中 `PlayerStatData` 的 54 个实际数据引用逐项一致。编辑器原目录只扫描剧情的 `StatModifyManager.Player` 调用，遗漏 23 项属性（包括心上人），另将防御保留为旧键 `defence`；现版防御键为 `combat-defence`。提取器改用已核对的完整键表，显示名仍优先复用本地语言表。

现场只读反编译 `Mortal.Story.LuaManager.GetStatData(string,int)`，确认它按 `GameStatType.StringValue` 查找 `PlayerStatManagerData.Instance.Stats.Get(type).FinalValue`；`Mortal.Story.StatModifyManager.SetPlayer(string,int)` 写对应属性基值。`Mortal.Core.LoverInfoPanel.UpdateStatus()` 直接以该属性值查询 `PlayerInfo/Lover/<编号>`，所以 `lover` 是编号属性，按 `==` 检定；“心上人已变为……”旗标不代替当前值。这里只补目录并复用现有生成入口，不改官方资产或包格式。2026-11-01 在 Windows 游戏 `release_1.0.6001.0` 的隔离试玩中已完成全部 54 项读取，以及 `lover` 成功／失败分支、腿法、儒学与防御的设置及检定；未逐项改写全部属性。

## 2026-10-31 旁白对齐与原地换表情接口核对

2026-11-06 清除画面人物：本机只读核对 `Fungus.Stage.CharactersOnStage` 返回舞台人物列表，`Mortal.Story.StoryStageController.Hide(PortraitOptions)` 先调用 `HideMood` 再交给原版退场。新增 `hide_all` 节点通过 `mod_char_hide_all()` 复用 Host 的 `CustomCharacterRuntime.HideAllOnStage()`，按现有逻辑清除自定义人物并以零淡出时长隐藏官方人物。该入口仅处理人物。此处记录接口依据，未作本次游戏实机验证。

2026-11-07 人物清场时长：再次只读核对本机 `Mortal.Story.StoryStageController.Hide(Fungus.PortraitOptions)` 与 `Fungus.PortraitOptions`。正时长清场传入 `fadeDuration`、`useDefaultSettings=false`、`waitUntilFinished=false`，由生成的 Lua 等待时长；自定义人物复用 Host 现有 `Hide(raw, fade)`。省略参数保留立即清场。已通过 Host 编译，未作本次游戏内淡出验收。

2026-11-07 滤镜预览：只读核对本机 `Mortal.Story.StoryCamera.ActiveVolume(string key, int active)`，它按键独立设置 `PostProcessingVolumeItem.Volume.enabled`。读取本机舞台 VolumeProfile 的 ColorAdjustments 色值：memory RGB 约 (1.059274, 0.948355, 0.643328)，dream (1.189207, 1.189207, 1.189207)，fire (2, 1.026768, 0.971698)，blurdim (0.641509, 0.641509, 0.641509)。编辑器对这四个预设模拟色调并近似绘制模糊、暗角，不执行 URP 景深或 FilmGrain；从中间步骤试玩的前置节点恢复各键开关。未提交原版资源，未作本次游戏画面一致性验收。

2026-11-04 单人气泡：定向只读核对本机 `StoryStageController.CreateMoodObject/Show/Hide/SetDimmed`、`StoryCharacterController.SetupMood/ShowMood` 及 `CharacterMoodPanel.Show(string,float)/Hide()`。原版所有舞台人物都会创建面板，`Show` 只按输入键匹配面板 Mapping，不要求人物自身有这个表情。Host 1.4.1 的 `mod_character_mood(character,icon)` 直接调用该人物实例的 `Mood.Show`，使用已读资源的九种 Mapping；不改 `StoryCharacterData`、表情键或官方资产，继续使用原版动画和朝向。隐藏单人、恢复自动、压暗/解除压暗、离场及清舞台分别沿原版入口处理；本条仅记录接口与实现依据，运行证据另记。

本次 Windows `release_1.0.6001.0` 隔离试玩中，实际观察到只有 `normal` 立绘的 `artist1`（武师）和 `aunt1`（大妈）同时显示独立气泡；叹号、音符、汗滴、害羞、阴影、乱线等可切换且立绘保持不变。已观察单人隐藏不影响另一人、恢复跟随普通表情、转身、压暗/解除压暗、离场重登不残留，以及全场关闭清除单人设置。自定义用户人物未接入，也未做全人物实机覆盖。

本机当前安装的 `Fungus.SayDialog.StoryTextObject` 返回正文 `UnityEngine.UI.Text`。Host 在显式靠左句前保存其 `alignment`，横向扩展正文区域并保留 5% 留白，下句开始前及清舞台时恢复对齐与原矩形布局。

现场只读反编译 `CharacterPlaceholder.LoadCharacterPortrait/GetPortrait`、`StoryCharacterController.LoadPortraitSync`、`Fungus.Character.GetPortrait`、`PortraitState.SetPortraitImageBySprite` 和 `PortraitController.Show/Hide/SetupPortrait`。`LoadPortraitSync` 会给已有 holder 补建表情 Image；`SetPortraitImageBySprite` 切换运行时 `portraitImage` 引用。原版 Show/Hide 的 SetupPortrait 会重置 holder，因此新增 `portrait` 仅包装这些加载及换图入口，对运行时 Image 分两段调用 `LeanTween.alpha`，不重新登场、不改官方资产。RGB 压暗、holder 朝向/偏移/旋转保留；用户人物同样在换图适配后恢复位置。2026-11-01 实机已观察官方与用户人物在无对白时换表情，以及普通／居中旁白的靠左留白。

2026-11-01 补查 `StoryCharacterController.ShowMood/GetPortraitName` 与 `CharacterMoodPanel.Show/Hide`：`GetPortraitName` 保存原表情键，`ShowMood` 使用该键与 holder 朝向显示气泡，图标由面板内官方 Mapping 自动匹配。独立 `mood` 节点复用 `mod_set_mood`，关闭即时隐藏，开启刷新台上未压暗的官方人物；`portrait` 的淡出阶段先隐藏气泡，淡入完成后按当前开关刷新。带 mood 节点的章节由 Host 开关控制，不发射旧的无条件隐藏语句，避免覆盖作者中途启用的选择；分支和回环以实际执行顺序为准。2026-11-01 实机已观察 player/shock 对应的红色叹号气泡随开启／关闭节点显示与隐藏；回环路径另由离线测试覆盖。

## 2026-10-27 人物持续压暗接口核对

当前 Windows 安装的 `Fungus.SayDialog.SetCharacter` 会自动调用 `Stage.SetDimmed`，`PortraitController.Show/ShowPortrait` 还会创建白色 RGB 补间。显式压暗由 `mod_char_dim` 统一记录；补丁在 `PortraitController.SetDimmed` / `StoryStageController.SetDimmed` 保留作者选择，并改写 `LeanTween.color(RectTransform, Color, float)` 的目标 RGB。`LeanTween.descriptions(GameObject)` / `cancel(int)` 仅用于替换 RGB 补间，保留 alpha 淡入淡出和移动。切章、清舞台和结束会话沿现有 `CustomCharacterRuntime.ClearAll` 清理。接口及 Host 构建已核对，实机效果另行验收。

## 2026-10-17 x64 更新核对

本次从本机 Whisky 安装的 `Mortal_Data/Managed/Mortal.Combat.dll`、`Mortal.Story.dll`、`Mortal.Core.dll` 只读检查以下受影响类型，没有计算游戏程序集哈希：

- `Mortal.Combat.CombatStat` 已不含 `HealthAddition`、`BlockAbsorbAddition`、`IgnoreNormalMode`。`Reset()` 仍从 `DefaultHealth`／`DefaultStamina` 初始化当前值，并清零失败率、中毒和麻痹累积。Host 的 `CombatRuntimeLevelPatch.ResetAuthorFacingState` 保留现有初始化，只对实际仍存在的这三个旧字段反射清零；现版不猜测替代字段。操作对象仍是每场克隆的 `CombatStat`，不修改官方 ScriptableObject。
- `Mortal.Story.StoryViewImage.LoadAsset(string)` 仍通过 `_viewAddressableData.GetByKey(name)` 取得 Sprite 地址。
- `Mortal.Core.AddressableCollectionData.GetByKey(string)` 现在取得当前语言并调用 `GetByKey(string,string)`；`AddressableData` 保留 `_key`／`_addressKey`，增加语言覆写，`GetAddressKeyForLang(string)` 可返回覆写地址。本次仅按既有构建流程提取默认背景映射，未改变 Host 的语言选择行为。

Windows 实机还确认 `Mortal.Core.CharacterIntroPanel` 同时提供 `IEnumerator Show(string key)` 与 `IEnumerator Show(string key, int mode)`。Host 的 Lua 桥接继续调用单参数入口，预检和 Harmony 特性显式指定 `string` 参数，修复仅按方法名查找触发的 `AmbiguousMatchException`。

这些是受影响接口与构建依赖核对，不代表所有游戏接口或实机交互已重新验收。创作字段和 `.lommod` 3／2／1 契约不变。

## 2026-10-19 同时执行组接口核对

本次只读反编译当前安装的 `Fungus.LuaEnvironment`、`Mortal.Story.CharacterPlaceholder` 与 `ViewFlowchartController`，并核对上文已用的舞台和黑幕入口。`LuaEnvironment.RunLuaCoroutine` 每帧推进 Lua 协程；现有 Host 的 `HostRunModLua` 同样逐帧推进，并将异常交给中止路径。`CharacterPlaceholder.LoadCharacterAsset(string)` 是可等待的资源加载，`LoadCharacterPortrait(string,string)` 同步填充表情资源；`PortraitController.Show/Hide(PortraitOptions)` 启动补间，`Stage.FadeDuration` 提供默认聚焦／压暗时长；`StoryTransitionBlack.TransitionIn/Out` 返回协程。

新的 `parallel` 编译到 Lua 协作式子协程，复用这些原有入口与既有 `wait/runwait`，不新增 C# Host 回调，不修改官方 ScriptableObject。仅允许演出动作；共享人物／通道／流图冲突会拒绝。使用游戏 DLL 内的 MoonSharp 进行纯解释器离线测试，所有舞台与游戏全局均为合成替身，未运行 Unity 或游戏。真实补间、资源加载和场景返回仍未实机验收。

编辑器黑幕预览补充核对：当前安装的 `Mortal.Story.StoryTransitionBlack.TransitionIn(string)` 将图像填充量推至 1 并隐藏剧情界面，`TransitionOut(string)` 推至 0 后恢复界面；`SetFillOrigin` 将 `rl` 设为 0、`lr` 及其他值设为 1。当前 `UnityEngine.UI.Image.OriginHorizontal` 的 0／1 分别是 Left／Right。持续时间来自场景组件的序列化字段，本次未读取场景资源，因此编辑器使用独立的 1 秒示意，不能作为实际时长或实机兼容证明。没有修改官方组件或包格式。


## 2026-10-17 x64 更新核对

本次从本机 Whisky 安装的 `Mortal_Data/Managed/Mortal.Combat.dll`、`Mortal.Story.dll`、`Mortal.Core.dll` 只读检查以下受影响类型，没有计算游戏程序集哈希：

- `Mortal.Combat.CombatStat` 已不含 `HealthAddition`、`BlockAbsorbAddition`、`IgnoreNormalMode`。`Reset()` 仍从 `DefaultHealth`／`DefaultStamina` 初始化当前值，并清零失败率、中毒和麻痹累积。Host 的 `CombatRuntimeLevelPatch.ResetAuthorFacingState` 保留现有初始化，只对实际仍存在的这三个旧字段反射清零；现版不猜测替代字段。操作对象仍是每场克隆的 `CombatStat`，不修改官方 ScriptableObject。
- `Mortal.Story.StoryViewImage.LoadAsset(string)` 仍通过 `_viewAddressableData.GetByKey(name)` 取得 Sprite 地址。
- `Mortal.Core.AddressableCollectionData.GetByKey(string)` 现在取得当前语言并调用 `GetByKey(string,string)`；`AddressableData` 保留 `_key`／`_addressKey`，增加语言覆写，`GetAddressKeyForLang(string)` 可返回覆写地址。本次仅按既有构建流程提取默认背景映射，未改变 Host 的语言选择行为。
- Windows 当前安装的 `Mortal.Core.CharacterIntroPanel` 经现场反编译确认同时提供 `IEnumerator Show(string key)` 与 `IEnumerator Show(string key, int mode)`；单参数入口转调双参数入口的 `mode=0`。Host 的 `intropanel.Show(key)` 桥接继续使用单参数入口，预检和 Harmony 特性均显式指定 `string` 参数，避免仅按方法名查找触发 `AmbiguousMatchException`、中断整个 Host 初始化。

这些是受影响接口与构建依赖核对，不代表所有游戏接口或实机交互已重新验收。创作字段和 `.lommod` 3／2／1 契约不变。


## 2026-10-24 事件与任务接入

本轮只读核对当前 Whisky 安装（Steam Build 26073097）的 `Mortal.Core`、`Mortal.Free` 与 `Mortal.Story`，没有启动游戏或计算程序集哈希。

- `MissionManagerData.UpdateCheckMissions/HasAnyMissionTrigger`：返回 Free 时保留官方任务优先，只有官方未选中剧情才调度附加自动事件。
- `FreePositionData.GetExecuteScript(float)`、`PositionController.OnPositionClick`：复用现有地图点击及扣点流程；新配置与旧战役触发器分别处理。
- `FreeManager.Start()` 返回 IEnumerator，末尾启动提醒对话协程而不等待；事件入口等待 `IsProcessing=false` 与 `_menuOpen/_saveOpen/_statOpen=false`。
- `LuaManager.ChangeScene(string,string,string)`：演出返回 Free 或显式结束时结算事件；`SetGameTime(int,int,int)` 用于配置中的时间结果。
- `PlayerStatManagerData.StoryKeyList` 由 `Save/Load` 逐项写入/恢复 `StorySave`；宿主只维护自己的命名空间记录，不修改 GameSave schema 或官方 Mission 资产。
- 结果动作复用 `StatModifyManager.Player/SetPlayer/Character/SetCharacter/AddTalent/AddStory/SetFlag/AddFlag`、`ItemDatabase.GetItem/AddItem/RemoveItem`；先检查原版 ID。这些类型均已本轮定向反编译并以当前 DLL 编译，未实机执行。

## 已确认

2026-10-24 全人物表情复扫：本机当前安装为 2026-10-20 构建（Steam Build 26073097）。现场只读反编译 `StoryCharacterConfig.Get(string)`、`StoryCharacterData.Id/PortraitResourceList`、`StoryCharaterImageItem.Mapping/AddressKey` 和 `CharacterPlaceholder` 的既有加载入口；补查 `Mortal.Story.StoryCharacterController.LoadPortrait(string)`／`LoadPortraitSync(string)`，两者均以 `FirstOrDefault(x => x.Mapping.Value == key)` 取表情资源。`special405/laugh2` 在原配置中重复出现且地址不同，扫描器须保留第一条，不能以后条覆盖或自行创造新的官方表情 ID。该修正仅作用于本地预览映射，未修改官方资源或 Host 接口；全量范围及核对结果见本轮 `out/portrait-scan-20261024/`，不作为游戏运行验收。

2026-10-20 立绘目录修复只读核对当前本机安装的 `Mortal.Story.CharacterPlaceholder.LoadCharacterAsset(string)`、`LoadCharacterPortrait(string,string)`、`GetPortrait(string,string)`，及 `Mortal.Core.StoryCharacterConfig.Get(string)`、`StoryCharacterData.Id`／`PortraitResourceList`。人物 ID 来自 Mapping.Value，表情与资源地址来自 PortraitResourceList；未从旧剧情中出现的表情推断完整清单。`girl5_9` 是独立的「崆峒_小梅_入魔」配置；`girl5_4` 当前指向普通成年小梅图片。编辑器的外观分组最终保存这些真实 ID，继续使用已有加载入口，没有修改官方对象或新增 Host 接口。当前安装的图片包位于 `StreamingAssets/aa/StandaloneWindows64`，本机只读提取 1,335 张图片成功、0 失败；这是资源提取证据，不是游戏运行验收。

| 能力 | 原版证据 | 可实现范围 |
| --- | --- | --- |
| 场景战斗 | `LuaManager.ChangeScene(name,key,nextScene)` 写入 `CurrentSceneKey` / `CurrentNextScene`；`CombatLevelConfig.Get()` 是 Combat 关卡的实际解析入口 | Battle 继续选择原版地图；Combat 使用运行时临时 ID，由 Host 即时组装隔离关卡，结束后回 Story，不借用固定原版决斗配置 |
| 场景切换就绪 | `LuaManager.Init()` 先 `StartCoroutine(UnloadLoading())`、不等待便立即 `ExecuteLuaScript()`；`SceneController` 在目标场景激活后仍以 `_currentLoadingScene` 记录 `Loading1` | Combat/Battle 由 Host 延迟切换：同时等待 `IsPrepare=false`、`IsLoading=false` 且 `_currentLoadingScene` 为空，再调用原版 `ChangeScene`，避免章节首节点与 Story 的异步卸载冲突后永久停在“读取中” |
| Combat 结果 | `CombatManager.GameOver(bool win)` | `win` / `lose`；原版先应用关卡 WinResult/LoseResult，再 `LoadNextScene()` |
| Combat 对手配置 | `CombatManager` 读取 `CL_<key>.EnemyStat` 并调用 `CombatActionController.SetStat(CombatStat)`；同一 `EnemyStat.Name` 可有不同形态，以 Story 中冻结的 normal 与 `CombatStat.AvatarAddressKey` 的精确关联消歧，再核对 `CombatAvatar` 四帧；`CombatActionController.Setup` 实例化 `CharacterPrefab`；`CombatStatUI.Setup()` 从 `_statData.GetNameKey()` 写顶部姓名 | Host 只克隆选中人物的身份、四帧与原版特效引用，重置并应用作者数值；隔离关卡清空 Events、WinResult、LoseResult、ConditionResult，独立背景不借用固定 CL。优先 Name＋normal 精确匹配；保留唯一 Name 动画与真实同肖像别名，同优先层四帧仍有歧义则拒绝，不猜目录或固定数值档。`max_health` 是 `CombatStatItem.BaseValue`，保留 `ModifyList`；技能初始化后显示 `FinalValue`，未显式写 `health` 时以最终满血进入。 |
| Combat 赵活覆盖 | `SetPlayerStat`：`MaxHealth=GetStatCollectionSummary(_playerTotalHealth)`，六维=`GameStat.FinalValue`；`GameStatConvertData.GetValue()` 返回 `_statData.FinalValue`；`PlayerStatData.Set`/`Talents.Set`；`CombatStatController.SetStat` 用 `new CombatStatItem(MaxHealth)`；`CombatStatItem` 分离 `BaseValue`、`ModifyList`、`FinalValue`，而 `CombatStatUI.UpdateHealth` 读 `FinalValue`；`CombatManager.InitCombatRound()` 在 `SetPlayerStat` 后执行双方 `InitSkill` | 战前把 `player_*` 当基准写入 GameStat.Value，让官方换算和被动生效；`player_max_health` 是额外基础值，必须在 `InitSkill` 后累加到原版 `_playerTotalHealth` 换算结果并保留 `ModifyList`，不能覆盖它。战后只还原改过的 GameStat/Talent。敌我都以最终血量同步原版治疗/受伤上限。 |
| 六维雷达图 | `RadarChartPanel.UpdateStatus()` 使用 `GameStat.FinalValue / Max`。`CombatCharacterStatusUI.UpdateRadarStat()` 按 `Strength`、`Dexterity`、`Sword`、`MartialWeapon`、`Fist`、`Stamina` 写入顶点。`UIPolygon.OnPopulateMesh()` 按 `VerticesDistances` 计算半径。 | 普通状态图沿用原版比例。决斗图沿用原版数字、增减颜色与前两段刻度，并按 `(FinalValue - 100) / 100` 延伸超过 200 的外层顶点。属性的写入留在决斗初始化，打开状态页只刷新显示。 |
| Combat 独立背景与首回合 | `CombatManager.Start()` 在 `yield return LoadCombatLevelAsset()` 后执行 `_round.Reset()`；`LoadCombatLevelAsset()` 末尾才 `StartCoroutine(InitCombatRound())`，后者在 `UnloadLoading()` 后调用 `_round.NextRound()`；`CombatRoundUI.Update()` 直接显示 `CombatRound.Value` | 自定义背景 Addressables 必须在原版 `LoadCombatLevelAsset()` 开始前完成预载，并写入本场克隆 `CombatLevel._backImage`，由原版同时赋给 `_backSprite` / `_backImage`。不能在原协程尾部异步等待，否则首回合会被后续 `Reset()` 显示为 0。 |
| Battle 结果 | `GameLevelManager.ShowGameOver(GameOverType,bool)` | `finish=true` 的 `FriendWin` / `EnemyWin` 可继续；`PlayerDie` 只给重试/标题，不伪造可继续分支 |
| Battle 模板 | `GameLevelManager.Setup()` 查找 `BL_<CurrentSceneKey>` | 只能引用游戏内已有 BattleLevel，不动态造地图、Prefab 或 AI |
| Battle 双方配置 | `GetFriendPeople/GetEnemyPeople`、`NpcSpawner.InitNpcList`（`prefab.name` 字典）、`ReadyPanel.Setup`、`CharacterHealth`/`HealthData`、`ReadyState` 跑向预制体 `ReadyPoint`、`Entity._originType` | 各阵营 `id:people` 相加为总人数；标题写 ReadyPanel；血量克隆 HealthData。具名角色先对同侧 BattleLevelConfig 预设，没有则用 catalog Animator 套到同侧底板。生成后只改写 Entity 阵营，不改官方 ReadyPoint/OutsidePosition。不改官方资产 |
| 战斗技能 | `SetPlayerBattleSkill` / `SetBattleSkillActive` / `SetBattleSkillLevel` / `ResetBattleSkill` | 可做战前技能配置；尚无已确认的通用临时状态效果 API |
| 商店库存 | `ShopDatabase` 公共 Books/Miscs/Specials 列表、`ShopItem(ItemData,int)`；`ShopPanel.Init()` 只枚举这三类 | Host 在包指纹绑定的受控会话中临时替换库存并复用官方 ShopPanel；结束或故障恢复原库存。Consumables 不在该面板买入列表中 |
| 单品价格 | `ShopPanel.AddBuyPanel` 调 `ItemData.GetBuyPrice(discount)`；`Open(int)` 只把 0/非0 映射为原版关系折扣/统一 50% 折扣 | 原版没有公共逐商品改价入口；`custom_shop` 只暴露 0/1 原版折扣，拒绝 `price` |
| 属性/好感/物品/天赋检定 | `LuaManager.GetStatData`、`Relationships.Get(type).Value`、`ItemDatabase.HasItem`、`Talents.Get(id).Level` | `stat_check` 直接调用原版 LuaManager；其余缺少 Story Lua 入口的读操作由 Host 提供严格只读 bridge，未知 id fail-closed |
| 存档 | `SaveSystem.CurrentSlot` / `SetSlot` / `SaveGameData(string)` / 私有 `AutoSaveData(string)` / `AutoLoadGameData(string)` / `SaveUniverseData()`；`SaveGamePanel.OnPanelOpen` / `SaveSlotPanel.Setup` | 每个 `campaign_id` 独占原版风格 001～020 手动栏位，分别映射到 `mod_campaign_<campaign_id>` 与 `_sNNN`；三类自动槽分别追加 `_auto`、`_auto_free`、`_auto_battle`。保存页和读档页都只显示当前 MOD 的栏位，空手动档可新建、已有手动档可覆盖/读取。Universe 保存时临时隐藏 MOD 槽并保持最后一个原版槽。Host Int32 sidecar 与 Gameplay checkpoint 同样按实际 MOD 槽绑定，不修改 GameSave schema |
| 标题读档 UI | `TitleManager._slotPanel/OpenSlot()`；`LoadGamePanel._saveSlots/_autoSaveSlot/CreateSlot/SetButtonNavigation`；`LoadSlotPanel`/`AutoSaveSlotPanel` 的 `_slot`、`Setup`、`OnTitleClick` | 临时接管原版槽位：左侧三类自动栏按预制体 `_slot` 绑隔离档，空栏走 `System/NoData`；右侧复用官方 001～020。`OnTitleClick` 在标题页必须重定向，不能读原版 `auto*`。关闭时调用原版重建逻辑恢复 001～020 |
| 游戏内/战役读档 | `MenuPanel.LoadButtonClick` 打开 `_loadPanel`；战役暂停是 `PausePanel.LoadButtonClick` 打开另一份 `_loadPanel` | MOD 战役中两处都复用标题那套战役存档页，并默认进入当前 MOD 的次级存档页，按当前 `campaign_id` 显示 001～020 手动隔离槽和三类自动槽 |
| 结算展示 | 已验证剧情入口 `mainui.DisplayMessageText`，以及 `reward` 已使用的属性/好感/天赋/物品/旗标原子接口 | `result_screen` 仅把标题/说明提示与现有奖励顺序组合；不新增、Patch 或猜测结算 UI |
| 自定义骰子 | `DiceMenuDialog.ExecuteRoll(string[],...)` 逐项写入 `CachedButtons[i]`，`UpdateSelection` 按结果序号选中按钮；`DiceCheckResult.ResultCount` 是随机点数与加值之和；当前提取的原版检查点结果档数最大为 4 | 作者直接设置 max、标题、固定加值及 2～4 个结果分段。Host 仅为特殊 MOD 检查名构造结果，继续复用原版 DiceMenuDialog。超过 4 档没有原版按钮容量证据，因此不开放 |

## 2026-10-27 官方插图预览与大图底色

- 实时反编译 `Mortal.Story.StoryPicture.Show(string key)` 确认加载 `Addressables.LoadAssetAsync<Sprite>("pic_" + key)`；提取器因此仅从本机 catalog 的 `pic_` 地址生成图键，使用 catalog 的真实内部路径解析 Sprite。当前目录共 537 个图键，`data/picture_keys.json` 保存键、目录分类及显示名称；图片仅写入用户本地预览缓存。
- 图片名称核对本机游戏的 `Mortal.Core.ItemData.Id` / `Image` 与 `Book.GetNameKey()`、`Misc.GetNameKey()`、`SpecialItem.GetNameKey()`：分别返回 `Book/Name/`、`Misc/Name/`、`Special/Name/` 加 ID，再从 `level0` 的 `LeanLanguageCSV` 读取简体正式名称。同一 Sprite 对应多个物品时列出别名。
- 锻冶、炼毒等开发项目另由 `UpgradeItemData.Key` / `Icon` 与 `GetNameKey()` 关联，名称键为 `Equip/Name/<Key>`；`DevelopItemPanel.Setup` 也用 `NextItem.Icon` 与 `NextItem.GetNameKey()` 显示。不能只查背包物品，否则会漏掉乌蚕宝衣、乌水仙、三阴虫草胶、彼岸仙香、玉霄神匕等正式名称。`Consumables.GetNameKey()` 为 `Consume/Name/<Id>`，本机仅有无图的模板条目，不提供额外图名。
- 剧情图说明依照本机原版 Lua 的实际显示段落、对应 `Story/` 台词或选项归纳，不能仅取显示前后少数句子：`ch3_1_4_1` 的 `food_125` 明指“素醒酒冰”；`ch2_2_5` 后续对白说明“王八刀”实际为“破山斩”；`ch4_3_8_4` 明指 `medi_002` 为“尸心丹”。
- 未直接通过 Lua 显示的图片还需核对配置：`CombatEventActionShowImage` 的 `ShowImage_小竹橫掃` 引用 `pic_big_girl_event_004`；`C_Effect_106_崆峒神威_01/02` 使用四名弟子特写；`StoryCharacterData` 的 `picture1`～`picture4` 的 `special2` 依次引用 `cut_in_001`～`004`，与 `ch5_6_6_4` 的实际演出对应。气泡图中的蓝衣呆毛人物为大师兄唐布衣，已与 `brother1` 原版立绘对照。
- 目录的 `name_source` 保留来源，`name_kind` 区分游戏名称（`game`）、原版剧情说明（`story`）、原版配置说明（`config`）及仅依据原图的画面说明（`visual`）。537 张均有可读标签；没有专名绑定证据的图使用画面说明，不声称已经找到官方专名。不收录原版完整脚本、台词或图片。
- `StoryMainUI.ShowPicture(string)`、`ShowItemPicture(string)` 与 `ShowBigPicture(string,int)` 调用相同的 `StoryPicture.Show`。大图的第二参 `color` 为 0 白底、1 黑底、2 透明；`cg kind=big` 必须传此参数，省略编辑字段时生成 0。`ShowMap(string,string)` / `ShowFamilyTree(string,string,float,float)` 为地图点位演出，`DisplayTitle(string)` 为本地化标题文本，不能当作图片地址。
- 本次实际从本机解码了普通插图、物品图和大图各一张；未启动游戏验证显示时序。自动用例检查图键映射、失败文件排除、缓存路径与大图参数。

2026-11-12 自定义普通图片与物品图：现场重读当前 `StoryMainUI.ShowPicture/HidePicture`、`ShowItemPicture/HideItemPicture`、`ShowBigPicture` 及 `StoryPicture.Show/Hide`。普通图与物品图在这两个 mainui 入口接入包内 image/item/martial 主图，克隆 `_picture` / `_itemPicture` 的当前场景实例，保留图框、淡入和原版移动，替换、隐藏与离场释放自有 Sprite/Texture；不注册虚构 Addressables 键、不改官方资源。事件图和大图同步支持物品／功法图标。修复自定义大图在原版拉伸锚点上设置 sizeDelta 导致超出图框的问题，改用居中固定锚点并按画布可见范围等比适配。Windows 隔离存档中完成 27 项定向实机检查及截图复核，覆盖自定义物品图／普通图、图标复用、原版物品图与普通图、替换后的资源释放、隐藏及舞台清理；不作为其它玩法或全部原版剧情的验收。

## 明确不支持

- 原版 Combat 的 `GameOver(bool)` 只提供胜负。Host 的限回合僵持使用自身的 `draw` 结果。Battle 的 `Timeout` 按当前关卡逻辑转成 FriendWin/EnemyWin。
- 动态创建 Battle 地图、NPC Prefab、模型、AI、武学动画或战斗机制。
- 把 `mission` 当 Mod Quest：它直接写 `MissionManagerData`，会污染原版任务命名空间。
- 把包哈希、水印或作者自报字段当官方认证。

## 验证等级

- **DECOMPILE VERIFIED**：本页表格和 JSON contract 中的签名、控制流与程序集哈希。
- **AUTO VERIFIED**：后续 Compiler/Editor/Host 单测和 Host 构建。
- **NOT VERIFIED IN GAME**：新增高层 Gameplay 节点在真实战斗、战役、商店中的交互与返回时序；实现后仍需实机验收。

## 2026-11-04 自定义人物气泡接口

本次重新读取本机 `Mortal.Story.dll` 中的 `StoryStageController`、`StoryCharacterController`、`CharacterMoodPanel` 和 `CharacterPortraitMood`。舞台 `_moodPrefab` 是原版角色 `SetupMood` 实例化的来源，自定义人物同样克隆该预制体到自己的 Holder。`CharacterMoodPanel.SetPosition(float,float)` 设置锚点偏移，`Show(string,float)` 选择 Mapping 和朝向，`Hide()` 关闭当前图标。实例随人物销毁，官方预制体保持原值。

预览提取读取本机 CharacterMoodPanel 映射、子物件 RectTransform，以及 AnimatorController 的无条件结束切换和 AnimationClip 精灵关键帧。单次动画保留末帧，带尾段循环的动画保留循环起点；序列帧补齐 Sprite 原有透明边距以保持定位。

单人气泡的 `offset_x`／`offset_y` 通过同一 `SetPosition` 接口叠加在官方 `StoryCharacterData.MoodPosition` 或用户人物百分比锚点上。官方位置仅在该人物有 Host 临时设置时恢复，用户人物偏移随体型缩放，离场和全场清除都会归零。

本轮 Windows 隔离试玩观察了自定义人物气泡偏移、转身镜像、位移跟随、压暗隐藏与恢复、换表情、单独隐藏、退场重登和全场清除。自定义立绘的尺寸改为读取舞台 Canvas 的本地 RectTransform 高度；复验换表情后保持体型，避免屏幕像素高度随分辨率改变造成重算差异。

### 2026-11-15 后台原生视频的独立存档路径

本次从已安装游戏的 `Mortal.Core.dll` 实时反编译核对 `Mortal.Core.SaveSystem`：私有 `GetUserFolder()`、`GetSaveDataFile(string)`、`GetLegendDataFile(int)`、`GetBackupDataFile(string)` 返回存档路径；备份直接组合 `Application.persistentDataPath/Backup`，不经过 `GetUserFolder()`。`Instance` getter 只查找已加载的 SaveSystem 实例；`LoadUniverseData()` 在缺少 Universe 时会写入默认全局数据，不能当作只读探测。

后台视频仅在 `--lom-video-worker <任务编号>` 专用进程中，在 Host Awake 的最前面给上述四个路径方法安装 prefix，统一返回本次任务的 `worker/profile` 内路径，并保留到进程退出。四个实际返回值验证通过后，才接受该任务的临时演出包请求；不加载用户的普通存档。独立桌面使用正常图形窗口和原有 `ScreenCapture` 取帧，不使用 `-batchmode`：本机该模式虽可推进剧情，但未产生可用的原生帧。正常 Host 未带专用参数时不启用这些路径补丁。

同日从本机 `UnityEngine.CoreModule.dll` 核对 `SystemInfo.supportsAsyncGPUReadback/IsFormatSupported`、`AsyncGPUReadback.RequestIntoNativeArray(ref NativeArray<byte>, Texture, int, TextureFormat, Action<AsyncGPUReadbackRequest>)`、`AsyncGPUReadbackRequest.done/hasError/WaitForCompletion`。取帧使用三份持久 NativeArray，完成后按帧序复制到三份固定托管缓冲，由单独线程写编码器；缓冲满时在同一帧等待，不推进未捕获的演出或音频。持久数组避免借用 `GetData` 数据跨帧失效；释放目标纹理前先等待本任务的读回结束。未支持异步读回的设备继续使用原有 `ReadPixels` 取帧。

### 2026-11-15 预览分辨率与人物容器坐标

实时读取本机 Story 场景及 `Fungus.PortraitController`、`Fungus.View`、`Fungus.CameraManager`、`UnityEngine.UI.CanvasScaler/Image`：共享 ViewSize 为 5.4，原版背景 SpriteRenderer 通过 BackCamera 的固定可视高度投影；人物 CanvasScaler 使用 Shrink，即 `max(W/1920,H/1080)`，36 个站位锚点为顶部居中，holder pivot 为底部居中。因此人物坐标应以画面顶部换算，不能对所有图层统一拉伸或居中 Cover。自定义背景通过 `StoryBackgroundLayer` 等比铺满背景相机可视区域。

本机 `Mortal.Story.CommonFlowchartController.Awake()` 把 `_shakeCamera.gameObject` 写入 `ShakeCamera`。Story 场景的该字段引用 BackCamera，common 的 shake 块用 `Fungus.ShakePosition` 驱动它。BackCamera 渲染第 0 层，StageCamera 渲染第 18 层。`StoryViewImage.Awake()` 读取同物体的 SpriteRenderer。`ViewFlowchartController.ShowView(string)` 在纯色切换时会停用这个物体。Host 在同一 View 父节点下创建独立 SpriteRenderer，沿用原版背景的相机层和排序，避免人物画布遮住特效。显式跨层排序需要把其他对象放在背景后面时，使用舞台 Image 并投影背景相机的位移。

`PortraitController.SetRectTransform` 复制实际槽尺寸，`CreatePortraitObject` 的 Image 拉满 holder 并 preserveAspect。BC1 槽为 1920×1920，BC2/BCB2 为 3500×1920，Talk 为 1920×1245，其余为 1920×1080。官方普通移动通过 stage.show 的 from 槽创建容器，移动只改变位置；并行独立位移保留既有容器，自定义人物移动结束后重新适配目标槽。预览在内存记录 holder 槽，F5 临时前置节点使用已有 show/move 恢复它；不新增作品字段。此处是本机接口与布局数据核对，不能替代对第三方截图所用工程和窗口状态的实机复现。

### 1.4.2 书页事件图

- 本次实时反编译确认 `Mortal.Story.StoryMainUI._picture` 为 `StoryPicture`，`ShowPicture(string)` 调用其 `Show`，加载 `pic_` 地址。`EventPictureRuntime` 克隆这个实例并禁用克隆的 `StoryPicture`，通过其 `_image` 设置原版或包内图片，使用 `preserveAspect` 适配左侧图框。克隆保留 `DialogUISizePosition`，清除时释放自己加载的 Sprite/Texture/Addressables handle。
- 自定义事件图的偏移通过克隆中 `StoryPicture._image` 的 `RectTransform` 锚点实现。游戏 1.0.6001.2 的左页图框为 400×588，`_image` 的父对象 `Mask` 以 `RectMask2D` 裁切。图框和题字仍由克隆书页负责布局。
- 原版 Story 场景的 `Picture/Mask/Image` 为左侧插图，`Picture/Text` 是右侧“事件”题字。仅在克隆中关闭题字的 `LeanLocalizedText` 后写入作者文字。可选下方文字复用 `saydialogs.narrative`，点击继续。原版书页 `pic_book_1` 仅从用户游戏提取到本地缓存。

### 2026-11-07 旧散装 MOD 格式与本机接口核对

旧格式依据 Binarizer `Plugin-DD2` 的 `Mortal` 分支，固定提交 `075e72253edb83212c132ef551b47e33d25009c6`。`Mods/<名称>/story/**/*.lua` 按文件 basename 取脚本编号，`CustomStory.csv` 为脚本、标题、作者三列，`StringTable.csv` 为完整本地化键与文字两列，同名键保留首项。资源包括 `Portraits/**/*.(png|jpg|gif)`、`Voice/**/*.mp3`、`DataTable/<SO类型>/<对象名>.json` 和 `LuaEquivalent/{Condition,Switch,Position}/**/*.lua`。旧 `SpriteConverter` 也可引用 MOD 根目录下其他相对图片路径。导入保持原目录只读，转换后的包内资源按 MOD 归属解析。[旧目录与资源加载源码](https://github.com/Binarizer/Plugin-DD2/blob/075e72253edb83212c132ef551b47e33d25009c6/ModSupport/Hooks/HookMods.cs)、[旧数据表与人物联动源码](https://github.com/Binarizer/Plugin-DD2/blob/075e72253edb83212c132ef551b47e33d25009c6/ModSupport/Hooks/HookDataTable.cs)

- 当前游戏的剧情立绘入口为 `CharacterPlaceholder.LoadCharacterAsset(string)`、`LoadCharacterPortrait(string,string)`、`GetPortrait(string,string)`，实际实例加载由 `StoryCharacterController.LoadPortrait/LoadPortraitSync/GetPortraitName` 和私有 `AddPortraitObject(Sprite)` 完成。人物编号来自 `StoryCharacterData.Id`，表情来自 `PortraitResourceList[].Mapping.Value`。旧文件名的 `人物_表情` 两段规则接入这些实例入口。切换舞台图像还需调用 `stage.show` 等舞台操作，`setcharacter` 设置发言人物。
- PNG/JPG 的同名 JSON 读取 `pivot`、`pixelsPerUnit`、`extrude`、`spriteType`，复用 `Sprite.Create` 对应参数。旧 GIF 加载使用默认 SpriteDesc，各帧 delay 按毫秒转换，每次 Unity Update 最多推进一帧并循环。Host 保留 Sprite 身份，替换其纹理像素供 Fungus 查找。旧 `normal` 头像联动对应当前 `PlayerAvatarPanel.OnEnable`、`SocialStatPanel.UpdateInfo`、`CombatCharacterStatusUI.Setup` 的 UI Image，按会话记录原值并在结束时恢复。
- 旧 `ext` 读取包括 `GetPlayerStat`、`GetEnemyTeamStat`、`GetRelationship`、`GetSkillLevel`、`GetBookLevel`、`GetDeveloped`、`GetDevelopLevel`、`GetFlag`、`GetCurrentTime`、`GetTimeValue`、`GetItemCount`，并保留旧生成器的 `GetDevelopd` 拼写。Host 在所属 `LuaEnvironment.Interpreter` 注册 `ext`。`LuaEquivalent` 分别接入当前 `CheckPointManager.Condition(string)`、`Switch(string)`、`Position(string)`，返回值依次为 bool、Int32、string。[旧扩展读取源码](https://github.com/Binarizer/Plugin-DD2/blob/075e72253edb83212c132ef551b47e33d25009c6/ModSupport/LuaExt.cs)
- 数据表运行时通过 `LegacyDataTableRuntime.Copy/RemapFields/SessionObject` 维护会话克隆及对象引用。此次反编译确认 `ReadStorySystem._dicStoryIndex` 是未序列化的运行态字典，`ExistKey` 直接访问该字典，`LuaManager.GetStoryText` 在解析本地化文字前先调用它。仅使用 `UnityEngine.Object.Instantiate` 克隆 SO 会遗漏这类状态，克隆需保留当时的托管集合与事件关系。`ReadStorySystem.Load(UniverseSave)` 重建已读字典，`SaveSystem.GetUniverseSaveData()` 只读反序列化文件，`LoadUniverseData()` 还涉及当前槽及缺档时写入，因此这些入口各有不同的生命周期含义。

本轮本机制样例已在游戏显示 GIF 来源的红色替换立绘与钱数 73。实际 Player.log 记录 `GameStat/Player_Money source=500 session=73 cloned=True source_unchanged=True`、`EXT 73`、`CONDITION true`、`SWITCH 2`、`POSITION Free`，确认这些查询与替换入口已执行。该轮首句对白曾因克隆后的已读字典为空而中断，后续状态复制修复已通过本轮旧 MOD 到 scope 样例的热重载及原值恢复实测，结果见下节。后续实机已观察 GIF 红绿帧、PNG/JPG 舞台切换、替换角色姓名与完整对白框，并由运行日志确认导入的 MP3 已转成 WAV 并进入 waveOut 播放。帧间隔以离线解码用例核对，未做人工计时或听觉验收。仅含资源／数据的附加包也通过正常原版＋MOD入口启动官方开篇，连续读取对白，本次日志运行异常为零。第三方实际旧 MOD 样本尚未取得，现有证据覆盖本机按上述公开格式自建的样例。

### 2026-11-07 F5 原版整章的继承角色与立绘

本次重新读取当前安装的 `CharacterPlaceholder`、`StoryCharacterController`、`Fungus.Character`、`PortraitController`、`PortraitState` 和 MoonSharp 转换器。`LoadCharacterAsset(string)` 在人物字典缺少该编号时创建实例，其 `Setup` 等待 `PortraitResourceList` 首项加载。`LoadCharacterPortrait(string,string)` 同步补充立绘资源。`GetPortraitName(string)` 会写入当前表情键，因此入口预载从结构化执行 AST 收集常量引用，再调用两个资源加载方法。

`ch5_6_8_3_4` 的 `original75` 只移动 `girl7_3`，沿用前章人物和当前立绘。Unity Player.log 曾记录“角色 Key girl7_3 不存在”。现场 IL 将第一次异常定位到 `CleanPortraitOptions` 的人物状态读取，预载人物后，第二次异常转到 `Show(PortraitOptions)` 将空立绘设为 `portraitImage` 后的访问。固定 F5 包在实际执行这个入场步骤时，仅对未指定立绘、尚未入场且当前立绘为空的人物，补入资源列表首张默认立绘。

`Character.Portraits` 的 C# 类型为 `List<Sprite>`。本机 MoonSharp 的 `ClrToScriptConversions.ObjectToDynValue` 将未注册为 userdata 的 `IList` 交给 `TableConversions.ConvertIListToTable`，后者按 `table[i + 1]` 写入。因此本轮实际 Lua 读取首张立绘使用 `Portraits[1]`。已直接加载游戏 DLL 中的 MoonSharp，执行当前 helper 并通过默认、显式立绘、已有立绘、已在舞台及空资源列表五个合成场景。相关编译回归共 14 项通过。

本轮 Windows 游戏实测已从另一 F5 样例热重载进入该章节，`original75` 正常登场并继续到 `original112` 的对白，观察到完整对白框、郁宝花、两名乞丐、实际房间背景及气泡。该次运行没有新增运行异常。另一次旧 MOD 样例切回 scope 样例，读数从 `source=500 session=73 source_unchanged=True` 恢复为 `source=500 session=500 cloned=False`，官方立绘和姓名同时恢复。


## 2026-11-14 同时震动、旁白高亮与配音等待

重新只读反编译当前安装的 `release_1.0.6001.0`：`FlowchartPlaceholder.common` 的 `shock` 块使用 `Fungus.ShakePosition.DoTween()`，它读取 `_amount: Vector3Data`、`axis`、`isLocal` 及继承的 `easeType`／`loopType`，调用 `Fungus.iTween.ShakePosition(GameObject, Hashtable)`。组内官方人物改用自己的 `Character.State.holder` 与具名 iTween；`iTween.StopByName(GameObject,string)` 只取消该实例，不改写 common 流图变量或官方资产。单独的历史震动输出仍可识别，重新导出使用当前实现。

旁白高亮沿用 `Fungus.Stage.GetActiveStage()`、`Stage.CharactersOnStage`、`CharacterPlaceholder.Get(string)` 及已有 `SetDimmed`／RGB 补间入口，只覆盖本句的可见人物明暗；结束恢复先前状态，不修改作者的 manual／until_dialogue／auto 策略。

`Fungus.Writer.ProcessTokens(List<TextTagToken>,bool,Action)` 中，`{x}` 的 `Exit` 与 `waitForInput=false` 的自然结束会绕过普通等待输入；当前 Lua 的 `say` 不开启原生 `waitForVO`。Host 仅在自定义语音仍播放时，在这些终点插入 `WaitForVoiceOver`，通过 `Writer.DoWaitVO()` 延长到实际音频结束，保留 inputFlag／exitFlag／instantComplete 的主动跳过。未配音句不改 tokens。

官方 `LuaManager.PlaySound(string)` 经 `SoundManager.PlaySound(string)` 每次调用 `AkSoundEngine.PostEvent(string,GameObject)`；原生 `GetPlayingIDsFromGameObject(GameObject,ref uint,uint[])` 可观察事件 ID，并不证明物理可听声部。隔离测试中同名 `Cymbal_001` 以 0／0.15／0.3 秒启动，观测到三个独立且同时活跃的事件；没有改动 Wwise 资产、声部上限或虚拟化设置。另有生成 Lua 的双人震动、旁白恢复、同一自定义声音叠加和真实 Writer 路径测试，总计 118 项断言通过，演出期间无已记录游戏错误。

## 2026-11-16 本地化空刷新与 MOD 台词注册

本次实时只读核对安装游戏 `LeanLocalization.dll` 的 `Lean.Localization.LeanLocalization.UpdateTranslations(bool forceUpdate = true)`、`Update()`、`RegisterTranslation(string)` 与私有静态字段 `pendingUpdates: bool`。`Update()` 每帧调用 `UpdateTranslations(false)`；后者在 `!pendingUpdates && !forceUpdate` 时直接返回，不清理翻译。真实刷新先将 `pendingUpdates` 置 false，再清除／重建 `CurrentTranslations`，最后触发 `OnLocalizationChanged`。`CurrentLanguage` setter 在语言改变后调用 `UpdateTranslations(true)`；本轮 focused 测试在无 Lean 实例时实际调用该 setter，不触发 `PlayerPrefs` 写入。Host Prefix 在入口捕获 `forceUpdate || pendingUpdates`，使用已安装 Harmony 的 `AccessTools.StaticFieldRefAccess<bool>(FieldInfo)` 缓存直接字段 getter，避免每帧反射装箱（本机 Unity Mono 的 `System.Reflection.Emit.DynamicMethod` 为不可用 stub，不直接使用它）；Postfix 仅对真实刷新恢复台词，显式 `ReadTextRegistry.Apply()` 仍完整写回。

包内 `Texts/LocalizedTexts` 只在 ModLoader 读取时构造，运行时热重载以 `ReloadMods → ReadTextRegistry.Rebuild` 换入新包；合并次序和 `Story/` 前缀可在 Rebuild／StoryLocale 改变时重建。`LeanTranslation` 对象不缓存，`CustomGameplayRuntime` 的独立动态文本仍在每次显式 Apply 中重写；不改变包的先加载者优先规则。
## 2026-11-16 游戏内 MOD 工坊样式

实时只读核对当前安装 `UnityEngine.IMGUIModule.dll` 的 `GUI.Window`、`GUI.matrix`、`GUIUtility.ScaleAroundPivot(Vector2,Vector2)` 及 `GUIStyle` 的字体、边距、边框与状态背景；当前 `UnityEngine.TextRenderingModule.dll` 提供 `Font.CreateDynamicFontFromOSFont(string[],int)`。Host 克隆自己的 GUISkin，创建自己的动态字体与小纹理，退出时销毁；不修改游戏皮肤、字体资产和剧情文本的字号。窗口用统一逻辑坐标随分辨率缩放，退出绘制后恢复原 GUI.skin／matrix。菜单遮挡沿用已有的独立透明 UGUI 射线接收层，菜单打开时覆盖画面，关闭后撤去。任务列表只绘制可见行，原版事件数据、选中日期和跳转调用保持原契约。

## 2026-11-28 全场人物明暗

全场人物明暗使用 `Fungus.Stage.GetActiveStage()` 和 `Stage.CharactersOnStage` 枚举当前已登场人物。现场读取 `Mortal.Story.CharacterPlaceholder.LoadCharacterAsset` 与 `Mortal.Core.StoryCharacterData.Id`，确认 `StoryCharacterController.Data.Id` 与登记人物时的键一致。原版人物沿用 `StoryStageController.SetDimmed(Character, bool)`，其中压暗时会隐藏气泡。自定义人物沿用 Host 的可见立绘快照与明暗补间。

本机 `Fungus.SayDialog.SetCharacter(Character)` 在有发言人物时按 `Stage.DimPortraits` 设置舞台上其他人物的明暗。Host 在同一入口更新自定义立绘；自定义人物发言走 Host 自己的发言入口，沿用这一舞台规则，也保留作者固定的亮暗和现有的聚焦顺序。

## 2026-11-28 决斗回合对白与结算

旧版在 `Mortal.Combat.CombatManager.StartAction(CombatActionResult)` 协程内完成死亡判定和回合结束效果，再调用 `CombatRound.NextRound()` 和 `StartRound()`。Host 在递增前读取 `CurrentRounds`，使用 `CombatActionController.Say(string)` 播放该回合的对白。该入口调用原版 `CombatDialogUI.Say`、`WaitNextInput()` 和 `Hide()`。双方存活且到达设定的结束回合时走 `GameOver(true)`。初始化回合、普通胜负和未配置回合对白的决斗沿用原版入口。

Steam Build 27203622 的 `CombatManager.StartAction(CombatActionResult)` 和 `IdleRound()` 都调用 `ResolveRoundEnd(int, float)`。本机该协程的 `MoveNext` 在死亡分支和回合结束效果之后，依次读取 `_round`、调用 `CombatRound.NextRound()`、调用 `CombatManager.StartRound()`。Host 按这段 IL 选择一个回合结束协程。新版使用 `ResolveRoundEnd`，旧版回退到包含同一序列的 `StartAction`。

Steam Build 27232455 复核了上述回合结算序列。`CombatEventConditionRound.Check(CombatManager)` 以 `CurrentRounds` 判定条件，关卡事件的 `CombatEventActionLoadScene.Action(CombatManager)` 可直接调用 `LoadNextScene()` 或 `LoadNewScene(string)`。本机多个原版决斗事件将回合数条件与直接转场动作配对。`GameOver(bool)` 的 `WinResult` 和 `LoseResult` 各只有一组，`ApplyConditionResult()` 另外应用条件旗标。作品配置 `draw` 后，Host 在双方存活且限回合对白结束时先记录僵持、还原本场主角数值，再调用原版 `CombatManager.LoadNextScene()`。
## 议题面板

安装游戏的 `Fungus.MenuDialog.AddOption` 与 `Mortal.Core.CustomMenuDialog.AddOption/UpdateOptions` 管理选项和回调。`BreakOptionButton.UpdateContent` 读取四段议题值，并按行动次数、个人贡献度决定能否选择。Host 通过原版 `choose` 等待选择，保留原版分支编号。自定义议题选中后使用 `PlayerStatManagerData.Stats.Add` 扣点。

原版章节中的顺序沿用 `LuaManager.SetNextScript/Init`。议题面板标题沿用场景组件的 `LeanLocalizedBehaviour.TranslationName`，面板关闭后恢复原来的键。

面板背景沿用 `StoryViewImage.LoadAsset` 使用的官方 View 地址，人物从 `StoryCharacterConfig.Get` 与 `StoryCharacterData.PortraitResourceList` 取得表情资源。临时图层挂在 `Fungus.Stage.PortraitCanvas`，替换人物时暂时隐藏已登场立绘，`CustomMenuDialog.OnDisable` 时归还显示状态和资源。

## 2026-12-01 决斗第三人和原版支援

本机 `CombatManager.LoadCombatLevelAsset()` 将 `CombatLevel.PlayerTalking` 传入 `CombatStatController.SetTalkingDialog(CombatTalkingDialog)`。`CreateTalking()` 先复制 NormalTalk，按 Karma 加入 GoodTalk 或 BadTalk。`TalkActionHandle` 优先使用连续嘴攻提供的台词，否则调用 `GetTalkingDialog()` 后由攻击者 `Say`。列表为空时返回空串。已核对本机 397 个原版关卡中 389 个使用 `Player_台詞_通用`，其余使用特定剧情台词。自定义决斗每场只克隆通用表，保留独立的对手空表，禁用原版 TalkingEvent。

本机 `CombatDialogItem.Action(CombatManager)` 将双方第三人的对白交给 `CombatManager.FriendSay(string,string,Sprite)` 和 `EnemySay(string,string,Sprite)`。两者调用各自的 `CombatDialogUI.Say`，等待 `WaitNextInput()` 后隐藏对白框。Host 复用这两个入口，官方人物姓名使用 `StoryCharacterData.NameKey` 确认的 `Character/<ID>`。

原版决斗头像来自已加载的 `CombatEventActionDialog._dialogs`。对白项的 `_characterKey.Value` 是人物 ID，`_characterImage` 是原版作者为该对白指定的 Sprite。Host 在一次决斗中复用能按人物 ID 唯一确定的第三人头像。有多个原版头像或没有可确定的头像时，沿用 `PortraitResourceList` 的默认立绘。原版对白项和 Sprite 均为只读引用。

`CombatStateEffectDatabase.GetByKey(string)` 读取当前决斗使用的效果，`CombatStateEffectScriptable.StateType` 为 `Support` 时才作为原版支援处理。编辑器目录来源为安装游戏中该数据库的 196 个唯一支援键。Host 调用 `CombatActionController.AddStateEffect(string,int)` 使用原版效果、图标和触发逻辑。

## 2026-12-15 决斗初始状态

用安装版 `Mortal.Combat.dll` 的 `CombatActionController`、`CombatStateEffectDatabase` 和 `CombatStateType` 核对。原版 `IEnumerator InitSkill()` 按天赋优先级调用 `IEnumerator AddStateEffect(string key, int addRounds)`。后者从数据库按键取定义，为当前角色创建状态实例，再交给原版 `AddEffect` 检查条件和生效。Host 在原迭代器完成后、援助之前调用相同入口，额外回合为 0。`bool ExistEffect(string key)` 只检查当前角色已有的状态，避免对天赋产生的同键状态重复施加。原版效果定义不改写。

`sharedassets6.assets` 中 `CombatStateEffectDatabase._items` 按数据库顺序取每个键的首项。将 `Buff` 和 `Debuff` 的 617 个唯一键及显示名收录在 `data/ref/combat_effects.json`。排除 `Support`，开战前用实际数据库检查类型与效果单元。

## 2026-12-01 对白文字显示速度

本机 `Fungus.SayDialog.GetSayDialog()` 取得活动对白框，`GetWriter()` 从同一物体取 Writer。原版 `Writer.Write(...)` 将台词分词后交给 `ProcessTokens(List<TextTagToken>,bool,Action)`。该方法每句从 `writingSpeed` 初始化当前速度，并处理 `TokenType.SpeedStart`。Host 在选定 Writer 开始本句时插入此 token，以字/秒传入数值。`CharacterSayDialog.DoSay` 在此之前调用 `TextLineSpacingConfig.CheckTextSize(string)` 按原字符串长度选择行距，因此速度只传给 Writer，台词和本地化键沿用原入口。

## 2026-12-01 连续对白

本机 `Lua/fungus` 的 `M.say` 将 `sayoptions.waitforinput` 和 `fadewhendone` 传给 `SayDialog.DoSay`，用 `M.runwait` 等协程结束。仅在勾选的句子将两项设为 false。`Writer.Write` 因而省略最后追加的输入停顿，`ProcessTokens` 在原文字播放结束后完成协程。Host 只在这一次 Writer 开始时跳过自定义配音的自动等候，作用完成后恢复上一组 `sayoptions`。

`Fungus.Writer.ProcessTokens` 在文字分段处理完后执行尾部的 `TokenType.Wait`，由 `DoWait` 使用原版计时与输入逻辑。勾选自动接续且填写停留时，Host 在本句尾部加入这个 token。普通对白的自动播放仍走 `Writer.DoWaitForInput` 和 `DialogInput.SetNextLineFlag`，在 `Writer.HasWordsRemaining` 为 false 的输入等待中使用指定秒数，保留语音结束条件。

## 2026-12-06 传奇记录与汗青书左图

本机 `Mortal.Story.StatModifyManager.AddStory(string)` 将未出现的键追加到 `Mortal.Core.PlayerStatManagerData.StoryKeyList`。`PlayerStatManagerData.StorySave(LegendSave)` 按列表顺序复制到 `LegendSave.Story`。普通存档也保存并加载这些 `StorySave.Key`。

`LegendInfoPanel.OnPanelOpen()` 读取本局的剧情键。`LegendStoryPanel.Open(LegendSave)` 和 `LibraryPanel.PrintLegendStory()` 读取选中档位的剧情键。三者都用 `LeanLocalizationResolver.GetString("LegendInfo/" + key)` 取正文。Host 只在这个解析入口识别带 MOD 前缀的正文快照。

`EndGamePanel.Open(string)` 先按结局键查原版收藏条目，再显示 `_picImage`、标题和描述。确认后，`_saveLibrary` 控制原版保存传奇界面。MOD 自定义结局沿用独立结局键，已有自定义传奇正文时启用保存槽流程。`SaveSystem.SaveLegendData(int, string)` 写入传奇档位。Host 保护原版档位，并通过 `LibraryPanel.OnLegendSlotClickHandler(int)` 补上自定义结局快照的标题供玩家选择。

Steam Build 27203622 的 `EndGamePanel.OnSaveLegendPanelOpen()` 改由 `LegendSlotPager.OpenAtFirstEmptySlot()` 刷新存档页。`LegendSlotPager.SetPage(int, bool)` 复用存档按钮，`SaveLegendSlotPanel.SetSlot(int)` 更换绝对档位后调用 `Setup()`。Host 在刷新前还原按钮可用状态，刷新后按当前档位重新保护原版存档。使用旧版 `_saveSlots` 的面板仍在打开时刷新。

## 2026-12-07 对白与旁白的立绘表情

本机 `Fungus.PortraitState.portrait` 读取当前人物的 `portraitImage.sprite`，`PortraitController.ShowPortrait(Character, string)` 接收 Sprite 名称并使用人物当前站位。留空对白直接由当前 Sprite 组织 `setcharacter` 的参数；首次发言未登场时使用 `StoryCharacterController.Setup` 已加载的首张 Sprite，通过原版 `ShowPortrait` 登场。旁白指定表情时复用 Host 的 `CharacterPresentation.PortraitTransition`，经 `CharacterPlaceholder.LoadCharacterPortrait`、`GetPortrait` 和 `PortraitState.SetPortraitImageBySprite` 更新当前舞台实例。自定义人物沿用 Host 已有的立绘状态与发言入口。

## 2026-12-07 连续独白遮罩

本机 `Mortal.Story.StoryThinkMask.Show(bool)` 直接将 `CanvasGroup.alpha` 设为 1 或 0，`SetLastPosition()` 将遮罩置为最后的同级元素。`Mortal.Story.SayDialogPlaceholder.think` 单独选取独白对白框。生成的 Lua 沿用这两个遮罩入口，跨独白保留自动遮罩，并由手动遮罩步骤接管显隐。

## 2026-12-09 特效旋转、自动对白收框与结局插图

`Mortal.Story.StoryEffectsController.SetupEffect` 以保持世界变换的方式实例化特效。实机复现了 `Blade_001` 等朝相机或世界轴对齐的普通 Billboard 即使发射器已转 90°，仍按原角度绘制。Host 绕舞台世界 Z 轴转动实例，同时通过 `ParticleSystem.MainModule.startRotation/startRotationZ` 给这些 Billboard 叠加画面角度，保留原有常量范围和曲线。复用时通过 `GetParticles/SetParticles` 同步存活粒子的角度。拉伸 Billboard 继续随原版发射方向旋转。

`Fungus.SayDialog.DoSay` 先保存本句的淡出选项，再启动 `Writer.Write`。Host 消费自动接续设置时启用当前实例的 `SayDialog.FadeWhenDone`。`UpdateAlpha` 在 Writer 写字和执行句末停留期间保持对白框可见，在 Writer 空闲后按原版时序淡出。已导出的自动接续调用同样生效。

`Mortal.Core.EndGamePanel.Open` 的图槽 `_picImage` 以左上为轴心，`UnityEngine.UI.Image` 等比适配时用该轴心分配留白。显示 MOD 插图期间把轴心移到图槽中心，经 `RectTransform.offsetMin/offsetMax` 保持原版遮罩范围。面板结束时恢复轴心、原 Sprite 和适配设置。

## 2026-12-09 原版指令节点

本机剧情场景中，`Fungus.LuaBindings.AddBindings` 将 `topmaskgradient` 绑定到 `Mortal.Core.CommonPanel`。节点调用 `CommonPanel.Show(bool)`，显示时原版执行 0.75 秒淡入，关闭时停用该面板对象。

屏幕闪光沿用 `flowcharts.common` 的 `flash` 块。原版从 `FlashName` 选择 `Fungus.SetAnimBool` 的动画参数，并用 `FlashDuration` 作为 `Fungus.Wait` 的秒数。节点先设置两个变量，再执行该块。

## 2026-12-15 画外音与条件援助

定向核对安装版 `Fungus.SayDialog.SetCharacter(Character)`，非空角色会调用 `SetCharacterName(string, Color)` 刷新名字和颜色，空角色清空名字。`Mortal.Core.CharacterSayDialog.SetCharacterName(string, Color)` 同时刷新称号。画外音保留旧 Lua 的收尾回调，不在淡出时写回 narrative 的名字。下一句通过原有 setcharacter 路径接管。

`Mortal.Combat.CombatStateEffectParameter.Source/Target` 对应持有者和对手。`CombatActionController.Stat` 返回 `CombatStatController`，其 `CurrentHealthPct` 已是 0～100 标度。援助在原有触发时机读取该值及 `CombatManager.CurrentRounds`，按触发前快照判断，状态使用同一 `AddStateEffect(string,int)` 入口。

## 2026-12-19 普通选项的条件解锁

核对安装版 `Mortal.Story.LuaManager.GetStatData(string,int)`，使用 `lover` 和正号 1 读取当前心系编号。普通菜单沿用 Fungus 的 `choose` 和 `choosetimer`。菜单文字以 ASCII `~` 开头时，原版去掉该前缀并调用 `Fungus.MenuDialog.AddOption(string,bool,LuaEnvironment,Closure)`，将第二个参数设为 false。按钮保留原序号，选中其他项仍返回其原始序号。只在生成的普通选项文字上按判定结果加前缀，议题面板、原版资源和存档数据均不改动。

视频自动选择也使用这个序号。核对安装版 `Mortal.Core.CustomMenuDialog.AddOption(string,bool,LuaEnvironment,Closure)` 与 `Fungus.MenuDialog` 的普通选项实现，锁定项在 `CachedButtons` 中仍占原槽位。录制时先检查按钮的 `gameObject.activeInHierarchy` 和 `interactable`。预设项带解锁条件且当前不可选时，按原顺序取首个可用按钮，调用其 `onClick` 前记下本次槽位。普通试玩保留玩家选择。

### 咖啡伴侣冲突提示

所有适配器通过 `CoffeeConflictReview.Register` 登记核对过的咖啡伴侣程序集版本和补丁检查方法。共享后置检查仅处理 `LOMAssistant.ConflictDetector.Intrudes(Patches, string, string)` 已判定为冲突的项目。每个适配器须限定所属插件并检查当前补丁，确认已协调后返回日志内容。无法确认时返回 null，检查异常、未知插件和版本不符时保留原判定。新增适配需要同时验证已协调项和同一方法上的未知冲突。

在 Windows 上将 `$game` 指向带 BepInEx 的隔离副本，运行以下命令验证多个适配器共用同一个 Harmony 后置检查。测试用本地替身模拟咖啡伴侣的判定。实机对照时，在加入冲突测试插件的副本上为 `Test-Startup.ps1` 同时传入 `-RequireCoffeeCoordination` 和 `-ExpectedConflictOwner <测试插件的 Harmony ID>`。

```powershell
dotnet build runtime/MortalModHost/test/CoffeeConflictReview -c Release "-p:GameDir=$game"
& ./runtime/MortalModHost/test/CoffeeConflictReview/bin/Release/net48/CoffeeConflictReview.exe
```

### HRS 1.3.2 与咖啡伴侣 3.10.0 的重叠入口

对安装版 release_1.0.6001.5 的受影响类型逐一用 ilspycmd -t 核实，并用隔离游戏副本的 Harmony 注册信息复核。Mortal.Combat.CombatActionController.ModifyHealth(int) 和 CombatManager.DisplayHealth(int, CombatActionController) 返回 IEnumerator，Mortal.Battle.BallWeapon.OnAttack()、Mortal.Core.SaveSystem.AutoSaveBattleData()、Mortal.Story.LuaManager.ChangeScene(string,string,string) 返回 void。HrsCoffeeCompatibility 在插件加载完毕后仅将已存在且匹配的 HRS 普通优先级前缀改为 High，保留咖啡伴侣图鉴的 First 存档保护，保留各自原有生效条件。Mortal.Core.TitleManager.DisplayPartner() 返回 void，SaveSystem.Instance.TitlePartner 为 int。当 HRS 选择 825 时，跳过咖啡伴侣附加的全员布局回调。仅对咖啡伴侣 3.10.0 已匹配并完成协调的六组补丁，将冲突提示改为逐项信息日志。未匹配的冲突仍由咖啡伴侣原样报告。

### 4.17 决斗表和剧情图片

本机 Mortal.Combat 的 CombatManager.Awake 初始化实例，Start 通过序列化字段 _levelConfig 调用 CombatLevelConfig.Get(string) 读取带 CL_ 前缀的关卡。LegacyDataTableRuntime 使用已有 sceneLoaded 回调，仅在关卡配置已载入时构建决斗表副本。实测在 Combat 场景可从管理器的配置查到 CL_HHG_wolf_01 和 CL_HHG_pirate_01。Mortal.Story.StoryMainUI.ShowPicture(string) 与 ShowBigPicture(string,int) 沿用现有前缀，仅在当前作品有对应 Picture/pic_<key>.png 时转给用户图片渲染器。

HRS.StoryPatch.PatchApplier 的 Parse(string) 和 Apply(string, List<Op>) 按原始章节名处理补丁。4.17 采用 MOD_ 注册名，因此仅在两包齐备、47 份补丁集合校验成功后对固定脚本副本重定位并应用一次。按文本行出现次数定位的指令需随版本复核。

### 自定义开发项目与普通音效淡出

复核 `Mortal.Core.UpgradeItemData.GetCurrentEvolutionItems()` 从原有演化条目构造本次选择列表。用户项目的 `enabled` 只控制 Host 的 `DevelopmentProjects.Append` 是否追加候选。当前装备的项目即使隐藏也保留回到基础原型的入口。解锁、进度、存读档与扩展回调均不读取显示开关。

用本机 Managed 的受影响类型复核。Mortal.Core.PlayerStatManagerData.GetUpgradeItemByKey(string) 依次查询 _weaponUpgradeItems 与 _poisonUpgradeItems，UpgradeItemCollectionData.Get(string) 返回匹配条目。UpgradeItemData.GetCurrentEvolutionItems() 提供下一层的 UpgradeDevelopItem 列表，DevelopPanel.CanDevelop() 检查 CheckConditions、RequiredLevel 和 NextItem.RequiredSectLevel。Host 按作品与项目键克隆 UpgradeItemData，保留效果、图标和等级数，改写副本 _key、_costMoney、_requiredSectlevel 与各级 _levelPoints。只给结果列表副本追加指向已解锁项目的选项。PlayerStatManagerData.Save(GameSave) 按 WeaponUpgradeItem 和 PoisonUpgradeItem 分类保存，Load(GameSave) 先 ResetData 再调用 UpgradeItemCollectionData.Set(string,int,int,bool)，恢复时先重建副本再沿用原 Setup。

Mortal.Story.LuaManager.PlaySound(string) 从 _soundData.GetKey(name) 取键。Mortal.Core.SoundManager.PlaySound(string) 在单例 gameObject 上提交 Sound_ 加键名。AK.Wwise.Unity.API 的 AkSoundEngine.PostEvent(string,GameObject) 返回 uint 播放实例号，GetEventIDFromPlayingID(uint) 查询活动实例，StopPlayingID(uint,int) 按毫秒结束。仅跟踪 MOD 剧情的一次性音效。自定义 PCM 音效通过各自播放器独立改变音量。

## 2026-12-25 开发项目、心情面板和原版战斗自动档

使用本机 release_1.0.6001.5 逐类型核实。以下只记录入口和行为。

- Mortal.Core.UpgradeItemData.Upgrade(int) 成功时先增级、清除当前点数、调用 UpgradeItemLevel.ModifyFlag()，再返回 true。UpdateStatus() 按 _resetWhenMaxLevel 重置。Setup(int,int,bool) 用于读档，不触发升级。独立项目用 CreateInstance 初始化等级和空的原生引用数组，原型项目仅修改克隆。新等级使用自己的 _levelPoints 和空 _flagModify、_talents。PlayerStatData.Add(GameStatType,int) 按 GameStat 的上下限增减。表单 54 个属性编号已与当前 GameStatType 的 StringValue 对照。
- Mortal.Core.DevelopPanel.CanDevelop() 查询 UpgradeDevelopItem.CheckConditions()、RequiredLevel 与 NextItem.RequiredSectLevel。原版 RequiredLevel 在已开发时返回 0，故只对本包独立对象返回自定义门槛。DevelopCurrentItem() 实际从旧项目 GetTotalReturnCostPoints()/GetTotalReturnCostMoney() 读取返还值，然后 ResetDevelop、SetCurrentUpgradeItem 和 Init。点数比例据此仅覆盖旧项目的 GetTotalReturnCostPoints()，不改变原版银两算法。
- PlayerStatManagerData.Load(GameSave) 经 UpgradeItemCollectionData.Set(string,int,int,bool) 恢复项目。先重建独立实例，再在 Load 结束后通知插件。PlayerStatManagerData.SetCurrentUpgradeItem(UpgradeItemType,string) 会在初始化新项目之前触发。Mortal.Story.StoryMainUI.DisplayMessageText(string) 交给 Mortal.Core.GameMessagePanel.DisplayMessage(string) 实例化提示。
- Mortal.Story.StoryStageController.SetDimmed(Fungus.Character,bool) 压暗时隐藏面板，恢复亮度时不调用 ShowMood。Show(Fungus.PortraitOptions) 的非零淡入或位移分支也会隐藏面板。CharacterMoodPanel.OnEnable() 会清空左右图标。仅对 MOD 演出在恢复焦点、过渡完成或面板重新启用后重新匹配，沿用 StoryCharacterController.ShowMood()、当前表情和原有手动覆盖。
- SaveSystem.AutoSaveBattleData() 写入 auto_battle，GetAutoSaveData(string) 提供带来源手动槽的 AutoGameSave。AutoLoadGameData(string) 直接使用 GameSave 进入读档流程。PR #123 在任何槽位和场景变化前验证自动档，保留 MOD 战斗、损坏记录和来源槽检查。
