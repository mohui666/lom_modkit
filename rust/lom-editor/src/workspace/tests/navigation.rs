use super::*;

#[test]
fn text_mod_dialog_accepts_a_dropped_file_without_touching_current_work() {
    let ctx = egui::Context::default();
    let mut app = app();
    let before = snapshot(&app.project);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("山门.MD");
    let text = "赵活：开门。";
    std::fs::write(&path, text).unwrap();
    let input = egui::RawInput {
        dropped_files: vec![egui::DroppedFile {
            path: Some(path.clone()),
            ..Default::default()
        }],
        ..Default::default()
    };
    let _ = ctx.run(input, |ctx| app.file_drop_dialog(ctx));
    assert!(app.text_mod.open);
    assert!(app.error.is_none());
    assert!(before == snapshot(&app.project));
    assert_eq!(std::fs::read_to_string(path).unwrap(), text);
}

#[test]
fn text_mod_dialog_reviews_then_corrects_only_the_chosen_source_line() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = app();
    app.managed_tab = true;
    app.text_mod.novel();
    let draw = |app: &mut App, events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1250., 900.),
                )),
                events,
                ..Default::default()
            },
            |ctx| app.dialogs(ctx),
        )
    };
    let mut out = draw(&mut app, vec![]);
    let review = crate::i18n::message("text_mod.review", &[("count", "2".into())]);
    for button in [
        review,
        crate::i18n::key("text_mod.dismiss"),
        crate::i18n::key("text_mod.literal"),
        crate::i18n::key("text_mod.apply"),
        crate::i18n::key("text_mod.edit"),
    ] {
        let event = click_named_option(&out, &button);
        draw(&mut app, vec![event]);
        out = draw(&mut app, vec![]);
    }
    let Some(Pending::FromText(project)) = app.tab_action else {
        panic!("Expected a new project");
    };
    let nodes = &project.stories["main"]["nodes"];
    assert_eq!(nodes[5]["text"], "这么晚了，谁来敲门？");
    assert_eq!(nodes[8]["mode"], "narrative");
    assert_eq!(nodes[8]["text"], "赵活（压低声音）：别叫大师兄听见。");
    assert_eq!(nodes[9]["character"], "sister1");
    assert_eq!(nodes[11]["text"], "在你脚底下。");
}

#[test]
fn text_mod_dialog_walks_each_choice_then_opens_an_independent_editable_tab() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = app();
    app.managed_tab = true;
    let before = snapshot(&app.project);
    let draw = |app: &mut App, events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1250., 900.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                app.shortcuts(ctx);
                app.dialogs(ctx);
            },
        )
    };
    app.text_mod.open = true;
    for (choice, ending) in [("撑开看看", "我说我那件袍子"), ("往她那边", "她把伞撑在了")]
    {
        let out = draw(&mut app, vec![]);
        let example = click_named_option(&out, &crate::i18n::key("text_mod.sample"));
        let out = draw(&mut app, vec![example]);
        let click = click_named_option(&out, choice);
        draw(&mut app, vec![click]);
        let out = draw(&mut app, vec![]);
        let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
        assert!(nodes.iter().any(|(_, n)| n
            .value()
            .or(n.label())
            .is_some_and(|s| s.starts_with(ending))));
    }
    let out = draw(
        &mut app,
        vec![key_event(egui::Key::N, egui::Modifiers::COMMAND)],
    );
    assert!(app.tab_action.is_none());
    let edit = click_named_option(&out, &crate::i18n::key("text_mod.edit"));
    draw(&mut app, vec![edit]);
    assert!(!app.text_mod.open);
    assert!(before == snapshot(&app.project));
    let next = app.tab_action.take().unwrap();
    assert!(matches!(next, Pending::FromText(_)));
    app.perform(next, &ctx);
    assert_eq!(app.project.stories.len(), 3);
    assert!(app.dirty());
    assert!(app.project.source.is_none());
}

#[test]
#[ignore = "manual timing of editor hot paths on a large project"]
fn manual_editor_performance_check() {
    fn measure(label: &str, runs: usize, mut operation: impl FnMut()) {
        let mut elapsed = Vec::with_capacity(runs);
        for _ in 0..runs {
            let started = Instant::now();
            operation();
            elapsed.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        elapsed.sort_by(f64::total_cmp);
        println!(
            "PERF {label} median_ms={:.3} p95_ms={:.3}",
            elapsed[runs / 2],
            elapsed[runs * 95 / 100]
        );
    }
    let mut app = app();
    let mut project = Project::new();
    let story = json!({"id":"main","start":"n0","nodes":(0..2000).map(|index| {
        json!({"id":format!("n{index}"),"type":"say","character":"player","portrait":"normal","text":format!("性能检查对白 {index}")})
    }).collect::<Vec<_>>()});
    project.stories.insert("main".into(), story);
    for index in 1..10 {
        let id = format!("chapter{index}");
        let mut story = project.stories["main"].clone();
        story["id"] = json!(id);
        project.stories.insert(id, story);
    }
    project
        .assets
        .insert("perf-unused.bin".into(), vec![42; 64 * 1024 * 1024]);
    app.install(project);
    measure("story_copy", 30, || {
        std::hint::black_box(app.story().clone());
    });
    measure("saved_status", 30, || {
        std::hint::black_box(app.dirty());
    });
    measure("change_tracking", 30, || app.track());
    let node = app.story()["nodes"][0].clone();
    measure("character_options", 30, || {
        std::hint::black_box(app.catalog.options("character_group", &node, &[], &[]));
    });
    let ctx = egui::Context::default();
    let draw = |app: &mut App| {
        std::hint::black_box(ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 900.0),
                )),
                ..Default::default()
            },
            |ctx| {
                app.sidebar(ctx);
                app.right(ctx);
                app.center(ctx);
            },
        ));
    };
    for _ in 0..3 {
        draw(&mut app);
    }
    measure("stage_frame", 30, || {
        draw(&mut app);
        app.track();
        std::hint::black_box(app.dirty());
    });
    app.view = View::Graph;
    draw_ready(&ctx, &mut app, draw);
    for _ in 0..3 {
        draw(&mut app);
    }
    measure("graph_frame", 30, || {
        draw(&mut app);
        app.track();
        std::hint::black_box(app.dirty());
    });
    assert!(!app.dirty() && app.undo.is_empty());
    assert_eq!(app.story()["nodes"][0], node);
}
#[test]
fn game_bookmarks_locate_dialogue_preserve_edits_and_use_the_unsaved_project_guard() {
    let mark = lom_core::story_bookmarks::Bookmark {
        schema: 1,
        script: "DEMO".into(),
        text_key: "D_SECOND".into(),
        text: String::new(),
        game_dir: PathBuf::new(),
        year: 1,
        month: 4,
        stage: 1,
        captured_utc: "2026-11-05T12:00:00Z".into(),
    };
    let mut app = app();
    app.install(Project::new_vanilla_patch("DEMO").unwrap());
    app.vanilla = crate::vanilla_panel::Panel::with_source(
        "DEMO",
        "say(luamanager.GetStoryText(\"D_FIRST\"))\nsay(luamanager.GetStoryText(\"D_SECOND\"))",
    );
    let before = snapshot(&app.project);
    let ctx = egui::Context::default();
    app.open_story_bookmark(mark.clone(), &ctx);
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1600.0, 1600.0),
            )),
            ..Default::default()
        },
        |ctx| app.center(ctx),
    );
    assert_eq!(app.vanilla.selected_key("DEMO"), Some("D_SECOND"));
    assert!(snapshot(&app.project) == before);
    let mut other = mark.clone();
    other.script = "OTHER".into();
    app.open_story_bookmark(other, &ctx);
    app.track();
    app.flush();
    assert_eq!(app.project.stories.len(), 2);
    assert_eq!(
        app.project.stories["main"],
        before.stories["main"].to_value()
    );
    app.undo();
    assert_eq!(snapshot(&app.project).stories, before.stories);
    app.install(Project::new());
    app.project.stories.get_mut("main").unwrap()["nodes"][0]["text"] = json!("未保存修改");
    app.track();
    let dirty = snapshot(&app.project);
    app.open_story_bookmark(mark, &ctx);
    assert!(matches!(app.pending, Some(Pending::OpenVanillaBookmark(_))));
    assert!(snapshot(&app.project) == dirty);
}
#[test]
fn editor_update_install_uses_the_existing_unsaved_project_decision() {
    let mut app = app();
    let ctx = egui::Context::default();
    app.project.stories.get_mut("main").unwrap()["nodes"][0]["text"] = json!("unsaved update test");
    app.track();
    app.flush();
    app.request(Pending::EditorUpdate, &ctx);
    assert!(
        app.pending.is_none(),
        "preparing an update does not exit the editor"
    );
    app.request(Pending::InstallEditorUpdate, &ctx);
    assert!(matches!(app.pending, Some(Pending::InstallEditorUpdate)));
    assert!(!app.updater.open);
    app.cancel_pending_action();
    assert!(app.dirty());
    assert_eq!(
        app.story().clone()["nodes"][0]["text"],
        "unsaved update test"
    );
}

#[test]
fn help_menu_offers_recent_logs_without_a_project_change() {
    use std::io::Read;
    // Keep the global logger and panic hook out of parallel test cases.
    if std::env::var_os("LOM_TEST_LOG_CHILD").is_none() {
        let profile = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "help_menu_offers_recent_logs_without_a_project_change",
                "--nocapture",
            ])
            .env("LOM_TEST_LOG_CHILD", "1")
            .env("LOCALAPPDATA", profile.path())
            .env("APPDATA", profile.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let root = profile.path().join("lom_modkit/logs");
        let read_files = |dir: &std::path::Path, ext: &str| {
            std::fs::read_dir(dir)
                .unwrap()
                .map(|e| e.unwrap().path())
                .filter(|p| p.extension().is_some_and(|x| x == ext))
                .collect::<Vec<_>>()
        };
        let logs = read_files(&root, "log");
        let exports = read_files(&root.join("exports"), "zip");
        assert_eq!((logs.len(), exports.len()), (1, 1));
        let disk = std::fs::read_to_string(&logs[0]).unwrap();
        let mut archive = zip::ZipArchive::new(std::fs::File::open(&exports[0]).unwrap()).unwrap();
        let mut zipped = String::new();
        archive
            .by_index(0)
            .unwrap()
            .read_to_string(&mut zipped)
            .unwrap();
        for text in [&disk, &zipped] {
            for sensitive in [
                "FakeUser",
                "chapter14",
                "假对白",
                "假搜索",
                "fakeKey",
                "fakePrivate",
                "秘密章节",
            ] {
                assert!(!text.contains(sensitive), "leaked {sensitive}");
            }
            for action in [
                "F5.event",
                "chapter.request",
                "chapter.enter",
                "chapter.finish",
                "matched=true",
                "document",
                "steps.search",
                "dialog.error",
                "logs.export",
                "timeout=true",
                "chapter=@",
            ] {
                assert!(text.contains(action), "missing {action}: {text}");
            }
        }
        return;
    }
    let _guard = crate::editor_log::start().unwrap();
    let mut probe = crate::editor_log::Panel::default();
    probe.observe("chapter14", 7, 1, "假搜索");
    probe.poll(
        &egui::Context::default(),
        &mut "假对白".into(),
        &mut Some(r"C:\Users\FakeUser\秘密章节".into()),
    );
    crate::editor_log::playback(
        &json!({"kind":"enter","script":"chapter14","node":"fakePrivate","timed_out":true,"message":"Bearer fakeKey"}),
    );
    log::error!("C:/Users/FakeUser/假对白");
    let mut fake=Project::new_vanilla_patch("DEMO").unwrap();
    fake.stories.insert("main".into(),json!({"nodes":[{"id":"fakePrivate","type":"end","next_script":"chapter14"}]}));
    let source=snapshot(&fake);
    let mut trace=super::super::chapter_jump::Trace::default();
    let enter=json!({"kind":"enter","script":"main","node":"fakePrivate"});
    trace.observe(&enter,&source);
    trace.observe(&json!({"kind":"enter","script":"chapter14","node":"fakePrivate"}),&source);
    trace.observe(&enter,&source);
    trace.observe(&json!({"state":"failed"}),&source);
    let mut app = app();
    let before = snapshot(&app.project);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let output = navigation_frame(&mut app, &ctx, vec![]);
    let event = click_named_option(&output, &crate::i18n::key("menu.help_item"));
    navigation_frame(&mut app, &ctx, vec![event]);
    let output = navigation_frame(&mut app, &ctx, vec![]);
    let event = click_named_option(&output, &crate::i18n::key("logs.export"));
    navigation_frame(&mut app, &ctx, vec![event]);
    assert!(before == snapshot(&app.project));
}

#[test]
fn file_menu_groups_secondary_actions_without_changing_the_project() {
    let mut app = app();
    let before = snapshot(&app.project);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let output = navigation_frame(&mut app, &ctx, vec![]);
    let event = click_named_option(&output, &tr("文件"));
    navigation_frame(&mut app, &ctx, vec![event]);
    let output = navigation_frame(&mut app, &ctx, vec![]);
    let labels: Vec<_> = output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .filter_map(|(_, node)| node.label())
        .collect();
    for key in [
        "editor.workspace.new_project",
        "editor.workspace.original_tools",
        "editor.workspace.export_menu",
        "editor.workspace.preview_assets",
    ] {
        assert!(
            labels
                .iter()
                .any(|label| label.starts_with(&crate::i18n::key(key))),
            "missing menu {key}: {labels:?}"
        );
    }
    assert!(!labels.contains(&crate::i18n::key("editor.workspace.import_original").as_str()));
    assert!(!labels.contains(&tr("从游戏提取预览素材…").as_str()));
    assert!(!labels.contains(&tr("导出诊断报告…").as_str()));
    let event = click_named_option(
        &output,
        &crate::i18n::key("editor.workspace.original_tools"),
    );
    navigation_frame(&mut app, &ctx, vec![event]);
    let output = navigation_frame(&mut app, &ctx, vec![]);
    let labels: Vec<_> = output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .filter_map(|(_, node)| node.label())
        .collect();
    for key in [
        "editor.workspace.import_original",
        "editor.workspace.routes",
        "editor.workspace.bookmark",
    ] {
        assert!(
            labels.contains(&crate::i18n::key(key).as_str()),
            "missing action {key}: {labels:?}"
        );
    }
    assert!(snapshot(&app.project) == before);
}

#[test]
fn primary_tabs_are_direct_click_targets_and_preserve_story_selection() {
    let mut app = app();
    let before = snapshot(&app.project);
    let selection = (app.current.clone(), app.selected);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let output = navigation_frame(&mut app, &ctx, vec![]);
    let nodes = output.platform_output.accesskit_update.unwrap().nodes;
    for (section, label) in [
        (Section::Materials, "素材管理"),
        (Section::Game, "游戏与 MOD"),
        (Section::Release, "发布"),
        (Section::Story, "剧情编辑"),
    ] {
        let target = nodes
            .iter()
            .find_map(|(id, node)| {
                (node.label() == Some(tr(label).as_str())
                    && node.role() == egui::accesskit::Role::Button)
                    .then_some(*id)
            })
            .expect("task tab must be directly visible");
        navigation_frame(
            &mut app,
            &ctx,
            vec![egui::Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::Click,
                    target,
                    data: None,
                },
            )],
        );
        assert_eq!(app.section(), section, "{label}");
        assert_eq!(app.story_panels_visible(), section == Section::Story);
        assert_eq!((app.current.clone(), app.selected), selection);
        assert!(snapshot(&app.project) == before);
    }
    app.open_tool_page(ToolPage::Editing);
    app.navigate(Section::Story);
    assert_eq!(
        app.center,
        Center::Node,
        "story tab returns from editing tools"
    );
}
#[test]
fn non_story_pages_do_not_accept_hidden_node_delete_or_paste() {
    let mut app = app();
    app.copy();
    let before = snapshot(&app.project);
    let ctx = egui::Context::default();
    for section in [Section::Materials, Section::Game, Section::Release] {
        app.navigate(section);
        navigation_frame(
            &mut app,
            &ctx,
            vec![
                key_event(egui::Key::Delete, egui::Modifiers::NONE),
                key_event(egui::Key::V, egui::Modifiers::COMMAND),
            ],
        );
        assert!(
            snapshot(&app.project) == before,
            "hidden story mutated from {section:?}"
        );
    }
}
#[test]
fn navigation_keeps_invalid_material_input_until_the_user_resolves_it() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("hero.png");
    std::fs::write(&image, b"image fixture").unwrap();
    let mut app = app();
    app.import_assets(vec![image], "test.hero", "hero", 0)
        .unwrap();
    app.center = Center::Assets;
    let mut draft: Value =
        app.project.assets[&app.asset_selection].json().unwrap();
    draft["files"]["main"] = json!("../outside.png");
    app.content_panel = crate::content_panel::ContentPanel::pending_fixture(
        &app.project,
        &app.asset_selection,
        draft,
    );
    let before = snapshot(&app.project);
    for section in [Section::Game, Section::Release, Section::Story] {
        app.navigate(section);
        assert_eq!(app.center, Center::Assets);
        assert!(app.content_panel.has_pending());
        assert!(app.error.is_some());
        assert!(snapshot(&app.project) == before);
    }
    app.open_tool_page(ToolPage::Library);
    assert_eq!(app.center, Center::Assets);
    let ctx = egui::Context::default();
    for event in [
        key_event(
            egui::Key::F,
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        ),
        key_event(egui::Key::F7, egui::Modifiers::NONE),
    ] {
        navigation_frame(&mut app, &ctx, vec![event]);
        assert_eq!(app.center, Center::Assets);
        assert!(app.content_panel.has_pending());
        assert!(snapshot(&app.project) == before);
    }
}
#[test]
fn every_task_page_can_be_read_without_modifying_the_project() {
    let mut app = app();
    let before = snapshot(&app.project);
    let ctx = egui::Context::default();
    for page in [
        ToolPage::Editing,
        ToolPage::Previews,
        ToolPage::Library,
        ToolPage::Game,
        ToolPage::Release,
        ToolPage::Maintenance,
    ] {
        app.open_tool_page(page);
        navigation_frame(&mut app, &ctx, vec![]);
        assert!(snapshot(&app.project) == before, "{page:?}");
    }
}
#[test]
fn help_menu_and_f1_open_help_and_feedback_without_changing_the_project() {
    let mut app = app();
    let before = snapshot(&app.project);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let draw = |app: &mut App, events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1200.0, 900.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                app.shortcuts(ctx);
                app.toolbar(ctx);
                app.tools_panel.show_dialog(ctx, &app.project);
            },
        )
    };
    let output = draw(&mut app, vec![]);
    let help = click_named_option(&output, &crate::i18n::key("menu.help_item"));
    let output = draw(&mut app, vec![help]);
    let guide = click_named_option(&output, &crate::i18n::key("help.guide_tab"));
    let output = draw(&mut app, vec![guide]);
    assert!(app.tools_panel.dialog_open());
    let text = output
        .platform_output
        .accesskit_update
        .unwrap()
        .nodes
        .into_iter()
        .filter_map(|(_, node)| node.label().or_else(|| node.value()).map(str::to_owned))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text.contains(&crate::i18n::key("help.guide_tab")), "{text}");
    assert!(
        text.contains(&crate::i18n::key("help.reference_tab")),
        "{text}"
    );
    assert!(
        text.contains("F6"),
        "The guide must be open without another expansion: {text}"
    );
    draw(
        &mut app,
        vec![key_event(egui::Key::N, egui::Modifiers::COMMAND)],
    );
    assert!(app.pending.is_none());
    draw(
        &mut app,
        vec![key_event(egui::Key::Escape, egui::Modifiers::NONE)],
    );
    assert!(!app.tools_panel.dialog_open());
    draw(
        &mut app,
        vec![key_event(egui::Key::F1, egui::Modifiers::NONE)],
    );
    assert!(app.tools_panel.dialog_open());
    draw(
        &mut app,
        vec![key_event(egui::Key::Escape, egui::Modifiers::NONE)],
    );
    assert!(!app.tools_panel.dialog_open());
    // Process modal teardown before clicking through the toolbar again.
    let output = draw(&mut app, vec![]);
    let help = click_named_option(&output, &crate::i18n::key("menu.help_item"));
    let output = draw(&mut app, vec![help]);
    let report = click_named_option(&output, &crate::i18n::key("feedback.title"));
    draw(&mut app, vec![report]);
    assert!(app.feedback_dialog.is_some());
    assert!(snapshot(&app.project) == before);
    assert!(!app.dirty());
}
#[test]
fn node_description_button_opens_its_own_reference_without_editing() {
    let mut app = app();
    app.selected = 1;
    assert_eq!(app.story().clone()["nodes"][1]["type"], "end");
    let before = snapshot(&app.project);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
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
                app.center(ctx);
                app.tools_panel.show_dialog(ctx, &app.project);
            },
        )
    };
    let output = draw(&mut app, vec![]);
    let target = output
        .platform_output
        .accesskit_update
        .unwrap()
        .nodes
        .into_iter()
        .find_map(|(id, node)| {
            (node.role() == egui::accesskit::Role::Button
                && node.label() == Some(tr("说明").as_str()))
            .then_some(id)
        })
        .expect("Description must be a clickable button, not just a hover label");
    let output = draw(
        &mut app,
        vec![egui::Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                action: egui::accesskit::Action::Click,
                target,
                data: None,
            },
        )],
    );
    assert!(app.tools_panel.dialog_open());
    let text = output
        .platform_output
        .accesskit_update
        .unwrap()
        .nodes
        .into_iter()
        .filter_map(|(_, n)| n.label().or_else(|| n.value()).map(str::to_owned))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        text.contains("结束后回到哪里"),
        "Opened the wrong article: {text}"
    );
    assert!(
        text.contains("下一章节"),
        "Missing end-node guidance: {text}"
    );
    assert!(snapshot(&app.project) == before);
    assert!(!app.dirty());
}
#[test]
fn advanced_node_rename_preserves_links_and_localizations() {
    let mut app = app();
    app.project.stories.get_mut("main").unwrap()["nodes"][0]["goto"] = json!("end1");
    app.project.stories.get_mut("main").unwrap()["localization"] =
        json!({"translations":{"cht":{"say1.text":"春日"}}});
    app.rename_dialog = Some(RenameDialog {
        target: RenameTarget::Node {
            story: "main".into(),
            node: "say1".into(),
        },
        value: "greeting".into(),
        error: None,
        focus_name: false,
    });
    app.commit_rename().unwrap();
    assert_eq!(app.story().clone()["start"], "greeting");
    assert_eq!(app.story().clone()["nodes"][0]["id"], "greeting");
    assert_eq!(app.story().clone()["nodes"][0]["goto"], "end1");
    assert_eq!(
        app.story().clone()["localization"]["translations"]["cht"]["greeting.text"],
        "春日"
    );
    assert!(app.story().clone()["localization"]["translations"]["cht"]
        .get("say1.text")
        .is_none());
}
#[test]
fn import_confirmation_generates_unique_identity_and_keeps_display_name() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("春日.png");
    std::fs::write(&image, b"image fixture").unwrap();
    let mut app = app();
    app.project.manifest["id"] = json!("my_mod");
    app.asset_import_dialog = Some(AssetImportDialog {
        extends: String::new(),
        kind: 0,
        name: "".into(),
        paths: vec![image.clone()],
        error: None,
    });
    let before = snapshot(&app.project);
    assert!(app.commit_asset_import().is_err());
    assert!(snapshot(&app.project) == before);
    app.asset_import_dialog.as_mut().unwrap().name = "春日背景".into();
    app.commit_asset_import().unwrap();
    let first = app.project.assets.clone();
    let meta: Value = app.project.assets[&app.asset_selection].json().unwrap();
    assert_eq!(meta["id"], "my_mod.image1");
    assert_eq!(meta["name"], "春日背景");
    app.asset_import_dialog = Some(AssetImportDialog {
        extends: String::new(),
        kind: 0,
        name: "另一张背景".into(),
        paths: vec![image],
        error: None,
    });
    app.commit_asset_import().unwrap();
    let meta: Value = app.project.assets[&app.asset_selection].json().unwrap();
    assert_eq!(meta["id"], "my_mod.image2");
    for (key, bytes) in first {
        assert!(app.project.assets[&key].same_bytes(&bytes).unwrap());
    }
    let committed = snapshot(&app.project);
    app.asset_import_dialog = Some(AssetImportDialog {
        extends: String::new(),
        kind: 1,
        name: "取消".into(),
        paths: vec![],
        error: None,
    });
    let ctx = egui::Context::default();
    let _ = ctx.run(
        egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        },
        |ctx| app.dialogs(ctx),
    );
    assert!(app.asset_import_dialog.is_none());
    assert!(snapshot(&app.project) == committed);
}

#[test]
fn chapter_jump_dialog_routes_a_literal_to_an_authored_chapter_and_undo_restores_it(){
    let mut app=app();
    let ctx=egui::Context::default();
    ctx.enable_accesskit();
    let literal=json!({"type":"native_action","id":"set","operations":lom_core::native_instructions::chapter_operations("chapter14",false)});
    app.project.stories.insert("chapter14".into(),json!({"id":"chapter14","title":"Next","story_schema":2,"start":"exit","nodes":[{"id":"exit","type":"end"}]}));
    app.project.stories.insert("main".into(),json!({"id":"main","story_schema":2,"start":"set","nodes":[literal,{"id":"exit","type":"end"}]}));
    app.current="main".into();
    app.center=Center::Node;
    app.selected=0;
    app.track();
    for k in ["jump.open","jump.project","chapter14  Next","jump.now","jump.apply"] {
        let label=if k.starts_with("jump."){crate::i18n::key(k)}else{k.to_owned()};
        let output=navigation_frame(&mut app,&ctx,vec![]);
        let event=click_named_option(&output,&label);
        navigation_frame(&mut app,&ctx,vec![event]);
    }
    assert_eq!(app.story()["nodes"][0]["next_script"],"chapter14");
    assert_eq!(app.story()["nodes"][0]["type"],"end");
    app.undo();
    assert_eq!(app.story()["nodes"][0],literal);
}
