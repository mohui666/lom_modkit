use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

fn cli(args: &[&str]) -> (i32, Value) {
    let result = Command::new(env!("CARGO_BIN_EXE_lomc"))
        .args(args)
        .arg("--json")
        .output()
        .unwrap();
    (
        result.status.code().unwrap(),
        serde_json::from_slice(&result.stdout)
            .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&result.stderr))),
    )
}
fn recipe(path: &Path, value: &Value) {
    fs::write(path, serde_json::to_vec(value).unwrap()).unwrap();
}

#[test]
fn sdk_bundles_the_complete_skill_and_checks_conflicts_before_writing() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("sdk");
    let skill = target.join("skill/lom-modkit-authoring");
    let original = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/lom-modkit-authoring");
    let args = ["sdk", "-o", target.to_str().unwrap()];
    let (code, report) = cli(&args);
    assert_eq!(code, 0, "{report}");
    let mut vsix =
        zip::ZipArchive::new(fs::File::open(target.join("lom-modkit.vsix")).unwrap()).unwrap();
    let metadata: Value =
        serde_json::from_reader(vsix.by_name("extension/package.json").unwrap()).unwrap();
    assert_eq!(metadata["version"], env!("CARGO_PKG_VERSION"));
    for file in [
        "extension.vsixmanifest",
        "extension/extension.js",
        "extension/language.js",
        "extension/project.js",
    ] {
        assert!(vsix.by_name(file).unwrap().size() > 64);
    }
    for section in ["", "agents", "references", "scripts"] {
        for entry in fs::read_dir(original.join(section)).unwrap() {
            let file = entry.unwrap().path();
            if file.is_file() {
                let path = file.strip_prefix(&original).unwrap();
                assert!(
                    fs::read(skill.join(path)).unwrap() == fs::read(&file).unwrap(),
                    "{path:?}"
                );
            }
        }
    }
    let other = dir.path().join("existing");
    let edited = other.join("skill/lom-modkit-authoring/scripts/review_audio.py");
    fs::create_dir_all(edited.parent().unwrap()).unwrap();
    fs::write(&edited, "custom").unwrap();
    assert_ne!(cli(&["sdk", "-o", other.to_str().unwrap()]).0, 0);
    assert_eq!(fs::read_to_string(edited).unwrap(), "custom");
    assert!(!other.join("lom_modkit/contract.json").exists());
}
#[test]
fn catalog_filter_writes_full_matching_rows_and_only_summarizes_stdout() {
    let directory = tempfile::tempdir().unwrap();
    let output = directory.path().join("catalog.json");
    let (code, summary) = cli(&[
        "schema",
        "catalog",
        "--filter",
        "ARTIST1",
        "-o",
        output.to_str().unwrap(),
        "--summary",
    ]);
    assert_eq!(code, 0, "{summary}");
    let catalog = lom_core::load_json(&output).unwrap();
    assert_eq!(catalog["schema"], 3);
    let expected = lom_core::validate::editor_data()["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == "artist1")
        .unwrap()
        .clone();
    assert!(catalog["characters"]
        .as_array()
        .unwrap()
        .contains(&expected));
    assert_eq!(
        summary["counts"]["characters"],
        catalog["characters"].as_array().unwrap().len()
    );
    assert_eq!(summary["output"], output.to_str().unwrap());
    assert_eq!(summary["section"], "catalog");
    assert!(summary.get("characters").is_none());
    assert!(serde_json::to_vec(&summary).unwrap().len() < 4096);
    let (code, chinese) = cli(&["schema", "catalog", "--filter", "武师"]);
    assert_eq!(code, 0, "{chinese}");
    assert!(chinese["characters"]
        .as_array()
        .unwrap()
        .contains(&expected));
}

#[test]
fn summaries_require_an_output_and_unmatched_catalog_entries_stay_empty() {
    let (code, error) = cli(&["schema", "nodes", "--summary"]);
    assert_eq!(code, 1);
    assert_eq!(error["ok"], false);
    let directory = tempfile::tempdir().unwrap();
    let project = directory.path().join("project");
    lom_core::project::Project::new().save_to(&project).unwrap();
    let output = directory.path().join("read.json");
    let (code, summary) = cli(&[
        "project-read",
        project.to_str().unwrap(),
        "-o",
        output.to_str().unwrap(),
        "--summary",
    ]);
    assert_eq!(code, 0, "{summary}");
    assert_eq!(summary["counts"]["chapters"], 1);
    assert_eq!(summary["counts"]["nodes"], 2);
    let read = lom_core::load_json(output).unwrap();
    let stories = read["project"]["stories"].as_object().unwrap();
    assert_eq!(stories.len(), 1);
    assert_eq!(stories["main"]["nodes"].as_array().unwrap().len(), 2);
    let (code, error) = cli(&["schema", "nodes", "--filter", "show"]);
    assert_eq!(code, 1);
    assert_eq!(error["ok"], false);
    let (code, catalog) = cli(&[
        "schema",
        "catalog",
        "--filter",
        "__no_catalog_entry_7f6382__",
    ]);
    assert_eq!(code, 0, "{catalog}");
    // Missing sections and an empty object must not pass as "no matches".
    let original = lom_core::validate::editor_data().as_object().unwrap();
    let filtered = catalog.as_object().unwrap();
    assert_eq!(filtered.len(), original.len());
    assert_eq!(catalog["schema"], 3);
    for (key, value) in original {
        let expected = match value {
            Value::Array(_) => json!([]),
            Value::Object(_) => json!({}),
            metadata => metadata.clone(),
        };
        assert_eq!(filtered.get(key), Some(&expected), "{key}");
    }
}
#[test]
fn all_showcase_nodes_and_assets_roundtrip_through_declarative_cli() {
    let dir = tempfile::tempdir().unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../samples/showcase3")
        .canonicalize()
        .unwrap();
    let (code, read) = cli(&["project-read", source.to_str().unwrap()]);
    assert_eq!(code, 0, "{read}");
    let mut request = read["project"].clone();
    request["manifest"]["name"] = json!("CLI 对象工程");
    request["stories"]["main"]["title"] = json!("CLI 第一章");
    let input = dir.path().join("request.json");
    recipe(&input, &request);
    let output = dir.path().join("project");
    let (code, result) = cli(&[
        "project",
        input.to_str().unwrap(),
        "-o",
        output.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{result}");
    let before = lom_core::project::Project::open(&source).unwrap();
    let after = lom_core::project::Project::open(&output).unwrap();
    assert!(before.assets.same_contents(&after.assets).unwrap());
    assert_eq!(before.paths, after.paths);
    assert_eq!(
        before.manifest["campaign_id"],
        after.manifest["campaign_id"]
    );
    assert_eq!(before.stories.len(), after.stories.len());
    let package = dir.path().join("story.lommod");
    let (code, result) = cli(&[
        "export",
        output.to_str().unwrap(),
        "-o",
        package.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{result}");
    let (code, result) = cli(&["inspect", package.to_str().unwrap()]);
    assert_eq!(code, 0, "{result}");
    let reopened = lom_core::project::Project::open(&package).unwrap();
    assert_eq!(after.stories, reopened.stories);
    assert_eq!(lom_core::project::Project::open(&source).unwrap(), before);
}

#[test]
fn bad_nodes_and_asset_paths_do_not_start_writing() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("request.json");
    let output = dir.path().join("project");
    let cases = [
        json!({"unknown":true}),
        json!({"stories":{"main":{"id":"main","start":"s","nodes":[{"id":"s","type":"say","mode":"narrative","text":"hi","goto":"missing"}]}}}),
        json!({"assets":{"assets/../../escape":"input.png"}}),
        json!({"manifest":{"id":"INVALID ID"}}),
    ];
    for value in cases {
        recipe(&input, &value);
        let (code, result) = cli(&[
            "project",
            input.to_str().unwrap(),
            "-o",
            output.to_str().unwrap(),
        ]);
        assert_eq!(code, 1, "{result}");
        assert_eq!(result["ok"], false);
        assert!(!output.exists(), "failed request wrote output: {result}");
    }
}

#[test]
fn deletions_require_save_as_and_unrelated_outputs_are_preserved() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("original");
    let mut project = lom_core::project::Project::new();
    let mut extra = project.stories["main"].clone();
    extra["id"] = json!("extra");
    project.stories.insert("extra".into(), extra);
    project.save_to(&root).unwrap();
    let input = dir.path().join("request.json");
    recipe(
        &input,
        &json!({"source":root,"stories":{"main":project.stories["main"]}}),
    );
    let (code, result) = cli(&[
        "project",
        input.to_str().unwrap(),
        "-o",
        root.to_str().unwrap(),
    ]);
    assert_eq!(code, 1, "{result}");
    assert_eq!(
        lom_core::project::Project::open(&root)
            .unwrap()
            .stories
            .len(),
        2
    );
    let target = dir.path().join("copy");
    let (code, result) = cli(&[
        "project",
        input.to_str().unwrap(),
        "-o",
        target.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{result}");
    assert_eq!(
        lom_core::project::Project::open(&target)
            .unwrap()
            .stories
            .len(),
        1
    );
    let original = fs::read(target.join("manifest.json")).unwrap();
    recipe(&input, &json!({"manifest":{"name":"should not overwrite"}}));
    assert_eq!(
        cli(&[
            "project",
            input.to_str().unwrap(),
            "-o",
            target.to_str().unwrap()
        ])
        .0,
        1
    );
    assert_eq!(fs::read(target.join("manifest.json")).unwrap(), original);
}

#[test]
fn csharp_export_is_request_relative_and_never_overwrites() {
    let dir = tempfile::tempdir().unwrap();
    let request = dir.path().join("plugin.json");
    let args = ["csharp-export", request.to_str().unwrap()];
    for invalid in [
        json!({"extension":"../bad","output":"out"}),
        json!({"extension":"demo.plugin","output":"out","typo":true}),
    ] {
        recipe(&request, &invalid);
        assert_ne!(cli(&args).0, 0);
        assert!(!dir.path().join("out").exists());
    }
    recipe(&request, &json!({"extension":"demo.plugin","output":"out"}));
    let (code, report) = cli(&args);
    assert_eq!(code, 0, "{report}");
    let path = dir
        .path()
        .join("out/LoM.Development.demo.plugin/Project.cs");
    assert!(fs::read_to_string(&path).unwrap().contains("demo.plugin"));
    fs::write(&path, "edited").unwrap();
    assert_ne!(cli(&args).0, 0);
    assert_eq!(fs::read_to_string(&path).unwrap(), "edited");
}
