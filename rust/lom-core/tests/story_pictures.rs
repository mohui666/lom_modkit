use lom_core::{content_edit, package, project::Project, release};
use serde_json::json;
use std::path::Path;

fn picture_project(content_type: &str, picture_kind: &str) -> Project {
    let mut project = Project::new();
    project.manifest["min_host_version"] = json!("1.4.1");
    let mut meta = json!({"schema":1,"content_schema":1,"id":"demo.art","type":content_type,
        "name":"自带图片","files":{"main":"icon.png"}});
    if content_type == "martial" {
        meta["levels"] = json!([{"points":10}]);
    }
    let prefix = format!("assets/user/{content_type}/demo.art");
    project.assets.insert(
        format!("{prefix}/content.json"),
        serde_json::to_vec(&meta).unwrap(),
    );
    project.assets.insert(
        format!("{prefix}/icon.png"),
        include_bytes!(
            "../../../samples/showcase3/assets/user/character/showcase.lin_deng/normal.png"
        )
        .to_vec(),
    );
    project.stories.insert(
        "main".into(),
        json!({"story_schema":2,"id":"main","start":"show","nodes":[
            {"id":"show","type":"cg","kind":picture_kind,"action":"show","key":"user:demo.art"},
            {"id":"hide","type":"cg","kind":picture_kind,"action":"hide"},
            {"id":"end","type":"end"}
        ]}),
    );
    project
}

#[test]
fn every_story_picture_packages_and_protects_images_and_item_manual_icons() {
    let root = tempfile::tempdir().unwrap();
    for content_type in ["image", "item", "martial"] {
        for kind in ["picture", "item", "event", "big"] {
            let mut project = picture_project(content_type, kind);
            let key = format!("assets/user/{content_type}/demo.art/content.json");
            assert!(content_edit::remove(&mut project, &key).is_err());
            let diagnostics = release::run_preflight(&project, release::Profile::Editing, "1.5.13");
            assert!(
                !diagnostics
                    .iter()
                    .any(|issue| issue.severity == "error" || issue.code == "unused_content"),
                "{diagnostics:?}"
            );
            let output = root.path().join(format!("{content_type}-{kind}.lommod"));
            project.export(&output).unwrap();
            let entries = package::read_package(&output).unwrap();
            assert!(entries.contains_key(&format!("assets/user/{content_type}/demo.art/icon.png")));
            let reopened = Project::open(&output).unwrap();
            assert_eq!(reopened.stories, project.stories);
            assert_eq!(
                reopened.manifest["min_host_version"],
                if content_type == "image" && kind == "big" {
                    "1.5.9"
                } else if content_type == "image" && kind == "event" {
                    "1.4.2"
                } else {
                    "1.5.13"
                }
            );
            assert!(release::unused_asset_paths(
                &project.stories,
                &project.assets.keys().cloned().collect::<Vec<_>>()
            )
            .is_empty());
        }
    }
}

#[test]
fn item_icon_and_gameplay_reference_can_share_the_same_definition() {
    let root = tempfile::tempdir().unwrap();
    let mut project = picture_project("item", "item");
    project.stories.get_mut("main").unwrap()["nodes"]
        .as_array_mut()
        .unwrap()
        .insert(
            1,
            json!({"id":"give","type":"item","kind":"misc","item":"user:demo.art","count":1}),
        );
    project.export(&root.path().join("item.lommod")).unwrap();
    project.stories.get_mut("main").unwrap()["nodes"][1]["kind"] = json!("special");
    assert!(project
        .export(&root.path().join("wrong-category.lommod"))
        .is_err());
    project.assets.clear();
    let diagnostics = release::run_preflight(&project, release::Profile::Editing, "1.5.13");
    assert!(diagnostics.iter().any(|issue| issue.code == "missing_image"
        && issue.story_id == "main"
        && issue.node_id == "show"));
}

#[test]
fn released_picture_package_can_be_edited_saved_exported_and_reopened() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/released-1.5.8-big-picture.lommod");
    let original = std::fs::read(&fixture).unwrap();
    let mut project = Project::open(&fixture).unwrap();
    // Keep its actual historical source/assets; change the formerly unsupported display channel.
    let story = project.stories.get_mut("main").unwrap();
    story["nodes"].as_array_mut().unwrap().drain(..2);
    story["start"] = json!("big");
    story["nodes"][0]["kind"] = json!("item");
    story["nodes"][0].as_object_mut().unwrap().remove("fade_in");
    for node in story["nodes"].as_array_mut().unwrap() {
        if node["id"] == "hide_big" {
            node["kind"] = json!("item");
        }
    }
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("edited");
    project.save_to(&source).unwrap();
    let saved = Project::open(&source).unwrap();
    let output = root.path().join("edited.lommod");
    saved.export(&output).unwrap();
    let reopened = Project::open(&output).unwrap();
    assert_eq!(reopened.stories, saved.stories);
    assert!(reopened.assets.same_contents(&saved.assets).unwrap());
    assert_eq!(std::fs::read(fixture).unwrap(), original);
    let mut entries = package::read_package(&output).unwrap();
    assert!(String::from_utf8_lossy(&entries["lua/main.lua"])
        .contains("ShowItemPicture(\"user:test.image\")"));
    entries.remove("package-content.sha256");
    entries
        .get_mut("lua/main.lua")
        .unwrap()
        .extend_from_slice(b"\nerror('unrelated replacement')\n");
    let tampered = root.path().join("tampered.lommod");
    package::write_package(entries, &tampered).unwrap();
    assert!(Project::open(&tampered).is_err());
}

#[test]
fn development_icon_survives_release_and_removal_checks() -> anyhow::Result<()> {
    for managed in [false, true] {
        let mut p = picture_project("image", "picture");
        let def = json!({"name":"配置","points":10,"template":"new_Medi","money":1,"sect":1,"icon":"user:demo.art"});
        let mut node = json!({"id":"show","type":"develop","key":"pill"});
        if managed {
            node["library"] = json!(true);
            p.manifest["development_library"]["pill"] = def;
        } else {
            node.as_object_mut()
                .unwrap()
                .extend(def.as_object().unwrap().clone());
        }
        p.stories.get_mut("main").unwrap()["nodes"] = json!([node,{"id":"end","type":"end"}]);
        let issues = release::run_preflight(&p, release::Profile::Release, "1.8.9");
        assert!(
            !issues.iter().any(|issue| matches!(
                issue.code.as_str(),
                "unused_content"
                    | "unused_critical_asset"
                    | "missing_image"
                    | "invalid_development_project"
            )),
            "{issues:?}"
        );
        let assets = p.assets.keys().cloned().collect::<Vec<_>>();
        let stats = release::statistics_with_manifest(&p.stories, &p.manifest, Some(&assets));
        assert_eq!(stats["images"], 1);
        assert_eq!(stats["unused_assets"], 0);
        let metadata = "assets/user/image/demo.art/content.json";
        assert!(content_edit::remove(&mut p, metadata).is_err());
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("icon.lommod");
        p.export(&file)?;
        let reopened = Project::open_for_editing(&file)?;
        assert!(reopened.assets.contains_key(metadata));
        let row = if managed {
            &mut p.manifest["development_library"]["pill"]
        } else {
            &mut p.stories.get_mut("main").unwrap()["nodes"][0]
        };
        row["icon"] = json!("user:demo.unknown");
        let errors = release::run_preflight(&p, release::Profile::Release, "1.8.9");
        for code in ["missing_image", "unused_content", "unused_critical_asset"] {
            assert!(
                errors.iter().any(|issue| issue.code == code),
                "{code} {errors:?}"
            );
        }
        assert!(p.export(&dir.path().join("missing.lommod")).is_err());
    }
    Ok(())
}
