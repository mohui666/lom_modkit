use lom_core::{codegen, project::Project};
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
