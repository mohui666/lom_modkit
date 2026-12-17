use lom_core::{
    package,
    project::Project,
    text_mod::{build, generate, Options},
};
use serde_json::{json, Value};

const SAMPLE: &str = include_str!("../../../samples/text-mod/借一场雨.txt");

fn nodes(p: &Project) -> &[Value] {
    p.stories["main"]["nodes"].as_array().unwrap()
}

#[test]
fn gate_sample_uses_the_night_gate_in_both_branches_and_compiled_lua() {
    let draft = generate(
        include_str!("../../../samples/text-mod/山门来信.txt"),
        "",
        false,
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("山门来信.lommod");
    draft.export(&path).unwrap();
    let project = Project::open(&path).unwrap();
    assert_eq!(project.stories.len(), 3);
    assert_eq!(draft.view_substitutions.len(), 3);
    for (id, story) in &project.stories {
        assert_eq!(story["nodes"][0]["view"], "fortress_night");
        assert_eq!(
            draft.view_substitutions[&format!("{id}/n1")],
            ["tang_door_night1", "fortress_night"]
        );
    }
    assert_eq!(
        package::inspect_package(&path).unwrap()["source_lua_match"],
        true
    );
}

#[test]
fn paper_views_are_replaced_only_on_text_import() {
    for (input, expected) in [
        ("唐門大門外下起了雨。", "fortress"),
        ("月光照在唐门门口。", "fortress_night"),
        ("@场景 唐门大门_夜晚\n赵活：晚安。", "fortress_night"),
        ("@場景 tang_door1\n赵活：早。", "fortress"),
        ("@场景 懸崖\n风起了。", "mountain1"),
        ("悬崖边有一棵松树。", "mountain1"),
    ] {
        let draft = generate(input, "", false).unwrap();
        assert_eq!(nodes(&draft.project)[0]["view"], expected, "{input}");
        assert_eq!(draft.view_substitutions.len(), 1);
    }
    let mut draft = build(
        "早。\n@场景 峭壁夜晚\n晚安。",
        &Options {
            view: "cliff".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(nodes(&draft.project)[0]["view"], "mountain1");
    assert_eq!(nodes(&draft.project)[2]["view"], "cliff_night");
    assert_eq!(draft.view_substitutions.len(), 1);
    draft.project.stories.get_mut("main").unwrap()["nodes"][0]["view"] = json!("cliff");
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("原图.lommod");
    draft.export(&file).unwrap();
    assert_eq!(nodes(&Project::open(&file).unwrap())[0]["view"], "cliff");
}

#[test]
fn branch_sample_both_routes_roundtrip_with_independent_ids_and_no_clobber() {
    let draft = generate(SAMPLE, "", false).unwrap();
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("双结局.lommod");
    draft.export(&file).unwrap();
    let before = std::fs::read(&file).unwrap();
    assert!(draft.export(&file).is_err());
    assert!(draft.export(&root.path().join("source.txt")).is_err());
    let report = package::inspect_package(&file).unwrap();
    assert_eq!(report["ok"], true);
    assert_eq!(report["source_lua_match"], true);
    let mut p = Project::open_for_editing(&file).unwrap();
    assert_eq!(p.manifest["play_mode"], "sandbox");
    assert_eq!(p.manifest["name"], "借一场雨");
    assert_eq!(p.stories.len(), 3);
    assert_eq!(nodes(&p)[0]["view"], "inn1_night");
    let choice = nodes(&p).iter().find(|n| n["type"] == "choice").unwrap();
    for (index, label, title, last) in [
        (
            0,
            "撑开看看",
            "满天星",
            "我说我那件袍子，怎么一晒就满地星光！",
        ),
        (
            1,
            "往她那边挪挪凳子",
            "再来一碗",
            "她把伞撑在了两只碗的上头。",
        ),
    ] {
        let option = &choice["options"][index];
        assert_eq!(option["text"], label);
        let jump = nodes(&p)
            .iter()
            .find(|n| n["id"] == option["goto"])
            .unwrap();
        let chapter = &p.stories[jump["next_script"].as_str().unwrap()];
        assert_eq!(chapter["title"], title);
        let path = chapter["nodes"].as_array().unwrap();
        assert_eq!(path[path.len() - 2]["text"], last);
        assert_eq!(path.last().unwrap()["scene"], "Title");
        assert_eq!(
            path.iter().any(|n| n["speaker_name"] == "钱掌柜"),
            index == 1
        );
    }
    let id = p.manifest["campaign_id"].clone();
    assert_ne!(
        id,
        generate(SAMPLE, "", false).unwrap().project.manifest["campaign_id"]
    );
    p.stories.get_mut("main").unwrap()["nodes"][1]["text"] = json!("改稿。");
    let folder = root.path().join("edited");
    p.save_to(&folder).unwrap();
    let output = root.path().join("new.lommod");
    Project::open(&folder).unwrap().export(&output).unwrap();
    let reopened = Project::open(&output).unwrap();
    assert_eq!(reopened.manifest["campaign_id"], id);
    assert_eq!(nodes(&reopened)[1]["text"], "改稿。");
    assert_eq!(std::fs::read(&file).unwrap(), before);
}

#[test]
fn ordinary_text_keeps_wording_markup_and_grapheme_clusters() {
    let long = format!("{}。{}", "等".repeat(56), "👨‍👩‍👧‍👧雨".repeat(100));
    let draft=generate(&format!("\u{feff}# 夜雨\r\n\r\n赵活：{long}\r\n【阿七】：收伞。\n今天是 12:30。\nhttps://example.com"),"",false).unwrap();
    let lines: Vec<_> = nodes(&draft.project)
        .iter()
        .filter(|n| n["type"] == "say")
        .collect();
    assert!(lines.len() > 5);
    let parts = &lines[..lines.len() - 3];
    assert_eq!(
        parts
            .iter()
            .map(|n| n["text"].as_str().unwrap())
            .collect::<String>(),
        long
    );
    assert!(parts
        .iter()
        .all(|n| n["character"] == "player" && !n["text"].as_str().unwrap().ends_with('‍')));
    assert_eq!(lines[parts.len()]["speaker_name"], "阿七");
    assert_eq!(lines.last().unwrap()["mode"], "narrative");
    let literal =
        "# 不是章名\n@场景 错误\n赵活：这是一句旁白。\n-> 结束\n<color=red>照原文</color>";
    let plain = generate(literal, "原文", true).unwrap();
    let output: Vec<_> = nodes(&plain.project)
        .iter()
        .filter_map(|n| n["text"].as_str())
        .collect();
    assert_eq!(output.join("\n"), literal);
    assert!(plain.cast.is_empty());
}

#[test]
fn natural_dialogue_voice_overrides_and_staging_use_real_resources() {
    let mut options = Options {
        title: "客栈".into(),
        author: "作者甲".into(),
        view: "forest".into(),
        ..Default::default()
    };
    options.roles.insert("掌柜".into(), String::new());
    options.roles.insert("阿乙".into(), "sister1".into());
    let d=build("赵活心想：“糟了。”\n阿乙：咦？\n赵活笑道：「好巧。」\n大师兄：等下。\n掌柜：谁的碗？\n@场景 客栈夜晚\n@音乐 子夜寄君书\n@音效 IdeaPop_001\n小师妹（笑）：回家。",&options).unwrap();
    let ns = nodes(&d.project);
    assert_eq!(ns[0]["view"], "forest");
    assert_eq!(ns[2]["mode"], "think");
    assert_eq!(ns[2]["text"], "糟了。");
    assert_eq!(ns[5]["portrait"], "laugh1");
    assert_eq!(ns[6]["type"], "hide");
    assert_eq!(ns[6]["character"], "sister1");
    assert_eq!(ns[7]["position"], ns[3]["position"]);
    assert!(ns
        .iter()
        .any(|n| n["mode"] == "offscreen" && n["speaker_name"] == "掌柜"));
    assert!(ns.iter().any(|n| n["type"] == "hide_all"));
    assert!(ns.iter().any(|n| n["view"] == "inn1_night"));
    assert!(ns
        .iter()
        .any(|n| n["type"] == "show" && n["position"] == "M"));
    let tmp = tempfile::tempdir().unwrap();
    d.export(&tmp.path().join("staged.lommod")).unwrap();
}

#[test]
fn invalid_input_identifies_the_source_line_and_route_problem() {
    for (text, reason) in [
        ("# 开场\n甲\n- 甲 -> 结束", "第 3 行"),
        ("一\n-> 不存在", "第 2 行"),
        ("# 门\n一\n# 门\n二", "第 3 行"),
        ("一\n-> 结束\n二", "第 3 行"),
        ("# 门\n一\n-> 门", "没有出口"),
        ("一\n-> 结束\n# 门\n进来。", "无法到达"),
        (" \n\t", "输入剧情"),
    ] {
        let error = generate(text, "", false).unwrap_err();
        assert!(format!("{error:#}").contains(reason), "{error:#}");
    }
    assert!(generate("# 门\n- 敲门 -> 门\n- 回家 -> 结束", "", false).is_ok());
}

#[test]
fn dialogue_in_prose_scripts_and_multi_speaker_paragraphs() {
    for source in [
        "赵活说：“我回来了。”",
        "“我回来了。”赵活说。",
        "赵活「我回来了。」",
        "【赵活】我回来了。",
        "赵活\n我回来了。",
        "【赵活】：我回来了。",
        "赵活：我回来了。",
        "**赵活**：我回来了。",
        "[赵活] 我回来了。",
        "赵活：\n我回来了。",
        "赵活——我回来了。",
        "趙活『我回来了。』",
    ] {
        let d = generate(source, "", false).unwrap();
        assert_eq!(d.lines, 1, "{source}");
        assert_eq!(nodes(&d.project)[2]["character"], "player", "{source}");
        assert_eq!(nodes(&d.project)[2]["text"], "我回来了。", "{source}");
    }
    for source in [
        "赵活：我回来了。小师妹：嗯。",
        "赵活：我回来了。\n小师妹：嗯。",
        "赵活「我回来了。」小师妹『嗯。』",
        "“我回来了。”赵活说。“嗯。”小师妹答道。",
        "赵活说：“我回来了。”小师妹道：“嗯。”",
    ] {
        let d = generate(source, "", false).unwrap();
        let ns = nodes(&d.project);
        assert_eq!(d.lines, 2, "{source}");
        assert_eq!(ns[2]["text"], "我回来了。", "{source}");
        assert_eq!(ns[4]["character"], "sister1", "{source}");
        assert_eq!(ns[4]["text"], "嗯。", "{source}");
    }
    let d = generate("赵活推开门，笑道：“我回来了。”小师妹没抬头。", "", false).unwrap();
    let ns = nodes(&d.project);
    assert_eq!(ns[1]["text"], "赵活推开门，");
    assert_eq!(ns[3]["text"], "我回来了。");
    assert_eq!(ns[3]["portrait"], "laugh1");
    assert_eq!(ns[4]["text"], "小师妹没抬头。");
    let d = generate("“你去吧，”赵活说，“我等你。”\r小师妹心想：好。", "", false).unwrap();
    let ns = nodes(&d.project);
    assert_eq!(ns[3]["character"], "player");
    assert_eq!(ns[3]["text"], "我等你。");
    assert_eq!(ns[5]["mode"], "think");
}

#[test]
fn mixed_input_degrades_without_silently_reassigning_roles() {
    let text="时间：深夜\n地点：唐门\n赵活（压低声音）：别出声。\n@赵活 你在哪？\n“别开门。”\n@lua print(1)\n@场景 不存在";
    let d = generate(text, "", false).unwrap();
    let ns = nodes(&d.project);
    assert_eq!(ns[1]["text"], "时间：深夜");
    assert_eq!(ns[2]["text"], "地点：唐门");
    assert_eq!(ns[4]["text"], "别出声。");
    assert_eq!(ns[4]["_editor"]["note"], "压低声音");
    assert_eq!(ns[5]["text"], "@赵活 你在哪？");
    assert_eq!(ns[6]["text"], "“别开门。”");
    assert!(d.offscreen.is_empty());
    assert!(d.review.contains_key(&3) && d.review.contains_key(&4) && d.review.contains_key(&5));
    assert!(d.review.contains_key(&6) && d.review.contains_key(&7));
    let tmp = tempfile::tempdir().unwrap();
    let path = d.export(&tmp.path().join("novel.lommod")).unwrap();
    assert_eq!(
        nodes(&Project::open(&path).unwrap())[4]["_editor"]["note"],
        "压低声音"
    );
    assert!(
        !String::from_utf8_lossy(&package::read_package(&path).unwrap()["lua/main.lua"])
            .contains("print(1)")
    );
}

#[test]
fn numbered_choices_route_to_named_chapters_or_flag_missing_destinations() {
    for list in [
        "1. 上山\n2. 回家",
        "1、上山\n2、回家",
        "（1）上山\n（2）回家",
    ] {
        let d = generate(list, "", false).unwrap();
        assert_eq!(d.choices, 1);
        assert!(!d.review.is_empty());
        let tmp = tempfile::tempdir().unwrap();
        d.export(&tmp.path().join("numbers.lommod")).unwrap();
        let d = generate(
            &format!("{list}\n# 上山\n山。\n-> 结束\n# 回家\n家。"),
            "",
            false,
        )
        .unwrap();
        assert_eq!(nodes(&d.project)[2]["next_script"], "chapter0002");
        assert_eq!(nodes(&d.project)[3]["next_script"], "chapter0003");
    }
}

#[test]
fn default_chain_and_untrusted_dialogue_are_data() {
    let d = generate(
        "一\n# 二\n赵活：\"); error('script') --\n# 三\n完。",
        "",
        false,
    )
    .unwrap();
    assert_eq!(
        nodes(&d.project).last().unwrap()["next_script"],
        "chapter0002"
    );
    assert_eq!(
        d.project.stories["chapter0002"]["nodes"][3]["next_script"],
        "chapter0003"
    );
    let dir = tempfile::tempdir().unwrap();
    let path = d.export(&dir.path().join("safe.lommod")).unwrap();
    let entries = package::read_package(&path).unwrap();
    assert!(!String::from_utf8_lossy(&entries["lua/chapter0002.lua"]).contains("error('script')"));
    assert!(String::from_utf8_lossy(&entries["texts.json"]).contains("error('script')"));
}
