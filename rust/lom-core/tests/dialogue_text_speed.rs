use lom_core::{codegen, project::Project, validate};
use serde_json::json;

#[test]
fn nonzero_text_speed_is_scoped_to_one_line_and_sets_host_minimum() {
    let mut story = json!({"id":"main","story_schema":2,"start":"line","nodes":[
        {"id":"line","type":"say","mode":"narrative","text":"慢慢读","font_size":32},
        {"id":"next","type":"say","mode":"narrative","text":"下一句"},
        {"id":"end","type":"end"}
    ]});
    let original = codegen::compile_story(&story, None, None, None).unwrap();
    story["nodes"][0]["text_speed"] = json!(0);
    assert_eq!(
        codegen::compile_story(&story, None, None, None).unwrap(),
        original
    );
    story["nodes"][0]["text_speed"] = json!(12);
    let edited = codegen::compile_story(&story, None, None, None).unwrap();
    let line = r#"say("{size=32}" .. luamanager.GetStoryText("MOD_MOD_main_line") .. "{/size}")"#;
    assert_eq!(
        edited,
        original.replace(line, &format!("mod_dialogue_speed(12)\n\t{line}"))
    );
    assert_ne!(edited, original);

    let mut project = Project::new();
    project.stories.insert("main".into(), story.clone());
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("speed.lommod");
    project.export(&path).unwrap();
    let reopened = Project::open(&path).unwrap();
    assert_eq!(reopened.manifest["min_host_version"], "1.6.17");
    assert_eq!(reopened.stories["main"], story);

    story["nodes"][0]["text_speed"] = json!(201);
    assert!(format!("{:#}", validate::validate_story(&story).unwrap_err()).contains("text_speed"));
}
