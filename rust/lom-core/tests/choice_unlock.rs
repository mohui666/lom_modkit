use lom_core::{analysis, codegen, package, project::Project, validate};
use serde_json::json;
use std::path::Path;

#[test]
fn unlocks_preserve_slots_and_reject_unplayable_menus() {
    let mut story = json!({"id":"main","start":"choose","nodes":[
        {"id":"choose","type":"choice","options":[
            {"text":"送信","goto":"yes","conditions":[
                {"type":"stat_check","key":"lover","op":"==","value":0},
                {"type":"custom_flag_check","key":"见面","op":">=","value":1}]},
            {"text":"离开","goto":"no"}]},
        {"id":"yes","type":"end"},{"id":"no","type":"end"}]});
    for (mode, expected) in [
        ("all", ["fail", "pass", "fail", "fail"]),
        ("any", ["pass", "pass", "fail", "pass"]),
    ] {
        story["nodes"][0]["options"][0]["match"] = json!(mode);
        let lua = codegen::compile_story(&story, None, None, None).unwrap();
        assert!(lua.contains("luamanager.GetStatData(\"lover\", 1) == 0"));
        assert!(lua.contains("then option1[1] = \"~\" .. option1[1] end"));
        assert!(lua.contains("option1[2] = \"离开\""));
        let tests = (0..4)
            .map(|i| {
                json!({"name":format!("c{i}"),"story":"main",
            "initial":{"variables":{"lover":i/2},"custom_flags":{"见面":i%2}},
            "actions":{"choices":[{"node":"choose","option":0}]},"assert":{"reaches_node":"yes"}})
            })
            .collect();
        let results = analysis::run_story_tests(
            &[("main".into(), story.clone())].into(),
            &serde_json::Value::Array(tests),
        )
        .unwrap();
        for (i, status) in expected.iter().enumerate() {
            assert_eq!(results[i]["status"], *status, "{results}");
        }
    }
    let mut blocked = story.clone();
    blocked["nodes"][0]["options"][1]["conditions"] =
        json!([{"type":"stat_check","key":"lover","op":"==","value":1}]);
    assert!(validate::validate_story(&blocked)
        .unwrap_err()
        .to_string()
        .contains("始终可选"));
    for invalid in [
        json!([]),
        json!([{"type":"raw","lua":"return true"}]),
        json!([{"type":"stat_check","key":"lover","op":">=","value":0}]),
        json!([{"type":"custom_flag_check","key":"x","op":"==","value":1,"goto":"no"}]),
    ] {
        story["nodes"][0]["options"][0]["conditions"] = invalid;
        assert!(validate::validate_story(&story).is_err());
    }
}

#[test]
fn released_package_gains_conditions_and_keeps_lua_ownership() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/released-1.5.11-render-base.lommod");
    let mut project = Project::open(&fixture).unwrap();
    let main = project.stories.get_mut("main").unwrap();
    let pick = json!({"id":"unlock","type":"choice","options":[
        {"text":"送信","goto":main["start"],"remember":"echo_letter","conditions":[
            {"type":"stat_check","key":"lover","value":5,"op":"=="}]},
        {"text":"告辞","goto":main["start"]}]});
    main["nodes"].as_array_mut().unwrap().insert(0, pick);
    main["start"] = json!("unlock");
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("edited");
    project.save_to(&folder).unwrap();
    let saved = Project::open(&folder).unwrap();
    let output = dir.path().join("edited.lommod");
    saved.export(&output).unwrap();
    let reopened = Project::open(&output).unwrap();
    assert_eq!(reopened.stories, project.stories);
    assert!(reopened.assets.same_contents(&project.assets).unwrap());
    let mut entries = package::read_package(&output).unwrap();
    entries.remove("package-content.sha256");
    let lua = entries.get_mut("lua/main.lua").unwrap();
    let changed = std::str::from_utf8(lua).unwrap().replace(
        "GetStatData(\"lover\", 1) == 5",
        "GetStatData(\"lover\", 1) == 4",
    );
    assert_ne!(changed.as_bytes(), lua);
    *lua = changed.into_bytes();
    let tampered = dir.path().join("tampered.lommod");
    package::write_package(entries, &tampered).unwrap();
    assert!(Project::open(&tampered).is_err());
}
