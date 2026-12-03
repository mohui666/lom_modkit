use lom_core::{codegen, project::Project, validate};
use serde_json::json;

#[test]
fn continuation_scopes_native_options_and_preserves_default_lua() {
    let mut story = json!({"id":"main","story_schema":2,"start":"first","nodes":[
        {"id":"first","type":"say","mode":"character","character":"player","text":"你先听我说","text_speed":24},
        {"id":"reply","type":"say","mode":"character","character":"brother4","text":"我听着"},
        {"id":"end","type":"end"}
    ]});
    let original = codegen::compile_story(&story, None, None, None).unwrap();
    story["nodes"][0]["auto_continue"] = json!(false);
    assert_eq!(
        codegen::compile_story(&story, None, None, None).unwrap(),
        original
    );
    story["nodes"][0]["auto_continue"] = json!(true);
    let lua = codegen::compile_story(&story, None, None, None).unwrap();
    let fast_line = concat!(
        "\tsayoptions.waitforinput = false\n",
        "\tsayoptions.fadewhendone = false\n",
        "\tmod_dialogue_continue(24)\n",
        "\tsay(luamanager.GetStoryText(\"MOD_MOD_main_first\"))\n",
        "\tsayoptions.waitforinput, sayoptions.fadewhendone = __lom_wait_input, __lom_fade_dialog\n",
    );
    assert!(lua.contains(fast_line));
    let following_lines = "node_reply = function()";
    assert_eq!(
        lua.split_once(following_lines).unwrap().1,
        original.split_once(following_lines).unwrap().1
    );

    let mut project = Project::new();
    project.stories.insert("main".into(), story.clone());
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("continuation.lommod");
    project.export(&path).unwrap();
    let reopened = Project::open(&path).unwrap();
    assert_eq!(reopened.manifest["min_host_version"], "1.6.18");
    assert_eq!(reopened.stories["main"], story);
}

#[test]
fn authored_wait_keeps_default_lua_at_zero_and_supports_both_auto_modes() {
    let mut story = json!({"id":"main","story_schema":2,"start":"first","nodes":[
        {"id":"first","type":"say","mode":"narrative","text":"等一会儿。","text_speed":12,"auto_continue":true},
        {"id":"next","type":"say","mode":"narrative","text":"手动时等点击。"},
        {"id":"end","type":"end"}
    ]});
    let original = codegen::compile_story(&story, None, None, None).unwrap();
    story["nodes"][0]["auto_wait_seconds"] = json!(0);
    assert_eq!(
        codegen::compile_story(&story, None, None, None).unwrap(),
        original
    );

    story["nodes"][0]["auto_wait_seconds"] = json!(2.5);
    story["nodes"][1]["auto_wait_seconds"] = json!(3);
    let edited = codegen::compile_story(&story, None, None, None).unwrap();
    assert_eq!(
        edited,
        original
            .replace("mod_dialogue_continue(12)", "mod_dialogue_timing(12, true, 2.5)")
            .replace(
                "\tsay(luamanager.GetStoryText(\"MOD_MOD_main_next\"))",
                "\tmod_dialogue_timing(0, false, 3)\n\tsay(luamanager.GetStoryText(\"MOD_MOD_main_next\"))",
            ),
    );

    let mut project = Project::new();
    project.stories.insert("main".into(), story.clone());
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("dialogue-wait.lommod");
    project.export(&path).unwrap();
    let reopened = Project::open(&path).unwrap();
    assert_eq!(reopened.manifest["min_host_version"], "1.6.19");
    assert_eq!(reopened.stories["main"], story);

    story["nodes"][0]["auto_wait_seconds"] = json!(-0.5);
    let error = validate::validate_story(&story).unwrap_err();
    assert!(format!("{error:#}").contains("auto_wait_seconds"));
}
