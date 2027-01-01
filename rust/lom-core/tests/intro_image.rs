use lom_core::{package, project::Project, validate};
use serde_json::json;

#[test]
fn custom_intro_resolves_image_only_in_lua_and_preserves_source() {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/released-1.5.4-name-base.lommod");
    let mut project = Project::open(&fixture).unwrap();
    let dir = "assets/user/image/lys001.image5";
    let metadata = json!({"schema":1,"id":"lys001.image5","type":"image","name":"人物",
        "files":{"main":"portrait.png"}});
    project.assets.insert(
        format!("{dir}/content.json"),
        serde_json::to_vec(&metadata).unwrap(),
    );
    let png = include_bytes!(
        "../../../samples/showcase3/assets/user/character/showcase.lin_deng/normal.png"
    );
    project
        .assets
        .insert(format!("{dir}/portrait.png"), png.to_vec());
    project.stories.get_mut("main").unwrap()["nodes"]
        .as_array_mut()
        .unwrap()
        .insert(
            1,
            json!({"id":"intro1","type":"intro","intro_source":"custom","name":"梁有诗",
               "text":"江陵初遇","image":"user:lys001.image5"}),
        );
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("edited");
    project.save_to(&source).unwrap();
    let edited = Project::open(&source).unwrap();
    let output = temp.path().join("edited.lommod");
    edited.export(&output).unwrap();
    let reopened = Project::open(&output).unwrap();
    assert_eq!(
        reopened.stories["main"]["nodes"][1]["image"],
        "user:lys001.image5"
    );
    let mut entries = package::read_package(&output).unwrap();
    let path = format!("{dir}/portrait.png");
    assert_eq!(entries[&path], png.as_slice());
    let from_disk = lom_core::codegen::compile_story(
        &edited.stories["main"],
        Some(&edited.manifest),
        Some("story/main.json"),
        Some(&source),
    )
    .unwrap();
    assert!(from_disk.contains(&path));
    let lua = std::str::from_utf8(&entries["lua/main.lua"]).unwrap();
    assert!(lua
        .lines()
        .any(|line| line.contains("mod_prepare_character_intro") && line.contains(&path)));
    entries.remove("package-content.sha256");
    entries
        .get_mut("lua/main.lua")
        .unwrap()
        .extend_from_slice(b"\nerror('unrelated')\n");
    let bad = temp.path().join("bad.lommod");
    package::write_package(entries, &bad).unwrap();
    assert!(Project::open(&bad).is_err());
}

#[test]
fn custom_intro_validates_both_image_forms() {
    for (image, valid) in [
        ("", true),
        ("assets/card.jpg", true),
        ("user:lys001.image5", true),
        ("user:../card.png", false),
        ("assets/../card.png", false),
        ("assets/card.wav", false),
    ] {
        let story = json!({"id":"main","start":"intro1","nodes":[
            {"id":"intro1","type":"intro","intro_source":"custom","name":"甲","text":"简介","image":image},
            {"id":"end","type":"end"}]});
        assert_eq!(validate::validate_story(&story).is_ok(), valid, "{image}");
    }
}

#[test]
fn custom_intro_requires_a_real_image_asset() {
    let mut project = Project::new();
    project.stories.insert("main".into(),json!({"id":"main","start":"intro1","nodes":[
        {"id":"intro1","type":"intro","intro_source":"custom","name":"甲","text":"简介","image":"user:lys001.image5"},
        {"id":"end","type":"end"}]}));
    let temp = tempfile::tempdir().unwrap();
    let error = project
        .export(&temp.path().join("missing.lommod"))
        .unwrap_err();
    assert!(format!("{error:#}").contains("lys001.image5"), "{error:#}");
}
