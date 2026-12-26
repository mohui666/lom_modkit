//! The source of a version comparison or a proposed edit may be an old
//! release. Reading it must never publish an upgrade into the author's files.
use lom_core::{devtools::request, migration, package, project::Project};
use serde_json::{json, Value};
use std::{fs, path::Path};

fn old_story() -> Value {
    json!({"story_schema":2,"id":"main","start":"say1","title":"旧章节","nodes":[
        {"id":"say1","type":"say","mode":"narrative","text":"原文"},
        {"id":"roll","type":"dice","check":"S0205_01_001",
         "options":[{"goto_失败":"end1","goto_成功":"end1","goto_大成功":"end1"}]},
        {"id":"end1","type":"end"}
    ]})
}

fn source_bytes() -> Vec<u8> {
    format!("\u{feff} {}\r\n", old_story()).into_bytes()
}

fn put_source(project: &Project, dir: &Path) {
    fs::create_dir_all(dir.join("story")).unwrap();
    fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec(&project.manifest).unwrap(),
    )
    .unwrap();
    fs::write(dir.join("story/original.json"), source_bytes()).unwrap();
}

fn assert_untouched(dir: &Path) {
    let story = dir.join("story");
    assert_eq!(
        fs::read(story.join("original.json")).unwrap(),
        source_bytes()
    );
    assert_eq!(fs::read_dir(story).unwrap().count(), 1);
    assert_eq!(fs::read_dir(dir).unwrap().count(), 2);
}

#[test]
fn snapshots_migrate_single_and_directory_chapters_only_in_memory() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("old");
    put_source(&Project::new(), &root);
    let file = root.join("story/original.json");
    let expected = migration::migrate_story(&old_story()).unwrap();
    assert!(expected.changed && expected.document["nodes"][1]["bands"].is_array());
    for path in [&file, &root] {
        let snapshot = Project::open_read_only(path).unwrap();
        assert_eq!(snapshot.stories["main"], expected.document);
        assert_eq!(snapshot.paths["main"], Path::new("original.json"));
        let editable = Project::open_read_only_for_editing(path).unwrap();
        assert_eq!(editable.stories, snapshot.stories);
        assert_untouched(&root);
    }
    // Normal editing still backs up and migrates this same input.
    let opened = Project::open_for_editing(&root).unwrap();
    assert_eq!(opened.stories["main"], expected.document);
    assert_eq!(
        fs::read(root.join("story/original.json.pre-migration-v2.bak")).unwrap(),
        source_bytes()
    );
    assert_eq!(lom_core::load_json(file).unwrap(), expected.document);
}

#[test]
fn querying_previewing_and_writing_a_copy_leave_all_three_versions_intact() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let p = Project::new();
    let sides = ["ours", "base", "theirs"];
    for name in sides {
        put_source(&p, &dir.join(name));
    }
    let execute = |v: Value| request::execute(&v, dir);
    assert!(execute(json!({"action":"unknown","project":"ours"})).is_err());
    assert_untouched(&dir.join("ours"));
    let r = execute(json!({"action":"revision","project":"ours"})).unwrap();
    assert_eq!(r["written"], false);
    assert_untouched(&dir.join("ours"));
    for request in [
        json!({"action":"checks","project":"ours"}),
        json!({"action":"diff","project":"ours","other":"theirs"}),
        json!({"action":"merge","project":"ours","other":"theirs","base":"base"}),
    ] {
        let result = execute(request).unwrap();
        assert_eq!(result["written"], false);
        assert_eq!(result["revision"], r["revision"]);
    }
    let mut edit = json!({"action":"patch","project":"ours","expected_revision":r["revision"],
        "edits":[{"story":"main","node":"say1","path":"/text","value":"修订"}]});
    let preview = execute(edit.clone()).unwrap();
    assert_eq!(preview["written"], false);
    edit["output"] = json!("new");
    let saved = execute(edit).unwrap();
    assert_eq!(saved["written"], true);
    assert_eq!(saved["output_revision"], preview["candidate_revision"]);
    let copy = Project::open(&dir.join("new")).unwrap();
    assert_eq!(copy.stories["main"]["nodes"][0]["text"], "修订");
    assert!(copy.stories["main"]["nodes"][1]["bands"].is_array());
    let output = copy.export(&dir.join("copy.lommod")).unwrap();
    assert_eq!(
        Project::open_read_only(&output).unwrap().stories,
        copy.stories
    );
    for name in sides {
        assert_untouched(&dir.join(name));
    }
}

#[test]
fn editable_snapshot_splits_imported_actions_but_archival_snapshot_keeps_the_source() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("script.json");
    let story = json!({"id":"script","story_schema":2,"start":"line","nodes":[
        {"type":"native_action","id":"line","goto":"end","operations":[
            {"kind":"assign","target":{"kind":"name","name":"x"},"value":{"kind":"literal","value":1}},
            {"kind":"assign","target":{"kind":"name","name":"x"},"value":{"kind":"literal","value":2}}
        ]},
        {"type":"end","id":"end"}
    ]});
    let raw = serde_json::to_vec(&story).unwrap();
    fs::write(&file, &raw).unwrap();
    let snapshot = Project::open_read_only(&file).unwrap();
    assert_eq!(snapshot.stories["script"], story);
    let editable = Project::open_read_only_for_editing(&file).unwrap();
    let steps = editable.stories["script"]["nodes"].as_array().unwrap();
    assert_eq!(steps.len(), 3);
    assert_eq!(steps[1]["goto"], "end");
    assert!(editable
        .matches_saved_story("script", &story, &editable.stories["script"])
        .unwrap());
    assert_eq!(fs::read(file).unwrap(), raw);
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
}

#[test]
fn released_package_can_be_copied_and_edited_but_mismatched_lua_still_fails_both_reads() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let original = include_bytes!("fixtures/released-1.5.9-filters.lommod");
    let old = dir.join("old.lommod");
    fs::write(&old, original).unwrap();
    let snapshot = Project::open_read_only(&old).unwrap();
    let mut p = Project::open_read_only_for_editing(&old).unwrap();
    assert_eq!(snapshot.stories, p.stories);
    p.stories.get_mut("main").unwrap()["nodes"][0]["duration"] = json!(0.8);
    p.save_to(&dir.join("edited")).unwrap();
    let saved = Project::open_read_only(&dir.join("edited")).unwrap();
    let output = saved.export(&dir.join("copy.lommod")).unwrap();
    let reopened = Project::open_read_only(&output).unwrap();
    assert_eq!(reopened.stories, saved.stories);
    assert_eq!(reopened.stories["main"]["nodes"][0]["duration"], 0.8);
    assert_eq!(fs::read(old).unwrap().as_slice(), original);

    let mut entries = package::read_package(&output).unwrap();
    entries.remove("package-content.sha256");
    entries
        .get_mut("lua/main.lua")
        .unwrap()
        .extend_from_slice(b"\nerror('unrelated Lua')\n");
    let unrelated = dir.join("unrelated.lommod");
    package::write_package(entries, &unrelated).unwrap();
    assert!(Project::open_read_only(&unrelated).is_err());
    assert!(Project::open_read_only_for_editing(&unrelated).is_err());
}
