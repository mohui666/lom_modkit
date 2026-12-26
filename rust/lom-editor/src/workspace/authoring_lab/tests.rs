use super::*;

pub(super) fn app(ctx: &egui::Context) -> App {
    let mut app = App::from_context(ctx, None, None);
    app.recovery_candidates.clear();
    app.auto_save_project = false;
    app.install(Project::new());
    app.authoring_lab.recipes.loaded = true;
    app
}

#[test]
fn checked_block_insert_toggle_and_undo_preserve_flow() {
    let ctx = egui::Context::default();
    let mut app = app(&ctx);
    let original = app.story().clone();
    app.select_step(0, false, false);
    let before = flow_edit::ports(app.story(), 0)[0].target.clone();
    let at = Insert::default()
        .run(
            &mut app,
            vec![
                json!({"type":"wait","seconds":0.5}),
                json!({"type":"say","mode":"narrative","text":"隐藏的台词"}),
            ],
        )
        .unwrap();
    assert_eq!(flow_edit::ports(app.story(), at + 1)[0].target, before);
    let inserted = app.story().clone();
    app.multiselect = BTreeSet::from([at, at + 1]);
    branch::toggle(&mut app, "").unwrap();
    for pos in at..=at + 1 {
        assert!(lab::is_disabled(&app.story()["nodes"][pos]));
        assert_eq!(preview::playback_duration(&app.story()["nodes"][pos]), 0.0);
        assert_eq!(flow_edit::ports(app.story(), pos)[0].target, before);
    }
    branch::toggle(&mut app, "").unwrap();
    assert_eq!(app.story(), &inserted);
    app.undo();
    assert!(lab::is_disabled(&app.story()["nodes"][at]));
    app.undo();
    assert_eq!(app.story(), &inserted);
    app.undo();
    assert_eq!(app.story(), &original);
}

#[test]
fn clipboard_is_bounded_and_keeps_recent_copies_first() {
    let mut dock = AuthoringLab::default();
    for i in 0..42 {
        dock.remember_clip("chapter", &[json!({"id":i})]);
    }
    dock.remember_clip("chapter", &[json!({"id":33})]);
    assert_eq!(dock.clips.len(), 30);
    assert_eq!(dock.clips.front().unwrap().steps[0]["id"], 33);
    assert_eq!(dock.clips.back().unwrap().steps[0]["id"], 12);
}

#[test]
fn multi_chapter_change_is_one_checked_undo_and_stale_edits_are_rejected() {
    let ctx = egui::Context::default();
    let mut app = app(&ctx);
    let chapters = lab::chapters(&app.project, "三月\n四月", "test", 2, 2, "春", true).unwrap();
    let edits = lab::Edits {
        stories: chapters.into_iter().collect(),
        ..Default::default()
    };
    commit(&mut app, edits, "新增").unwrap();
    assert_eq!(
        app.project.stories["test02"]["nodes"][1]["next_script"],
        "test03"
    );
    let q = lab::Query {
        kind: "say".into(),
        ..Default::default()
    };
    let changes = lab::batch(&app.project, &q, "font_size", &json!(28)).unwrap();
    let edits = lab::apply_changes(&app.project, &changes).unwrap();
    commit(&mut app, edits, "批量").unwrap();
    assert_eq!(app.project.stories["test03"]["nodes"][0]["font_size"], 28);
    assert!(lab::apply_changes(&app.project, &changes).is_err());
    app.undo();
    assert!(app.project.stories["test03"]["nodes"][0]
        .get("font_size")
        .is_none());
    app.undo();
    assert!(!app.project.stories.contains_key("test02"));
    assert!(!app.project.stories.contains_key("test03"));
}

#[test]
fn repeat_uses_edited_parameters_without_copying_dialogue() {
    let mut app = app(&egui::Context::default());
    app.select_step(0, false, false);
    app.add_node("wait");
    let mut wait = app.story()["nodes"][app.selected].clone();
    wait["seconds"] = json!(1.75);
    app.replace_authored_step(wait, None);
    let mut dock = std::mem::take(&mut app.authoring_lab);
    dock.repeat_last(&mut app).unwrap();
    assert_eq!(app.story()["nodes"][app.selected]["seconds"], 1.75);
    let old = json!({"type":"say","id":"speaker","mode":"narrative","text":"保留"});
    let mut new = old.clone();
    new["font_size"] = json!(27);
    new["text"] = json!("另一个人");
    dock.remember_edit("main", &old, &new);
    app.select_step(0, false, false);
    let keep = app.story()["nodes"][0]["text"].clone();
    dock.repeat_last(&mut app).unwrap();
    assert_eq!(app.story()["nodes"][0]["font_size"], 27);
    assert_eq!(app.story()["nodes"][0]["text"], keep);
}

#[test]
fn frame_renders_each_panel_in_a_narrow_and_wide_dock() {
    let ctx = egui::Context::default();
    let mut app = app(&ctx);
    let before = app.story().clone();
    for width in [510., 1216.] {
        for &(page, _) in PAGES {
            app.authoring_lab.select(page);
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 660.),
                )),
                ..Default::default()
            };
            let frame = ctx.run(input, |ctx| {
                app.authoring_lab_frame(ctx);
                egui::CentralPanel::default().show(ctx, |ui| app.authoring_lab_ui(ui));
            });
            assert!(
                app.authoring_lab.error.is_none(),
                "{page} {:?}",
                app.authoring_lab.error
            );
            assert!(!frame.shapes.is_empty(), "{page}");
        }
    }
    assert_eq!(app.story(), &before);
}

#[test]
fn section_plan_scales_with_rows_and_preserves_group_order() {
    let mut s = json!({"id":"main","nodes":[],"_editor":{"sections":[]}});
    let count = 1200;
    let size = 40;
    for i in 0..count {
        s["nodes"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":format!("n{i}"),"type":"wait","seconds":1}));
    }
    let groups=(0..count/size).rev().map(|i|json!({"id":format!("g{i}"),"start":format!("n{}",i*size),"end":format!("n{}",(i+1)*size-1)})).collect::<Vec<_>>();
    s["_editor"]["sections"] =
        json!([{"id":"s","title":"全章","start":"n0","end":"n1199","groups":groups}]);
    let start = Instant::now();
    let rows = authoring::section_rows(&s);
    eprintln!(
        "section rows for {count} steps, {} groups in {:?}",
        count / size,
        start.elapsed()
    );
    assert_eq!(rows.len(), 1 + count / size + count);
    assert!(matches!(
        rows[1],
        authoring::Row::Header {
            group: Some(29),
            ..
        }
    ));
    assert!(matches!(
        rows[2],
        authoring::Row::Node { index: 0, depth: 2 }
    ));
    s["_editor"]["sections"][0]["groups"][29]["end"] = json!("n40");
    assert_eq!(authoring::section_rows(&s).len(), count);
}

#[test]
fn repeating_an_inline_action_uses_the_new_speakers_first_valid_glyph() {
    let mut app = app(&egui::Context::default());
    let nodes = vec![
        json!({"type":"say","mode":"character","character":"player","text":"别动"}),
        json!({"type":"say","mode":"character","character":"sister1","text":"谁啊？"}),
    ];
    app.select_step(0, false, false);
    let at = Insert::default().run(&mut app, nodes).unwrap();
    app.select_step(at, false, false);
    let mut line = app.story()["nodes"][at].clone();
    assert!(cues::add(&mut line, &json!({"at":0,"word":"别"}), "shock"));
    app.replace_authored_step(line, None);
    app.select_step(at + 1, false, false);
    let mut dock = std::mem::take(&mut app.authoring_lab);
    dock.repeat_last(&mut app).unwrap();
    assert_eq!(
        app.story()["nodes"][at + 1]["cues"][0]["character"],
        "sister1"
    );
    assert_eq!(app.story()["nodes"][at + 1]["cues"][0]["word"], "谁");
    assert_eq!(app.story()["nodes"][at + 1]["text"], "谁啊？");
}

#[test]
fn navigation_restores_steps_assets_and_variables_in_order() {
    let mut app = app(&egui::Context::default());
    let mut dock = std::mem::take(&mut app.authoring_lab);
    app.select_step(0, false, false);
    dock.history.visit(&app);
    app.select_step(1, false, false);
    dock.history.visit(&app);
    app.center = Center::Assets;
    app.asset_selection = "user/portrait/test.png".into();
    dock.history.visit(&app);
    let symbol = lab::Symbol::new(lab::Domain::Custom, "钥匙");
    dock.history.variable(&app, &symbol);
    dock.navigate(&mut app, false);
    assert_eq!(app.center, Center::Assets);
    assert_eq!(app.asset_selection, "user/portrait/test.png");
    dock.navigate(&mut app, false);
    assert_eq!(app.center, Center::Node);
    assert_eq!(app.selected, 1);
    dock.navigate(&mut app, false);
    assert_eq!(app.selected, 0);
    dock.navigate(&mut app, true);
    assert_eq!(app.selected, 1);
    dock.navigate(&mut app, true);
    dock.navigate(&mut app, true);
    assert_eq!(PAGES[dock.page].0, "impact");
}

#[test]
fn shortcut_toggle_is_consumed_once_and_ime_input_remains_passthrough() {
    let ctx = egui::Context::default();
    let mut app = app(&ctx);
    app.select_step(0, false, false);
    let key = egui::Event::Key {
        key: egui::Key::Slash,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    };
    let ime = egui::Event::Ime(egui::ImeEvent::Preedit("拼".into()));
    let _ = ctx.run(
        egui::RawInput {
            events: vec![ime, key.clone()],
            ..Default::default()
        },
        |ctx| {
            assert!(!app.editor_shortcuts(ctx));
            assert!(!lab::is_disabled(&app.story()["nodes"][0]));
        },
    );
    let release = egui::Event::Key {
        key: egui::Key::Slash,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    };
    let _ = ctx.run(
        egui::RawInput {
            events: vec![release, key],
            ..Default::default()
        },
        |ctx| {
            assert!(app.editor_shortcuts(ctx));
            assert!(!app.editor_shortcuts(ctx));
            assert!(lab::is_disabled(&app.story()["nodes"][0]));
        },
    );
}

#[test]
fn step_picker_only_materializes_rows_visible_after_scrolling() {
    let ctx = egui::Context::default();
    for offset in [0., 125000.] {
        let mut visible = Vec::new();
        let mut extent = 0.;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(360., 210.),
                )),
                ..Default::default()
            },
            |ctx| {
                visible.clear();
                egui::CentralPanel::default().show(ctx, |ui| {
                    chrome::tune(ui);
                    let response = egui::ScrollArea::vertical()
                        .max_height(140.)
                        .vertical_scroll_offset(offset)
                        .show(ui, |ui| {
                            let _ = menu_rows(ui, 20000, |index| {
                                visible.push(index);
                                (false, index.to_string(), String::new())
                            });
                        });
                    extent = response.content_size.y;
                });
            },
        );
        assert!(extent > 450000., "missing scroll extent {extent}");
        assert!(!visible.is_empty() && visible.len() < 15, "{visible:?}");
        if offset == 0. {
            assert_eq!(visible[0], 0);
        } else {
            assert!(visible[0] > 2000, "{visible:?}");
        }
    }
}

#[test]
fn authoring_selection_and_batch_wrap_in_dock_without_horizontal_spill() {
    let ctx = egui::Context::default();
    let mut app = app(&ctx);
    let mut issues = vec![];
    for &(page, _) in PAGES {
        app.authoring_lab.select(page);
        for width in [420., 550., 700., 820., 1024., 1312.] {
            let mut measured = 0.;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 920.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        chrome::tune(ui);
                        let available = ui.available_width();
                        app.authoring_lab_ui(ui);
                        measured = ui.min_rect().width() - available;
                    });
                },
            );
            assert!(
                app.authoring_lab.error.is_none(),
                "{page} {:?}",
                app.authoring_lab.error
            );
            if measured >= 3. {
                issues.push(format!("{page} dock at {width} overflows by {measured}px"));
            }
        }
    }
    assert!(issues.is_empty(), "{issues:#?}");
}

#[test]
fn shift_after_undo_does_not_select_deleted_rows() {
    let mut app = app(&egui::Context::default());
    app.select_step(0, false, false);
    Insert::default()
        .run(&mut app, vec![json!({"type":"wait","seconds":1}); 5])
        .unwrap();
    assert_eq!(app.selected, 5);
    app.undo();
    assert_eq!(app.story()["nodes"].as_array().unwrap().len(), 2);
    let anchored = app.selected;
    app.select_step(0, true, false);
    assert_eq!(app.selected_indices(), (0..=anchored).collect::<Vec<_>>());
    app.redo();
    app.select_step(3, true, false);
    assert_eq!(app.selected_indices(), vec![0, 1, 2, 3]);
}

#[test]
fn pasted_disabled_range_restores_without_enabling_the_source() {
    let mut app = app(&egui::Context::default());
    app.select_step(0, false, false);
    let original = app.story()["nodes"][0].clone();
    branch::toggle(&mut app, "").unwrap();
    app.copy();
    app.paste();
    app.track();
    app.flush();
    let pasted = app.story().clone();
    assert_eq!(app.selected, 1);
    assert!(lab::is_disabled(&app.story()["nodes"][1]));
    branch::toggle(&mut app, "").unwrap();
    assert!(lab::is_disabled(&app.story()["nodes"][0]));
    assert!(!lab::is_disabled(&app.story()["nodes"][1]));
    assert_eq!(app.story()["nodes"][1]["text"], original["text"]);
    app.undo();
    assert_eq!(app.story(), &pasted);
    app.redo();
    assert!(lab::is_disabled(&app.story()["nodes"][0]));
}

#[test]
fn newly_added_dialogue_after_an_explicit_jump_keeps_the_route() {
    let mut app = app(&egui::Context::default());
    let mut p = app.project.clone();
    let story = p.stories.get_mut("main").unwrap();
    story["nodes"][0]["goto"] = json!("end1");
    story["nodes"].as_array_mut().unwrap().insert(
        1,
        json!({"type":"message","id":"other","text":"another route"}),
    );
    app.install(p);
    app.select_step(0, false, false);
    let original = app.story().clone();
    app.add_node("say");
    app.track();
    app.flush();
    let inserted = app.story().clone();
    assert_eq!(app.selected, 1);
    assert_eq!(inserted["nodes"][0]["goto"], inserted["nodes"][1]["id"]);
    assert_eq!(inserted["nodes"][1]["goto"], "end1");
    assert_eq!(inserted["nodes"][2], original["nodes"][1]);
    app.undo();
    assert_eq!(app.story(), &original);
    app.redo();
    assert_eq!(app.story(), &inserted);
}

#[test]
fn merged_story_can_be_edited_parked_restored_and_reopened() {
    let mut app = app(&egui::Context::default());
    let mut base = app.project.clone();
    let s = base.stories.get_mut("main").unwrap();
    s["localization"] = json!({"default_locale":"chs","translations":{"ja":{"say1.text":"訳文"}}});
    let mut ours = base.clone();
    let mut theirs = base.clone();
    ours.stories.get_mut("main").unwrap()["nodes"][0]["text"] = json!("调整后的正文");
    theirs.stories.get_mut("main").unwrap()["nodes"][0]["font_size"] = json!(27);
    let merged = lom_core::devtools::merge(&base, &ours, &theirs, &BTreeMap::new())
        .unwrap()
        .candidate
        .unwrap();
    app.install(merged);
    app.select_step(0, false, false);
    let before = app.story().clone();
    branch::park(&mut app, 0, 0, "暂存").unwrap();
    let parked = app.story().clone();
    let (restored, _) = lab::unpark(&parked, 0).unwrap();
    app.apply_story_edit(restored).unwrap();
    assert_eq!(app.story(), &before);
    app.undo();
    assert_eq!(app.story(), &parked);
    app.redo();
    assert_eq!(app.story(), &before);
    let q = lab::Query {
        kind: "say".into(),
        ..Default::default()
    };
    let changes = lab::batch(&app.project, &q, "font_size", &json!(32)).unwrap();
    let edits = lab::apply_changes(&app.project, &changes).unwrap();
    commit(&mut app, edits, "批改").unwrap();
    let dir = tempfile::tempdir().unwrap();
    app.project.save_to(&dir.path().join("merged")).unwrap();
    let opened = Project::open(&dir.path().join("merged")).unwrap();
    let s = &opened.stories["main"];
    assert_eq!(s["nodes"][0]["text"], "调整后的正文");
    assert_eq!(s["nodes"][0]["font_size"], 32);
    assert_eq!(s["localization"]["translations"]["ja"]["say1.text"], "訳文");
}

#[test]
fn parked_step_ids_survive_later_inserts_and_do_not_become_live_targets() {
    let mut app = app(&egui::Context::default());
    let mut p = app.project.clone();
    let s = p.stories.get_mut("main").unwrap();
    s["nodes"] = json!([
        {"id":"say1","type":"say","mode":"narrative","text":"存放的对白"},
        {"id":"added1","type":"wait","seconds":1.0},
        {"id":"condition1","type":"wait","seconds":0.5},
        {"id":"fallback1","type":"wait","seconds":0.25},
        {"id":"bridge","type":"wait","seconds":0.5},
        {"id":"end1","type":"end"}
    ]);
    app.install(p);
    app.select_step(0, false, false);
    branch::park(&mut app, 0, 3, "存放").unwrap();
    let parked = app.story().clone();
    assert_eq!(app.next_id("say"), "say2");
    let block = vec![json!({"type":"wait","seconds":1.0})];
    assert!(lab::linear_block(&parked, block.clone(), "say1", "added").is_err());
    let gate = json!({"type":"custom_flag_check","key":"钥匙","op":">=","value":1});
    let wrapped = lab::wrap(&parked, 0, 0, gate, block.clone(), "end1").unwrap();
    assert_eq!(wrapped["nodes"][0]["id"], "condition2");
    assert!(wrapped["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|n| n["id"] == "fallback2"));
    app.select_step(0, false, false);
    let inserted = Insert::default().run(&mut app, block).unwrap();
    assert_eq!(app.story()["nodes"][inserted]["id"], "added2");
    let (restored, _) = lab::unpark(app.story(), 0).unwrap();
    app.apply_story_edit(restored).unwrap();
    assert_eq!(app.story()["nodes"][0]["text"], "存放的对白");
    assert_eq!(app.story()["nodes"][5]["id"], "added2");
}

#[test]
fn compact_chapter_sidebar_never_draws_selection_over_the_add_step_bar() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = app(&ctx);
    let mut p = app.project.clone();
    let s = p.stories.get_mut("main").unwrap();
    s["start"] = json!("n0");
    s["nodes"] = Value::Array((0..1000).map(|i| json!({
        "id":format!("n{i}"), "type":"say","mode":"narrative","text":format!("sidebar_row_{i}")
    })).collect());
    app.install(p);
    app.selected = 654;
    let mut failures = Vec::new();
    for h in [900., 445., 326., 238., 185., 320., 490., 760.] {
        let draw = |app: &mut App| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280., h),
                    )),
                    ..Default::default()
                },
                |ctx| app.sidebar(ctx),
            )
        };
        let _ = draw(&mut app);
        let frame = draw(&mut app);
        let tree = frame.platform_output.accesskit_update.unwrap().nodes;
        let footer = tree
            .iter()
            .find_map(|(_, n)| {
                (n.label() == Some(crate::i18n::key("usability.dialogue.add_steps").as_str()))
                    .then(|| n.bounds())
                    .flatten()
            })
            .unwrap();
        let selected = tree.iter().find_map(|(_, n)| {
            n.label()
                .is_some_and(|s| s.contains("sidebar_row_654"))
                .then(|| n.bounds())
                .flatten()
        });
        if !selected.is_some_and(|r| r.y0 >= 0. && r.y1 < footer.y0 && r.y1 > r.y0 + 20.) {
            failures.push(format!(
                "view {h} selected {selected:?} over footer {footer:?}"
            ));
        }
        for shape in &frame.shapes {
            if let egui::epaint::Shape::Text(text) = &shape.shape {
                if text.galley.text().contains("sidebar_row_")
                    && shape.clip_rect.max.y as f64 > footer.y0
                {
                    failures.push(format!(
                        "view {h} clip {:?} over footer {footer:?}",
                        shape.clip_rect
                    ));
                    break;
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn clipboard_collects_actors_beyond_the_first_row_including_cues_and_parallel_actions() {
    let mut dock = AuthoringLab::default();
    let rows = vec![
        json!({"id":"a","type":"wait","seconds":0.5}),
        json!({"id":"b","type":"say","mode":"character","character":"sister1","portrait":"angry1","text":"喂","cues":[{"at":0,"word":"喂","type":"shock","character":"player"}]}),
        json!({"id":"c","type":"parallel","actions":[{"type":"show","character":"sister1"},{"type":"hide","character":"master"}]}),
        json!({"id":"d","type":"say","mode":"narrative","character":"ignored","text":"旁白"}),
    ];
    dock.remember_clip("intro", &rows);
    let entry = dock.clips.front().unwrap();
    assert_eq!(entry.chapter, "intro");
    assert_eq!(entry.steps, rows);
    assert_eq!(
        entry.actors,
        vec![
            ("sister1".into(), "angry1".into()),
            ("player".into(), "normal".into()),
            ("master".into(), "normal".into())
        ]
    );
}

#[test]
fn mouse_side_buttons_navigate_real_history_without_editing() {
    let ctx = egui::Context::default();
    let mut app = app(&ctx);
    let initial = app.story().clone();
    let frame = |app: &mut App, events| {
        let _ = ctx.run(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ctx| app.authoring_lab_frame(ctx),
        );
    };
    app.select_step(0, false, false);
    frame(&mut app, vec![]);
    app.select_step(1, false, false);
    frame(&mut app, vec![]);
    for (button, step) in [
        (egui::PointerButton::Extra1, 0),
        (egui::PointerButton::Extra2, 1),
    ] {
        for pressed in [true, false] {
            frame(
                &mut app,
                vec![egui::Event::PointerButton {
                    pos: egui::pos2(8., 8.),
                    button,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        assert_eq!(app.selected, step);
    }
    assert_eq!(app.story(), &initial);
}

#[test]
fn shift_drag_selects_in_both_directions_without_reordering() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = app(&ctx);
    let mut p = app.project.clone();
    let s = p.stories.get_mut("main").unwrap();
    s["start"] = json!("n0");
    s["nodes"]=Value::Array((0..7).map(|i|json!({"id":format!("n{i}"),"type":"say","mode":"narrative","text":format!("drag_row_{i}")})).collect());
    app.install(p);
    let original = app.story().clone();
    let draw = |app: &mut App, events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280., 850.),
                )),
                modifiers: egui::Modifiers::SHIFT,
                events,
                ..Default::default()
            },
            |ctx| app.sidebar(ctx),
        )
    };
    let _ = draw(&mut app, vec![]);
    for (a, b) in [(1, 4), (5, 2)] {
        let nodes = draw(&mut app, vec![])
            .platform_output
            .accesskit_update
            .unwrap()
            .nodes;
        let find = |i| {
            let target = format!("drag_row_{i}");
            let r = nodes
                .iter()
                .find_map(|(_, n)| {
                    n.label()
                        .is_some_and(|v| v.contains(&target))
                        .then(|| n.bounds())
                        .flatten()
                })
                .unwrap();
            egui::pos2(((r.x0 + r.x1) * 0.5) as f32, ((r.y0 + r.y1) * 0.5) as f32)
        };
        let from = find(a);
        let to = find(b);
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::SHIFT,
        };
        let _ = draw(
            &mut app,
            vec![egui::Event::PointerMoved(from), press(from, true)],
        );
        let _ = draw(
            &mut app,
            vec![egui::Event::PointerMoved(from + egui::vec2(12., 0.))],
        );
        let _ = draw(&mut app, vec![egui::Event::PointerMoved(to)]);
        let _ = draw(&mut app, vec![press(to, false)]);
        assert_eq!(
            app.selected_indices(),
            (a.min(b)..=a.max(b)).collect::<Vec<_>>()
        );
        assert_eq!(app.story(), &original);
    }
}

#[test]
fn sidebar_drag_to_storage_preserves_selected_rows_and_restores_their_route() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = app(&ctx);
    app.select_step(0, false, false);
    let at = Insert::default()
        .run(
            &mut app,
            vec![
                json!({"type":"say","mode":"narrative","text":"stash_this_row"}),
                json!({"type":"wait","seconds":0.5}),
            ],
        )
        .unwrap();
    app.select_step(at, false, false);
    app.select_step(at + 1, true, false);
    app.authoring_lab.select("branch");
    app.authoring_lab.branch.mode = 2;
    let original = app.story().clone();
    let draw = |app: &mut App, events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280., 850.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                app.sidebar(ctx);
                egui::CentralPanel::default().show(ctx, |ui| app.authoring_lab_ui(ui));
            },
        )
    };
    let locate = |frame: &egui::FullOutput, label: &str| {
        let tree = &frame
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes;
        let r = tree
            .iter()
            .find_map(|(_, n)| {
                n.label()
                    .is_some_and(|v| v.contains(label))
                    .then(|| n.bounds())
                    .flatten()
            })
            .unwrap_or_else(|| panic!("Control missing: {label}"));
        egui::pos2(((r.x0 + r.x1) * 0.5) as f32, ((r.y0 + r.y1) * 0.5) as f32)
    };
    let press = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let _ = draw(&mut app, vec![]);
    let frame = draw(&mut app, vec![]);
    let from = locate(&frame, "stash_this_row");
    let to = locate(&frame, &crate::i18n::key("authoring.branch.store"));
    let _ = draw(
        &mut app,
        vec![egui::Event::PointerMoved(from), press(from, true)],
    );
    let _ = draw(
        &mut app,
        vec![egui::Event::PointerMoved(from + egui::vec2(12., 0.))],
    );
    let payload = egui::DragAndDrop::payload::<StepDrag>(&ctx).expect("step drag");
    assert_eq!(payload.indices, vec![at, at + 1]);
    let _ = draw(&mut app, vec![egui::Event::PointerMoved(to)]);
    let _ = draw(&mut app, vec![press(to, false)]);
    let parked = app.story().clone();
    assert_eq!(
        parked["_editor"]["parked"][0]["nodes"],
        Value::Array(original["nodes"].as_array().unwrap()[at..=at + 1].to_vec())
    );
    assert_eq!(parked["nodes"].as_array().unwrap().len(), 2);
    let frame = draw(&mut app, vec![]);
    let button = locate(&frame, &crate::i18n::key("authoring.branch.put_back"));
    let _ = draw(
        &mut app,
        vec![egui::Event::PointerMoved(button), press(button, true)],
    );
    let _ = draw(&mut app, vec![press(button, false)]);
    assert_eq!(app.story(), &original);
    app.undo();
    assert_eq!(app.story(), &parked);
}
