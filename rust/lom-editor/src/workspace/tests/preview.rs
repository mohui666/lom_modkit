use super::*;

#[test]
fn graph_layout_survives_prose_edits_but_routes_and_history_invalidate_it() {
    let mut app = app();
    let mut project = Project::new();
    project.stories.insert("main".into(), json!({
        "id":"main","story_schema":2,"start":"a","nodes":[
            {"id":"a","type":"say","text":"夜雨"},
            {"id":"b","type":"choice","options":[{"text":"留","goto":"a"},{"text":"走","goto":"end"}]},
            {"id":"end","type":"end"}
        ]
    }));
    app.install(project);
    app.sync_preview_selection();
    let before = app.graph_layout_revision;
    let mut line = app.story()["nodes"][0].clone();
    line["text"] = json!("夜雨初歇");
    app.replace_authored_step(line.clone(), None);
    assert_ne!(app.document_revision, before);
    assert_eq!(app.graph_layout_revision, before);
    assert_eq!(app.story()["nodes"][0]["text"], "夜雨初歇");
    app.flush();
    line["goto"] = json!("end");
    app.replace_authored_step(line, None);
    let redirect = app.graph_layout_revision;
    assert_ne!(redirect, before);
    assert_eq!(lom_core::analysis::successors(app.story(), 0), ["end"]);
    app.flush();
    app.undo();
    assert_ne!(app.graph_layout_revision, redirect);
    assert_eq!(lom_core::analysis::successors(app.story(), 0), ["b"]);
    let undo = app.graph_layout_revision;
    app.redo();
    assert_ne!(app.graph_layout_revision, undo);
    let redo = app.graph_layout_revision;
    app.selected = 1;
    let mut choice = app.story()["nodes"][1].clone();
    choice["options"][0]["text"] = json!("再留片刻");
    app.replace_authored_step(choice, None);
    assert_ne!(app.graph_layout_revision, redo);
    assert!(preview::edges(app.story()).iter().any(|(_, _, label)| label == "再留片刻"));
}

#[test]
fn editing_one_parallel_step_keeps_preview_in_sync_with_full_replay() {
    let mut app = app();
    let mut project = Project::new();
    project.stories.insert("main".into(), json!({
        "id":"main","story_schema":2,"start":"a","nodes":[
            {"id":"a","type":"show","character":"player","position":"L1"},
            {"id":"b","type":"parallel","actions":[{"type":"offset","character":"player","x":10}]},
            {"id":"c","type":"say","text":"夜雨"}
        ]
    }));
    app.install(project);
    app.selected = 1;
    app.sync_preview_selection();
    let check = |app: &mut App| {
        let story = &app.project.stories["main"];
        let cached = app.preview.state_versioned(story, "c", app.document_revision);
        assert_eq!(cached, &preview::simulate(story, "c"));
    };
    check(&mut app);
    let mut node = app.story()["nodes"][1].clone();
    for action in [
        json!({"type":"offset","character":"player","x":90}),
        json!({"type":"render_priority","layer":"character","priority":2}),
        json!({"type":"offset","character":"player","x":15}),
    ] {
        node["actions"][0] = action;
        app.replace_authored_step(node.clone(), None);
        check(&mut app);
    }
}

#[test]
fn cached_preview_switches_chapters_without_reusing_the_previous_dialogue() {
    let mut app = app();
    let mut project = Project::new();
    let mut other = project.stories["main"].clone();
    other["id"] = json!("other");
    other["nodes"][0]["text"] = json!("另一章的对白");
    project.stories.insert("other".into(), other);
    app.install(project);
    app.sync_preview_selection();
    let main_revision = app.document_revision;
    let main_layout = app.graph_layout_revision;
    let original = app
        .preview
        .state_versioned(&app.project.stories["main"], "say1", main_revision)["dialog"]["text"]
        .clone();
    app.current = "other".into();
    app.sync_preview_selection();
    assert_ne!(app.document_revision, main_revision);
    assert_ne!(app.graph_layout_revision, main_layout);
    assert_eq!(
        app.preview
            .state_versioned(&app.project.stories["other"], "say1", app.document_revision)
            ["dialog"]["text"],
        "另一章的对白"
    );
    app.current = "main".into();
    app.sync_preview_selection();
    assert_eq!(
        app.preview
            .state_versioned(&app.project.stories["main"], "say1", app.document_revision)["dialog"]
            ["text"],
        original
    );
}

#[test]
#[cfg(windows)]
fn preview_audio_waits_for_preparation_and_follows_transport_without_changing_the_project() {
    let mut app = app();
    app.install(
        Project::open(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples/showcase3"))
            .unwrap(),
    );
    app.current = "main".into();
    app.selected = app.story().clone()["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .position(|node| node["id"] == "audio_preview_mix")
        .unwrap();
    app.center = Center::Node;
    app.view = View::Stage;
    app.preview_sound = true;
    app.sync_preview_selection();
    let (mixer, _source) = rodio::mixer::mixer(1, 8000);
    app.preview_audio.test_mixer = Some(mixer);
    let original = snapshot(&app.project);
    app.toggle_preview();
    assert!(
        app.tick_preview_audio(),
        "both clips must be ready before the visual clock continues"
    );
    let frozen = app.preview_elapsed.unwrap();
    assert!(frozen < 0.1);
    assert!(!app.tick_preview_audio());
    assert!(app.preview_audio.warnings().is_empty());
    app.toggle_preview();
    assert!(!app.auto);
    app.toggle_preview();
    assert!(app.auto);
    assert!(
        !app.tick_preview_audio(),
        "resuming must reuse prepared audio"
    );
    app.last_step = Instant::now() - Duration::from_secs(4);
    app.advance_preview();
    app.sync_preview_selection();
    assert!(app.auto, "automatic navigation preserves playback");
    app.tick_preview_audio();
    assert_eq!(app.preview_audio.location().unwrap().1, "scene1");
    app.selected += 1;
    app.sync_preview_selection();
    assert!(!app.auto);
    assert!(app.preview_audio.location().is_none());
    app.toggle_preview();
    app.tick_preview_audio();
    assert!(
        app.preview_audio.location().is_some(),
        "a new start restores earlier persistent music"
    );
    app.stop_preview();
    assert!(!app.auto);
    assert!(app.preview_audio.location().is_none());
    assert_eq!(app.preview_elapsed, None);
    assert!(snapshot(&app.project) == original);
}

#[test]
fn preview_choices_resume_playback_through_consecutive_branches() {
    let mut app = choice_preview();
    app.auto = true;
    for target in ["choice2", "say1"] {
        app.last_step = Instant::now() - Duration::from_secs(60);
        app.advance_preview();
        assert!(app.auto);
        assert!(app.preview_waiting_branch);
        let waiting = app.selected;
        app.advance_preview();
        assert_eq!(app.selected, waiting);
        app.follow_preview_target(target);
        app.sync_preview_selection();
        assert!(app.auto, "a choice must not act like manual node selection");
        assert!(!app.preview_waiting_branch);
        assert_eq!(app.preview_elapsed, Some(0.0));
    }
    app.last_step = Instant::now() - Duration::from_secs(60);
    app.advance_preview();
    assert_eq!(app.story().clone()["nodes"][app.selected]["id"], "end1");
    app.last_step = Instant::now() - Duration::from_secs(60);
    app.advance_preview();
    assert!(!app.auto);
}
#[test]
fn preview_choice_preserves_pause_and_manual_navigation_stops_playback() {
    let mut app = choice_preview();
    app.follow_preview_target("say1");
    app.sync_preview_selection();
    assert!(!app.auto);
    app.selected = 0;
    app.sync_preview_selection();
    app.auto = true;
    app.last_step = Instant::now() - Duration::from_secs(60);
    app.advance_preview();
    app.follow_preview_target("missing");
    assert_eq!(app.selected, 0);
    assert!(app.preview_waiting_branch);
    app.follow_preview_target("choice1");
    assert!(app.auto);
    assert!(!app.preview_waiting_branch);
    app.selected = 2;
    app.sync_preview_selection();
    assert!(!app.auto);
    assert!(!app.preview_waiting_branch);
}
#[test]
fn playtest_snapshot_freezes_pending_edits_before_worker_launch() {
    let mut app = app();
    app.install(Project::new());
    let mut other = app.story().clone();
    other["id"] = json!("second");
    app.project.stories.insert("second".into(), other);
    app.project.stories.get_mut("main").unwrap()["nodes"][0]["text"] = json!("按键时");
    app.project.assets.insert("assets/voice.ogg".into(), vec![4, 5, 6]);
    let expected = app.project.clone();
    let make_project = app.project_snapshot();

    app.project.stories.get_mut("main").unwrap()["nodes"][0]["text"] = json!("新稿");
    app.project.stories.remove("second");
    app.project.assets.insert("assets/voice.ogg".into(), vec![7, 8]);
    app.project.manifest["name"] = json!("另一个名字");
    app.track();
    let captured = std::thread::spawn(make_project).join().unwrap();
    assert_eq!(captured, expected);
    assert_eq!(app.story()["nodes"][0]["text"], "新稿");
    assert!(!app.project.stories.contains_key("second"));
}

#[test]
fn playtest_start_uses_the_chapter_entry_without_changing_selection() {
    let mut app = app();
    app.project.stories.insert(
        "main".into(),
        json!({"id":"main","title":"测试章","start":"intro","nodes":[
        {"id":"later","type":"end"},{"id":"intro","type":"wait","seconds":1}]}),
    );
    app.current = "main".into();
    app.selected = 0;
    assert_eq!(app.playtest_node(false), "later");
    assert_eq!(app.playtest_node(true), "intro");
    assert_eq!(app.selected, 0);
}

#[test]
fn event_test_entry_selects_the_current_story_and_reveals_settings_without_starting_the_game() {
    let mut app = app();
    let mut project = Project::new_scenario("addon");
    let event = project.scenario.as_mut().unwrap()["events"][0].clone();
    let mut unrelated = event.clone();
    unrelated["id"] = json!("unrelated");
    unrelated["script"] = json!("other");
    project.scenario.as_mut().unwrap()["events"] = json!([unrelated, event]);
    app.install(project);
    app.current = "main".into();
    app.scenario_selection.event = Some("unrelated".into());
    let original = snapshot(&app.project);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    app.open_event_test(&ctx);
    assert_eq!(app.center, Center::Events);
    assert_eq!(app.scenario_selection.event.as_deref(), Some("opening"));
    let output = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 1200.0),
            )),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                assert!(crate::scenario_test::show(
                    ui,
                    &app.project,
                    app.scenario_selection.event.as_deref(),
                    &app.catalog
                )
                .is_none());
            });
        },
    );
    assert!(output
        .platform_output
        .accesskit_update
        .unwrap()
        .nodes
        .iter()
        .any(|(_, node)| node.label() == Some(crate::i18n::key("editor.event_test.run").as_str())));
    assert!(snapshot(&app.project) == original);
}
#[test]
fn dragging_a_mood_updates_the_same_node_as_the_form() {
    assert_mood_drag_updates(None, false);
}
#[test]
fn dragging_a_group_mood_updates_only_its_action() {
    for action in [0, 1] {
        assert_mood_drag_updates(Some(action), false);
    }
    assert_mood_drag_updates(Some(0), true);
}
#[test]
fn preview_drag_and_corner_resize_commit_one_undo_each() {
    let mut app = app();
    app.project.stories.insert("main".into(), json!({"story_schema":2,"id":"main","start":"show","nodes":[
        {"id":"show","type":"show","character":"user:test.actor","position":"M","facing":"left","goto":"early"},
        {"id":"early","type":"say","text":"前面的对白保持原来位置。","mode":"narrative","goto":"line"},
        {"id":"line","type":"say","text":"摆好的人物会继续留在这句对白里。","mode":"narrative","goto":"end"},
        {"id":"end","type":"end"}]}));
    app.project.assets.insert("assets/user/character/test.actor/content.json".into(),
        serde_json::to_vec(&json!({"content_schema":1,"id":"test.actor","type":"character","name":"测试人物","portraits":{"normal":"normal.png"}})).unwrap());
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(80, 160, image::Rgba([255, 0, 0, 255]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    app.project.assets.insert(
        "assets/user/character/test.actor/normal.png".into(),
        png.into_inner(),
    );
    app.selected = 2;
    app.preview.layout_mode = true;
    app.view = View::Stage;
    app.center = Center::Node;
    app.last = snapshot(&app.project);
    let original = snapshot(&app.project);
    let earlier = preview::simulate(&app.story().clone(), "early")["actors"].clone();
    let ctx = egui::Context::default();
    let draw = |app: &mut App, events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1200.0, 800.0),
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
    let bounds = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::Managed(0) => {
                Some(mesh.calc_bounds())
            }
            _ => None,
        })
        .expect("actor portrait is drawn");
    let pointer = |pos, pressed| egui::Event::PointerButton {
        pos,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: Default::default(),
    };
    let center = bounds.center();
    let moved = center + Vec2::new(30.0, -20.0);
    draw(
        &mut app,
        vec![egui::Event::PointerMoved(center), pointer(center, true)],
    );
    draw(&mut app, vec![egui::Event::PointerMoved(moved)]);
    assert_eq!(
        app.story().clone()["nodes"].as_array().unwrap().len(),
        4,
        "live dragging is a draft"
    );
    draw(&mut app, vec![pointer(moved, false)]);
    let offset = app.story().clone()["nodes"][3].clone();
    assert_eq!(offset["type"], "offset");
    assert_eq!(offset["absolute"], true);
    assert!(offset["x"].as_f64().unwrap() > 30.0);
    assert!(offset["y"].as_f64().unwrap() > 20.0);
    assert_eq!(app.story().clone()["nodes"][app.selected]["id"], "offset1");
    assert_eq!(
        preview::simulate(&app.story().clone(), "early")["actors"],
        earlier
    );
    assert_eq!(app.undo.len(), 1);
    assert!(app.history_label(false).contains(&crate::i18n::message(
        "history.move", &[("actor", "测试人物".into())]
    )));
    app.undo();
    assert!(snapshot(&app.project) == original);
    app.redo();
    let moved_snapshot = snapshot(&app.project);
    app.selected = 3;
    draw(&mut app, vec![]);
    let output = draw(&mut app, vec![]);
    let corner = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Rect(shape)
                if shape.stroke.color == Color32::from_rgb(25, 130, 220)
                    && shape.rect.width() < 20.0 =>
            {
                Some(shape.rect.center())
            }
            _ => None,
        })
        .expect("selected portrait has resize handles");
    let larger = corner + Vec2::new(-24.0, -30.0);
    // Native input can deliver an entire short gesture in one frame.
    draw(
        &mut app,
        vec![
            egui::Event::PointerMoved(corner),
            pointer(corner, true),
            egui::Event::PointerMoved(larger),
            pointer(larger, false),
        ],
    );
    let scaled = app.story().clone()["nodes"][3].clone();
    assert_eq!(
        app.story().clone()["nodes"].as_array().unwrap().len(),
        5,
        "a second gesture reuses the layout step"
    );
    assert!(scaled["scale"].as_f64().unwrap() > 100.0, "{scaled}");
    assert_eq!(scaled["x"], offset["x"]);
    assert_eq!(scaled["y"], offset["y"]);
    assert_eq!(app.undo.len(), 2);
    assert!(app.history_label(false).contains(&crate::i18n::message(
        "history.scale", &[("actor", "测试人物".into())]
    )));
    app.undo();
    assert!(snapshot(&app.project) == moved_snapshot);
    app.selected = 3;
    draw(&mut app, vec![]);
    let output = draw(&mut app, vec![]);
    let center = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::Managed(0) => {
                Some(mesh.calc_bounds().center())
            }
            _ => None,
        })
        .unwrap();
    draw(
        &mut app,
        vec![egui::Event::PointerMoved(center), pointer(center, true)],
    );
    draw(
        &mut app,
        vec![egui::Event::PointerMoved(center + Vec2::splat(20.0))],
    );
    draw(
        &mut app,
        vec![key_event(egui::Key::Escape, Default::default())],
    );
    draw(&mut app, vec![pointer(center + Vec2::splat(20.0), false)]);
    assert!(
        snapshot(&app.project) == moved_snapshot,
        "Esc discards the uncommitted gesture"
    );
    assert_eq!(app.undo.len(), 1);
    draw(
        &mut app,
        vec![egui::Event::PointerMoved(center), pointer(center, true)],
    );
    draw(
        &mut app,
        vec![egui::Event::PointerMoved(center + Vec2::splat(20.0))],
    );
    app.view = View::Graph;
    draw(&mut app, vec![pointer(center + Vec2::splat(20.0), false)]);
    app.view = View::Stage;
    draw(&mut app, vec![pointer(center + Vec2::splat(40.0), false)]);
    assert!(
        snapshot(&app.project) == moved_snapshot,
        "leaving the stage discards a gesture"
    );
    draw(
        &mut app,
        vec![egui::Event::PointerMoved(center), pointer(center, true)],
    );
    draw(
        &mut app,
        vec![egui::Event::PointerMoved(center + Vec2::splat(20.0))],
    );
    app.install(app.project.clone());
    app.selected = 3;
    draw(&mut app, vec![pointer(center + Vec2::splat(40.0), false)]);
    assert!(
        snapshot(&app.project) == moved_snapshot,
        "a new project cannot inherit a pending drag"
    );
    app.selected = 3;
    app.delete();
    app.track();
    let deleted = app.story().clone();
    assert_eq!(deleted["nodes"][0]["goto"], "early");
    assert_eq!(deleted["nodes"][1]["goto"], "line");
    assert!(preview::route(&deleted, "line").is_some());
    assert!(preview::route(&deleted, "end").is_some());
    app.undo();
    assert!(snapshot(&app.project) == moved_snapshot);
    app.redo();
    assert_eq!(app.story().clone(), deleted);
}

#[test]
fn imported_nested_preview_can_select_skipped_arms_and_restore_auto_without_edits() {
    let mut app = app();
    let mut project = Project::new();
    let story = json!({"id":"main","story_schema":2,"vanilla_import":{"schema":2},"start":"outer","nodes":[
        {"id":"outer","type":"native_branch","success":"short","failure":"inner"},
        {"id":"short","type":"scene","view":"library","goto":"join"},
        {"id":"inner","type":"native_branch","success":"long","failure":"join"},
        {"id":"long","type":"scene","view":"bamboo_villa_dusk"},
        {"id":"actor","type":"show","character":"player","position":"L1"},
        {"id":"track","type":"music","name":"user:theme"},
        {"id":"join","type":"wait","seconds":0.1},
        {"id":"later","type":"say","text":"汇合之后"},
        {"id":"end","type":"end"}
    ]});
    project.stories.insert("main".into(), story.clone());
    app.install(project);
    app.selected = 7;
    app.sync_preview_selection();
    let rev = app.document_revision;
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let frame = |app: &mut App, events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1280., 850.),
                )),
                events,
                ..Default::default()
            },
            |ctx| app.right(ctx),
        )
    };
    frame(&mut app, vec![]);
    let output = frame(&mut app, vec![]);
    frame(&mut app, vec![click_named_option(&output, &tr("预览路线"))]);
    assert!(app.route_picker_open);
    let output = frame(&mut app, vec![]);
    let click = click_named_option(&output, &format!("{}  →  4", tr("条件成立")));
    frame(&mut app, vec![click]);
    assert!(app.route_picker_open);
    let s = &app.project.stories["main"];
    let p = &mut app.preview;
    assert_eq!(
        p.sync_routes(s, rev).choices().get("outer").unwrap(),
        "inner"
    );
    let stage = p.state_versioned(s, "later", rev);
    assert_eq!(stage["view"], "bamboo_villa_dusk");
    assert!(stage["actors"]["player"].is_object());
    assert_eq!(stage["music"]["name"], "user:theme");
    assert!(p.state_before_versioned(s, "join", rev)["actors"]["player"].is_object());
    let mut copy = s.clone();
    let edit = crate::preview_layout::Change {
        target: crate::preview_layout::Target::Character("player".into()),
        x: 35.,
        y: 0.,
        scale: 100.,
        effect_scale: None,
    };
    crate::preview_layout::apply_preview(&mut copy, 7, &edit, p, rev).unwrap();
    assert_eq!(p.state_versioned(s, "short", rev)["view"], "library");
    assert_eq!(
        p.state_versioned(s, "later", rev)["view"],
        "bamboo_villa_dusk"
    );
    let mut changed = s.clone();
    changed["nodes"][7]["text"] = json!("修改台词");
    assert_eq!(
        p.state_versioned(&changed, "later", rev + 1)["view"],
        "bamboo_villa_dusk"
    );
    p.choose_route(s, rev, "outer", Some("short"));
    assert_eq!(p.state_versioned(s, "later", rev)["view"], "library");
    p.choose_route(s, rev, "inner", Some("long"));
    assert_eq!(
        p.state_versioned(s, "later", rev)["view"],
        "bamboo_villa_dusk"
    );
    p.choose_route(s, rev, "inner", Some("join"));
    let empty = p.state_versioned(s, "later", rev);
    assert!(empty["view"].is_null() && empty["actors"]["player"].is_null());
    p.choose_route(s, rev, "", None);
    assert_eq!(
        p.state_versioned(s, "later", rev),
        &preview::simulate(s, "later")
    );
    p.choose_route(s, rev, "inner", Some("long"));
    changed["nodes"][2]["success"] = json!("join");
    assert!(!p
        .sync_routes(&changed, rev + 1)
        .choices()
        .contains_key("inner"));
    assert_eq!(app.selected, 7);
    assert_eq!(app.story(), &story);
    assert!(!app.dirty());
}

#[test]
fn native_playback_pauses_for_an_exit_then_keeps_the_chosen_route_through_the_merge() {
    let mut app = app();
    let source = lom_core::vanilla_import::import(
        "setsaydialog(saydialogs.narrative)\nsetcharacter(narrative)\nif original then\nsay(\"岔路对白\")\nend\nsay(\"汇合对白\")\n",
        "main", "原版分支", "DEMO", &BTreeMap::new()
    ).unwrap();
    let mut project = Project::new();
    project.stories.insert("main".into(), source);
    app.install(project);
    let branch = app.story()["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .position(|n| n["type"] == "native_branch")
        .unwrap();
    let yes = app.story()["nodes"][branch]["success"]
        .as_str()
        .unwrap()
        .to_owned();
    app.selected = branch;
    app.sync_preview_selection();
    app.auto = true;
    app.last_step = Instant::now() - Duration::from_secs(60);
    app.advance_preview();
    assert!(app.route_picker_open && app.preview_waiting_branch);
    app.follow_preview_target(&yes);
    let index = app.selected;
    assert_ne!(index, branch);
    app.selected = branch;
    app.sync_preview_selection();
    app.auto = true;
    app.last_step = Instant::now() - Duration::from_secs(60);
    app.advance_preview();
    assert_eq!(app.selected, index);
    assert!(app.auto && !app.preview_waiting_branch);
    let fresh = app.project.clone();
    app.install(fresh);
    assert!(app
        .preview
        .sync_routes(&app.project.stories["main"], app.document_revision)
        .choices()
        .is_empty());
}
