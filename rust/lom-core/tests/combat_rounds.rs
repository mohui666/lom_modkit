use lom_core::{codegen, localization, project::Project, validate};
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
