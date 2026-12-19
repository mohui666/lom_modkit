use lom_core::{codegen, package, project::Project, validate};
use serde_json::json;
use std::{fs, path::Path};

#[test]
fn curve_and_blend_are_opt_in_and_keep_legacy_scripts_byte_for_byte() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/released-1.5.11-render-base.lommod");
    let original = fs::read(&fixture).unwrap();
    let old = package::read_package(&fixture).unwrap();
    let mut p = Project::open(&fixture).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let plain = dir.join("plain.lommod");
    p.export(&plain).unwrap();
    assert_eq!(
        package::read_package(&plain).unwrap()["lua/main.lua"],
        old["lua/main.lua"]
    );
    let ns = p.stories.get_mut("main").unwrap()["nodes"]
        .as_array_mut()
        .unwrap();
    ns.splice(0..0,[
        json!({"id":"walk","type":"move","character":"player","from":"L1","to":"M","curve":"smooth","arc_y":85,"duration":1.5}),
        json!({"id":"adjust","type":"offset","character":"player","x":-50,"y":0,"duration":0.5,"arc_x":-7,"curve":"brake"}),
        json!({"id":"mix","type":"music","name":"戰鬥_002","op":"play","crossfade":1.25}),
    ]);
    p.stories.get_mut("main").unwrap()["start"] = json!("walk");
    p.save_to(&dir.join("edited")).unwrap();
    let edited = Project::open(&dir.join("edited")).unwrap();
    let edited_package = dir.join("edited.lommod");
    edited.export(&edited_package).unwrap();
    let r = Project::open(&edited_package).unwrap();
    assert_eq!(r.stories, edited.stories);
    assert!(r.assets.same_contents(&edited.assets).unwrap());
    assert_eq!(r.manifest["min_host_version"], "1.8.0");
    let mut entries = package::read_package(&edited_package).unwrap();
    let lua = std::str::from_utf8(&entries["lua/main.lua"]).unwrap();
    assert!(
        lua.contains(r#"mod_character_move_preserve("player", "L1", "M", 1.5, "smooth", 0, 85)"#),
        "{lua}"
    );
    assert!(
        lua.contains(r#"mod_character_layout("player", -50, 0, -1, false, 0.5, "brake", -7, 0)"#)
    );
    assert!(lua.contains(r#"mod_music_crossfade("戰鬥_002", 1.25)"#));
    let low = dir.join("low.lommod");
    let mut mismatched = entries.clone();
    mismatched.remove("package-content.sha256");
    let mut meta: serde_json::Value = serde_json::from_slice(&mismatched["manifest.json"]).unwrap();
    meta["min_host_version"] = "1.7.11".into();
    mismatched.insert(
        "manifest.json".into(),
        lom_core::stable_json(&meta).unwrap(),
    );
    package::write_package(mismatched, &low).unwrap();
    assert!(Project::open(&low).is_err());
    entries.remove("package-content.sha256");
    entries
        .get_mut("lua/main.lua")
        .unwrap()
        .extend_from_slice(b"\nerror('unrelated Lua')\n");
    let altered = dir.join("altered.lommod");
    package::write_package(entries, &altered).unwrap();
    assert!(Project::open(&altered).is_err());
    assert_eq!(fs::read(fixture).unwrap(), original);
}

#[test]
fn group_movement_supports_curves_and_rejects_invalid_or_unbounded_input() {
    let mut story = json!({"id":"main","start":"a","nodes":[
        {"id":"a","type":"parallel","actions":[{"type":"move","character":"user:demo.actor","from":"M","to":"L1","curve":"ease_in","arc_x":4.5,"duration":2},{"type":"music","name":"戰鬥_002","crossfade":1.5}]},
        {"id":"z","type":"end"}]});
    let lua = codegen::compile_story(&story, None, None, None).unwrap();
    assert!(lua.contains(
        r#"mod_character_move_preserve("user:demo.actor", "M", "L1", 2, "ease_in", 4.5, 0)"#
    ));
    assert!(validate::needs_performance_host(&story));
    for (i, k, v) in [
        (0, "curve", json!("jump")),
        (0, "arc_x", json!(9000.)),
        (0, "arc_y", json!(1e60)),
        (1, "crossfade", json!(-1.)),
        (1, "op", json!("stop")),
    ] {
        let orig = story.clone();
        story["nodes"][0]["actions"][i][k] = v;
        assert!(validate::validate_story(&story).is_err(), "{k}");
        story = orig;
    }
}

#[test]
fn alternate_readings_keep_their_files_without_becoming_playable_lines() {
    let mut project = Project::new();
    let wav = include_bytes!(
        "../../../samples/showcase3/assets/user/audio/showcase.lin_greeting/lin_greeting.wav"
    );
    for id in ["takes.first", "takes.second", "takes.unused"] {
        let root = format!("assets/user/audio/{id}");
        let meta = json!({"id":id,"name":id,"schema":1,"content_schema":1,"type":"audio","audio_kind":"sound","files":{"main":"line.wav"}});
        project.assets.insert(
            format!("{root}/content.json"),
            lom_core::stable_json(&meta).unwrap(),
        );
        project
            .assets
            .insert(format!("{root}/line.wav"), wav.to_vec());
    }
    project.stories.insert("main".into(),json!({"id":"main","story_schema":2,"start":"hello","nodes":[
        {"id":"hello","type":"say","character":"player","text":"一","voice":"user:takes.first",
        "_editor":{"dialogue_takes":[{"text":"二","voice":"user:takes.second"},{"text":"三","voice":""}],
        "remark":"user:takes.unused"}},
        {"id":"end","type":"end"}
    ]}));
    let temp = tempfile::tempdir().unwrap();
    let out = temp.path().join("takes.lommod");
    project.export(&out).unwrap();
    let entries = package::read_package(&out).unwrap();
    let lua = std::str::from_utf8(&entries["lua/main.lua"]).unwrap();
    assert!(lua.contains("user:takes.first"));
    assert!(!lua.contains("user:takes.second"));
    assert!(!entries.keys().any(|k| k.contains("/takes.unused/")));
    let mut reopened = Project::open(&out).unwrap();
    for id in ["takes.first", "takes.second"] {
        let path = format!("assets/user/audio/{id}/line.wav");
        assert_eq!(&*reopened.assets.get(&path).unwrap().read().unwrap(), wav);
    }
    let n = &mut reopened.stories.get_mut("main").unwrap()["nodes"][0];
    let next = n["_editor"]["dialogue_takes"][0].clone();
    n["_editor"]["dialogue_takes"][0] = json!({"text":n["text"],"voice":n["voice"]});
    n["voice"] = next["voice"].clone();
    n["text"] = next["text"].clone();
    let edited = temp.path().join("second.lommod");
    reopened.export(&edited).unwrap();
    let saved = Project::open(&edited).unwrap();
    assert_eq!(saved.stories, reopened.stories);
    assert!(saved.assets.same_contents(&reopened.assets).unwrap());
    reopened.stories.get_mut("main").unwrap()["nodes"][0]["_editor"]["dialogue_takes"][0]
        ["voice"] = json!("user:../line");
    let err = reopened
        .export(&temp.path().join("bad.lommod"))
        .unwrap_err();
    assert!(format!("{err:#}").contains("hello"));
}
