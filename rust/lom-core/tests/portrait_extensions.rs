use lom_core::{content, content_edit, package, project::Project, release, validate};
use serde_json::{json, Value};

fn project() -> Project {
    let mut project = Project::new();
    let meta = json!({"schema":1,"id":"demo.xia","type":"character","name":"Extra portraits",
        "extends":"special825","files":{"main":"tired.png"},
        "portraits":{"tired":"tired.png","sleep":"sleep.png"},"scale":280.5});
    let root = "assets/user/character/demo.xia";
    project.assets.insert(
        format!("{root}/content.json"),
        serde_json::to_vec(&meta).unwrap(),
    );
    let image = include_bytes!(
        "../../../samples/showcase3/assets/user/character/showcase.lin_deng/normal.png"
    );
    for name in ["tired.png", "sleep.png"] {
        project
            .assets
            .insert(format!("{root}/{name}"), image.to_vec());
    }
    project.stories.insert("main".into(), json!({"id":"main","start":"show1","nodes":[
        {"id":"show1","type":"show","character":"special825","portrait":"tired","position":"M"},
        {"id":"say1","type":"say","character":"special825","portrait":"sleep","text":"Extra expression"},
        {"id":"normal","type":"portrait","character":"special825","portrait":"normal"},
        {"id":"end1","type":"end"}]}));
    project
}

#[test]
fn portrait_calibration_survives_save_export_and_reopen_and_requires_the_new_host() {
    let mut project = project();
    project.stories.get_mut("main").unwrap()["story_schema"] = json!(2);
    let key = "assets/user/character/demo.xia/content.json";
    let mut metadata: Value = project.assets[key].json().unwrap();
    metadata["portrait_reference"] = json!("tired");
    metadata["portrait_layouts"] =
        json!({"tired":{"x":-24.5,"y":-80,"scale":85.5},"sleep":{"x":3,"y":-90,"scale":100}});
    content_edit::update(&mut project, key, &metadata, &Default::default()).unwrap();
    let root = tempfile::tempdir().unwrap();
    project.save_to(&root.path().join("source")).unwrap();
    let saved = Project::open(&root.path().join("source")).unwrap();
    let package = root.path().join("calibrated.lommod");
    saved.export(&package).unwrap();
    let loaded = Project::open(&package).unwrap();
    let actual: Value = loaded.assets[key].json().unwrap();
    assert_eq!(actual["portrait_layouts"]["tired"]["x"], -24.5);
    assert_eq!(actual["portrait_reference"], "tired");
    assert_eq!(loaded.manifest["min_host_version"], "1.4.6");
    for (name, bytes) in &project.assets {
        if name.ends_with(".png") {
            assert!(loaded.assets[name].same_bytes(bytes).unwrap(), "{name}");
        }
    }
}

#[test]
fn added_expressions_compile_travel_with_the_package_and_preserve_official_ones() {
    let project = project();
    // A preview mapping alone must never authorize a missing game resource.
    assert!(validate::validate_story(&project.stories["main"]).is_err());
    let empty = validate::catalog_view(&Default::default()).unwrap();
    assert!(std::ptr::eq(&*empty, validate::editor_data()));
    let catalog = validate::catalog_view(&project.assets).unwrap();
    assert!(matches!(catalog, std::borrow::Cow::Owned(_)));
    validate::validate_story_with_catalog(&project.stories["main"], &catalog).unwrap();
    let issues = release::run_preflight(&project, release::Profile::Release, "1.4.3");
    assert!(
        !issues.iter().any(|i| i.severity == "error"
            || i.code == "unused_content"
            || i.code == "unused_critical_asset"),
        "{issues:?}"
    );
    let output = tempfile::tempdir().unwrap();
    let path = output.path().join("portable.lommod");
    project.export(&path).unwrap();
    package::inspect_package(&path).unwrap();
    let loaded = Project::open(&path).unwrap();
    assert_eq!(loaded.manifest["min_host_version"], "1.4.3");
    assert_eq!(loaded.assets.len(), project.assets.len());
    for (key, bytes) in &project.assets {
        if !key.ends_with("content.json") {
            assert!(
                loaded.assets.get(key) == Some(bytes),
                "image changed: {key}"
            );
        }
    }
    assert_eq!(
        loaded.stories["main"]["nodes"][0]["character"],
        "special825"
    );
    assert!(!String::from_utf8(
        loaded.assets["assets/user/character/demo.xia/content.json"].read().unwrap().into_owned()
    )
    .unwrap()
    .contains("normal"));
}

#[test]
fn extensions_do_not_relax_validation_for_other_people_or_undefined_expressions() {
    let project = project();
    let catalog = validate::catalog_with_assets(&project.assets).unwrap();
    for (character, portrait) in [("special825", "missing"), ("player", "tired")] {
        let mut story = project.stories["main"].clone();
        story["nodes"][0]["character"] = json!(character);
        story["nodes"][0]["portrait"] = json!(portrait);
        assert!(validate::validate_story_with_catalog(&story, &catalog).is_err());
    }
    let mut project = project;
    assert!(
        content_edit::remove(&mut project, "assets/user/character/demo.xia/content.json").is_err()
    );
    let mut duplicate: Value =
        project.assets["assets/user/character/demo.xia/content.json"].json()
            .unwrap();
    duplicate["id"] = json!("demo.duplicate");
    project.assets.insert(
        "assets/user/character/demo.duplicate/content.json".into(),
        serde_json::to_vec(&duplicate).unwrap(),
    );
    assert!(validate::catalog_with_assets(&project.assets)
        .unwrap_err()
        .to_string()
        .contains("多份扩展"));
}

#[test]
fn released_164_override_can_be_removed_without_editing_the_story() {
    // Packaged by the compiler embedded in the published 1.6.4 editor.
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/released-1.6.4-portrait-override.lommod");
    let original_file = std::fs::read(&fixture).unwrap();
    let key = "assets/user/character/demo.player_extra/content.json";
    let mut project = Project::open(&fixture).unwrap();
    let original = project.clone();
    let meta: Value = project.assets[key].json().unwrap();
    assert_eq!(meta["files"]["main"], meta["portraits"]["normal"]);

    let refs = content_edit::story_references(&project, &meta);
    assert_eq!(
        refs.iter()
            .map(|r| (
                r.node_id.as_deref().unwrap(),
                r.field.as_str(),
                r.value.as_str()
            ))
            .collect::<Vec<_>>(),
        [
            ("entrance", "portrait", "normal"),
            ("dialogue", "portrait", "normal"),
            ("expressions", "actions[1].portrait", "tired"),
        ]
    );
    for error in [
        content_edit::remove(&mut project, key).unwrap_err(),
        content_edit::remove_extension_portrait(&mut project, key, "tired").unwrap_err(),
    ] {
        assert!(error
            .to_string()
            .contains("\"expressions\"(actions[1].portrait)"));
    }
    assert_eq!(project, original);

    // Once the new expression is no longer needed, the entire extension can be
    // deleted even while all three steps still use the overridden normal.
    let mut whole = original.clone();
    whole.stories.get_mut("main").unwrap()["nodes"][2]["actions"][1]["portrait"] = json!("normal");
    let stories = whole.stories.clone();
    content_edit::remove(&mut whole, key).unwrap();
    assert!(whole.assets.is_empty());
    assert_eq!(whole.stories, stories);
    validate::validate_story(&whole.stories["main"]).unwrap();

    content_edit::remove_extension_portrait(&mut project, key, "normal").unwrap();
    assert_eq!(project.stories, original.stories);
    let restored: Value = project.assets[key].json().unwrap();
    assert_eq!(restored["portraits"], json!({"tired":"tired.png"}));
    assert_eq!(restored["files"]["main"], "tired.png");
    assert!(restored.get("portrait_reference").is_none());
    assert!(restored["portrait_layouts"].get("normal").is_none());
    assert_eq!(
        restored["portrait_layouts"]["tired"],
        meta["portrait_layouts"]["tired"]
    );
    let old_image = meta["portraits"]["normal"].as_str().unwrap();
    assert!(!project.assets.contains_key(&format!(
        "assets/user/character/demo.player_extra/{old_image}"
    )));

    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("source");
    let output = temp.path().join("restored.lommod");
    project.save_to(&source).unwrap();
    let saved = Project::open(&source).unwrap();
    saved.export(&output).unwrap();
    let result = Project::open(&output).unwrap();
    assert_eq!(result.stories, original.stories);
    assert!(result.assets.same_contents(&saved.assets).unwrap());
    assert_eq!(
        package::inspect_package(&output).unwrap()["source_lua_match"],
        true
    );
    assert_eq!(std::fs::read(&fixture).unwrap(), original_file);
}

#[test]
fn scales_preserve_small_large_and_fractional_values_and_reject_invalid_input() {
    for scale in [0.01, 25.5, 280.5, 2500.0] {
        let mut meta: Value = project().assets["assets/user/character/demo.xia/content.json"].json()
        .unwrap();
        meta["scale"] = json!(scale);
        let normalized = content::normalize_content_metadata(&meta).unwrap();
        assert_eq!(normalized["scale"].as_f64(), Some(scale));
        assert!(normalized["portraits"].get("normal").is_none());
        assert_eq!(
            content::content_metadata_payload(&normalized)["extends"],
            "special825"
        );
        for node in [
            json!({"id":"scale","type":"overlay","action":"show","slot":"art","image":"user:demo.image","scale":scale}),
            json!({"id":"scale","type":"custom_cg","action":"show","image":"user:demo.image","scale":scale}),
        ] {
            validate::validate_story(
                &json!({"id":"main","start":"scale","nodes":[node,{"id":"end1","type":"end"}]}),
            )
            .unwrap();
        }
    }
    for value in [json!(0), json!(-1), json!(true), json!("NaN"), json!(1e100)] {
        assert!(content::positive_scale(&value, "scale").is_err());
    }
}
