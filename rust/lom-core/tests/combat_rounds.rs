use lom_core::{analysis, codegen, editing, localization, project::Project, validate};
use serde_json::json;

#[test]
fn duel_round_dialogue_exports_with_localization_and_reopens() {
    let dialogue = json!([
        {"round": 1, "speaker": "player", "text": "试招；山;路=远！"},
        {"round": 3, "speaker": "enemy", "text": "点到为止。"}
    ]);
    let mut story = json!({"story_schema":2,"id":"main","start":"duel","nodes":[
        {"id":"duel","type":"combat","character":"artist1","win":"won","lose":"lost",
         "round_limit":3,"round_dialogues":dialogue},
        {"id":"won","type":"end"},
        {"id":"lost","type":"end"}],
        "localization":{"default_locale":"chs","translations":{"cht":{
            "duel.round_dialogues.1.text":"點到為止。"
        }}}
    });
    let localized = localization::apply_story_locale(&story, "cht").unwrap();
    let lua = codegen::compile_story(&localized, None, None, None).unwrap();
    let payload = json!({"limit":3,"dialogues":localized["nodes"][0]["round_dialogues"]});
    assert!(lua.contains(&codegen::lua_str(&payload.to_string())));
    assert!(lua.contains("點到為止。"));

    let mut project = Project::new();
    project.stories.insert("main".into(), story.clone());
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("turns.lommod");
    project.export(&path).unwrap();
    let reopened = Project::open(&path).unwrap();
    assert_eq!(reopened.manifest["min_host_version"], "1.6.14");
    assert_eq!(reopened.stories, project.stories);

    story["nodes"][0]["round_limit"] = json!(2);
    let error = validate::validate_story(&story).unwrap_err();
    assert!(format!("{error:#}").contains("第 2 条回合对白晚于结束回合 2"));
}

#[test]
fn duel_draw_round_exports_and_renames_an_independent_target() {
    let story = json!({"story_schema":2,"id":"main","start":"duel","nodes":[
        {"id":"duel","type":"combat","character":"artist1","win":"won","lose":"lost",
         "round_limit":3,"draw":"result"},
        {"id":"result","type":"battle_result","kind":"combat","win":"won","lose":"lost","draw":"tied"},
        {"id":"won","type":"end"},{"id":"lost","type":"end"},{"id":"tied","type":"end"}
    ]});
    let lua = codegen::compile_story(&story, None, None, None).unwrap();
    let payload = json!({"limit":3, "dialogues":[], "draw":"result"});
    assert!(lua.contains(&codegen::lua_str(&payload.to_string())));
    assert!(lua.contains("elseif gameplay_result == \"draw\" then return node_tied()"));
    assert_eq!(analysis::successors(&story, 0), ["lost", "result", "won"]);
    assert_eq!(analysis::successors(&story, 1), ["lost", "tied", "won"]);

    let mut renamed = story.clone();
    editing::retarget(&mut renamed, &[("tied".into(), "standoff".into())].into());
    assert_eq!(renamed["nodes"][1]["draw"], "standoff");

    let mut project = Project::new();
    project.manifest["min_host_version"] = json!("1.6.14");
    project.manifest["tested_host_version"] = json!("1.6.26");
    project.stories.insert("main".into(), story.clone());
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("draw.lommod");
    project.export(&path).unwrap();
    let reopened = Project::open(&path).unwrap();
    assert_eq!(reopened.manifest["min_host_version"], "1.6.27");
    assert!(reopened.manifest.get("tested_host_version").is_none());
    assert_eq!(reopened.stories, project.stories);

    let mut invalid = story.clone();
    invalid["nodes"][0]
        .as_object_mut()
        .unwrap()
        .remove("round_limit");
    let error = validate::validate_story(&invalid).unwrap_err();
    assert!(format!("{error:#}").contains("僵持分支 draw 需要指定结束回合"));
    invalid = story.clone();
    invalid["nodes"][0]["draw"] = json!("missing");
    let error = validate::validate_story(&invalid).unwrap_err();
    let message = format!("{error:#}");
    assert!(
        message.contains("\"draw\" 的僵持分支") && message.contains("\"missing\""),
        "{message}"
    );
    invalid = story;
    invalid["nodes"][1]["kind"] = json!("battle");
    let error = validate::validate_story(&invalid).unwrap_err();
    assert!(format!("{error:#}").contains("战役结果类型不支持僵持分支 draw"));
}

#[test]
fn original_support_and_guest_dialogue_require_the_new_host_and_keep_original_ids() {
    let story = json!({"story_schema":2,"id":"main","start":"duel","nodes":[
        {"id":"duel","type":"combat","character":"artist1","win":"won","lose":"won",
         "player_supports":["C011_1"],"enemy_supports":["C509"],
         "round_dialogues":[
            {"round":1,"speaker":"player_guest","character":"brother1","text":"接着来。"},
            {"round":1,"speaker":"enemy_guest","character":"brother4","text":"好。"}
         ]},
        {"id":"won","type":"end"}]
    });
    let lua = codegen::compile_story(&story, None, None, None).unwrap();
    assert!(lua.contains("player_supports=C011_1;enemy_supports=C509"));
    assert!(lua.contains("player_guest") && lua.contains("enemy_guest"));
    let mut project = Project::new();
    project.stories.insert("main".into(), story.clone());
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("guest.lommod");
    project.export(&path).unwrap();
    let reopened = Project::open(&path).unwrap();
    assert_eq!(reopened.manifest["min_host_version"], "1.6.16");
    assert_eq!(reopened.stories["main"], story);

    let mut invalid = story;
    invalid["nodes"][0]["player_supports"][0] = json!("T001");
    assert!(validate::validate_story(&invalid).is_err());
    invalid["nodes"][0]["player_supports"][0] = json!("C011_1");
    invalid["nodes"][0]["round_dialogues"][1]["character"] = json!("user:unknown.guest");
    project.stories.insert("main".into(), invalid);
    assert!(
        project
            .export(&folder.path().join("missing-guest.lommod"))
            .is_err()
    );
}
