use lom_core::{codegen, content, package, project::Project, validate};
use serde_json::{json, Value};

fn duel() -> Value {
    json!({"story_schema":2,"id":"main","start":"duel","nodes":[
        {"id":"duel","type":"combat","character":"brother1","win":"won","lose":"lost"},
        {"id":"won","type":"end"},{"id":"lost","type":"end"}
    ]})
}

#[test]
fn duel_defaults_preserve_lua_and_the_original_host_floor() {
    let original = codegen::compile_story(&duel(), None, None, None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut floor = None;
    for (index, id) in [None, Some(""), Some("player")].into_iter().enumerate() {
        let mut story = duel();
        if let Some(id) = id {
            story["nodes"][0]["player_character"] = json!(id);
        }
        let lua = codegen::compile_story(&story, None, None, None).unwrap();
        assert_eq!(lua, original);
        assert!(!lua.contains("player_character="));
        let path = dir.path().join(format!("default-{index}.lommod"));
        let mut project = Project::new();
        project.stories.insert("main".into(), story);
        project.export(&path).unwrap();
        let reopened = Project::open(&path).unwrap();
        let version = &reopened.manifest["min_host_version"];
        assert_ne!(version, "1.9.1");
        assert_eq!(&*floor.get_or_insert_with(|| version.clone()), version);
    }
}

#[test]
fn duel_selection_survives_edit_export_and_reopen() {
    let mut project = Project::new();
    project.manifest["tested_host_version"] = json!("1.9.0");
    let mut story = duel();
    story["nodes"][0]["player_character"] = json!("special829");
    let lua = codegen::compile_story(&story, None, None, None).unwrap();
    assert!(lua.contains("character=brother1;player_character=special829;"));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("selected.lommod");
    project.stories.insert("main".into(), story.clone());
    project.export(&path).unwrap();
    let mut edited = Project::open(&path).unwrap();
    assert_eq!(edited.manifest["min_host_version"], "1.9.1");
    assert!(edited.manifest.get("tested_host_version").is_none());
    assert_eq!(edited.stories["main"], story);
    // Selecting the same actor on both sides is legal.
    edited.stories.get_mut("main").unwrap()["nodes"][0]["character"] = json!("special829");
    let second = dir.path().join("rematch.lommod");
    edited.export(&second).unwrap();
    assert_eq!(Project::open(&second).unwrap().stories, edited.stories);

    for invalid in ["missing_official_actor", "user:", "player;strength=300"] {
        story["nodes"][0]["player_character"] = json!(invalid);
        assert!(validate::validate_story(&story).is_err());
    }
}

#[test]
fn duel_retains_a_custom_character_used_only_on_the_player_side() {
    let mut project = Project::new();
    let mut story = duel();
    story["nodes"][0]["player_character"] = json!("user:demo.actor");
    project.stories.insert("main".into(), story.clone());
    let dir = tempfile::tempdir().unwrap();
    assert!(project.export(&dir.path().join("missing.lommod")).is_err());
    let meta = content::normalize_content_metadata(&json!({
        "schema":1,"id":"demo.actor","type":"character","name":"测试人物",
        "files":{"main":"normal.png"},"portraits":{"normal":"normal.png"}
    })).unwrap();
    let metadata = "assets/user/character/demo.actor/content.json";
    let image = "assets/user/character/demo.actor/normal.png";
    project.assets.insert(metadata.into(), serde_json::to_vec(&meta).unwrap());
    project.assets.insert(
        image.into(),
        include_bytes!("../../../samples/showcase3/assets/user/character/showcase.lin_deng/normal.png").to_vec(),
    );
    let path = dir.path().join("custom.lommod");
    project.export(&path).unwrap();
    let entries = package::read_package(&path).unwrap();
    assert!(entries.contains_key(metadata) && entries.contains_key(image));
    assert_eq!(Project::open(&path).unwrap().stories["main"], story);
}
