use super::*;

fn chapter(ctx: &egui::Context) -> App {
    let mut app = super::super::tests::fixture(ctx);
    let mut story = app.story().clone();
    story["nodes"] = json!([
        {"id":"line","type":"show","character":"player","position":"M","portrait":"normal"},
        {"id":"hold","type":"wait","seconds":1.0},
        {"id":"move","type":"move","character":"player","from":"M","to":"L1","duration":2.0},
        {"id":"cross","type":"transition","phase":"in","dir":"lr","wait_after":0.5},
        {"id":"group","type":"parallel","actions":[
            {"type":"wait","seconds":1.5},
            {"type":"move","character":"player","from":"L1","to":"M","duration":0.5,"start_delay":0.25}
        ]},
        {"id":"exit","type":"hide","character":"player","fadeDuration":0.25,"wait_for_completion":true},
        {"id":"finish","type":"end"}
    ]);
    apply_story(&mut app, story).unwrap();
    app
}
fn model(app: &mut App) -> Model {
    let r = Route::read(app).unwrap();
    Model::build(app, r, &Lengths::new())
}
fn clip(m: &Model, index: usize, part: Part) -> usize {
    m.clips
        .iter()
        .position(|c| c.index == index && c.part == part)
        .unwrap()
}

#[test]
fn reused_tags_and_stacked_effects_end_at_the_matching_stop() {
    let mut app = super::super::tests::fixture(&egui::Context::default());
    app.project.stories.get_mut("main").unwrap()["nodes"] = json!([
        {"type":"effect","id":"line","name":"rain","tag":"sky"},
        {"type":"wait","id":"a","seconds":1.0},
        {"type":"effect","id":"mist","name":"fog","tag":"sky"},
        {"type":"effect","id":"spark","name":"rain","tag":"sky","c":2},
        {"type":"wait","id":"b","seconds":1.0},
        {"type":"effect","id":"leave","name":"rain","play":false},
        {"type":"wait","id":"c","seconds":1.0},
        {"type":"effect","id":"clear","tag":"sky","play":false},
        {"type":"wait","id":"d","seconds":1.0},
        {"type":"end","id":"finish"}
    ]);
    let route = Route {
        steps: (0..10).collect(),
        ..Default::default()
    };
    let m = Model::build(&app, route, &Lengths::new());
    for (index, stop) in [(0, 2), (2, 7), (3, 5)] {
        assert_eq!(m.clips[clip(&m, index, Part::Main)].end, m.starts[stop]);
        assert!(!m.clips[clip(&m, index, Part::Main)].persists);
    }
}

#[test]
fn viewport_indexes_only_intersecting_clips_late_in_a_long_chapter() {
    let mut app = super::super::tests::fixture(&egui::Context::default());
    let count = 8192;
    app.project.stories.get_mut("main").unwrap()["nodes"] = Value::Array(
        (0..count)
            .map(|i| json!({"id":format!("hold{i}"),"type":"wait","seconds":0.25}))
            .collect(),
    );
    let route = Route {
        steps: (0..count).collect(),
        ..Default::default()
    };
    let m = Model::build(&app, route, &Lengths::new());
    let visible = m
        .visible(1000.05, 1000.4)
        .map(|(_, c)| c.index)
        .collect::<Vec<_>>();
    assert_eq!(visible, [4000, 4001]);
    assert_eq!(m.visible(2600., 2700.).count(), 0);
}

#[test]
fn timing_tracks_include_parallel_offsets_sustained_visibility_and_transition_hold_once() {
    let mut app = chapter(&egui::Context::default());
    let m = model(&mut app);
    let actor = &m.clips[clip(&m, 0, Part::Main)];
    let mov = &m.clips[clip(&m, 4, Part::Child(1))];
    assert_eq!((actor.start, actor.end), (0., 6.25));
    assert_eq!((mov.start, mov.end), (4.75, 5.25));
    assert_eq!(m.starts, [0., 0., 1., 3., 4.5, 6., 6.25]);
    assert_eq!(m.duration, 6.25);
    assert!(m.visible(4.8, 5.0).any(|(_, c)| c.index == 0));
    let mut change =
        Edit::new(app.story(), &m, clip(&m, 4, Part::Child(1)), Handle::Start).unwrap();
    change.adjust(0.5, true);
    assert_eq!(change.following_shift(app.story(), &Lengths::new()), 0.);
    change.adjust(2., true);
    assert_eq!(change.following_shift(app.story(), &Lengths::new()), 1.25);
    assert!(change.apply(&mut app, &m).unwrap());
    assert_eq!(app.story()["nodes"][4]["actions"][1]["start_delay"], 2.25);
    assert!(change.apply(&mut app, &m).is_err());
    app.undo();
    assert_eq!(app.story()["nodes"][4]["actions"][1]["start_delay"], 0.25);
}

#[test]
fn moving_a_clip_updates_the_preceding_wait_or_inserts_a_safe_new_wait() {
    let mut app = chapter(&egui::Context::default());
    let initial = app.project.clone();
    for (index, handle, key, delta, expected) in [
        (2, Handle::Start, "seconds", -0.5, 0.5),
        (2, Handle::End, "duration", 0.5, 2.5),
        (3, Handle::End, "wait_after", 0.5, 1.),
        (1, Handle::End, "seconds", 1.5, 2.5),
    ] {
        let m = model(&mut app);
        let mut e = Edit::new(app.story(), &m, clip(&m, index, Part::Main), handle).unwrap();
        assert_eq!(e.key(), key);
        e.adjust(delta, false);
        assert_eq!(e.value, expected);
        assert!(e.apply(&mut app, &m).unwrap());
        let at = if handle == Handle::Start {
            index - 1
        } else {
            index
        };
        assert_eq!(app.story()["nodes"][at][key], expected);
        app.undo();
        assert_eq!(app.project, initial);
    }
    let m = model(&mut app);
    let mut e = Edit::new(app.story(), &m, clip(&m, 0, Part::Main), Handle::Start).unwrap();
    e.adjust(0.749, true);
    assert_eq!(e.key(), "wait.seconds");
    e.apply(&mut app, &m).unwrap();
    assert_eq!(app.story()["nodes"][0]["seconds"], 0.75);
    assert_eq!(app.story()["nodes"][0]["goto"], "line");
    assert_eq!(app.story()["start"], app.story()["nodes"][0]["id"]);
}

#[test]
fn unknown_audio_is_a_marker_while_local_audio_and_tagged_effects_get_real_spans() {
    let mut app = chapter(&egui::Context::default());
    let story = app.project.stories.get_mut("main").unwrap();
    story["nodes"] = json!([
        {"id":"line","type":"sound","kind":"sound","name":"user:demo.a"},
        {"id":"hold","type":"wait","seconds":0.1},
        {"id":"fx","type":"effect","name":"Rain_001","tag":"scene","stop_after":0.48},
        {"id":"old","type":"sound","kind":"sound","name":"unknown"},
        {"id":"later","type":"wait","seconds":1.0},
        {"id":"end","type":"end"}
    ]);
    app.track();
    let length = audio::duration(
        &Asset::from(assets::silence(850).unwrap()),
        &AtomicBool::new(false),
    )
    .unwrap();
    let route = Route::read(&mut app).unwrap();
    let m = Model::build(
        &app,
        route,
        &Lengths::from([("user:demo.a".into(), length)]),
    );
    let one = &m.clips[clip(&m, 0, Part::Main)];
    assert!((one.end - 0.85).abs() < 0.0001 && !one.unknown);
    assert!((m.clips[clip(&m, 2, Part::Main)].end - 0.58).abs() < 0.001);
    assert!(m.clips[clip(&m, 3, Part::Main)].unknown);
    let e = Edit::new(app.story(), &m, clip(&m, 3, Part::Main), Handle::End).unwrap();
    assert_eq!(e.key(), "wait_after");
}

#[test]
fn egui_pointer_drag_commits_once_on_release_and_undo_restores_the_original() {
    let ctx = egui::Context::default();
    let mut app = chapter(&ctx);
    assets::insert(
        &mut app.project.assets,
        json!({"schema":1,"type":"audio","name":"测试音效",
        "id":"demo.effect","audio_kind":"sound","files":{"main":"tick.wav"}}),
        BTreeMap::from([("tick.wav".into(), assets::silence(500).unwrap().into())]),
    )
    .unwrap();
    app.track();
    app.flush();
    let mut s = app.story().clone();
    s["nodes"][5]["wait_after"] = json!(0.25);
    s["nodes"].as_array_mut().unwrap().insert(
        6,
        json!({
            "id":"cue","type":"sound","kind":"sound","name":"user:demo.effect","wait_after":0.3
        }),
    );
    apply_story(&mut app, s).unwrap();
    let original = app.project.clone();
    let mut tracks = Tracks::default();
    let mut index = assets::Index::default();
    index.sync(&app.project.assets);
    let frame = |events: Vec<egui::Event>, app: &mut App, tracks: &mut Tracks| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1100., 810.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    tracks.ui(ui, app, &index, &mut String::new()).unwrap();
                });
            },
        );
    };
    for (node, handle, at, key) in [
        (1, Handle::End, 1, "seconds"),
        (2, Handle::Start, 1, "seconds"),
        (2, Handle::End, 2, "duration"),
        (3, Handle::End, 3, "wait_after"),
        (6, Handle::Start, 5, "wait_after"),
        (6, Handle::End, 6, "wait_after"),
    ] {
        for _ in 0..2 {
            frame(Vec::new(), &mut app, &mut tracks);
        }
        let target = clip(tracks.model.as_ref().unwrap(), node, Part::Main);
        let rect = tracks
            .cursor
            .boxes
            .iter()
            .find(|(i, h, _)| *i == target && *h == handle)
            .unwrap()
            .2;
        let from = rect.center();
        let to = from + egui::vec2(42., 0.);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            vec![egui::Event::PointerMoved(from), button(from, true)],
            &mut app,
            &mut tracks,
        );
        frame(vec![egui::Event::PointerMoved(to)], &mut app, &mut tracks);
        assert!(tracks.cursor.dragging, "{node} {handle:?} {rect:?}");
        assert_eq!(app.project, original);
        frame(vec![button(to, false)], &mut app, &mut tracks);
        assert!(!tracks.cursor.dragging);
        assert!(
            app.story()["nodes"][at][key].as_f64().unwrap()
                > original.stories["main"]["nodes"][at][key].as_f64().unwrap()
        );
        app.undo();
        assert_eq!(app.project, original);
    }
}

#[test]
fn timeline_separates_exclusive_branches_stops_at_cycles_and_keeps_a_merge_shared() {
    let mut app = super::super::tests::fixture(&egui::Context::default());
    let s = app.project.stories.get_mut("main").unwrap();
    s["nodes"] = json!([
        {"id":"line","type":"choice","options":[{"text":"A","goto":"a"},{"text":"B","goto":"b"}]},
        {"id":"a","type":"wait","seconds":1,"goto":"merge"},
        {"id":"b","type":"wait","seconds":2,"goto":"merge"},
        {"id":"merge","type":"move","character":"player","duration":1.,"from":"L1","to":"M","goto":"loop"},
        {"id":"loop","type":"wait","seconds":1,"goto":"merge"}
    ]);
    app.track();
    assert_eq!(model(&mut app).route.exits, ["a", "b"]);
    app.selected = 2;
    let m = model(&mut app);
    assert_eq!(m.route.steps, vec![0, 2, 3, 4]);
    assert!(m.route.cycle && m.route.merges.contains(&3));
    let e = Edit::new(app.story(), &m, clip(&m, 3, Part::Main), Handle::Start).unwrap();
    assert_eq!(e.key(), "wait.seconds");
}
