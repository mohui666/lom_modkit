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
