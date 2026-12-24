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
    assert_eq!(r.manifest["min_host_version"], "1.8.8");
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
