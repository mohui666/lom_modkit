use lom_core::{
    analysis::{analyze_project, run_story_tests, successors},
    codegen::compile_story,
    editing::references,
    validate::validate_story,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn example() -> Value {
    json!({"id":"main","start":"set","nodes":[
        {"id":"set","type":"custom_flag","key":"约定","op":"set","value":3},
        {"id":"dec","type":"custom_flag","key":"约定","op":"add","value":-2},
        {"id":"test","type":"custom_flag_check","key":"约定","op":"==","value":1,"success":"yes","failure":"no"},
        {"id":"yes","type":"end"},
        {"id":"no","type":"end"}
    ]})
}

#[test]
fn custom_flags_compile_to_private_numbers_and_validate_inputs() {
    let mut story = example();
    let lua = compile_story(&story, None, None, None).unwrap();
    assert!(lua.contains("modvars[\"约定\"] = 3"));
    assert!(lua.contains("(modvars[\"约定\"] or 0) + (-2)"));
    assert!(lua.contains("((modvars and modvars[\"约定\"]) or 0) == 1"));
    for api in [
        "SetFlag",
        "GetFlagData",
        "AddStory",
        "AddFlag",
        "mod_persistent_",
    ] {
        assert!(!lua.contains(api));
    }
    assert_eq!(successors(&story, 2), ["no", "yes"]);
    for bad in ["", " 名字", "名字 ", "a\nb", &"字".repeat(65)] {
        story["nodes"][0]["key"] = json!(bad);
        assert!(validate_story(&story).is_err(), "{bad:?}");
    }
    story["nodes"][0]["key"] = json!("引号\"和\\");
    let escaped = compile_story(&story, None, None, None).unwrap();
    assert!(escaped.contains(r#"modvars["引号\"和\\"]"#));
    for (index, field, bad) in [
        (0, "value", json!(1.5)),
        (1, "value", json!(2147483648_i64)),
        (2, "value", json!(-2147483649_i64)),
        (2, "op", json!("=")),
        (2, "success", json!("missing")),
    ] {
        let mut invalid = story.clone();
        invalid["nodes"][index][field] = bad;
        assert!(validate_story(&invalid).is_err());
    }
}

#[test]
fn cross_chapter_flags_have_zero_defaults_and_separate_references() {
    let mut main = example();
    main["nodes"][3]["next_script"] = json!("other");
    let stories = BTreeMap::from([
        ("main".into(), main),
        (
            "other".into(),
            json!({"id":"other","start":"next","nodes":[
                {"id":"next","type":"custom_flag_check","key":"约定","op":">=","value":1,"success":"limit","failure":"bad"},
                {"id":"limit","type":"custom_flag","key":"次数","op":"add","value":1},
                {"id":"zero","type":"custom_flag_check","key":"未设置","op":"<","value":1,"success":"ok","failure":"bad"},
                {"id":"ok","type":"end"},
                {"id":"bad","type":"end"},
                {"id":"separate","type":"flag","flag":"约定"}
            ]}),
        ),
    ]);
    let results = run_story_tests(&stories, &json!([
        {"name":"test","story":"main","initial":{"flags":{"约定":true},"variables":{"约定":50},"custom_flags":{"次数":2147483647}},
        "assert":{"reaches_node":"ok","custom_flags":{"约定":1,"次数":2147483647,"未设置":0},"flags":{"约定":true},"variables":{"约定":50}}},
        {"name":"fresh","story":"other","assert":{"reaches_node":"bad","custom_flags":{"约定":0}}}
    ])).unwrap();
    for result in results.as_array().unwrap() {
        assert_eq!(result["status"], "pass", "{result}");
    }
    let report = analyze_project(&stories, &json!({"entry":"main"}));
    let flag = report["symbols"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["kind"] == "custom_flag" && s["name"] == "约定")
        .unwrap();
    assert_eq!(flag["writes"], 2);
    assert_eq!(flag["reads"], 2);
    assert_eq!(
        references(&stories, &json!({}), "custom_flag", "约定", None).len(),
        4
    );
}

#[test]
fn project_merge_keeps_same_name_in_independent_projects_separate() {
    let mut first = lom_core::project::Project::new();
    let mut second = lom_core::project::Project::new();
    first.stories.insert("main".into(), example());
    second.stories.insert("main".into(), example());
    lom_core::project_merge::merge(&mut first, &second).unwrap();
    assert_eq!(first.stories["main"]["nodes"][0]["key"], "约定");
    for i in 0..3 {
        assert_eq!(
            first.stories["merge1_main"]["nodes"][i]["key"],
            "merge1_约定"
        );
        assert_eq!(second.stories["main"]["nodes"][i]["key"], "约定");
    }
}
