use lom_core::{codegen, package, project::Project, validate};
use serde_json::json;
use std::path::Path;

#[test]
fn march_allows_arbitrary_pairs_and_returns_but_checks_every_point() {
    let mut story = json!({"id":"main","start":"go","nodes":[
        {"id":"go","type":"cg","action":"show","kind":"march","key":"Home","key2":"K2"},
        {"id":"end","type":"end"}]});
    let lua = codegen::compile_story(&story, None, None, None).unwrap();
    assert!(lua.contains("mainui.ShowMap(\"Home\", \"K2\")"));
    story["nodes"][0]["key2"] = json!("Home");
    assert!(validate::validate_story(&story).is_err());
    for bad in [
        json!(["Unknown"]),
        json!([1]),
        json!(["A1", "A1"]),
        json!(["Home"]),
        json!(["A1", "Home"]),
    ] {
        story["nodes"][0]["waypoints"] = bad;
        assert!(validate::validate_story(&story).is_err());
    }
    story["nodes"][0]["waypoints"] = json!(["A1"]);
    validate::validate_story(&story).unwrap();
    for [from, to] in validate::march_routes() {
        let node = &mut story["nodes"][0];
        node.as_object_mut().unwrap().remove("waypoints");
        node["key"] = json!(from);
        node["key2"] = json!(to);
        validate::validate_story(&story).unwrap();
    }
}

#[test]
fn automatic_march_fills_roads_and_preserves_explicit_stops() {
    let mut node = json!({"key":"Home","key2":"K2","auto_route":true});
    assert_eq!(
        validate::resolved_march_path(&node).unwrap(),
        ["Home", "A1", "J3", "K1", "K2"]
    );
    node["waypoints"] = json!(["D1", "Home", "J3"]);
    assert_eq!(
        validate::resolved_march_path(&node).unwrap(),
        ["Home", "D1", "Home", "A1", "J3", "K1", "K2"]
    );
    for &from in validate::march_points() {
        for &to in validate::march_points() {
            if from == to {
                continue;
            }
            let node = json!({"key":from,"key2":to,"auto_route":true});
            if from == "C" || to == "C" {
                assert!(validate::resolved_march_path(&node).is_err());
                continue;
            }
            let route = validate::resolved_march_path(&node).unwrap();
            assert_eq!(route.first(), Some(&from));
            assert_eq!(route.last(), Some(&to));
            assert_eq!(
                route
                    .iter()
                    .collect::<std::collections::BTreeSet<_>>()
                    .len(),
                route.len()
            );
            for leg in route.windows(2) {
                assert!(validate::march_graph()[leg[0]].contains(leg[1]));
            }
        }
    }
}

#[test]
fn released_package_accepts_march_and_keeps_lua_ownership() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/released-1.5.11-render-base.lommod");
    let mut project = Project::open(&fixture).unwrap();
    let main = project.stories.get_mut("main").unwrap();
    let pick = json!({"id":"go","type":"cg","kind":"march","action":"show",
        "key":"Home","waypoints":["J3"],"auto_route":true,"key2":"K2"});
    main["nodes"].as_array_mut().unwrap().insert(0, pick);
    main["start"] = json!("go");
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
    let text = std::str::from_utf8(lua).unwrap();
    let calls: Vec<_> = text
        .lines()
        .filter(|line| line.contains("mainui.") && line.contains("Map("))
        .map(str::trim)
        .collect();
    assert_eq!(
        calls,
        [
            r#"runwait(mainui.ShowMap("Home", "A1"))"#,
            r#"runwait(mainui.ShowMap("A1", "J3"))"#,
            r#"runwait(mainui.ShowMap("J3", "K1"))"#,
            r#"runwait(mainui.ShowMap("K1", "K2"))"#,
            "runwait(mainui.HideMap())",
        ]
    );
    let changed = text.replace("J3", "D1");
    assert_ne!(changed.as_bytes(), lua);
    *lua = changed.into_bytes();
    let tampered = dir.path().join("tampered.lommod");
    package::write_package(entries, &tampered).unwrap();
    assert!(Project::open(&tampered).is_err());
}
