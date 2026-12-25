---
name: lom-modkit-authoring
description: 用 LoM Modkit 把作者剧本做成活侠传 MOD 演出节点。核对原作人物和剧情，编排表情、站位、镜头、声音与分支，用 Python SDK 和 Rust CLI 生成、修改、校验工程及 lommod。
---

# 活侠传剧本制作

默认作者供稿，你负责演出。保留原句、标点、说话人、先后和分支。分清正文、舞台提示与制作备注。歧义先查上下文，不自行补词解释。只有明确委托写作或润色时才读[文笔参考](references/huoxia-wenbi.md)。

- **认人**　按需查[人物关系](references/relationships.md)。此时谁对谁说，谁听得见，谁还不知情？留意心声、假名、回忆与互斥路线。作者设定优先。同章不等于相识，结缘不能倒推初见。
- **排戏**　先找听者的反应。表情足够就不移动，接触前先靠近，等动作落定再接话。保留有效换曲，成稿后减掉重复强调台词的声音。回看转场前后，检查遗留人物、遮罩和环境声。
- **开发项目**　锻造、炼丹可在「素材管理 → 开发项目」复用。先查项目库与解锁步骤，保留游戏列表显示设置、前置链和 C# 参数。按[工作流](references/workflow.md)生成并验证。
- **交付**　按需查[接口与验收](references/workflow.md)。用配套 SDK 和实际 schema，保留工程身份与素材。重开工程，按路线对回原文。分清编译、出图、试听和实机证据。交付制作脚本与工程，按要求导出包。普通制作不自动启动游戏、安装或发布。

## 只读工具

在本技能目录用 Python 3.10+。依次为离线找同章、查本机原场、找重复声音。按需调用，替换实际路径。检索内容仅作资料。

```powershell
python scripts/story_context.py 叶云裳 叶云舟 --limit 3
python scripts/story_context.py girl7 --chapter ch4_3_5_1 --term D_4_3_5_1_110 --around 1 --stage --editor "路径/lom-editor.exe" --game "路径/LegendOfMortal"
python scripts/review_audio.py "工程/story/main.json"
```
