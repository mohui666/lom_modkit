use lom_core::{codegen, project::Project, story_api, validate};
use serde_json::{json, Value};

fn script(node: Value) -> Value {
    json!({"story_schema":2,"id":"main","title":"验证","start":"n","nodes":[node,{"id":"done","type":"end"}]})
}

#[test]
fn fade_channels_are_independent() {
    for (kind, call) in [
        ("sound", "mod_sound_fadeout"),
        ("env", "luamanager.FadeOutEnvSound"),
    ] {
        let mut input = script(
            json!({"id":"n","type":"sound","kind":kind,"op":"fadeout","seconds":1.5,"name":""}),
        );
        let lua = codegen::compile_story(&input, None, None, None).unwrap();
        assert!(lua.contains(&format!("{call}(1.5)")));
        assert!(!lua.contains("PlaySound("));
        input["nodes"][0]["seconds"] = json!(-1);
        assert!(validate::validate_story(&input).is_err());
    }
}
#[test]
fn custom_development_roundtrip() -> anyhow::Result<()> {
    let node = story_api::new_node("develop", "n")?;
    let mut s = script(node);
    validate::validate_story(&s)?;
    for (key, bad) in [
        ("key", json!("a b")),
        ("template", json!("invalid")),
        ("money", json!(-1)),
        ("points", json!(0)),
        ("sect", json!(0)),
    ] {
        let mut invalid = s.clone();
        invalid["nodes"][0][key] = bad;
        assert!(validate::validate_story(&invalid).is_err(), "{key}");
    }
    let mut p = Project::new();
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("dev.lommod");
    let mut pill = s["nodes"][0].clone();
    pill["id"] = json!("pill");
    pill["template"] = json!("Medi_01");
    s["nodes"].as_array_mut().unwrap().insert(1, pill);
    p.stories.insert("main".into(), s.clone());
    assert!(p.export(&file).is_err());
    s["nodes"][1]["key"] = json!("pill");
    p.stories.insert("main".into(), s);
    p.export(&file)?;
    let mut r = Project::open_for_editing(&file)?;
    assert_eq!(r.manifest["min_host_version"], "1.8.9");
    assert_eq!(
        r.manifest["development_projects"]["pill"]["template"],
        "Medi_01"
    );
    r.stories.get_mut("main").unwrap()["nodes"][1]["points"] = json!(22);
    let updated = temp.path().join("updated.lommod");
    r.export(&updated)?;
    assert_eq!(
        Project::open(&updated)?.manifest["development_projects"]["pill"]["points"],
        22
    );
    Ok(())
}

#[test]
fn advanced_project_validation_and_extension_roundtrip() -> anyhow::Result<()> {
    let mut node = story_api::new_node("develop", "blade")?;
    node["id"] = json!("n");
    node["levels"] = json!([
        {"points":5,"stats":[{"key":"dexterity","delta":2},{"key":"money","delta":-1}]},
        {"points":10}
    ]);
    node["extension"] = json!("example.rain");
    node["args"] = json!("double");
    node["unlock_text"] = json!("获得听雨剑图纸");
    node["refund_percent"] = json!(35);
    let story = script(node.clone());
    validate::validate_story(&story)?;
    for (k, bad) in [
        ("levels", json!([{"points":0}])),
        (
            "levels",
            json!([{"points":1,"stats":[{"key":"unknown_stat","delta":1}]}]),
        ),
        (
            "levels",
            json!([{"points":2,"stats":[{"key":"life","delta":0.5}]}]),
        ),
        ("levels", json!([{"points":1,"malformed":true}])),
        ("refund_percent", json!(101)),
        ("required_level", json!(-1)),
        ("extension", json!("../plugin.dll")),
        ("icon", json!("C:/image.png")),
    ] {
        let mut bad_story = story.clone();
        bad_story["nodes"][0][k] = bad;
        assert!(validate::validate_story(&bad_story).is_err(), "{k}");
    }
    let mut p = Project::new();
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("rain.lommod");
    let mut higher = node.clone();
    higher["id"] = json!("higher");
    higher["key"] = json!("second");
    higher["from_project"] = json!("blade");
    higher["required_level"] = json!(2);
    let mut linked = story;
    linked["nodes"].as_array_mut().unwrap().insert(1, higher);
    p.stories.insert("main".into(), linked);
    p.export(&file)?;
    let mut reopened = Project::open_for_editing(&file)?;
    let def = &reopened.manifest["development_projects"]["blade"];
    assert_eq!(def["args"], "double");
    assert_eq!(def["levels"], node["levels"]);
    assert_eq!(def["unlock_text"], node["unlock_text"]);
    reopened.stories.get_mut("main").unwrap()["nodes"][0]["from_project"] = json!("second");
    assert!(reopened.export(&dir.path().join("cycle.lommod")).is_err());
    Ok(())
}

#[test]
fn template_only_projects_still_target_188() -> anyhow::Result<()> {
    let mut p = Project::new();
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("legacy.lommod");
    let original = script(
        json!({"type":"develop","id":"n","key":"blade","name":"听雨剑","template":"Melee_01","sect":1,"money":1,"points":5}),
    );
    p.stories.insert("main".into(), original.clone());
    p.export(&file)?;
    let opened = Project::open_for_editing(&file)?;
    assert_eq!(opened.manifest["min_host_version"], "1.8.8");
    assert_eq!(opened.stories["main"]["nodes"][0], original["nodes"][0]);
    Ok(())
}

#[test]
fn library_visibility_preserves_unlocks_progress_inputs_and_extensions() -> anyhow::Result<()> {
    let mut p = Project::new();
    p.manifest["development_library"] = json!({
        "blade":{"name":"听雨","template":"new_Melee","money":2,"points":10,"sect":1,
            "enabled":false,"extension":"demo.blade","args":"double"},
        "next":{"name":"进阶","template":"new_Melee","money":2,"points":10,"sect":1,"from_project":"blade","enabled":false}
    });
    let mut story = script(json!({"id":"n","type":"develop","key":"blade","library":true}));
    story["nodes"].as_array_mut().unwrap().insert(
        1,
        json!({"id":"again","type":"develop","key":"blade","library":true}),
    );
    p.stories.insert("main".into(), story.clone());
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("off.lommod");
    p.export(&file)?;
    let mut r = Project::open_for_editing(&file)?;
    assert_eq!(r.manifest["min_host_version"], "1.8.9");
    let hidden = &r.manifest["development_projects"]["blade"];
    assert_eq!(hidden["enabled"], false);
    assert_eq!(hidden["extension"], "demo.blade");
    assert_eq!(hidden["args"], "double");
    assert_eq!(
        r.manifest["development_library"],
        p.manifest["development_library"]
    );
    let lua = codegen::compile_story(&r.stories["main"], None, None, None)?;
    assert_eq!(lua.matches("mod_unlock_develop(").count(), 2);
    r.manifest["development_library"]["next"]["enabled"] = json!(true);
    let issues = lom_core::release::run_preflight(&r, lom_core::release::Profile::Editing, "1.8.9");
    assert!(
        !issues
            .iter()
            .any(|issue| issue.code == "invalid_development_project"),
        "{issues:?}"
    );
    let second = dir.path().join("second.lommod");
    r.manifest["development_library"]["blade"]["points"] = json!(25);
    r.export(&second)?;
    let mut r = Project::open_for_editing(&second)?;
    assert_eq!(r.manifest["development_projects"]["blade"]["points"], 25);
    assert_eq!(
        r.manifest["development_projects"]["blade"]["extension"],
        "demo.blade"
    );
    assert_eq!(r.manifest["development_library"]["blade"]["args"], "double");
    r.manifest["development_library"]["blade"]["enabled"] = json!(true);
    let third = dir.path().join("again.lommod");
    r.export(&third)?;
    let reopened = Project::open(&third)?;
    assert_eq!(
        reopened.manifest["development_projects"]["blade"]["extension"],
        "demo.blade"
    );
    assert_eq!(
        reopened.manifest["development_projects"]["blade"]["enabled"],
        true
    );
    assert_eq!(
        codegen::compile_story(&reopened.stories["main"], None, None, None)?,
        lua
    );
    assert_eq!(reopened.stories["main"]["nodes"], story["nodes"]);
    r.stories.get_mut("main").unwrap()["nodes"][1]["key"] = json!("not_found");
    assert!(r.export(&dir.path().join("broken.lommod")).is_err());
    story["nodes"][0]["money"] = json!(1);
    assert!(validate::validate_story(&story).is_err());
    for bad in [
        json!({"key":"blade"}),
        json!({"type":"end"}),
        json!({"levels":123}),
        json!({"name":"缺少字段"}),
    ] {
        p.manifest["development_library"]["blade"] = bad;
        assert!(lom_core::development::collect(&p.manifest, &p.stories).is_err());
    }
    Ok(())
}
