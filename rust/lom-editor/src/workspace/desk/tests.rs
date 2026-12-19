use super::*;
use egui::accesskit::{Action as EventAction, ActionRequest, Role};

fn app(ctx: &egui::Context) -> App {
    let mut a = App::from_context(ctx, None, None);
    let mut p = Project::new();
    p.stories.insert("main".into(),json!({"id":"main","title":"试演","start":"intro","nodes":[
        {"type":"show","id":"intro","character":"player","position":"L1","portrait":"normal"},
        {"type":"say","id":"test","character":"player","text":"稍等一下。","portrait":"normal","text_speed":8},
        {"type":"end","id":"finish"}
    ]}));
    a.install(p);
    a.selected = 1;
    a.auto_save_project = false;
    a.recovery_candidates.clear();
    ctx.enable_accesskit();
    a
}
fn draw(ctx: &egui::Context, a: &mut App, events: Vec<egui::Event>) -> egui::FullOutput {
    ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1050., 740.),
            )),
            events,
            ..Default::default()
        },
        |ctx| {
            a.sync_preview_selection();
            a.track();
            a.desk_body(ctx);
        },
    )
}
fn click(ctx: &egui::Context, a: &mut App, button: &str) {
    let out = draw(ctx, a, vec![]);
    let nodes = out.platform_output.accesskit_update.unwrap().nodes;
    let target = nodes
        .iter()
        .find(|(_, n)| n.label() == Some(button) && n.role() == Role::Button)
        .unwrap_or_else(|| {
            panic!(
                "missing {button}: {:?}",
                nodes
                    .iter()
                    .filter_map(|(_, n)| n.label())
                    .collect::<Vec<_>>()
            )
        })
        .0;
    draw(
        ctx,
        a,
        vec![egui::Event::AccessKitActionRequest(ActionRequest {
            target,
            action: EventAction::Click,
            data: None,
        })],
    );
}
#[test]
fn inline_tool_survives_initial_selection_and_commits_one_undoable_revision() {
    let ctx = egui::Context::default();
    let mut a = app(&ctx);
    let before = a.story().clone();
    a.open_desk("variants");
    draw(&ctx, &mut a, vec![]);
    click(&ctx, &mut a, &t("duplicate"));
    assert!(a.desk.is_some());
    click(&ctx, &mut a, &t("keep_variants"));
    assert!(
        a.desk.is_none(),
        "{:?}",
        a.desk.as_ref().and_then(|w| w.error.clone())
    );
    let line = &a.story()["nodes"][1];
    assert_eq!(line["text"], "稍等一下。");
    assert_eq!(line["_editor"]["dialogue_takes"][0]["text"], line["text"]);
    a.undo();
    assert_eq!(a.story(), &before);
}
#[test]
fn in_place_pages_are_read_only_until_apply_and_can_esc_without_a_modal() {
    let ctx = egui::Context::default();
    let mut a = app(&ctx);
    let before = a.story().clone();
    for k in [
        "revision", "rhythm", "sync", "cast", "length", "live", "checks", "screen",
    ] {
        a.open_desk(k);
        let out = draw(&ctx, &mut a, vec![]);
        let w = a.desk.as_ref().unwrap();
        assert_eq!(w.rev, a.document_revision);
        assert!(w.error.is_none(), "{k} {:?}", w.error);
        let tree = out.platform_output.accesskit_update.unwrap();
        assert!(!tree.nodes.iter().any(|(_, n)| n.role() == Role::Dialog));
        if k == "revision" {
            click(&ctx, &mut a, &t("pair"));
            assert!(a.desk.is_some());
        }
        if k == "rhythm" {
            click(&ctx, &mut a, &t("record"));
            click(&ctx, &mut a, &t("stop"));
        }
        draw(
            &ctx,
            &mut a,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(a.desk.is_none(), "{k}");
        assert_eq!(a.story(), &before);
    }
}

// The fixture uses the same request and route file as F5. Run only against
// the isolated copy named by the tester; never pick a running game implicitly.
#[test]
#[cfg(windows)]
#[ignore = "requires LOM_LIVE_QA with the isolated game waiting at the test line"]
fn live_click_round_trip_uses_the_real_waiting_writer() {
    let root = PathBuf::from(std::env::var_os("LOM_LIVE_QA").unwrap());
    let ctx = egui::Context::default();
    let mut a = app(&ctx);
    let game = root.join("game");
    assert_eq!(a.tools_panel.game_directory(), game);
    let request = std::fs::read_to_string(root.join("request.txt")).unwrap();
    let request = request.trim();
    let dir = lom_core::game_tools::plugin_dir(&game).join("playtest-status");
    let route = std::fs::read_to_string(dir.join(format!("{request}.route"))).unwrap();
    let event: Value = serde_json::from_str(route.lines().last().unwrap()).unwrap();
    assert_eq!(event["node"], "test");
    assert_eq!(event["script"], "main");
    a.review.live = Some(event);
    a.open_desk("live");
    draw(&ctx, &mut a, vec![]);
    click(&ctx, &mut a, &t("connect"));
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let out = draw(&ctx, &mut a, vec![]);
        let tree = out.platform_output.accesskit_update.unwrap();
        let received = t("received");
        if tree.nodes.iter().any(|(_, n)| {
            n.label() == Some(received.as_str()) || n.value() == Some(received.as_str())
        }) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "game did not accept live click, {:?}",
            a.desk.as_ref().and_then(|w| w.error.clone())
        );
        std::thread::sleep(Duration::from_millis(40));
    }
    let reply = lom_core::load_json(dir.join(format!("{request}.live-result.json"))).unwrap();
    assert_eq!(reply["result"], "applied");
    assert_eq!(reply["paused"], true);
    click(&ctx, &mut a, &t("restore"));
    assert!(a.desk.is_none());
    for _ in 0..100 {
        if let Ok(reply) = lom_core::load_json(dir.join(format!("{request}.live-result.json"))) {
            if reply["result"] == "restored" && reply["paused"] == false {
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    panic!("live restore was not acknowledged");
}

#[test]
fn controls_have_edges_at_rest_in_each_theme_and_keep_the_document_unframed() {
    let ctx = egui::Context::default();
    for theme in shell::Theme::ALL {
        shell::apply_theme(&ctx, theme);
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    let fill = ui.visuals().window_fill;
                    tool_controls(ui);
                    let bar = &ui.spacing().scroll;
                    assert!(bar.dormant_handle_opacity > 0.);
                    assert!(bar.allocated_width() >= bar.bar_width + 2.);
                    let widgets = &ui.visuals().widgets;
                    assert_eq!(ui.visuals().window_fill, fill);
                    for w in [&widgets.inactive, &widgets.hovered, &widgets.noninteractive] {
                        assert_eq!(w.bg_stroke.width, 1.);
                        assert_eq!(w.bg_stroke.color.a(), 255);
                        assert_ne!(w.bg_stroke.color, fill, "{theme:?}");
                    }
                    assert_ne!(
                        widgets.inactive.bg_stroke.color,
                        widgets.hovered.bg_stroke.color
                    );
                });
        });
    }
}

#[test]
fn rhythm_switch_record_an_expression_apply_and_undo_on_the_same_line() {
    let ctx = egui::Context::default();
    let mut a = app(&ctx);
    let before = a.story().clone();
    a.open_desk("sync");
    draw(&ctx, &mut a, vec![]);
    click(&ctx, &mut a, &t("rhythm"));
    click(&ctx, &mut a, &t("record"));
    draw(
        &ctx,
        &mut a,
        vec![egui::Event::Key {
            key: egui::Key::P,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    click(&ctx, &mut a, &t("stop"));
    assert_eq!(a.story(), &before);
    click(&ctx, &mut a, &t("commit"));
    assert!(
        a.desk.is_none(),
        "{:?}",
        a.desk.as_ref().and_then(|w| w.error.clone())
    );
    assert_eq!(a.selected, 1);
    let node = &a.story()["nodes"][a.selected];
    assert_eq!(node["cues"][0]["type"], "portrait");
    assert_eq!(node["cues"][0]["character"], "player");
    a.undo();
    assert_eq!(a.story(), &before);
}

#[test]
fn inserting_a_performance_keeps_the_authors_line_selected() {
    let ctx = egui::Context::default();
    let mut a = app(&ctx);
    let mut proposal = a.story().clone();
    insert_before(&mut proposal, 1, vec![json!({"type":"wait","seconds":0.2})]).unwrap();
    a.apply_story_edit(proposal).unwrap();
    assert_eq!(a.story()["nodes"][a.selected]["id"], "test");
    assert_eq!(a.story()["nodes"][a.selected - 1]["goto"], "test");
}

#[test]
fn audition_is_available_when_guessed_cue_positions_would_lose_a_word() {
    let ctx = egui::Context::default();
    let mut a = app(&ctx);
    let mut p = a.project.clone();
    let line = &mut p.stories.get_mut("main").unwrap()["nodes"][1];
    line["cues"] = json!([{"type":"pause","at":0,"word":"稍","duration":0.25}]);
    line["_editor"]["dialogue_takes"] = json!([{"text":"等等。"}]);
    a.install(p);
    a.selected = 1;
    a.auto_save_project = false;
    let before = a.story().clone();
    a.open_desk("variants");
    click(&ctx, &mut a, &format!("{} 1", t("variant")));
    click(&ctx, &mut a, &t("audition"));
    let tree = draw(&ctx, &mut a, vec![])
        .platform_output
        .accesskit_update
        .unwrap();
    assert!(tree
        .nodes
        .iter()
        .any(|(_, n)| n.label() == Some(t("adopt").as_str()) && n.is_disabled()));
    assert!(tree
        .nodes
        .iter()
        .any(|(_, n)| n.label() == Some(t("stop").as_str()) && !n.is_disabled()));
    assert!(a.desk.as_ref().unwrap().error.is_none());
    click(&ctx, &mut a, &t("keep_variants"));
    assert!(a.desk.is_none());
    assert_eq!(a.story()["nodes"][1]["cues"], before["nodes"][1]["cues"]);
}

#[test]
#[cfg(windows)]
#[ignore = "requires the Windows two-take audio fixture in LOM_LIVE_QA"]
fn packaged_voice_takes_can_be_auditioned_and_switched() {
    fn listen(ctx: &egui::Context, a: &mut App) {
        click(ctx, a, &t("audition"));
        assert!(
            a.desk.as_ref().unwrap().error.is_none(),
            "{:?}",
            a.desk.as_ref().unwrap().error
        );
        assert!(a.audio.playing());
        let deadline = Instant::now() + Duration::from_secs(12);
        while a.audio.playing() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(25));
            a.audio.update().unwrap();
        }
    }
    let root = PathBuf::from(std::env::var_os("LOM_LIVE_QA").unwrap());
    let ctx = egui::Context::default();
    let mut a = app(&ctx);
    a.install(Project::open(&root.join("voiced-new.lommod")).unwrap());
    a.auto_save_project = false;
    a.selected = 3;
    let before = a.story().clone();
    assert_eq!(before["nodes"][3]["voice"], "user:test.take1");
    let choose = format!("{} 1", t("variant"));
    a.open_desk("variants");
    listen(&ctx, &mut a);
    click(&ctx, &mut a, &choose);
    listen(&ctx, &mut a);
    assert_eq!(a.story(), &before);
    a.leave_desk();

    // The original "我" and "会" have no counterpart in the second take.
    // The author relocates both to "等", a shared word, in memory only.
    let mut adjusted = before.clone();
    for cue in adjusted["nodes"][3]["cues"].as_array_mut().unwrap() {
        cue["at"] = json!(0);
        cue["word"] = json!("等");
    }
    a.apply_story_edit(adjusted).unwrap();
    a.open_desk("variants");
    click(&ctx, &mut a, &choose);
    click(&ctx, &mut a, &t("adopt"));
    assert!(
        a.desk.is_none(),
        "{:?}",
        a.desk.as_ref().and_then(|w| w.error.clone())
    );
    let temp = tempfile::tempdir().unwrap();
    let saved = temp.path().join("swapped.lommod");
    a.project.export(&saved).unwrap();
    a.install(Project::open(&saved).unwrap());
    a.auto_save_project = false;
    a.selected = 3;
    let node = &a.story()["nodes"][3];
    assert_eq!(node["voice"], "user:test.take2");
    assert_eq!(node["text"], "慢着，等一下！");
    assert_eq!(
        node["_editor"]["dialogue_takes"][0]["voice"],
        "user:test.take1"
    );
    assert_eq!(node["_editor"]["dialogue_takes"][0]["text"], "等我一会儿。");
    assert_eq!(node["cues"][0]["at"], 3);
    assert_eq!(node["cues"][1]["at"], 3);
    a.open_desk("variants");
    listen(&ctx, &mut a);
    click(&ctx, &mut a, &choose);
    listen(&ctx, &mut a);
    a.leave_desk();
}

fn bounds(frame: &egui::FullOutput, label: &str) -> egui::Rect {
    let rect = frame
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::Button && node.label() == Some(label))
        .unwrap_or_else(|| panic!("no button {label}"))
        .1
        .bounds()
        .unwrap();
    egui::Rect::from_min_max(
        egui::pos2(rect.x0 as f32, rect.y0 as f32),
        egui::pos2(rect.x1 as f32, rect.y1 as f32),
    )
}

fn tap(pos: egui::Pos2) -> Vec<egui::Event> {
    [true, false]
        .map(|pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        })
        .to_vec()
}

#[test]
fn story_menu_reaches_the_last_command_in_a_short_window() {
    let ctx = egui::Context::default();
    let mut a = app(&ctx);
    let frame = |a: &mut App, events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1350., 460.),
                )),
                events,
                ..Default::default()
            },
            |ctx| a.menu_toolbar(ctx),
        )
    };
    let menu = bounds(&frame(&mut a, vec![]), &tr("剧情工具"));
    frame(&mut a, vec![egui::Event::PointerMoved(menu.center())]);
    frame(&mut a, tap(menu.center()));
    frame(&mut a, vec![]);
    let open = frame(&mut a, vec![]);
    let search = bounds(&open, &key("usability.search.button"));
    assert!(search.top() > menu.bottom());
    let last = tr("统计");
    assert!(bounds(&open, &last).bottom() > 460.);
    for _ in 0..7 {
        frame(
            &mut a,
            vec![
                egui::Event::PointerMoved(search.center()),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0., -150.),
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    let end = bounds(&frame(&mut a, vec![]), &last);
    assert!(end.top() > menu.bottom() && end.bottom() < 460.);
    frame(&mut a, vec![egui::Event::PointerMoved(end.center())]);
    frame(&mut a, tap(end.center()));
    assert!(matches!(a.view, View::Statistics));
    assert!(!egui::Popup::is_any_open(&ctx));
    frame(&mut a, vec![egui::Event::PointerMoved(menu.center())]);
    frame(&mut a, tap(menu.center()));
    let reopened = frame(&mut a, vec![]);
    assert_eq!(
        bounds(&reopened, &key("usability.search.button")).top(),
        search.top()
    );
}

#[test]
fn rhythm_buttons_respond_inside_the_edge_and_leave_the_gap_inert() {
    let ctx = egui::Context::default();
    let mut a = app(&ctx);
    a.open_desk("rhythm");
    draw(&ctx, &mut a, vec![]);
    let frame = draw(&ctx, &mut a, vec![]);
    let record = bounds(&frame, &t("record"));
    let replay = bounds(&frame, &t("replay"));
    assert!(replay.left() > record.right());
    let gap = egui::pos2((replay.left() + record.right()) / 2., record.center().y);
    let blank = draw(&ctx, &mut a, vec![egui::Event::PointerMoved(gap)]);
    assert_eq!(blank.platform_output.cursor_icon, egui::CursorIcon::Default);
    draw(&ctx, &mut a, tap(gap));
    let frame = draw(&ctx, &mut a, vec![]);
    assert!(!frame
        .platform_output
        .accesskit_update
        .unwrap()
        .nodes
        .iter()
        .any(|(_, n)| n.label() == Some(t("stop").as_str())));
    let inside = egui::pos2(record.right() - 3., record.center().y);
    let hovered = draw(&ctx, &mut a, vec![egui::Event::PointerMoved(inside)]);
    assert_eq!(
        hovered.platform_output.cursor_icon,
        egui::CursorIcon::PointingHand
    );
    draw(&ctx, &mut a, tap(inside));
    let recording = draw(&ctx, &mut a, vec![]);
    assert!(bounds(&recording, &t("stop")).is_positive());
    click(&ctx, &mut a, &t("stop"));
}

#[test]
fn return_page_names_the_changed_position_and_can_undo_its_restoration() {
    let ctx = egui::Context::default();
    let mut a = app(&ctx);
    let mut p = a.project.clone();
    let n = json!({"id":"motion","type":"move","from":"L1","to":"RM1","character":"player","duration":1.0,
        "_editor":{"segment":{"members":["motion"],"return_to":"test"}}});
    p.stories.get_mut("main").unwrap()["nodes"]
        .as_array_mut()
        .unwrap()
        .insert(1, n);
    a.install(p);
    a.auto_save_project = false;
    a.selected = 1;
    let before = a.story().clone();
    a.open_desk("return_check");
    let out = draw(&ctx, &mut a, vec![]);
    let tree = out.platform_output.accesskit_update.unwrap();
    for label in [
        t("entry_state"),
        t("exit_state"),
        crate::i18n::term("positions", "L1", "L1"),
        crate::i18n::term("positions", "RM1", "RM1"),
    ] {
        assert!(
            tree.nodes
                .iter()
                .any(|(_, n)| n.label() == Some(&label) || n.value() == Some(&label)),
            "missing {label}: {:?}",
            tree.nodes
                .iter()
                .filter_map(|(_, n)| n.label().or_else(|| n.value()))
                .collect::<Vec<_>>()
        );
    }
    click(&ctx, &mut a, &t("restore_stage"));
    assert!(
        a.desk.is_none(),
        "{:?}",
        a.desk.as_ref().and_then(|d| d.error.clone())
    );
    assert_eq!(a.story()["nodes"][1]["_editor"]["segment"]["restore"], true);
    a.undo();
    assert_eq!(a.story(), &before);
}

// These measure CPU work in update() without a renderer or GPU queue.
#[test]
#[ignore = "manual release profiling of the story tools with long chapters"]
fn profile_story_workspaces() {
    let ctx = egui::Context::default();
    let mut frame = eframe::Frame::_new_kittest();
    let mut a = App::from_context(&ctx, None, None);
    let temp = tempfile::tempdir().unwrap();
    a.recovery_dir = temp.path().join("recovery");
    a.auto_save_project = false;
    a.recovery_candidates.clear();
    a.frame = 2;
    let mut frame_ms = |a: &mut App| {
        let start = Instant::now();
        std::hint::black_box(ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1600., 950.),
                )),
                ..Default::default()
            },
            |ctx| eframe::App::update(a, ctx, &mut frame),
        ));
        assert!(a.error.is_none(), "{:?}", a.error);
        start.elapsed().as_secs_f64() * 1e3
    };
    for count in [500, 2000, 10000] {
        let mut p = Project::new();
        let steps=(0..count).map(|i|json!({"type":"say","id":format!("s{i}"),
            "text":format!("走到屋檐下的第 {i} 步，雨还没有停。"),"character":"player","portrait":"normal","text_speed":8
        })).collect::<Vec<_>>();
        p.stories.insert(
            "main".into(),
            json!({"story_schema":2,"id":"main","title":"演出","start":"s0","nodes":steps}),
        );
        let start = Instant::now();
        a.install(p);
        a.current = "main".into();
        a.selected = count - 1;
        a.center = Center::Node;
        a.view = View::Stage;
        let install = start.elapsed().as_secs_f64() * 1e3;
        println!(
            "BENCH install_{count} open_ms={install:.3} first_ms={:.3}",
            frame_ms(&mut a)
        );
        for page in [
            "cast", "length", "rhythm", "sync", "live", "revision", "variants", "screen", "checks",
        ] {
            let now = Instant::now();
            a.open_desk(page);
            let open = now.elapsed().as_secs_f64() * 1e3;
            let first = frame_ms(&mut a);
            let mut samples = (0..12).map(|_| frame_ms(&mut a)).collect::<Vec<_>>();
            samples.sort_by(f64::total_cmp);
            assert!(
                a.desk.as_ref().is_some_and(|w| w.kind == page
                    && w.error.is_none()
                    && w.rev == a.document_revision
                    && w.step == a.selected),
                "{page}"
            );
            let mut frames = 13;
            while a.desk_pending() && frames < 1800 {
                frame_ms(&mut a);
                frames += 1;
            }
            assert!(!a.desk_pending());
            println!("BENCH {page}_{count} open_ms={open:.3} first_ms={first:.3} p50_ms={:.3} max_ms={:.3} frames={frames}",samples[6],samples[11]);
            a.leave_desk();
            assert!(!a.dirty());
        }
        for at in (4..count - 2).step_by(13) {
            a.project.stories.get_mut("main").unwrap()["nodes"][at] = json!({"type":"choice","id":format!("s{at}"),"options":[{"text":"上山","goto":format!("s{}",at+1)},{"text":"下山","goto":format!("s{}",at+2)}]});
        }
        let mut latency = Vec::new();
        for _ in 0..5 {
            let start = Instant::now();
            let (paths, limit) = reading::tally(a.story());
            latency.push(start.elapsed().as_secs_f64() * 1e3);
            assert!(limit && !paths.is_empty());
        }
        latency.sort_by(f64::total_cmp);
        println!(
            "BENCH branches_{count} p50_ms={:.3} max_ms={:.3}",
            latency[2], latency[4]
        );
    }
}

#[test]
#[ignore = "manual release benchmark using a local .lommod package in LOM_PERF_PACKAGE"]
fn profile_package_io() {
    let path = PathBuf::from(std::env::var_os("LOM_PERF_PACKAGE").unwrap());
    let temp = tempfile::tempdir().unwrap();
    let dst = temp.path().join("demo.lommod");
    let mut times: [Vec<f64>; 3] = Default::default();
    for _ in 0..7 {
        let start = Instant::now();
        let project = Project::open(&path).unwrap();
        times[0].push(start.elapsed().as_secs_f64() * 1e3);
        let start = Instant::now();
        std::hint::black_box(lom_core::package::inspect_package(&path).unwrap());
        times[1].push(start.elapsed().as_secs_f64() * 1e3);
        let start = Instant::now();
        project.export(&dst).unwrap();
        times[2].push(start.elapsed().as_secs_f64() * 1e3);
        let reopened = Project::open(&dst).unwrap();
        assert_eq!(reopened.stories, project.stories);
        assert_eq!(reopened.assets.len(), project.assets.len());
    }
    for (label, mut m) in ["open", "inspect", "export"].into_iter().zip(times) {
        m.sort_by(f64::total_cmp);
        println!("BENCH pack_{label} p50_ms={:.3} max_ms={:.3}", m[3], m[6]);
    }
}

#[test]
#[ignore = "release profile of word markers and repeated error checks in an unfinished chapter"]
fn profile_desk_costs() {
    let ctx = egui::Context::default();
    let mut a = app(&ctx);
    for count in [80, 500, 2000] {
        let mut times = Vec::new();
        a.project.stories.get_mut("main").unwrap()["nodes"][1]["text"] = json!("江".repeat(count));
        a.track();
        for _ in 0..5 {
            let now = Instant::now();
            std::hint::black_box(rhythm::Rhythm::new(&a, true).unwrap());
            times.push(now.elapsed().as_secs_f64() * 1e3);
        }
        times.sort_by(f64::total_cmp);
        println!(
            "BENCH markers_{count} p50_ms={:.3} max_ms={:.3}",
            times[2], times[4]
        );
    }
    for n in [500, 1000, 2000] {
        let mut p = Project::new();
        let steps: Vec<_> = (0..n)
            .map(|i| json!({"type":"say","id":format!("s{i}"),"mode":"narrative","text":"…"}))
            .collect();
        p.stories.insert(
            "main".into(),
            json!({"story_schema":2,"id":"main","title":"未完成","start":"s0","nodes":steps}),
        );
        for cycle in [false, true] {
            if cycle {
                p.stories.get_mut("main").unwrap()["nodes"][n - 1]["goto"] =
                    json!(format!("s{}", n / 2));
            }
            let mut times = Vec::new();
            for _ in 0..3 {
                let now = Instant::now();
                let report = lom_core::analysis::analyze_project(&p.stories, &p.manifest);
                times.push(now.elapsed().as_secs_f64() * 1e3);
                assert_eq!(
                    report["issues"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter(|row| row["code"] == "no_exit_scc")
                        .count(),
                    if cycle { n / 2 } else { 0 }
                );
            }
            times.sort_by(f64::total_cmp);
            println!(
                "BENCH analysis_{cycle}_{n} p50_ms={:.3} max_ms={:.3}",
                times[1], times[2]
            );
        }
    }
}
