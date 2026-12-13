use super::*;

fn app(ctx: &egui::Context) -> App {
    let mut app = App::from_context(ctx, None, None);
    app.recovery_candidates.clear();
    app.auto_save_project = false;
    app
}

#[test]
fn separate_editors_transfer_steps_through_copy_and_paste_events_and_undo_once() {
    let source_ctx = egui::Context::default();
    let target_ctx = egui::Context::default();
    let mut source = app(&source_ctx);
    source.project.stories.get_mut("main").unwrap()["nodes"] = json!([
        {"id":"line","type":"choice","options":[{"text":"line","goto":"pause"}]},
        {"id":"pause","type":"wait","seconds":2}
    ]);
    source.multiselect = BTreeSet::from([0, 1]);
    let output = source_ctx.run(
        egui::RawInput {
            events: vec![egui::Event::Copy],
            ..Default::default()
        },
        |ctx| source.shortcuts(ctx),
    );
    let text = output
        .platform_output
        .commands
        .into_iter()
        .find_map(|command| {
            if let egui::OutputCommand::CopyText(text) = command {
                Some(text)
            } else {
                None
            }
        })
        .unwrap();
    let mut target = app(&target_ctx);
    let before = snapshot(&target.project);
    assert!(target.clipboard.is_empty());
    let _ = target_ctx.run(
        egui::RawInput {
            events: vec![egui::Event::Paste(text)],
            ..Default::default()
        },
        |ctx| target.shortcuts(ctx),
    );
    target.track();
    target.flush();
    let nodes = target.story()["nodes"].as_array().unwrap();
    assert_eq!(nodes.len(), 4);
    assert_eq!(nodes[1]["options"][0]["text"], "line");
    assert_eq!(nodes[1]["options"][0]["goto"], nodes[2]["id"]);
    assert_ne!(nodes[1]["id"], "line");
    target.undo();
    assert!(snapshot(&target.project) == before);
}

#[test]
fn unrelated_or_malformed_clipboard_never_pastes_stale_steps() {
    let ctx = egui::Context::default();
    let mut target = app(&ctx);
    target.clipboard = vec![json!({"id":"stale","type":"wait","seconds":1})];
    let before = snapshot(&target.project);
    for text in [
        "普通文字",
        r#"{"format":"lom-modkit/steps","version":1,"nodes":[null]}"#,
        r#"{"format":"lom-modkit/steps","version":1,"nodes":[{"id":"n","type":"missing"}]}"#,
        r#"{"format":"lom-modkit/steps","version":1,"nodes":[{"id":"n","type":"wait"},{"id":"n","type":"end"}]}"#,
    ] {
        target.paste_from_system(text);
        assert!(target.error.take().is_some());
        assert!(snapshot(&target.project) == before);
    }
}

#[test]
fn paste_menu_requests_the_native_clipboard_even_with_an_empty_local_buffer() {
    let ctx = egui::Context::default();
    let mut target = app(&ctx);
    let output = ctx.run(Default::default(), |ctx| target.request_system_paste(ctx));
    assert!(output.viewport_output.values().any(|viewport| viewport
        .commands
        .iter()
        .any(|command| matches!(command, egui::ViewportCommand::RequestPaste))));
    assert!(target.node_paste_requested);
    assert!(target.clipboard.is_empty());
    // An empty/image clipboard sends no paste event; the request must expire
    // before a later copy inside a text field can be mistaken for step copying.
    let _ = ctx.run(Default::default(), |ctx| target.shortcuts(ctx));
    assert!(!target.node_paste_requested);
}

#[test]
fn content_clipboard_renames_only_references_preserves_edges_and_undo() {
    let dir = tempfile::tempdir().unwrap();
    let mut target = app(&egui::Context::default());
    let mut source = app(&egui::Context::default());
    let file = dir.path().join("frame.png");
    image::RgbaImage::new(5, 6).save(&file).unwrap();
    target
        .import_assets(vec![file.clone()], "test.rain", "雨景", 0)
        .unwrap();
    target.track();
    target.flush();
    let initial = snapshot(&target.project);
    let file = dir.path().join("rain.png");
    image::RgbaImage::new(4, 4).save(&file).unwrap();
    source
        .import_assets(vec![file.clone()], "test.rain", "雨景", 0)
        .unwrap();
    source
        .import_assets(vec![file.clone()], "test.actor", "阿雨", 1)
        .unwrap();
    source
        .import_assets(vec![file], "test.unused", "未使用", 0)
        .unwrap();
    let ns = vec![
        json!({"type":"background","id":"entry","image":"user:test.rain","goto":"talk"}),
        json!({"type":"say","id":"talk","text":"user:test.rain","character":"user:test.actor","portrait":"normal"}),
    ];
    let text = clipboard_assets::encode(&ns, &source.project.assets).unwrap();
    assert!(!text.contains("test.unused"));
    drop(source);
    target.receive_steps(&text).unwrap();
    let mut x = target.transfer.take().unwrap();
    assert!(snapshot(&target.project) == initial);
    x.rename.insert("test.rain".into(), "test.rain".into());
    assert!(x.prepare(&target).is_err());
    x.rename.insert("test.rain".into(), "test.rain_new".into());
    target.commit_transfer(&x).unwrap();
    assert!(target.error.is_none(), "{:?}", target.error);
    let ns = &target.story()["nodes"];
    assert_eq!(ns[1]["image"], "user:test.rain_new");
    assert_eq!(ns[1]["goto"], ns[2]["id"]);
    assert_eq!(ns[2]["text"], "user:test.rain");
    assert_eq!(ns[2]["character"], "user:test.actor");
    let path = dir.path().join("pasted");
    let mut copy = target.project.clone();
    copy.save_to(&path).unwrap();
    let reopened = open_project(&path).unwrap();
    assert!(reopened
        .assets
        .same_contents(&target.project.assets)
        .unwrap());
    assert_eq!(
        reopened.stories["main"]["nodes"][2]["text"],
        "user:test.rain"
    );
    target.undo();
    assert!(snapshot(&target.project) == initial);
}
#[test]
fn untrusted_asset_bundle_rejects_paths_and_unused_files() {
    let mut target = app(&egui::Context::default());
    let initial = snapshot(&target.project);
    let mut payload = json!({"format":FORMAT,"version":2,"nodes":[{"id":"say","type":"say","text":"x","voice":"user:test.audio"}],
        "content":{"test.audio":{"metadata":{"schema":1,"id":"test.audio","type":"audio","name":"x","files":{"main":"../escape.wav"}},"files":{"../escape.wav":"YQ=="}}}});
    assert!(target.receive_steps(&payload.to_string()).is_err());
    payload["content"]["test.audio"]["metadata"]["files"]["main"] = "ok.wav".into();
    payload["content"]["test.audio"]["files"]["ok.wav"] = "YQ==".into();
    assert!(target.receive_steps(&payload.to_string()).is_err());
    assert!(snapshot(&target.project) == initial);
}

#[test]
fn numeric_lover_selection_travels_with_its_actor_and_refuses_an_occupied_number() {
    let mut dst = app(&egui::Context::default());
    let mut src = app(&egui::Context::default());
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("avatar.png");
    image::RgbaImage::new(16, 16).save(&file).unwrap();
    let bundle = |app: &mut App, id: &str| {
        app.import_assets(vec![file.clone()], id, id, 1).unwrap();
        let path = format!("assets/user/character/{id}/content.json");
        let mut meta = app.project.assets[&path].json().unwrap();
        meta["lover_id"] = json!(17);
        app.project
            .assets
            .insert(path, lom_core::stable_json(&meta).unwrap());
        let nodes = [json!({"id":"set","type":"stat_set","key":"lover","value":17})];
        clipboard_assets::encode(&nodes, &app.project.assets).unwrap()
    };
    let a = bundle(&mut src, "test.first");
    assert!(a.contains("test.first"));
    let before = snapshot(&dst.project);
    dst.receive_steps(&a).unwrap();
    let pasted = snapshot(&dst.project);
    assert_eq!(dst.story()["nodes"][1]["value"], 17);
    assert!(dst
        .project
        .assets
        .contains_key("assets/user/character/test.first/content.json"));
    let other = bundle(&mut app(&egui::Context::default()), "test.second");
    assert!(dst.receive_steps(&other).is_err());
    assert!(snapshot(&dst.project) == pasted);
    dst.undo();
    assert!(snapshot(&dst.project) == before);
}
