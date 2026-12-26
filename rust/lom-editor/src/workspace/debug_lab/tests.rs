use super::*;
use model::{Settings, Stop};
use std::{fs, io::Write};
use transport::{TraceReader, Update};

const ID: &str = "11111111111111111111111111111111";
const OTHER: &str = "22222222222222222222222222222222";

fn status(paused: bool, visit: u64) -> Value {
    json!({"format":1,"request_id":ID,"state":"running","paused":paused,"seq":2,
        "visit":visit,"script":"main","node":"check","watch":{"custom_flag:a":"1","date:current":"1-1-1"},
        "time_ms":SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis()})
}

fn file(root: &Path, id: &str, suffix: &str) -> PathBuf {
    lom_core::game_tools::plugin_dir(root)
        .join("playtest-status")
        .join(format!("{id}.debug{suffix}"))
}

fn sample() -> Project {
    let mut p = Project::new();
    p.stories.insert(
        "main".into(),
        json!({"id":"main","nodes":[
            {"id":"inc","type":"custom_flag","key":"a","op":"add","value":1},
            {"id":"check","type":"custom_flag_check","key":"a","value":1},
            {"id":"finish","type":"end"}
        ]}),
    );
    p
}

#[test]
fn launch_is_scoped_and_does_not_change_story_or_manifest() {
    let project = sample();
    let story = project.stories["main"].clone();
    let manifest = project.manifest.clone();
    let mut settings = Settings::default();
    assert!(settings.toggle("main", "check"));
    assert!(settings.active("main", "check"));
    assert!(!settings.active("side", "check"));
    *settings
        .stops
        .get_mut("main")
        .unwrap()
        .get_mut("check")
        .unwrap() = Stop {
        key: "custom_flag:a".into(),
        value: "+2".into(),
        op: ">=".into(),
        hit: 3,
    };
    settings.watch.insert("stat:mental".into(), "-4".into());
    settings.watch.insert("date:current".into(), String::new());
    let target = ("main".into(), "finish".into());
    let plan = settings.launch(&project, Some(&target)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    stage(dir.path(), None).unwrap();
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    stage(dir.path(), Some(&plan)).unwrap();
    assert!(stage(dir.path(), Some(&plan)).is_err());
    let body: Value =
        serde_json::from_slice(&fs::read(file(dir.path(), &plan.request, "-plan.json")).unwrap())
            .unwrap();
    assert_eq!(body["format"], 1);
    assert_eq!(body["request_id"], plan.request);
    assert_eq!(
        body["watch"],
        json!(["custom_flag:a", "date:current", "stat:mental"])
    );
    assert_eq!(body["initial"], json!({"stat:mental":"-4"}));
    assert_eq!(body["until"], json!({"script":"main","node":"finish"}));
    assert_eq!(
        body["stops"][0],
        json!({"script":"main","node":"check","key":"custom_flag:a","value":"2","op":">=","hit":3})
    );
    assert_eq!(project.manifest, manifest);
    assert_eq!(project.stories["main"], story);
    assert!(!settings.toggle("main", "check"));
    assert!(settings.stops.is_empty());
    assert!(settings.payload(None).unwrap()["until"].is_null());
    assert_ne!(
        settings.launch(&project, None).unwrap().request,
        plan.request
    );
    settings.toggle("missing", "check");
    assert!(settings.launch(&project, None).is_err());
}

#[test]
fn suspended_steps_keep_the_breakpoint_without_sending_it_to_the_host() {
    let mut project = sample();
    let original = project.stories["main"].clone();
    let target = ("main".to_owned(), "inc".to_owned());
    let mut settings = Settings::default();
    settings.toggle("main", "inc");
    settings.toggle("main", "finish");
    settings
        .stops
        .get_mut("main")
        .unwrap()
        .get_mut("inc")
        .unwrap()
        .key = "custom_flag:a".into();
    let suspended = lom_core::authoring_lab::suspend(&original, 0, 0, "").unwrap();
    project.stories.insert("main".into(), suspended);
    assert!(settings.launch(&project, Some(&target)).is_err());
    let dormant: Value =
        serde_json::from_slice(&settings.launch(&project, None).unwrap().bytes).unwrap();
    assert_eq!(
        dormant["stops"],
        json!([{"script":"main","node":"finish","hit":0}])
    );
    assert_eq!(dormant["watch"], json!([]));
    assert!(settings.active("main", "inc"));
    project.stories.insert("main".into(), original);
    let active: Value =
        serde_json::from_slice(&settings.launch(&project, Some(&target)).unwrap().bytes).unwrap();
    assert_eq!(active["stops"].as_array().unwrap().len(), 2);
    assert_eq!(active["watch"], json!(["custom_flag:a"]));
}

#[test]
fn launch_error_closes_worker_before_debugger_connects_without_mixing_sessions() {
    let dir = tempfile::tempdir().unwrap();
    let launch = file(dir.path(), ID, ".json").with_file_name(format!("{ID}.json"));
    fs::create_dir_all(launch.parent().unwrap()).unwrap();
    let write = |id, state| {
        let message = json!({"request_id":id,"format":1,"state":state,"message":"请重启游戏"});
        fs::write(&launch, serde_json::to_vec(&message).unwrap()).unwrap();
    };
    write(OTHER, "failed");
    assert!(transport::launch_failure(dir.path(), ID).is_err());
    write(ID, "sent");
    assert_eq!(transport::launch_failure(dir.path(), ID).unwrap(), None);
    for state in ["event_not_triggered", "failed", "restart_required"] {
        write(ID, state);
        let worker =
            transport::Worker::spawn(dir.path().into(), ID.into(), egui::Context::default())
                .unwrap();
        let msg = worker
            .incoming
            .recv_timeout(Duration::from_secs(3))
            .unwrap();
        assert!(msg.finished && msg.status.is_none());
        assert_eq!(msg.error, "请重启游戏");
    }
}

#[test]
fn preview_scalars_match_host_constraints_and_custom_item_keys_survive() {
    for bad in [
        "",
        ":",
        "lua:exec",
        "custom_flag:",
        "stat:t\n",
        "quest:bad key",
        "event_var:!",
        "item:misc:",
        "item:other:100",
        "date:unknown",
    ] {
        assert!(model::check_key(bad).is_err(), "{bad}");
    }
    for (key, value) in [
        ("flag:a", "2"),
        ("stat:mental", "1e5"),
        ("stat:mental", "-2147483649"),
        ("affinity:a", "101"),
        ("item:misc:user:k", "-1"),
        ("date:current", "1-2-3"),
        ("talent:a", "2"),
        ("quest:a", "done"),
        ("event_task:a", "**"),
    ] {
        assert!(model::checked_value(key, value).is_err(), "{key}");
    }
    assert_eq!(model::checked_value("event_task:x", "001").unwrap(), "001");
    assert_eq!(model::checked_value("affinity:x", "+45").unwrap(), "45");
    assert_eq!(
        model::selected_key(
            &json!({"type":"item","kind":"misc","item":"user:showcase.courier_token"})
        )
        .unwrap(),
        "item:misc:user:showcase.courier_token"
    );
    assert_eq!(
        model::selected_key(&json!({"type":"mod_quest","quest":"join"})).unwrap(),
        "quest:join"
    );
    let mut settings = Settings::default();
    for i in 0..32 {
        settings.watch.insert(format!("flag:k{i}"), String::new());
    }
    assert!(settings.payload(None).is_ok());
    settings.watch.insert("date:current".into(), String::new());
    assert!(settings.payload(None).is_err());
}

#[test]
fn textual_conditions_match_the_runtime_date_and_task_contract() {
    let mut settings = Settings::default();
    settings.toggle("main", "check");
    let mut condition = |key: &str, op: &str, value: &str| {
        let stop = settings
            .stops
            .get_mut("main")
            .unwrap()
            .get_mut("check")
            .unwrap();
        stop.key = key.into();
        stop.op = op.into();
        stop.value = value.into();
        settings.payload(None)
    };
    let date = condition("date:current", "==", "02-03-1").unwrap();
    assert_eq!(date["stops"][0]["value"], "2-3-1");
    for raw in ["1", "2-13-3", "2-3-4", "2-3-0", "2-3-1-2"] {
        assert!(condition("date:current", "==", raw).is_err());
    }
    assert!(condition("date:current", ">=", "2-3-1").is_err());
    assert!(condition("quest:a", "!=", "unknown").is_err());
    assert!(condition("event_task:join", "==", "bad state").is_err());
    for state in model::QUEST_STATES {
        assert_eq!(
            condition("quest:a", "!=", state).unwrap()["stops"][0]["value"],
            state
        );
    }
    assert_eq!(
        condition("event_task:join", "==", "001").unwrap()["stops"][0]["value"],
        "001"
    );
}

#[test]
fn presets_roundtrip_without_autoloading_untrusted_commands() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("presets.json");
    let mut settings = Settings::default();
    settings.toggle("main", "inc");
    settings.watch.insert("quest:join".into(), "active".into());
    model::save_profile(&path, "test", Some(&settings)).unwrap();
    let read = model::read_profiles(&path).unwrap();
    assert_eq!(read["test"], settings);
    assert!(model::save_profile(&path, "test", None).unwrap().is_empty());
    let untrusted = br#"{"test":{"stops":{},"watch":{},"cmd":"launch"}}"#;
    fs::write(&path, untrusted).unwrap();
    assert!(model::read_profiles(&path).is_err());
    assert!(model::save_profile(&path, "test", Some(&settings)).is_err());
    assert_eq!(fs::read(&path).unwrap(), untrusted);
}

#[test]
fn commands_require_matching_visit_pause_and_watch() {
    let paused = status(true, 11);
    let msg = transport::message(ID, &paused, "set", "custom_flag:a", "-9").unwrap();
    assert_eq!(msg["visit"], 11);
    assert_eq!(msg["value"], "-9");
    assert_eq!(field(&msg, "nonce").len(), 32);
    for cmd in ["set", "step", "continue", "restore"] {
        assert!(transport::message(ID, &status(false, 11), cmd, "custom_flag:a", "2").is_err());
        assert!(transport::message(OTHER, &paused, cmd, "custom_flag:a", "2").is_err());
    }
    assert!(transport::message(ID, &paused, "set", "custom_flag:b", "2").is_err());
    assert!(transport::message(ID, &paused, "set", "date:current", "2").is_err());
    assert!(transport::message(ID, &paused, "run", "", "").is_err());
    assert!(transport::message(ID, &status(false, 3), "pause", "", "").is_ok());
    assert!(transport::message(ID, &status(true, 0), "continue", "", "").is_err());
}

#[test]
fn incremental_trace_reads_only_committed_rows_and_rejects_cross_run_or_gaps() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), ID, ".trace");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut file = fs::File::create(&path).unwrap();
    let mut reader = TraceReader::default();
    let row = |id: &str, n: u64| {
        json!({"request_id":id,"kind":"change","seq":n,"visit":1,"after":"5"}).to_string()
    };
    let second = row(ID, 2);
    write!(file, "{}\r\n{}", row(ID, 1), &second[..10]).unwrap();
    assert_eq!(reader.next(dir.path(), ID).unwrap().len(), 1);
    assert!(reader.next(dir.path(), ID).unwrap().is_empty());
    writeln!(file, "{}", &second[10..]).unwrap();
    assert_eq!(reader.next(dir.path(), ID).unwrap()[0]["seq"], 2);
    assert!(reader.next(dir.path(), "../foo").is_err());
    writeln!(file, "{}", row(OTHER, 3)).unwrap();
    assert!(reader.next(dir.path(), ID).is_err());
    assert_eq!(reader.seq, 2);
    drop(file);
    fs::write(&path, format!("{}\n", row(ID, 2))).unwrap();
    assert!(TraceReader::default().next(dir.path(), ID).is_err());
    fs::write(&path, vec![b'x'; 256 * 1024]).unwrap();
    assert!(TraceReader::default().next(dir.path(), ID).is_err());
}

#[test]
fn acknowledged_commands_and_picker_follow_only_the_current_session() {
    let mut client = Client::new(ID.into(), PathBuf::new(), 5);
    let mut focus = session::Follow::default();
    client.pending = Some((OTHER.into(), Instant::now()));
    client.apply(
        Update {
            status: Some(status(true, 1)),
            ..Default::default()
        },
        &mut focus,
    );
    assert_eq!(focus.at, Some(("main".into(), "check".into())));
    assert!(!client.ready());
    let mut reply = status(true, 1);
    reply["nonce"] = json!(OTHER);
    reply["reply"] = json!("ok");
    let mut focus = session::Follow::default();
    client.apply(
        Update {
            status: Some(reply.clone()),
            ..Default::default()
        },
        &mut focus,
    );
    assert_eq!(focus.at, None);
    assert!(client.paused());
    let pick = json!({"kind":"pick","request_id":ID,"hits":[{"script":"side","node":"actor"}]});
    client.apply(
        Update {
            rows: vec![pick],
            ..Default::default()
        },
        &mut focus,
    );
    assert!(focus.picked);
    assert_eq!(focus.at, Some(("side".into(), "actor".into())));
    reply["time_ms"] = json!(1);
    client.apply(
        Update {
            status: Some(reply),
            ..Default::default()
        },
        &mut focus,
    );
    assert!(!client.ready());
    let mut focus = session::Follow::default();
    client.apply(
        Update {
            rows: vec![json!({"kind":"pick","request_id":OTHER,"hits":[]})],
            ..Default::default()
        },
        &mut focus,
    );
    assert!(!focus.picked);
}

#[test]
fn timings_separate_manual_wait_and_keep_bounded_histories() {
    let mut journal = session::Journal::default();
    for (node, us) in [("a", 30), ("b", 40), ("a", 25)] {
        journal.add(json!({"kind":"duration","script":"s","node":node,"type":"wait","us":us,"paused_us":2000}));
    }
    assert_eq!(journal.steps.count, 3);
    assert_eq!(journal.steps.paused, 6000);
    assert_eq!(journal.steps.micros, 95);
    assert_eq!(journal.steps.ranked(false)[0].total, 55);
    assert_eq!(journal.steps.ranked(true)[0].peak, 40);
    journal.add(
        json!({"kind":"asset","script":"s","node":"a","name":"gif","us":44,"ok":false,"bytes":115}),
    );
    assert_eq!(journal.assets.ranked(false)[0].bytes, 115);
    assert_eq!(journal.assets.ranked(false)[0].failed, 1);
    for i in 0..3000 {
        journal.add(json!({"kind":"extension","callback":"CanDevelop","seq":i,"message":""}));
    }
    assert_eq!(journal.total_callbacks, 3000);
    assert_eq!(journal.callbacks.len(), 2048);
    assert_eq!(journal.callbacks.front().unwrap()["seq"], 952);
    assert_eq!(session::delta("4", "9"), " (+5)");
    assert_eq!(session::delta("active", "failed"), "");
}

#[test]
fn game_changes_without_matching_write_are_not_attached_to_the_previous_step() {
    let mut client = Client::new(ID.into(), PathBuf::new(), 1);
    let project = sample();
    let mut snapshot = snapshot(&project);
    client.origins.capture(&snapshot);
    snapshot.stories.clear();
    let rows = [
        ("inc", "custom_flag:a"),
        ("inc", "custom_flag:b"),
        ("check", "custom_flag:a"),
    ]
    .into_iter()
    .map(|(node, key)| {
        json!({"request_id":ID,"kind":"change","script":"main","node":node,"key":key,
            "origin":"observed","before":"1","after":"2"})
    })
    .collect();
    client.apply(
        Update {
            rows,
            ..Default::default()
        },
        &mut session::Follow::default(),
    );
    let history = &client.journal.changes;
    assert_eq!(history[0]["origin"], "authored");
    assert_eq!(history[1]["origin"], "unassigned");
    assert_eq!(history[2]["origin"], "unassigned");
}

#[test]
fn observed_reward_entries_and_actual_remembered_choices_are_attributed_individually() {
    let mut project = sample();
    project.stories.get_mut("main").unwrap()["nodes"] = json!([
        {"id":"reward","type":"reward","entries":[
            {"kind":"item","category":"misc","key":"user:token"},
            {"kind":"stat","key":"money"},{"kind":"affinity","key":"sister1"}]},
        {"id":"select","type":"choice","options":[{"remember":"a"},{"remember":"b"}]},
        {"id":"test","type":"item_check","category":"misc","item":"user:token"},
        {"id":"done","type":"end"}]);
    let mut client = Client::new(ID.into(), PathBuf::new(), 1);
    client.origins.capture(&snapshot(&project));
    for (node, key, index, expected) in [
        ("reward", "stat:money", 0, true),
        ("reward", "affinity:sister1", 0, true),
        ("reward", "item:misc:user:token", 0, true),
        ("reward", "item:book:user:token", 0, false),
        ("select", "persistent:b", 1, true),
        ("select", "persistent:a", 1, false),
        ("test", "item:misc:user:token", 0, false),
    ] {
        let mut row = json!({"kind":"change","script":"main","node":node,"key":key,"option":index,
            "origin":"observed","before":"0","after":"1"});
        client.origins.resolve(&mut row);
        assert_eq!(row["origin"] == "authored", expected, "{key}");
    }
    let n = &project.stories["main"]["nodes"][2];
    assert_eq!(
        model::selected_key(n).as_deref(),
        Some("item:misc:user:token")
    );
    assert_eq!(
        model::selected_key(&json!({"type":"affinity_check","character":"sister1"})).as_deref(),
        Some("affinity:sister1")
    );
    assert_eq!(
        model::selected_key(&json!({"type":"stat_check","key":"money"})).as_deref(),
        Some("stat:money")
    );
    assert_eq!(
        model::selected_key(&json!({"type":"flag_check","source":"flag_value","flag":"M20008"}))
            .as_deref(),
        Some("game_flag:M20008")
    );
    assert!(
        model::selected_key(&json!({"type":"flag_check","source":"condition","flag":"cond"}))
            .is_none()
    );
}

#[test]
fn rust_worker_and_host_contract_exchange_commands_and_close() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), ID, ".json");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut paused = status(true, 1);
    paused["seq"] = json!(0);
    fs::write(&path, serde_json::to_vec(&paused).unwrap()).unwrap();
    let worker =
        transport::Worker::spawn(dir.path().into(), ID.into(), egui::Context::default()).unwrap();
    let read = || {
        worker
            .incoming
            .recv_timeout(Duration::from_secs(4))
            .unwrap()
    };
    assert_eq!(read().status.as_ref(), Some(&paused));
    let cmd = transport::message(ID, &paused, "step", "", "").unwrap();
    let sent = file(dir.path(), ID, "-command.json");
    worker.outgoing.send(cmd.clone()).unwrap();
    let start = Instant::now();
    while !sent.is_file() && start.elapsed() < Duration::from_secs(4) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(lom_core::load_json(&sent).unwrap(), cmd);
    paused["state"] = json!("closed");
    paused["paused"] = json!(false);
    paused["seq"] = json!(1);
    paused["nonce"] = cmd["nonce"].clone();
    let row = json!({"kind":"end","visit":1,"seq":1,"request_id":ID});
    fs::write(file(dir.path(), ID, ".trace"), format!("{row}\n")).unwrap();
    lom_core::project::atomic_write(&path, &serde_json::to_vec(&paused).unwrap()).unwrap();
    let ended = read();
    assert!(ended.finished);
    assert_eq!(ended.rows, vec![row]);
}

#[test]
fn temporary_entry_only_applies_to_run_until_target_and_stale_sources_are_rejected() {
    let ctx = egui::Context::default();
    let mut app = App::from_context(&ctx, None, None);
    app.auto_save_project = false;
    let current = app.current.clone();
    let start = app.playtest_node(true);
    let selected = app.playtest_node(false);
    let entry = "__custom_entry".to_owned();
    app.project.stories.get_mut(&current).unwrap()["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": entry, "type": "wait", "seconds": 0.2, "goto": selected}));
    let before = app.project.stories.clone();
    app.debug_lab.entry = Some((current.clone(), entry.clone()));
    assert_eq!(app.playtest_node(true), start);
    app.debug_lab.target = Some((current.clone(), selected.clone()));
    assert_eq!(app.playtest_node(true), entry);
    assert_eq!(app.playtest_node(false), selected);
    assert_eq!(app.debug_lab.launch_entry("other"), None);
    let plan = app.debug_launch().unwrap().unwrap();
    let payload: Value = serde_json::from_slice(&plan.bytes).unwrap();
    assert_eq!(payload["until"]["node"], selected);
    assert_eq!(app.playtest_node(true), start);
    app.debug_lab.entry = Some((current.clone(), "deleted".to_owned()));
    app.debug_lab.target = Some((current, selected));
    assert!(app.debug_launch().is_err());
    assert_eq!(app.playtest_node(true), start);
    assert_eq!(app.project.stories, before);
}

#[test]
fn every_debug_tab_renders_without_documents_or_state_changes() {
    let ctx = egui::Context::default();
    let mut app = App::from_context(&ctx, None, None);
    app.auto_save_project = false;
    let before = app.project.stories.clone();
    assert!(app.debug_launch().unwrap().is_none());
    let node = app.playtest_node(false);
    app.debug_lab.stop_editor((app.current.clone(), node));
    app.debug_lab
        .settings
        .watch
        .insert("date:current".into(), String::new());
    let mut client = Client::new(ID.into(), PathBuf::new(), 1);
    client.apply(
        Update {
            status: Some(status(true, 2)),
            ..Default::default()
        },
        &mut session::Follow::default(),
    );
    app.debug_lab.client = client;
    for (page, key) in PAGES {
        assert!(app.debug_lab.capture(&format!("dev-debug-{key}")));
        assert_eq!(app.debug_lab.page as u8, page as u8);
        assert!(!t(key).starts_with("devdebug."));
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(960., 540.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.debug_gutter(ui, 0);
                    app.debug_lab_ui(ui);
                });
            },
        );
        assert!(!output.shapes.is_empty());
    }
    assert_eq!(app.project.stories, before);
}

#[test]
fn narrow_docked_debugger_tabs_fit_the_available_width() {
    let ctx = egui::Context::default();
    let mut app = App::from_context(&ctx, None, None);
    app.auto_save_project = false;
    for width in [480., 700., 960., 1350.] {
        for (page, key) in PAGES {
            app.debug_lab.page = page;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 490.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        chrome::tune(ui);
                        let available = ui.available_width();
                        app.debug_lab_ui(ui);
                        assert!(
                            ui.min_rect().width() <= available + 1.,
                            "{key} used {} of {available}",
                            ui.min_rect().width()
                        );
                    });
                },
            );
        }
    }
}

#[test]
fn real_gutter_click_toggle_and_secondary_edit_enable_only_local_debugging() {
    let ctx = egui::Context::default();
    let mut app = App::from_context(&ctx, None, None);
    app.auto_save_project = false;
    let story = app.story().clone();
    let script = app.current.clone();
    let id = field(&story["nodes"][0], "id");
    assert!(!id.is_empty());
    let frame = |app: &mut App, events: Vec<egui::Event>| {
        let mut point = egui::Pos2::ZERO;
        let _ = ctx.run(
            egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(700., 350.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    point = ui.available_rect_before_wrap().min + egui::vec2(7., 9.);
                    app.debug_gutter(ui, 0);
                });
            },
        );
        point
    };
    let pos = frame(&mut app, vec![]);
    for (button, expected) in [
        (egui::PointerButton::Primary, true),
        (egui::PointerButton::Primary, false),
        (egui::PointerButton::Secondary, true),
    ] {
        for pressed in [true, false] {
            frame(
                &mut app,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(app.debug_lab.settings.active(&script, id), expected);
    }
    assert!(app.debug_lab.enabled);
    assert!(matches!(app.debug_lab.page, Page::Stops));
    assert_eq!(
        app.debug_lab.controls.focused,
        Some((script, id.to_owned()))
    );
    assert_eq!(app.story(), &story);
    assert!(app.debug_lab.client.request.is_empty());
}
