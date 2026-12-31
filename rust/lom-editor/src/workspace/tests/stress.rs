use super::*;

#[cfg(windows)]
fn imported_soak_app() -> (App, String) {
    let path = std::env::var_os("LOM_ORIGINAL_SOAK_SOURCE").expect("set LOM_ORIGINAL_SOAK_SOURCE");
    let input = lom_core::load_json(path).unwrap();
    let source = input["source"].as_str().unwrap();
    let target = input["target"].as_str().unwrap();
    let texts = serde_json::from_value(input["translations"].clone()).unwrap();
    let mut story =
        lom_core::native_flow::import(source, "main", "原版章节长时间编辑", target, &texts)
            .unwrap();
    // Restore the adjacent explicit links used in previously saved imports.
    let len = story["nodes"].as_array().unwrap().len();
    for index in 0..len - 1 {
        if lom_core::analysis::follows_next(&story["nodes"][index]) {
            let next = story["nodes"][index + 1]["id"].clone();
            let origin = lom_core::vanilla_import::origin_index(&story["nodes"][index]).unwrap();
            story["nodes"][index]["goto"] = next.clone();
            story["vanilla_import"]["origins"][origin]["node"]["goto"] = next;
        }
    }
    let mut project = Project::new_vanilla_patch(target).unwrap();
    project.manifest["entry"] = json!("main");
    project.stories.clear();
    project.stories.insert("main".into(), story);
    let mut app = app();
    app.install(project);
    app.current = "main".into();
    (app, target.to_owned())
}

#[test]
#[cfg(windows)]
#[ignore = "manual comparison on a locally imported chapter"]
fn measure_imported_line_edit() {
    let (mut app, _) = imported_soak_app();
    let nodes = app.story()["nodes"].as_array().unwrap();
    let index = nodes.iter().rposition(|n| n["type"] == "say").unwrap();
    let mut edited = nodes[index].clone();
    let target = edited["id"].as_str().unwrap().to_owned();
    app.selected = index;
    let mut rebuilt = Preview::new(Path::new("."));
    let mut cached_times = Vec::new();
    let mut rebuilt_times = Vec::new();
    let mut edit_times = Vec::new();
    let mut checks = Vec::new();
    let mut uncached = Vec::new();
    let mut cache = live_compile::Cache::default();
    for i in 0..25 {
        edited["text"] = json!(format!("长章节编辑 {i}"));
        let started = Instant::now();
        app.replace_authored_step(edited.clone(), None);
        let edit = started.elapsed();
        let revision = app.document_revision;
        let story = &app.project.stories["main"];
        let started = Instant::now();
        let current = app.preview.state_versioned(story, &target, revision);
        let cached = started.elapsed();
        let started = Instant::now();
        let full = rebuilt.state_versioned(story, &target, revision);
        let rebuild = started.elapsed();
        assert_eq!(current, full);
        assert_eq!(story["nodes"][index]["text"], edited["text"]);
        let started = Instant::now();
        app.prepare_live_snapshot();
        let incremental = cache.analyze(&app.last);
        let checked = started.elapsed();
        let started = Instant::now();
        let reference = live_compile::Cache::default().analyze(&app.last);
        let complete = started.elapsed();
        assert_eq!(incremental, reference);
        if i > 0 {
            checks.push(checked.as_secs_f64() * 1e3);
            uncached.push(complete.as_secs_f64() * 1e3);
            cached_times.push(cached.as_secs_f64() * 1e3);
            rebuilt_times.push(rebuild.as_secs_f64() * 1e3);
            edit_times.push(edit.as_secs_f64() * 1e3);
        }
    }
    report_timings("imported_edit", &mut edit_times);
    report_timings("imported_checks", &mut checks);
    report_timings("imported_checks_rebuilt", &mut uncached);
    report_timings("imported_preview_cached", &mut cached_times);
    report_timings("imported_preview_rebuilt", &mut rebuilt_times);
}

#[test]
#[cfg(windows)]
#[ignore = "manual imported chapter insert, replay and undo timings"]
fn measure_imported_insertion() {
    let (mut app, _) = imported_soak_app();
    app.sync_preview_selection();
    let count = app.story()["nodes"].as_array().unwrap().len();
    app.clipboard =
        vec![json!({"id":"test","type":"say","mode":"narrative","text":"插入回放验证"})];
    let mut full = Preview::new(Path::new("."));
    let mut inserts = Vec::new();
    let mut cached = Vec::new();
    let mut rebuilt = Vec::new();
    let mut checks = Vec::new();
    let mut cache = live_compile::Cache::default();
    app.prepare_live_snapshot();
    cache.analyze(&app.last);
    for i in 0..25 {
        let base = count / 2 + i * 17;
        let nodes = app.story()["nodes"].as_array().unwrap();
        let row = (base..nodes.len() - 1)
            .find(|&row| {
                nodes[row]["goto"].is_string() && nodes[row]["goto"] == nodes[row + 1]["id"]
            })
            .unwrap();
        app.selected = row;
        let start = Instant::now();
        app.paste();
        let insert = start.elapsed();
        assert!(app.error.is_none(), "{:?}", app.error);
        assert_eq!(app.selected, row + 1);
        let story = &app.project.stories["main"];
        let target = story["nodes"][app.selected]["id"].as_str().unwrap();
        let start = Instant::now();
        let actual = app
            .preview
            .state_versioned(story, target, app.document_revision);
        let reuse = start.elapsed();
        let start = Instant::now();
        let reference = full.state_versioned(story, target, app.document_revision);
        let rebuild = start.elapsed();
        assert_eq!(actual, reference);
        let started = Instant::now();
        app.prepare_live_snapshot();
        let updated = cache.analyze(&app.last);
        let check = started.elapsed();
        assert_eq!(updated, live_compile::Cache::default().analyze(&app.last));
        if i > 0 {
            checks.push(check.as_secs_f64() * 1e3);
            inserts.push(insert.as_secs_f64() * 1e3);
            cached.push(reuse.as_secs_f64() * 1e3);
            rebuilt.push(rebuild.as_secs_f64() * 1e3);
        }
    }
    report_timings("imported_paste", &mut inserts);
    report_timings("imported_insert_checks", &mut checks);
    report_timings("imported_insert_preview", &mut cached);
    report_timings("imported_insert_rebuilt", &mut rebuilt);
    for redo in [false, true] {
        let mut times = Vec::new();
        for i in 1..=25 {
            let start = Instant::now();
            if redo {
                app.redo()
            } else {
                app.undo()
            }
            times.push(start.elapsed().as_secs_f64() * 1e3);
            let expected = count + if redo { i } else { 25 - i };
            assert_eq!(app.story()["nodes"].as_array().unwrap().len(), expected);
        }
        report_timings(
            if redo {
                "imported_insert_redo"
            } else {
                "imported_insert_undo"
            },
            &mut times,
        );
    }
    assert!(snapshot(&app.project) == app.last);
}

#[test]
#[cfg(windows)]
#[ignore = "manual ten-minute soak with an original chapter from the installed game"]
fn original_chapter_edit_soak() {
    let (mut app, target) = imported_soak_app();
    // Installation expands legacy compound instructions into editable steps.
    let len = app.story()["nodes"].as_array().unwrap().len();
    app.managed_tab = true;
    app.frame = 1;
    let temporary = tempfile::tempdir().unwrap();
    app.recovery_dir = temporary.path().join("recovery");
    app.clipboard =
        vec![json!({"id":"inserted","type":"say","mode":"narrative","text":"插入压力验证"})];

    let ctx = egui::Context::default();
    let mut frame = eframe::Frame::_new_kittest();
    let duration = Duration::from_secs(
        std::env::var("LOM_ORIGINAL_SOAK_SECONDS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(610),
    );
    let began = Instant::now();
    let mut edit_at = began;
    let mut evidence_at = began;
    let mut edits = 0;
    let mut frame_times = Vec::new();
    let mut insert_times = Vec::new();
    let mut slow_frames = 0;
    let mut slowest_frame = Duration::ZERO;
    let mut slowest_insert = Duration::ZERO;
    println!(
        "ORIGINAL_SOAK target={target} nodes={len} duration={} debug={}",
        duration.as_secs(),
        cfg!(debug_assertions)
    );
    while began.elapsed() < duration {
        let tick = Instant::now();
        if tick >= edit_at {
            let nodes = app.story()["nodes"].as_array().unwrap();
            let len = nodes.len();
            let pivot = (len / 2 + edits * 17) % (len - 1);
            // Inserting after an old adjacent goto normalizes it to ordinary
            // fallthrough. Exercise all old links, then keep editing the result.
            let mut candidates = (pivot..len - 1).chain(0..pivot);
            let index = candidates
                .clone()
                .find(|&index| {
                    nodes[index]["goto"].is_string()
                        && nodes[index]["goto"] == nodes[index + 1]["id"]
                })
                .or_else(|| candidates.find(|&index| lom_core::analysis::follows_next(&nodes[index])))
                .expect("chapter should still contain an editable linear edge");
            let continuation = nodes[index + 1]["id"].clone();
            app.selected = index;
            app.center = Center::Node;
            let start = Instant::now();
            app.paste();
            let elapsed = start.elapsed();
            slowest_insert = slowest_insert.max(elapsed);
            insert_times.push(elapsed.as_secs_f64() * 1000.0);
            assert!(app.error.is_none(), "{:?}", app.error);
            let story = app.story();
            assert_eq!(story["nodes"][index + 2]["id"], continuation);
            let inserted = story["nodes"][index + 1]["id"].as_str().unwrap();
            assert!(lom_core::analysis::successors(story, index).iter().any(|id| id == inserted));
            assert_eq!(lom_core::analysis::successors(story, index + 1), [continuation.as_str().unwrap()]);
            edits += 1;
            edit_at = tick + Duration::from_millis(4750);
        }
        let started = Instant::now();
        std::hint::black_box(ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1500.0, 960.0),
                )),
                ..Default::default()
            },
            |ctx| eframe::App::update(&mut app, ctx, &mut frame),
        ));
        let elapsed = started.elapsed();
        slowest_frame = slowest_frame.max(elapsed);
        frame_times.push(elapsed.as_secs_f64() * 1000.0);
        if elapsed >= Duration::from_millis(250) {
            slow_frames += 1;
            println!(
                "ORIGINAL_SLOW at_s={:.3} elapsed_ms={:.3} edits={edits} saving={} checking={}",
                began.elapsed().as_secs_f64(),
                elapsed.as_secs_f64() * 1000.,
                app.saving(),
                app.live_compile.is_some()
            );
        }
        if tick >= evidence_at {
            let label = format!("original_at_{}s_edits_{edits}", began.elapsed().as_secs());
            memory(&label);
            println!(
                "ORIGINAL_SOAK frames_over_250ms={slow_frames} max_frame_ms={} max_insert_ms={}",
                slowest_frame.as_millis(),
                slowest_insert.as_millis()
            );
            evidence_at = tick + Duration::from_secs(30);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    app.flush();
    assert_eq!(app.story()["nodes"].as_array().unwrap().len(), len + edits);
    lom_core::validate::validate_story(app.story()).unwrap();
    assert!(edits > 0);
    assert_eq!(app.undo.len(), edits.min(100));
    report_timings("original_frame", &mut frame_times);
    report_timings("original_insert", &mut insert_times);
    memory("original_final");
    println!("ORIGINAL_SOAK finished_secs={} edits={edits} undo={} frames_over_250ms={slow_frames} max_frame_ms={} max_insert_ms={}",
        began.elapsed().as_secs(), app.undo.len(), slowest_frame.as_millis(), slowest_insert.as_millis());
    let last = app.last.clone();
    app.undo();
    assert_eq!(
        app.story()["nodes"].as_array().unwrap().len(),
        len + edits - 1
    );
    app.redo();
    assert!(snapshot(&app.project) == last);
}

#[cfg(windows)]
fn memory(label: &str) {
    #[repr(C)]
    struct Counters {
        size: u32,
        faults: u32,
        values: [usize; 9],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
    }
    #[link(name = "psapi")]
    unsafe extern "system" {
        fn GetProcessMemoryInfo(
            process: *mut std::ffi::c_void,
            counters: *mut Counters,
            size: u32,
        ) -> i32;
    }
    let mut counters = Counters {
        size: std::mem::size_of::<Counters>() as u32,
        faults: 0,
        values: [0; 9],
    };
    assert_ne!(
        unsafe {
            GetProcessMemoryInfo(
                GetCurrentProcess(),
                &mut counters,
                std::mem::size_of::<Counters>() as u32,
            )
        },
        0
    );
    println!(
        "MEMORY {label} working_mib={:.2} private_mib={:.2} peak_working_mib={:.2}",
        counters.values[1] as f64 / 1048576.0,
        counters.values[8] as f64 / 1048576.0,
        counters.values[0] as f64 / 1048576.0
    );
}

#[test]
#[cfg(windows)]
#[ignore = "manual comparison of shared versus private form catalogs"]
fn measure_catalog_memory() {
    let first = Catalog::new();
    memory("catalog_base");
    let mut catalogs = (0..12)
        .map(|_| {
            let mut catalog = Catalog::new();
            catalog.sync_assets(&Default::default());
            assert!(std::ptr::eq(&*first.data, &*catalog.data));
            catalog
        })
        .collect::<Vec<_>>();
    memory("catalog_shared_12");
    for catalog in &mut catalogs {
        catalog.schema.to_mut();
        catalog.data.to_mut();
    }
    memory("catalog_private_12");
    std::hint::black_box(catalogs);
}

#[test]
#[cfg(windows)]
#[ignore = "manual release-build memory pressure with 100 edits and undo/redo"]
fn release_editor_history_memory_pressure() {
    let mut app = app();
    let mut project = Project::new();
    let story = json!({"id":"main","title":"压力测试","start":"n0","nodes":
        (0..2000).map(|i| json!({"id":format!("n{i}"),"type":"say","mode":"narrative",
            "text":format!("内存压力对白 {i}，检查撤销历史保留与释放。")})).collect::<Vec<_>>()});
    project.stories.insert("main".into(), story);
    for chapter in 1..10 {
        let id = format!("chapter{chapter}");
        let mut story = project.stories["main"].clone();
        story["id"] = json!(id);
        project.stories.insert(id, story);
    }
    project
        .assets
        .insert("stress-unused.bin".into(), vec![42; 64 * 1024 * 1024]);
    app.install(project);
    memory("history_open_20k_64mib");
    for edit in 0..100 {
        app.project.stories.get_mut("main").unwrap()["nodes"][1999]["text"] =
            json!(format!("内存编辑 {edit}"));
        app.track();
        app.flush();
    }
    assert_eq!(app.undo.len(), 100);
    memory("history_after_100_edits");
    let mut undo = Vec::with_capacity(50);
    for i in (49..99).rev() {
        let start = Instant::now();
        app.undo();
        undo.push(start.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(
            app.project.stories["main"]["nodes"][1999]["text"],
            format!("内存编辑 {i}")
        );
    }
    report_timings("20000_undo", &mut undo);
    memory("history_after_50_undo");
    let mut redo = Vec::with_capacity(50);
    for i in 50..100 {
        let start = Instant::now();
        app.redo();
        redo.push(start.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(
            app.project.stories["main"]["nodes"][1999]["text"],
            format!("内存编辑 {i}")
        );
    }
    report_timings("20000_redo", &mut redo);
    memory("history_after_50_redo");
    for id in 1..10 {
        assert_eq!(
            app.project.stories[&format!("chapter{id}")]["nodes"][1999]["text"],
            "内存压力对白 1999，检查撤销历史保留与释放。"
        );
    }
    app.install(Project::new());
    memory("history_after_close");
}

fn report_timings(label: &str, values: &mut [f64]) {
    values.sort_by(f64::total_cmp);
    println!(
        "STRESS {label} p50_ms={:.3} p95_ms={:.3} max_ms={:.3}",
        values[values.len() / 2],
        values[values.len() * 95 / 100],
        values[values.len() - 1]
    );
}

#[test]
#[ignore = "manual release-build stress profile of editor frame and edit latency"]
fn release_editor_stress_profile() {
    let cases = std::env::var("LOM_STRESS_NODES")
        .ok()
        .map(|value| vec![value.parse::<usize>().unwrap()])
        .unwrap_or_else(|| vec![2000, 10000]);
    for per_chapter in cases {
        let mut app = app();
        let mut project = Project::new();
        let mut story = json!({"story_schema":2,"id":"main","title":"压力测试","start":"n0","nodes":
            (0..per_chapter).map(|i| json!({"id":format!("n{i}"),"type":"say",
                "mode":"narrative","text":format!("压力测试对白 {i}，检查编辑与切换步骤是否卡顿。")
            })).collect::<Vec<_>>()});
        if std::env::var_os("LOM_STRESS_GROUPED").is_some() {
            story["_editor"] = json!({"sections":(0..per_chapter).step_by(200).map(|start| {
                let end = (start + 199).min(per_chapter - 1);
                json!({"id":format!("section{start}"),"title":"分区","start":format!("n{start}"),"end":format!("n{end}"),
                    "groups":(start..=end).step_by(50).map(|a| json!({"id":format!("group{a}"),"title":"分组","start":format!("n{a}"),"end":format!("n{}",(a+49).min(end))})).collect::<Vec<_>>()})
            }).collect::<Vec<_>>()});
        }
        project.stories.insert("main".into(), story);
        for chapter in 1..10 {
            let id = format!("chapter{chapter}");
            let mut story = project.stories["main"].clone();
            story["id"] = json!(id);
            project.stories.insert(id, story);
        }
        for asset in 0..4 {
            project.assets.insert(
                format!("assets/stress-unused-{asset}.bin"),
                vec![42; 16 * 1024 * 1024],
            );
        }
        app.install(project);
        println!("STRESS project chapters=10 nodes_per_chapter={per_chapter} total_nodes={} media_mib=64 debug={}", per_chapter * 10, cfg!(debug_assertions));
        // Measure just the UI part of dispatch, with neither full project
        // destruction nor game startup charged to the two capture paths.
        let mut deep_copy = Vec::new();
        let mut freeze = Vec::new();
        for _ in 0..7 {
            let started = Instant::now();
            let full = std::hint::black_box(app.project.clone());
            deep_copy.push(started.elapsed().as_secs_f64() * 1000.);
            let started = Instant::now();
            let snapshot = std::hint::black_box(app.project_snapshot());
            freeze.push(started.elapsed().as_secs_f64() * 1000.);
            drop(snapshot);
            drop(full);
        }
        report_timings(&format!("{per_chapter}_f5_copy"), &mut deep_copy);
        report_timings(&format!("{per_chapter}_f5_snapshot"), &mut freeze);
        let ctx = egui::Context::default();
        let draw = |app: &mut App, mode: usize| {
            let mut parts = [0.0; 4];
            std::hint::black_box(ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1400.0, 900.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    for (index, action) in [App::sidebar, App::right, App::center]
                        .into_iter()
                        .enumerate()
                    {
                        let start = Instant::now();
                        if mode == 3 || mode == index {
                            action(app, ctx);
                        }
                        parts[index] = start.elapsed().as_secs_f64() * 1000.0;
                    }
                },
            ));
            let start = Instant::now();
            app.track();
            parts[3] = start.elapsed().as_secs_f64() * 1000.0;
            parts
        };
        for (view, label) in [(View::Stage, "stage"), (View::Graph, "graph")] {
            app.view = view;
            app.selected = 0;
            draw_ready(&ctx, &mut app, |app| {
                draw(app, 3);
            });
            for _ in 0..3 {
                draw(&mut app, 3);
            }
            let mut parts = [Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new()];
            for _ in 0..40 {
                let start = Instant::now();
                let times = draw(&mut app, 3);
                for i in 0..4 {
                    parts[i].push(times[i]);
                }
                parts[4].push(start.elapsed().as_secs_f64() * 1000.0);
            }
            for (i, part) in ["sidebar", "preview", "form", "track", "frame"]
                .into_iter()
                .enumerate()
            {
                report_timings(&format!("{per_chapter}_{label}_{part}"), &mut parts[i]);
            }
        }
        app.view = View::Stage;
        for selected in [per_chapter / 2, per_chapter - 1] {
            app.selected = selected;
            let start = Instant::now();
            draw(&mut app, 3);
            println!(
                "STRESS {per_chapter}_select_{selected} cold_ms={:.3}",
                start.elapsed().as_secs_f64() * 1000.0
            );
        }
        let mut edit = Vec::new();
        for i in 0..10 {
            let start = Instant::now();
            app.project.stories.get_mut("main").unwrap()["nodes"][per_chapter - 1]["text"] =
                json!(format!("编辑压力检查 {i}"));
            app.track();
            edit.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        report_timings(&format!("{per_chapter}_edit_capture"), &mut edit);
        // Include the frame after each keystroke: idle frames reuse the preview,
        // whereas typing used to discard every prefix and replay the chapter.
        for parallel in [false, true] {
            if parallel {
                app.project.stories.get_mut("main").unwrap()["nodes"][per_chapter - 1] = json!({
                    "id":format!("n{}", per_chapter - 1),"type":"parallel","actions":[
                        {"type":"show","character":"player","position":"L","portrait":"normal"},
                        {"type":"offset","character":"player","x":25,"y":10,"duration":0.5},
                        {"type":"wait","seconds":1}
                    ]
                });
                app.track();
            }
            let mut editing = [Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new()];
            for i in 0..20 {
                let start = Instant::now();
                let node =
                    &mut app.project.stories.get_mut("main").unwrap()["nodes"][per_chapter - 1];
                if parallel {
                    node["actions"][1]["x"] = json!(i);
                } else {
                    node["text"] = json!(format!("连续打字检查 {i}"));
                }
                app.track();
                let times = draw(&mut app, 3);
                for part in 0..4 {
                    editing[part].push(times[part]);
                }
                editing[4].push(start.elapsed().as_secs_f64() * 1000.0);
            }
            let kind = if parallel { "parallel_edit" } else { "typing" };
            for (i, part) in ["sidebar", "preview", "form", "track", "frame"]
                .into_iter()
                .enumerate()
            {
                report_timings(&format!("{per_chapter}_{kind}_{part}"), &mut editing[i]);
            }
        }
        let saved = tempfile::tempdir().unwrap();
        let start = Instant::now();
        assert!(app.save_at(saved.path(), false), "{:?}", app.error);
        let request_ms = start.elapsed().as_secs_f64() * 1000.0;
        let mut saving_frames = Vec::new();
        while app.saving() {
            let frame = Instant::now();
            draw(&mut app, 3);
            saving_frames.push(frame.elapsed().as_secs_f64() * 1000.0);
            app.poll_background_save(&ctx);
            assert!(start.elapsed() < Duration::from_secs(30), "保存未完成");
        }
        println!(
            "STRESS {per_chapter}_background_save request_ms={request_ms:.3} total_ms={:.3}",
            start.elapsed().as_secs_f64() * 1000.0
        );
        if !saving_frames.is_empty() {
            report_timings(&format!("{per_chapter}_saving_frame"), &mut saving_frames);
        }
        assert!(app.error.is_none(), "{:?}", app.error);
        assert!(!app.dirty());
        let reopened = Project::open(saved.path()).unwrap();
        assert_eq!(reopened.stories, app.project.stories);
        assert_eq!(reopened.assets.len(), app.project.assets.len());
    }
}

/// Drive the same form update, revision tracking and complete egui frame as
/// a normal edit. The component benchmark above deliberately covers raw writes.
#[test]
#[ignore = "manual release-build comparison of full editor frames"]
fn profile_whole_editor_edits() {
    let temp = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut frame = eframe::Frame::_new_kittest();
    let mut draw = |app: &mut App| {
        std::hint::black_box(ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1580., 960.),
                )),
                ..Default::default()
            },
            |ctx| eframe::App::update(app, ctx, &mut frame),
        ));
    };
    for count in [500, 2000, 10000] {
        let mut app = app();
        app.recovery_dir = temp.path().join(format!("recovery-{count}"));
        app.frame = 2;
        let mut project = Project::new();
        let nodes = (0..count)
            .map(|i| {
                if i % 13 == 5 && i + 2 < count {
                    json!({"id":format!("s{i}"),"type":"choice","options":[
                        {"text":"收下","goto":format!("s{}",i+1)},
                        {"text":"还给她","goto":format!("s{}",i+2)}]})
                } else {
                    json!({"id":format!("s{i}"),"type":"say","mode":"narrative",
                        "text":format!("走到屋檐下的第 {i} 步，雨还没有停。")})
                }
            })
            .collect::<Vec<_>>();
        project.stories.insert(
            "main".into(),
            json!({"story_schema":2,"id":"main","title":"夜雨","start":"s0","nodes":nodes}),
        );
        app.install(project);
        app.current = "main".into();
        app.center = Center::Node;
        app.selected = count - 1;
        for (view, label) in [(View::Stage, "stage"), (View::Graph, "graph")] {
            app.view = view;
            let start = Instant::now();
            draw_ready(&ctx, &mut app, &mut draw);
            let first = start.elapsed().as_secs_f64() * 1000.;
            for _ in 0..3 {
                draw(&mut app);
            }
            let mut line = app.story()["nodes"][count - 1].clone();
            let mut tick = 0;
            for edit in [false, true] {
                let mut samples = Vec::new();
                for _ in 0..36 {
                    let started = Instant::now();
                    if edit {
                        tick += 1;
                        line["text"] = format!("屋檐下的雨声 {label} {tick}").into();
                        app.replace_authored_step(line.clone(), None);
                    }
                    draw(&mut app);
                    samples.push(started.elapsed().as_secs_f64() * 1000.);
                    assert_eq!(app.story()["nodes"][count - 1], line);
                    assert_eq!(app.selected, count - 1);
                    assert!(app.error.is_none(), "{:?}", app.error);
                }
                samples.sort_by(f64::total_cmp);
                println!(
                    "FRAME count={count} view={label} edit={edit} open_ms={first:.3} median_ms={:.3} p95_ms={:.3} max_ms={:.3}",
                    samples[18], samples[34], samples[35]
                );
            }
            app.flush();
            let started = Instant::now();
            for _ in 0..20 {
                std::hint::black_box(app.history_label(false));
            }
            println!(
                "UNDO_LABEL count={count} view={label} mean_ms={:.3}",
                started.elapsed().as_secs_f64() * 50.
            );
            assert!(app.dirty());
            app.undo();
            assert_ne!(app.story()["nodes"][count - 1], line);
            app.redo();
            assert_eq!(app.story()["nodes"][count - 1], line);
        }
        // Include the first complete frame after each jump, with the same
        // selection path as a click on a different step in the sidebar.
        app.view = View::Stage;
        draw(&mut app);
        let mut jumps = Vec::with_capacity(36);
        for i in 1..=36 {
            let selected = i * 7919 % count;
            let start = Instant::now();
            app.select_step(selected, false, false);
            draw(&mut app);
            jumps.push(start.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(app.selected, selected);
            assert!(app.error.is_none(), "{:?}", app.error);
        }
        report_timings(&format!("{count}_select_frame"), &mut jumps);
    }
}
