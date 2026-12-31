use super::*;

#[test]
fn delta_undo_coalesces_typing_and_promotes_mixed_batches_without_losing_edits() {
    let mut app = app();
    let mut p = Project::new();
    p.stories.insert(
        "main".into(),
        json!({"id":"main","start":"a","nodes":[
        {"id":"a","type":"say","text":"before","mode":"narrative"},
        {"id":"b","type":"say","text":"other","mode":"narrative"},
        {"id":"end","type":"end"}]}),
    );
    app.install(p);
    app.sync_preview_selection();
    let original = app.last.clone();
    let layout = app.graph_layout_revision;
    for line in ["one", "two", "three"] {
        let mut node = app.story()["nodes"][0].clone();
        node["text"] = json!(line);
        app.replace_authored_step(node, None);
    }
    app.flush();
    assert!(
        matches!(&app.undo[..], [history::Entry::Step { index: 0, node, .. }] if node["text"] == "before")
    );
    assert_eq!(
        original.stories["main"].to_value()["nodes"][0]["text"],
        "before"
    );
    assert!(app.history_label(false).contains("three"));
    app.undo();
    assert!(app.last == original && !app.dirty());
    assert!(app.history_label(true).contains("three"));
    app.redo();
    assert_eq!(app.graph_layout_revision, layout);
    let typed = app.last.clone();
    for (i, line) in [(0, "changed"), (1, "second")] {
        app.selected = i;
        let mut node = app.story()["nodes"][i].clone();
        node["text"] = json!(line);
        app.replace_authored_step(node, None);
    }
    app.project.manifest["name"] = json!("changed name");
    app.track();
    app.flush();
    assert!(matches!(app.undo.last(), Some(history::Entry::Document(_))));
    let batch = app.last.clone();
    app.undo();
    assert!(app.last == typed && snapshot(&app.project) == typed);
    app.redo();
    assert!(app.last == batch && snapshot(&app.project) == batch);
    app.undo();
    app.undo();
    assert!(app.last == original && snapshot(&app.project) == original);
    app.project.stories.get_mut("main").unwrap()["nodes"][1]["text"] = json!("raw");
    app.track();
    assert!(app.redo.is_empty());
    app.project.stories.get_mut("main").unwrap()["nodes"]
        .as_array_mut()
        .unwrap()
        .remove(0);
    app.track();
    app.undo();
    assert!(app.last == original && snapshot(&app.project) == original);
}

#[test]
fn raw_step_edits_keep_the_directory_and_undo_without_replacing_unchanged_rows() {
    let mut app = app();
    let mut project = Project::new();
    project.stories.insert(
        "main".into(),
        json!({"id":"main","start":"s0","nodes":(0..99).map(|i|
            json!({"id":format!("s{i}"),"type":"say","text":format!("line {i}")})
        ).collect::<Vec<_>>()}),
    );
    app.install(project);
    app.sync_preview_selection();
    let view = app.chapter_view();
    let original = app.last.stories["main"].clone();
    let revision = app.document_revision;
    let ptr = app.story()["nodes"].as_array().unwrap().as_ptr();
    let node = &mut app.project.stories.get_mut("main").unwrap()["nodes"][98];
    *node = json!({"text":"line 98","type":"say","id":"s98"});
    app.track();
    app.flush();
    assert!(std::sync::Arc::ptr_eq(&original, &app.last.stories["main"]));
    assert!(!app.dirty() && app.undo.is_empty());
    assert_eq!(app.document_revision, revision);

    app.project.stories.get_mut("main").unwrap()["nodes"][98]["text"] = json!("edited");
    app.track();
    app.flush();
    assert_eq!(app.chapter_view.as_ref().unwrap().0, app.document_revision);
    assert!(std::sync::Arc::ptr_eq(&view, &app.chapter_view()));
    app.undo();
    assert_eq!(app.story()["nodes"].as_array().unwrap().as_ptr(), ptr);
    assert_eq!(app.story()["nodes"][98]["text"], "line 98");
    assert_eq!(app.chapter_view.as_ref().unwrap().0, app.document_revision);
    assert!(!app.dirty());
    app.redo();
    assert_eq!(app.story()["nodes"].as_array().unwrap().as_ptr(), ptr);
    assert_eq!(app.story()["nodes"][98]["text"], "edited");
    app.project.stories.get_mut("main").unwrap()["nodes"]
        .as_array_mut()
        .unwrap()
        .swap(2, 98);
    app.track();
    let reordered = app.chapter_view();
    assert!(!std::sync::Arc::ptr_eq(&view, &reordered));
    assert_eq!(reordered.ids[2], "s98");
    assert_eq!(reordered.ids[98], "s2");
}

#[test]
fn a_view_taken_between_untracked_writes_cannot_promote_temporary_ids() {
    let mut app = app();
    app.install(Project::new());
    app.project.stories.get_mut("main").unwrap()["nodes"][0]["id"] = json!("draft_id");
    let draft = app.chapter_view();
    assert_eq!(draft.ids[0], "draft_id");
    let revision = app.document_revision;
    app.project.stories.get_mut("main").unwrap()["nodes"][0]["id"] = json!("say1");
    app.track();
    assert_eq!(app.document_revision, revision);
    assert_eq!(app.chapter_view().ids[0], "say1");

    app.chapter_view = None;
    app.project.stories.get_mut("main").unwrap()["nodes"][0]["id"] = json!("draft_id");
    let draft = app.chapter_view();
    assert_eq!(draft.ids[0], "draft_id");
    let first = &mut app.project.stories.get_mut("main").unwrap()["nodes"][0];
    first["id"] = json!("say1");
    first["text"] = json!("final text");
    app.track();
    let actual = app.chapter_view();
    assert_eq!(actual.ids[0], "say1");
    assert!(!std::sync::Arc::ptr_eq(&actual, &draft));

    // A temporary match to a *previously verified* view is equally transient.
    let set_id = |app: &mut App, id: &str| {
        app.project.stories.get_mut("main").unwrap()["nodes"][0]["id"] = json!(id);
    };
    set_id(&mut app, "renamed");
    app.track();
    set_id(&mut app, "say1");
    assert_eq!(app.chapter_view().ids[0], "say1");
    set_id(&mut app, "renamed");
    app.project.stories.get_mut("main").unwrap()["nodes"][0]["text"] = json!("next text");
    app.track();
    assert_eq!(app.chapter_view().ids[0], "renamed");
}

#[test]
fn raw_preview_edits_follow_bulk_writes_and_chapter_changes_with_matching_ids() {
    fn stage(app: &mut App) -> Value {
        app.preview
            .state_versioned(
                &app.project.stories[&app.current],
                "say",
                app.document_revision,
            )
            .clone()
    }
    let mut project = Project::new();
    for (chapter, position) in [("main", "L1"), ("other", "R1")] {
        project.stories.insert(
            chapter.into(),
            json!({"id":chapter,"start":"show","nodes":[
                {"id":"show","type":"show","character":"player","position":position},
                {"id":"say","type":"say","text":chapter},
                {"id":"end","type":"end"}
            ]}),
        );
    }
    let mut app = app();
    app.install(project);
    app.sync_preview_selection();
    assert_eq!(stage(&mut app)["actors"]["player"]["position"], "L1");
    app.project.stories.get_mut("main").unwrap()["nodes"][1]["text"] = json!("changed");
    app.track();
    assert_eq!(stage(&mut app)["dialog"]["text"], "changed");
    app.current = "other".into();
    app.project.stories.get_mut("other").unwrap()["nodes"][1]["text"] = json!("right");
    app.track();
    // The preview still points at main until sync_preview_selection runs.
    assert_eq!(stage(&mut app)["actors"]["player"]["position"], "R1");
    app.sync_preview_selection();
    assert_eq!(stage(&mut app)["dialog"]["text"], "right");
    let nodes = &mut app.project.stories.get_mut("other").unwrap()["nodes"];
    nodes[0]["position"] = json!("L1");
    nodes[1]["text"] = json!("bulk");
    app.track();
    let updated = stage(&mut app);
    assert_eq!(updated["actors"]["player"]["position"], "L1");
    assert_eq!(updated["dialog"]["text"], "bulk");
    app.project.stories.get_mut("main").unwrap()["nodes"][0]["position"] = json!("R1");
    app.project.stories.get_mut("other").unwrap()["nodes"][1]["text"] = json!("with asset");
    app.project
        .assets
        .insert("unrelated.bin".into(), vec![1; 16]);
    app.track();
    assert_eq!(stage(&mut app)["dialog"]["text"], "with asset");
    app.current = "main".into();
    app.sync_preview_selection();
    assert_eq!(stage(&mut app)["actors"]["player"]["position"], "R1");
}

#[test]
fn chapter_views_and_search_follow_bulk_edits_replacements_and_undo() {
    let mut app = app();
    let mut other = app.story().clone();
    other["id"] = json!("other");
    app.project.stories.insert("other".into(), other);
    app.track();
    app.flush();
    app.mark_saved();
    let view = app.chapter_view();
    assert!(std::sync::Arc::ptr_eq(&view, &app.chapter_view()));
    let search = app.step_search("bulk-marker");
    assert!(search.is_empty());
    assert!(std::sync::Arc::ptr_eq(
        &search,
        &app.step_search("bulk-marker")
    ));
    for story in app.project.stories.values_mut() {
        story["nodes"][0]["text"] = json!("bulk-marker");
    }
    app.track();
    app.flush();
    assert_eq!(app.step_search("bulk-marker").len(), 2);
    assert!(std::sync::Arc::ptr_eq(&view, &app.chapter_view()));
    app.undo();
    assert!(app.step_search("bulk-marker").is_empty());
    assert!(!app.dirty());
    app.redo();
    assert_eq!(app.step_search("bulk-marker").len(), 2);
    // Replacing a whole map through deserialization must still refresh search,
    // even if the row structure and chapter IDs stay the same.
    let mut replacement = serde_json::to_value(&app.project.stories).unwrap();
    replacement["main"]["nodes"][0]["text"] = json!("replacement-marker");
    app.project.stories = serde_json::from_value(replacement).unwrap();
    app.track();
    assert_eq!(app.step_search("bulk-marker").len(), 1);
    assert_eq!(app.step_search("replacement-marker").len(), 1);
    app.project.stories.remove("other");
    app.project
        .stories
        .insert("third".into(), app.story().clone());
    app.track();
    assert!(!app.last.stories.contains_key("other"));
    assert!(app.last.stories.contains_key("third"));
}

#[test]
fn inserted_names_reserve_live_parked_and_new_ids_and_do_not_leak_across_undo() {
    let mut app = app();
    app.project.stories.get_mut("main").unwrap()["_editor"]["parked"] =
        json!([{"nodes":[{"id":"wait1"},{"id":"line_copy1"}]}]);
    app.track();
    app.flush();
    let old = std::sync::Arc::as_ptr(&app.chapter_view());
    app.add_node("wait");
    assert_eq!(app.story()["nodes"][app.selected]["id"], "wait2");
    assert_eq!(old, std::sync::Arc::as_ptr(&app.chapter_view()));
    app.clipboard = vec![json!({"type":"wait","id":"line","seconds":0.5})];
    for n in 2..=5 {
        app.paste();
        let id = format!("line_copy{n}");
        let view = app.chapter_view();
        assert_eq!(old, std::sync::Arc::as_ptr(&view));
        assert_eq!(view.ids[app.selected], id);
        assert!(view.contains_id(&id));
        assert_eq!(app.story()["nodes"][app.selected]["id"], id);
        assert_eq!(view.rows, authoring::section_rows(app.story()));
    }
    let old_view = app.chapter_view();
    app.undo();
    assert!(!app.chapter_view().contains_id("line_copy5"));
    assert!(old_view.contains_id("line_copy5"));
    app.paste();
    assert_eq!(app.story()["nodes"][app.selected]["id"], "line_copy5");
    app.project.stories.get_mut("main").unwrap()["nodes"][0]["id"] = json!("line_copy6");
    app.paste();
    assert_eq!(app.story()["nodes"][app.selected]["id"], "line_copy7");
}

#[test]
fn grouped_chapter_rows_reuse_prose_edits_but_follow_sections_ids_and_undo() {
    let mut app = app();
    app.project.stories.insert(
        "main".into(),
        json!({"id":"main","start":"n1","nodes":[
            {"id":"n1","type":"say","text":"原文"},
            {"id":"n2","type":"wait","seconds":1},
            {"id":"n3","type":"end"}
        ]}),
    );
    app.project.stories.get_mut("main").unwrap()["_editor"] = json!({"sections":[{
        "id":"section1","title":"分区","start":"n1","end":"n3","collapsed":false,
        "groups":[{"id":"group1","title":"分组","start":"n1","end":"n3","collapsed":false}]
    }]});
    app.track();
    app.flush();
    let view = app.chapter_view();
    assert!(view.sections_error.is_none());
    app.project.stories.get_mut("main").unwrap()["nodes"][0]["text"] = json!("继续创作");
    app.track();
    app.flush();
    assert!(std::sync::Arc::ptr_eq(&view, &app.chapter_view()));

    app.project.stories.get_mut("main").unwrap()["_editor"]["sections"][0]["collapsed"] =
        json!(true);
    app.track();
    app.flush();
    let collapsed = app.chapter_view();
    assert!(!std::sync::Arc::ptr_eq(&view, &collapsed));
    assert_eq!(collapsed.rows, authoring::section_rows(app.story()));
    app.undo();
    assert_eq!(app.chapter_view().rows, view.rows);

    app.project.stories.get_mut("main").unwrap()["nodes"][0]["id"] = json!("renamed");
    app.track();
    assert!(app.chapter_view().sections_error.is_some());
    assert_eq!(
        app.chapter_view().rows,
        authoring::section_rows(app.story())
    );
    app.current = "other".into();
    app.project
        .stories
        .insert("other".into(), json!({"id":"other","nodes":[]}));
    assert!(app.chapter_view().rows.is_empty());
}

#[test]
fn chapter_history_shares_unchanged_content_and_captures_pending_edits() {
    let mut app = app();
    app.project
        .stories
        .insert("other".into(), app.project.stories["main"].clone());
    app.project
        .assets
        .insert("media.bin".into(), vec![42; 1024]);
    app.asset_dirty = true;
    app.track();
    app.flush();
    let other = app.last.stories["other"].clone();
    let assets = app.last.assets.clone();
    let original = app.project.stories["main"].clone();
    app.project.stories.get_mut("main").unwrap()["nodes"][0]["text"] = json!("第一次修改");
    app.track();
    app.flush();
    app.project.stories.get_mut("main").unwrap()["nodes"][0]["text"] = json!("未到下一帧的修改");
    app.undo();
    assert_eq!(
        app.project.stories["main"]["nodes"][0]["text"],
        "第一次修改"
    );
    app.undo();
    assert_eq!(app.project.stories["main"], original);
    app.redo();
    app.redo();
    assert_eq!(
        app.project.stories["main"]["nodes"][0]["text"],
        "未到下一帧的修改"
    );
    assert!(std::sync::Arc::ptr_eq(&other, &app.last.stories["other"]));
    assert!(std::sync::Arc::ptr_eq(&assets, &app.last.assets));
    assert_eq!(&*app.project.assets["media.bin"].read().unwrap(), vec![42; 1024]);
}

#[test]
fn released_picture_package_survives_history_save_and_reexport() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../lom-core/tests/fixtures/released-1.5.18-picture-fades.lommod");
    let project = Project::open(&fixture).unwrap();
    let original = project.stories.clone();
    let mut app = app();
    app.install(project);
    app.project.stories.get_mut("main").unwrap()["title"] = json!("旧版本工程继续编辑");
    app.track();
    app.flush();
    app.undo();
    assert_eq!(app.project.stories, original);
    app.redo();
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    assert!(app.save_at(&source, false), "{:?}", app.error);
    super::recovery_tests::finish_saves(&mut app);
    assert!(app.error.is_none(), "{:?}", app.error);
    app.project.stories.get_mut("main").unwrap()["title"] = json!("保存后继续编辑");
    app.track();
    assert!(app.save_at(&source, false), "{:?}", app.error);
    super::recovery_tests::finish_saves(&mut app);
    assert!(app.error.is_none(), "{:?}", app.error);
    let mut reopened = Project::open(&source).unwrap();
    assert_eq!(reopened.stories, app.project.stories);
    let package = root.path().join("reexport.lommod");
    reopened.save_to(&package).unwrap();
    assert_eq!(
        Project::open(&package).unwrap().stories,
        app.project.stories
    );
}

#[test]
fn change_tracking_ignores_json_key_order_but_keeps_edits_in_other_chapters() {
    let mut app = app();
    let story = app.project.stories["main"].clone();
    app.project.stories.insert("other".into(), story);
    app.track();
    app.flush();
    app.mark_saved();
    let story = app.project.stories.get_mut("other").unwrap();
    let entries: Vec<_> = story
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    *story = Value::Object(entries.into_iter().rev().collect());
    app.track();
    assert!(!app.dirty());
    app.project.stories.get_mut("other").unwrap()["nodes"][0]["text"] = json!("另一章也要记录");
    app.track();
    assert!(app.dirty());
    app.flush();
    app.undo();
    assert_ne!(
        app.project.stories["other"]["nodes"][0]["text"],
        "另一章也要记录"
    );
}

#[test]
fn cached_saved_status_follows_reverts_save_undo_and_redo() {
    let mut app = app();
    let clean = app.project.stories.clone();
    assert!(!app.dirty());
    app.project.stories.get_mut("main").unwrap()["nodes"][0]["text"] = json!("修改");
    app.track();
    assert!(app.dirty());
    app.project.stories = clean;
    app.track();
    assert!(!app.dirty());
    app.flush();
    app.project.stories.get_mut("main").unwrap()["nodes"][0]["text"] = json!("保存内容");
    app.track();
    app.flush();
    app.mark_saved();
    assert!(!app.dirty());
    app.undo();
    assert!(app.dirty());
    app.redo();
    assert!(!app.dirty());
}

#[test]
fn original_dialogue_flag_insertion_ui_undoes_and_does_not_save_original_lua() {
    let mut app = app();
    app.install(Project::new_vanilla_patch("DEMO").unwrap());
    let source = "if original then say(\"原对白\") end\nadvance_original()";
    app.vanilla = crate::vanilla_panel::Panel::with_source("DEMO", source);
    let before = snapshot(&app.project);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let draw = |app: &mut App, events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600.0, 1600.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                app.right(ctx);
                app.center(ctx);
            },
        )
    };
    draw(&mut app, vec![]);
    let output = draw(&mut app, vec![]);
    // AccessKit returns nodes by ID, not screen order. Select the checkbox
    // for the before-line insertion by its position, not either label's ID.
    let target = output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .filter(|(_, node)| node.label() == Some("仅在旗标检定成立时插入"))
        .min_by(|(_, a), (_, b)| a.bounds().unwrap().y0.total_cmp(&b.bounds().unwrap().y0))
        .unwrap()
        .0;
    let click = egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
        action: egui::accesskit::Action::Click,
        target,
        data: None,
    });
    draw(&mut app, vec![click]);
    app.track();
    app.flush();
    assert_eq!(
        app.story().clone()["vanilla_patch"]["edits"][0]["before_condition"]["source"],
        "condition"
    );
    assert!(!serde_json::to_string(&app.project.stories)
        .unwrap()
        .contains("advance_original"));
    assert!(app.project.assets.is_empty());
    app.undo();
    assert!(snapshot(&app.project) == before);
    app.redo();
    app.project.stories.get_mut("main").unwrap()["vanilla_patch"]["edits"][0]["before"] =
        json!("新增对白");
    app.project.stories.get_mut("main").unwrap()["vanilla_patch"]["edits"][0]["before_condition"]
        ["flag"] = json!("DEMO_CHECKPOINT");
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("project");
    app.project.save_to(&path).unwrap();
    assert_eq!(Project::open(&path).unwrap().stories, app.project.stories);
    let pending_before = snapshot(&app.project);
    app.track();
    app.request(Pending::NewVanillaPatch, &ctx);
    assert!(matches!(app.pending, Some(Pending::NewVanillaPatch)));
    assert!(snapshot(&app.project) == pending_before);
}
#[test]
fn legacy_rotation_preference_preserves_project_angles_and_other_settings() {
    let mut app = app();
    let before = snapshot(&app.project);
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("preferences.json");
    std::fs::write(&path, r#"{"custom":"keep","ui_locale":"chs"}"#).unwrap();
    app.set_legacy_character_rotation(true, &path).unwrap();
    assert!(app.preview.legacy_character_rotation);
    let prefs = lom_core::load_json(&path).unwrap();
    assert_eq!(prefs["legacy_character_rotation"], true);
    assert_eq!(prefs["custom"], "keep");
    app.set_legacy_character_rotation(false, &path).unwrap();
    assert!(!app.preview.legacy_character_rotation);
    assert!(snapshot(&app.project) == before);
}
