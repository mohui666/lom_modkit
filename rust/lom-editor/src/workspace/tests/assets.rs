use super::*;

#[test]
fn ending_uses_a_registered_image_after_save_and_package_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("cover.png");
    image::RgbaImage::new(4, 6).save(&image).unwrap();
    let mut app = app();
    app.import_assets(vec![image], "test.cover", "结局插图", 0)
        .unwrap();
    app.catalog.sync_assets(&app.project.assets);
    let ending = json!({
        "id":"finish","type":"goto_scene","scene":"End",
        "title":"结局","image":"user:test.cover"
    });
    assert!(app
        .catalog
        .options("ending_image", &ending, &[], &[])
        .iter()
        .any(|(id, _)| id == "user:test.cover"));
    let story = json!({
        "story_schema":2,"id":"main","title":"结局测试","start":"record",
        "nodes":[{"id":"record","type":"legend_text","text":"第一行\n第二行"}, ending]
    });
    app.project.stories.insert("main".into(), story.clone());
    let path = dir.path().join("saved");
    app.project.save_to(&path).unwrap();
    let mut saved = open_project(&path).unwrap();
    let package = dir.path().join("ending.lommod");
    saved.export(&package).unwrap();
    let reopened = open_project(&package).unwrap();
    assert_eq!(reopened.stories["main"], story);
    assert_eq!(reopened.manifest["min_host_version"], "1.6.22");
    assert!(reopened.assets.same_contents(&saved.assets).unwrap());
    assert!(reopened
        .assets
        .contains_key("assets/user/image/test.cover/content.json"));

    saved.assets.remove("assets/user/image/test.cover/content.json");
    assert!(saved.export(&dir.path().join("unregistered.lommod")).is_err());
}

#[test]
fn opening_a_released_portrait_override_repairs_it_and_preserves_explicit_overrides() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../lom-core/tests/fixtures/released-1.6.4-portrait-override.lommod");
    let original_bytes = std::fs::read(&fixture).unwrap();
    let original = Project::open(&fixture).unwrap();
    let key = "assets/user/character/demo.player_extra/content.json";
    let meta: Value = original.assets[key].json().unwrap();
    let mut app = App::from_context(&egui::Context::default(), Some(fixture.clone()), None);
    let repaired: Value = app.project.assets[key].json().unwrap();
    assert_eq!(repaired["portraits"], json!({"tired":"tired.png"}));
    assert_eq!(repaired["files"], meta["files"]);
    assert_eq!(
        repaired["portrait_layouts"]["tired"],
        meta["portrait_layouts"]["tired"]
    );
    assert_eq!(app.project.stories, original.stories);
    assert!(app.dirty());

    app.undo();
    assert!(app.project.assets.same_contents(&original.assets).unwrap());
    assert!(!app.dirty());
    app.redo();
    let expected_assets = app.project.assets.clone();
    assert_eq!(
        &*expected_assets[key].read().unwrap(),
        lom_core::stable_json(&repaired).unwrap()
    );

    let temp = tempfile::tempdir().unwrap();
    let saved = temp.path().join("saved");
    let exported = temp.path().join("restored.lommod");
    app.project.save_to(&saved).unwrap();
    app.install(open_project(&saved).unwrap());
    assert!(app.project.assets.same_contents(&expected_assets).unwrap());
    assert!(!app.dirty());
    app.project.export(&exported).unwrap();
    let result = Project::open(&exported).unwrap();
    let result_meta: Value = result.assets[key].json().unwrap();
    assert_eq!(result_meta["portraits"], repaired["portraits"]);
    assert_eq!(result.stories, original.stories);
    assert_eq!(std::fs::read(&fixture).unwrap(), original_bytes);

    // The normal slot and main use different files after an explicit replacement.
    let mut explicit = original.clone();
    let mut explicit_meta = meta.clone();
    explicit_meta["files"]["main"] = json!("tired.png");
    explicit
        .assets
        .insert(key.into(), lom_core::stable_json(&explicit_meta).unwrap());
    app.install(explicit.clone());
    assert!(app.project.assets.same_contents(&explicit.assets).unwrap());
    assert!(!app.dirty());

    // File names from explicit imports (normal.png) predate both slot writes.
    let mut named_import = original.clone();
    let mut imported_meta = meta.clone();
    imported_meta["files"]["main"] = json!("normal.png");
    imported_meta["portraits"]["normal"] = json!("normal.png");
    named_import.assets.insert(
        "assets/user/character/demo.player_extra/normal.png".into(),
        original.assets[&format!(
            "assets/user/character/demo.player_extra/{}",
            meta["portraits"]["normal"].as_str().unwrap()
        )]
            .clone(),
    );
    named_import
        .assets
        .insert(key.into(), lom_core::stable_json(&imported_meta).unwrap());
    app.install(named_import.clone());
    assert!(app.project.assets.same_contents(&named_import.assets).unwrap());
    assert!(!app.dirty());
}

#[test]
fn copying_all_project_images_keeps_layout_variants_parallel_groups_and_one_undo() {
    let temp = tempfile::tempdir().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../lom-core/tests/fixtures/released-1.5.9-scenario-modes.lommod");
    let original_package = std::fs::read(&fixture).unwrap();
    let mut incoming = Project::open(&fixture).unwrap();
    let pixels = temp.path().join("normal.png");
    image::RgbaImage::new(2, 3).save(&pixels).unwrap();
    let pixels = std::fs::read(pixels).unwrap();
    for (kind, id, extends) in [
        ("image", "copy.picture", ""),
        ("character", "copy.hero", ""),
        ("character", "copy.player", "player"),
    ] {
        let directory = format!("assets/user/{kind}/{id}");
        let mut meta = json!({"schema":1,"content_schema":1,"id":id,"type":kind,"name":id,
            "files":{"main":"normal.png"}});
        if kind == "character" {
            meta["portraits"] = json!({"normal":"normal.png","happy":"normal.png"});
            meta["scale"] = json!(370);
            meta["portrait_layouts"] = json!({"normal":{"scale":100,"x":0,"y":0}});
            if !extends.is_empty() {
                meta["extends"] = json!(extends);
            }
        }
        incoming.assets.insert(
            format!("{directory}/content.json"),
            lom_core::stable_json(&meta).unwrap(),
        );
        incoming
            .assets
            .insert(format!("{directory}/normal.png"), pixels.clone());
    }
    let mut original_layout = json!({"id":"custom","title":"原有图片演出","story_schema":2,"start":"first","nodes":[
        {"id":"first","type":"show","character":"user:copy.hero","position":"L","portrait":"normal","scale":82,"facing":"right"},
        {"id":"first_offset","type":"offset","character":"user:copy.hero","absolute":true,"x":-1.5,"y":2,"scale":126,"duration":0},
        {"id":"picture","type":"overlay","action":"show","slot":"main","image":"user:copy.picture","position":"left","x":-22,"y":13,"scale":146},
        {"id":"second","type":"parallel","actions":[
            {"type":"offset","character":"user:copy.hero","absolute":true,"x":6.5,"y":-7,"scale":94,"duration":0,"start_delay":0.3},
            {"type":"overlay","action":"show","slot":"main","image":"user:copy.picture","position":"right","x":14,"y":22,"scale":211},
            {"type":"show","character":"player","position":"R","portrait":"happy","scale":97}
        ]},
        {"id":"player_offset","type":"offset","character":"player","absolute":true,"x":3,"y":5,"scale":184,"duration":0},
        {"id":"line","type":"say","character":"user:copy.hero","portrait":"happy","text":"不要复制原正文","voice":"user:missing.voice"},
        {"id":"official","type":"cg","kind":"item","action":"show","key":"book1"},
        {"id":"last","type":"custom_cg","action":"show","image":"user:copy.picture","scale":74,"x":3,"y":-6},
        {"id":"end","type":"end"}
    ]});
    let nodes = original_layout["nodes"].as_array_mut().unwrap();
    let end = nodes.pop().unwrap();
    for kind in ["event", "picture", "item", "big"] {
        nodes.push(json!({"id":format!("custom_{kind}"),"type":"cg","kind":kind,"action":"show","key":"user:copy.picture","scale":123}));
        nodes.push(json!({"id":format!("hide_{kind}"),"type":"cg","kind":kind,"action":"hide"}));
    }
    nodes.push(end);
    incoming
        .stories
        .insert("custom".into(), original_layout.clone());
    let source = temp.path().join("source");
    incoming.save_to(&source).unwrap();
    let original_story = std::fs::read(source.join("story/custom.json")).unwrap();

    let mut app = app();
    let before = snapshot(&app.project);
    let entry = app.project.manifest["entry"].clone();
    let scenario = app.project.scenario.clone();
    app.copy_project_images_at(&source);
    assert!(app.error.is_none(), "{:?}", app.error);
    assert_eq!(app.project.manifest["entry"], entry);
    assert_eq!(app.project.scenario, scenario);
    assert!(
        app.project.assets.same_contents(&incoming.assets).unwrap(),
        "copy preserves exact asset bytes"
    );
    // The released fixture already has one image layout in main; both that
    // historical layout and the newly authored custom layout are retained.
    assert_eq!(app.project.stories.len(), before.stories.len() + 2);
    let layout = &app.project.stories["image_layout1"];
    assert!(!serde_json::to_string(layout)
        .unwrap()
        .contains("不要复制原正文"));
    assert!(!serde_json::to_string(layout)
        .unwrap()
        .contains("missing.voice"));
    let pictures: Vec<_> = layout["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|node| node["type"] == "cg")
        .collect();
    assert_eq!(pictures.len(), 8);
    assert!(pictures
        .iter()
        .filter(|node| node["action"] == "show")
        .all(|node| node["key"] == "user:copy.picture" && node["scale"] == 123));
    let second = layout["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["type"] == "parallel")
        .unwrap();
    assert_eq!(second["actions"], original_layout["nodes"][3]["actions"]);
    let second_id = second["id"].as_str().unwrap();
    let original_state = crate::preview::simulate(&original_layout, "second");
    let copied_state = crate::preview::simulate(layout, second_id);
    for key in ["actors", "overlays"] {
        assert_eq!(copied_state[key], original_state[key], "{key}");
    }
    let copied = snapshot(&app.project);
    assert_eq!(app.undo.len(), 1);
    app.undo();
    assert!(snapshot(&app.project) == before);
    app.redo();
    assert!(snapshot(&app.project) == copied);
    let saved = temp.path().join("saved");
    app.project.save_to(&saved).unwrap();
    let reopened = open_project(&saved).unwrap();
    assert_eq!(reopened.stories, app.project.stories);
    assert!(
        reopened.assets.same_contents(&incoming.assets).unwrap(),
        "project save preserves exact asset bytes"
    );
    let output = temp.path().join("copied.lommod");
    reopened.export(&output).unwrap();
    let exported = open_project(&output).unwrap();
    assert_eq!(exported.stories, reopened.stories);
    assert!(exported.assets.keys().eq(incoming.assets.keys()));
    for (path, original) in &incoming.assets {
        if path.ends_with("/content.json") {
            // Package export already normalizes metadata (e.g. 0 -> 0.0 in
            // portrait registration); verify that all authored settings agree.
            let normalized = |bytes: &[u8]| {
                lom_core::content::normalize_content_metadata(
                    &serde_json::from_slice(bytes).unwrap(),
                )
                .unwrap()
            };
            assert_eq!(
                normalized(&exported.assets[path].read().unwrap()),
                normalized(&original.read().unwrap()),
                "{path}"
            );
        } else {
            assert!(exported.assets[path].same_bytes(original).unwrap(), "{path}");
        }
    }
    assert_eq!(
        std::fs::read(source.join("story/custom.json")).unwrap(),
        original_story
    );
    assert_eq!(std::fs::read(fixture).unwrap(), original_package);
}

#[test]
fn image_copy_without_layout_does_not_add_chapters_and_conflicts_leave_everything_unchanged() {
    let temp = tempfile::tempdir().unwrap();
    let mut incoming = Project::new();
    let meta = "assets/user/image/copy.one/content.json";
    let image = "assets/user/image/copy.one/main.png";
    incoming.assets.insert(
        meta.into(),
        lom_core::stable_json(&json!({
            "schema":1,"content_schema":1,"id":"copy.one","type":"image","name":"尚未使用的图片","files":{"main":"main.png"}
        }))
        .unwrap(),
    );
    incoming
        .assets
        .insert(image.into(), b"original picture".to_vec());
    let source = temp.path().join("source");
    incoming.save_to(&source).unwrap();
    let mut app = app();
    let stories = app.project.stories.clone();
    app.copy_project_images_at(&source);
    assert!(app.error.is_none(), "{:?}", app.error);
    assert_eq!(app.project.stories, stories);
    assert!(app.project.assets.same_contents(&incoming.assets).unwrap());
    let before = snapshot(&app.project);
    std::fs::write(source.join(image), b"different picture").unwrap();
    app.copy_project_images_at(&source);
    assert!(app.error.as_ref().unwrap().contains("同名图片素材"));
    assert!(snapshot(&app.project) == before);
}

#[test]
fn error_navigation_selects_the_owned_node_and_asset() {
    let mut app = app();
    let ctx = egui::Context::default();
    let story = json!({"id":"main","nodes":[{"id":"shared","type":"wait","seconds":1}]});
    app.project.stories.insert("main".into(), story.clone());
    app.project.stories.insert("other".into(), story);
    let raw = "story/other.json: 节点 \"shared\"(wait): 字段 \"seconds\" 必须是数字";
    app.go_to_problem(&ctx, crate::error_location::resolve(raw, &app.project));
    assert_eq!(app.current, "other");
    assert_eq!(app.selected, 0);
    assert_eq!(app.center, Center::Node);
    let path = "assets/user/image/demo.picture/content.json";
    app.project.assets.insert(path.into(), b"{}".to_vec());
    app.go_to_problem(
        &ctx,
        crate::error_location::resolve("用户内容 demo.picture 的图片不存在", &app.project),
    );
    assert_eq!(app.center, Center::Assets);
    assert_eq!(app.asset_selection, path);
}
#[cfg(windows)]
#[test]
#[ignore = "requires installed game settings; run the test executable from the complete Windows bundle"]
fn old_project_audio_failure_does_not_block_existing_or_new_nodes() {
    fn draw(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1600.0, 1200.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                app.center(ctx);
                app.dialogs(ctx);
            },
        )
    }
    fn start(app: &mut App) {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let output = draw(app, &ctx, vec![]);
        let event = click_named_option(&output, &tr("试听音频"));
        draw(app, &ctx, vec![event]);
        assert!(app.error.is_none(), "{:?}", app.error);
        assert!(app.audio.playing());
    }
    fn prepare(app: &mut App) -> anyhow::Result<()> {
        let deadline = Instant::now() + Duration::from_secs(30);
        while app.audio.preparing() {
            app.audio.update()?;
            assert!(Instant::now() < deadline, "试听准备超时");
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }

    let temp = tempfile::tempdir().unwrap();
    let legacy = temp.path().join("旧工程.json");
    // Older nodes omit the optional op/kind fields. Loading must preserve
    // those fields and a failed old reference must not poison later previews.
    let original = lom_core::stable_json(&json!({
        "story_schema":2,"id":"main","title":"旧工程","start":"sound1",
        "nodes":[
            {"id":"sound1","type":"sound","name":"Sword_Fight_001"},
            {"id":"music1","type":"music","name":"主題_001"},
            {"id":"sound2","type":"sound","name":"Cymbal_001"},
            {"id":"env1","type":"sound","kind":"env","name":"DrumRoll_001"},
            {"id":"end1","type":"end"}
        ]
    }))
    .unwrap();
    std::fs::write(&legacy, &original).unwrap();
    let package =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/showcase3-legacy.lommod");
    for path in [&legacy, &package] {
        let mut app = app();
        let game = app.tools_panel.game_directory();
        assert!(game.join("Mortal_Data").is_dir(), "游戏目录未配置");
        app.install(Project::open(path).unwrap());
        app.recovery_dir = temp.path().join("recovery");
        let existing: Vec<_> = app.story().clone()["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|node| {
                matches!(node["type"].as_str(), Some("music" | "sound"))
                    && node["name"] != "Sword_Fight_001"
            })
            .map(|node| node["id"].as_str().unwrap().to_owned())
            .collect();
        let before = snapshot(&app.project);
        app.add_node("sound");
        let selected = app.selected;
        app.project.stories.get_mut("main").unwrap()["nodes"][selected]["name"] =
            json!("Sword_Fight_001");
        start(&mut app);
        let error = prepare(&mut app).unwrap_err().to_string();
        assert!(error.contains("Sword_Fight_001"), "{error}");
        assert!(!error.contains('�'), "{error}");
        assert!(!app.audio.playing());
        app.error = Some(error);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let output = draw(&mut app, &ctx, vec![]);
        let event = click_named_option(&output, &tr("关闭"));
        draw(&mut app, &ctx, vec![event]);
        assert!(app.error.is_none());
        for id in existing {
            app.selected = app.story().clone()["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .position(|node| node["id"] == id)
                .unwrap();
            start(&mut app);
            prepare(&mut app).unwrap();
            app.audio.stop();
        }
        for (kind, name) in [("music", "主題_001"), ("sound", "Cymbal_001")] {
            app.add_node(kind);
            let selected = app.selected;
            app.project.stories.get_mut("main").unwrap()["nodes"][selected]["name"] = json!(name);
            start(&mut app);
            prepare(&mut app).unwrap();
            app.audio.stop();
        }
        assert_eq!(app.tools_panel.game_directory(), game);
        assert_eq!(std::fs::read(&legacy).unwrap(), original);
        // Playback must leave all existing nodes and assets intact.
        let after = snapshot(&app.project);
        assert!(before.assets.same_contents(&after.assets).unwrap());
        for node in before.stories["main"].to_value()["nodes"]
            .as_array()
            .unwrap()
        {
            assert!(after.stories["main"].to_value()["nodes"]
                .as_array()
                .unwrap()
                .contains(node));
        }
    }
}
#[test]
fn duplicate_content_names_select_distinct_assets_without_renaming_metadata() {
    let mut app = app();
    for id in ["demo.a", "demo.b"] {
        app.project.assets.insert(
            format!("assets/user/image/{id}/content.json"),
            serde_json::to_vec(
                &json!({"id":id,"type":"image","name":"同名素材","files":{"main":"main.png"}}),
            )
            .unwrap(),
        );
    }
    let before = snapshot(&app.project);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let output = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(700.0, 900.0),
            )),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.assets(ui));
        },
    );
    let _ = click_named_option(&output, "同名素材 1 ");
    let event = click_named_option(&output, "同名素材 2 ");
    let _ = ctx.run(
        egui::RawInput {
            events: vec![event],
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.assets(ui));
        },
    );
    assert_eq!(app.asset_selection, "assets/user/image/demo.b/content.json");
    assert!(snapshot(&app.project) == before);
}
#[test]
fn copied_chapter_preserves_all_content_and_does_not_redirect_explicit_links() {
    let mut app = app();
    let mut source = app.story().clone();
    source["nodes"][1]["next_script"] = json!("main");
    source["localization"] = json!({"translations":{"cht":{"say1.text":"春日"}}});
    source["_editor"] = json!({"tests":[{"story":"main","name":"本章测试"}],"sections":[{"id":"a","start":"say1","end":"end1"}]});
    app.project.stories.insert("main".into(), source.clone());
    let mut occupied = source.clone();
    occupied["id"] = json!("chapter1");
    app.project.stories.insert("chapter1".into(), occupied);
    app.begin_chapter(true);
    app.chapter_dialog.as_mut().unwrap().name = "另一段故事".into();
    app.commit_chapter().unwrap();
    assert_eq!(app.current, "chapter2");
    let mut expected = source.clone();
    expected["id"] = json!("chapter2");
    expected["title"] = json!("另一段故事");
    assert_eq!(app.story().clone(), expected);
    assert_eq!(app.project.stories["main"], source);
    assert_eq!(app.project.manifest["entry"], "main");
    app.begin_chapter(true);
    app.commit_chapter().unwrap();
    assert_eq!(app.current, "chapter3");
}
#[test]
fn undo_and_redo_keep_invalid_content_drafts_and_existing_history() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("hero.png");
    std::fs::write(&image, b"image fixture").unwrap();
    let mut app = app();
    app.import_assets(vec![image], "test.hero", "hero", 0)
        .unwrap();
    app.track();
    app.flush();
    app.project.manifest["name"] = json!("new title");
    app.track();
    app.flush();
    app.undo();
    assert!(!app.undo.is_empty());
    assert!(!app.redo.is_empty());
    let mut draft: Value =
        app.project.assets[&app.asset_selection].json().unwrap();
    draft["files"]["main"] = json!("../outside.png");
    app.content_panel = crate::content_panel::ContentPanel::pending_fixture(
        &app.project,
        &app.asset_selection,
        draft,
    );
    let project = snapshot(&app.project);
    let history = (app.undo.len(), app.redo.len());
    app.undo();
    assert!(snapshot(&app.project) == project);
    assert!(app.content_panel.has_pending());
    assert!(app.error.is_some());
    app.redo();
    assert!(snapshot(&app.project) == project);
    assert!(app.content_panel.has_pending());
    assert_eq!((app.undo.len(), app.redo.len()), history);
}
#[test]
fn character_import_accepts_timestamp_filename_and_independent_display_name() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("26_04_23_17_53_52.png");
    image::RgbaImage::new(1, 1).save(&image).unwrap();
    for name in ["normal", "我的角色"] {
        let mut app = app();
        app.asset_import_dialog = Some(AssetImportDialog {
            extends: String::new(),
            kind: 1,
            name: name.into(),
            paths: vec![image.clone()],
            error: None,
        });
        app.commit_asset_import().unwrap();
        let meta: Value =
            app.project.assets[&app.asset_selection].json().unwrap();
        assert_eq!(meta["name"], name);
        assert_eq!(meta["portraits"], json!({"normal":"26_04_23_17_53_52.png"}));
        assert_eq!(meta["files"]["main"], "26_04_23_17_53_52.png");
        assert_eq!(app.project.assets.len(), 2);
    }
}
#[test]
fn official_character_import_lists_new_expressions_under_the_original_identity() {
    let directory = tempfile::tempdir().unwrap();
    let paths: Vec<_> = ["tired.png", "sleep.png"]
        .into_iter()
        .map(|name| {
            let path = directory.path().join(name);
            image::RgbaImage::new(2, 3).save(&path).unwrap();
            path
        })
        .collect();
    let mut app = app();
    app.import_assets_with_target(paths, "demo.xia", "Extra expressions", 1, "special825")
        .unwrap();
    let meta: Value = app.project.assets[&app.asset_selection].json().unwrap();
    assert_eq!(meta["extends"], "special825");
    assert_eq!(
        meta["portraits"],
        json!({"tired":"tired.png", "sleep":"sleep.png"})
    );
    app.catalog.sync_assets(&app.project.assets);
    let options = app
        .catalog
        .options("portrait", &json!({"character":"special825"}), &[], &[]);
    for name in ["tired", "sleep", "normal"] {
        assert!(options.iter().any(|(id, _)| id == name));
    }
    assert!(!app.catalog.data["characters"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["id"] == "user:demo.xia"));
    app.project.stories.get_mut("main").unwrap()["nodes"] = json!([
        {"id":"say1","type":"show","character":"special825","position":"M","portrait":"tired"},
        {"id":"end1","type":"end"}]);
    let lua = compile_with_assets(&app.project, &app.project.stories["main"]).unwrap();
    assert!(lua.contains("characters.LoadCharacterPortrait(\"special825\", \"tired\")"));
}
#[test]
fn character_import_appends_selections_and_preserves_same_named_files() {
    let dir = tempfile::tempdir().unwrap();
    let paths: Vec<_> = [
        ("a/normal.png", b"first".as_slice()),
        ("b/normal.png", b"second".as_slice()),
        ("c/normal_1.png", b"reserved".as_slice()),
        ("d/NORMAL.PNG", b"fourth".as_slice()),
    ]
    .into_iter()
    .map(|(name, bytes)| {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        path
    })
    .collect();
    let mut draft = AssetImportDialog {
        extends: String::new(),
        kind: 1,
        name: String::new(),
        paths: vec![],
        error: None,
    };
    draft.select_files(vec![paths[0].clone()]);
    draft.name = "自定人物".into();
    draft.select_files(vec![paths[0].clone(), paths[1].clone()]);
    draft.select_files(paths[2..].to_vec());
    assert_eq!(draft.paths, paths);
    assert_eq!(draft.name, "自定人物");
    let mut app = app();
    app.asset_import_dialog = Some(draft);
    app.commit_asset_import().unwrap();
    let meta: Value = app.project.assets[&app.asset_selection].json().unwrap();
    let prefix = app.asset_selection.strip_suffix("content.json").unwrap();
    assert_eq!(meta["files"]["main"], "normal.png");
    assert_eq!(meta["portraits"]["normal"], "normal.png");
    assert_eq!(meta["portraits"]["portrait_1"], "normal_2.png");
    assert_eq!(meta["portraits"]["normal_1"], "normal_1.png");
    assert_eq!(meta["portraits"]["NORMAL"], "NORMAL_3.PNG");
    for (name, bytes) in [
        ("normal.png", b"first".as_slice()),
        ("normal_2.png", b"second".as_slice()),
        ("normal_1.png", b"reserved".as_slice()),
        ("NORMAL_3.PNG", b"fourth".as_slice()),
    ] {
        assert_eq!(&*app.project.assets[&format!("{prefix}{name}")].read().unwrap(), bytes);
    }
}
#[test]
fn character_import_keeps_every_image_and_never_overwrites_normal_or_named_portraits() {
    let dir = tempfile::tempdir().unwrap();
    let names = [
        "26_04_23_17_53_52.png",
        "中文.png",
        "portrait_1.png",
        "happy.png",
        "happy.jpg",
        "normal.png",
        "abcdefghijklmnopqrstuvwxyzabcdefg.png",
        "face-smile.png",
    ];
    let paths = names
        .iter()
        .map(|name| {
            let path = dir.path().join(name);
            std::fs::write(&path, b"image fixture").unwrap();
            path
        })
        .collect();
    let mut app = app();
    app.import_assets(paths, "test.hero", "角色", 1).unwrap();
    let meta: Value = app.project.assets[&app.asset_selection].json().unwrap();
    assert_eq!(meta["portraits"]["normal"], names[0]);
    assert_eq!(meta["portraits"]["portrait_1"], "portrait_1.png");
    assert_eq!(meta["portraits"]["happy"], "happy.png");
    let portraits = meta["portraits"].as_object().unwrap();
    assert_eq!(portraits.len(), names.len());
    for name in names {
        assert!(
            portraits.values().any(|value| value == name),
            "missing {name}"
        );
    }
    lom_core::content::normalize_content_metadata(&meta).unwrap();
}
#[test]
fn gameplay_content_imports_defaults_and_exposes_typed_selectors() {
    let dir = tempfile::tempdir().unwrap();
    let icon = dir.path().join("icon.png");
    std::fs::write(&icon, b"sample icon").unwrap();
    let mut app = app();
    app.import_assets(vec![], "demo.awakening", "万木逢春", 10)
        .unwrap();
    app.catalog.sync_assets(&app.project.assets);
    assert!(app
        .catalog
        .options("talent", &Value::Null, &[], &[])
        .iter()
        .any(|(id, name)| id == "user:demo.awakening" && name.contains("万木逢春")));
    for (kind, index, id) in [
        ("item", 5, "demo.token"),
        ("martial", 6, "demo.manual"),
        ("support", 7, "demo.aid"),
    ] {
        app.import_assets(vec![icon.clone()], id, "测试内容", index)
            .unwrap();
        let key = format!("assets/user/{kind}/{id}/content.json");
        let meta: Value = app.project.assets[&key].json().unwrap();
        assert_eq!(meta["type"], kind);
        lom_core::content::normalize_content_metadata(&meta).unwrap();
    }
    app.catalog.sync_assets(&app.project.assets);
    assert!(app
        .catalog
        .options("item", &json!({"kind":"misc"}), &[], &[])
        .iter()
        .any(|(id, _)| id == "user:demo.token"));
    assert!(app
        .catalog
        .options("item", &json!({"kind":"book"}), &[], &[])
        .iter()
        .any(|(id, _)| id == "user:demo.manual"));
    assert!(app
        .catalog
        .options("support", &Value::Null, &[], &[])
        .iter()
        .any(|(id, _)| id == "user:demo.aid"));
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(2, 2)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    std::fs::write(&icon, bytes.into_inner()).unwrap();
    app.import_assets(vec![icon.clone(), icon.clone()], "demo.strike", "试招", 8)
        .unwrap();
    app.import_assets(vec![icon], "demo.tonic", "丹药", 9)
        .unwrap();
    app.catalog.sync_assets(&app.project.assets);
    let skill: Value =
        app.project.assets["assets/user/skill/demo.strike/content.json"].json()
            .unwrap();
    assert_eq!(skill["animation"]["frames"].as_array().unwrap().len(), 2);
    assert_ne!(
        skill["animation"]["frames"][0],
        skill["animation"]["frames"][1]
    );
    assert!(app
        .catalog
        .options("skill", &Value::Null, &[], &[])
        .iter()
        .any(|(id, _)| id == "user:demo.strike"));
    assert!(app
        .catalog
        .options("field_consumable", &Value::Null, &[], &[])
        .iter()
        .any(|(id, _)| id == "user:demo.tonic"));
}
#[test]
fn asset_import_is_atomic_and_undo_redo_restores_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("hero.png");
    std::fs::write(&image, b"image fixture").unwrap();
    let mut app = app();
    assert!(app
        .import_assets(vec![image.clone()], "Invalid-ID", "hero", 0)
        .is_err());
    assert!(app.project.assets.is_empty());
    app.import_assets(vec![image], "my_mod.hero", "hero", 0)
        .unwrap();
    app.track();
    app.flush();
    let imported = app.project.assets.clone();
    assert_eq!(imported.len(), 2);
    assert!(app.dirty());
    app.undo();
    assert!(app.project.assets.is_empty());
    assert!(!app.dirty());
    app.redo();
    assert!(app.project.assets.same_contents(&imported).unwrap());
    assert!(app.dirty());
}
#[test]
fn project_intro_compilation_uses_project_assets_not_global_repository() {
    let mut project = Project::new();
    let prefix = "assets/user/character/rust_fixture.hero";
    let meta = json!({"schema":1,"content_schema":1,"id":"rust_fixture.hero","type":"character","name":"hero","files":{"main":"normal.png"},"portraits":{"normal":"normal.png"},"intro":{"name":"项目内人物","title":"项目内标题","text":"来自项目素材"}});
    project.assets.insert(
        format!("{prefix}/content.json"),
        serde_json::to_vec(&meta).unwrap(),
    );
    project
        .assets
        .insert(format!("{prefix}/normal.png"), vec![1]);
    let story = json!({"id":"main","story_schema":2,"start":"intro","nodes":[{"id":"intro","type":"intro","intro_source":"character","character":"user:rust_fixture.hero"},{"id":"end","type":"end"}]});
    let lua = compile_with_assets(&project, &story).unwrap();
    assert!(lua.contains("项目内人物"));
    assert!(lua.contains("来自项目素材"));
}
#[test]
fn project_open_entries_preserve_settings_events_assets_and_all_chapters() {
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("project");
    let mut project = template_project("linear_dialogue").unwrap();
    project.manifest["name"] = json!("完整作品设置");
    project.save_to(&target).unwrap();
    for path in [
        target.clone(),
        target.join("story"),
        target.join("manifest.json"),
        target.join("story/main.json"),
        target.join("scenario.json"),
    ] {
        let mut opened = open_project(&path).unwrap();
        assert_eq!(opened.manifest, project.manifest, "{}", path.display());
        assert_eq!(opened.scenario, project.scenario);
        assert_eq!(opened.stories, project.stories);
        assert_eq!(opened.source, project.source);
        opened.manifest["description"] = json!("编辑后保存");
        opened.save_to(&target).unwrap();
        project = open_project(&target).unwrap();
        assert_eq!(project.manifest["description"], "编辑后保存");
    }
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../lom-core/tests/fixtures/released-1.5.4-name-base.lommod");
    let original = std::fs::read(&fixture).unwrap();
    let mut legacy = open_project(&fixture).unwrap();
    legacy.manifest["description"] = json!("旧版作品仍可修改");
    legacy.save_to(&root.path().join("legacy")).unwrap();
    let package = root.path().join("edited.lommod");
    legacy.export(&package).unwrap();
    assert_eq!(open_project(&package).unwrap().stories, legacy.stories);
    assert_eq!(std::fs::read(&fixture).unwrap(), original);
}
#[test]
fn imported_step_image_is_applied_and_undone_with_its_asset() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("image.png");
    std::fs::write(&file, b"fixture image").unwrap();
    for kind in ["overlay", "event", "picture", "item", "big"] {
        let mut app = app();
        let id = app.story().clone()["nodes"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let mut node = json!({"id":id,"type":"cg","kind":kind,"action":"show"});
        if kind == "overlay" {
            node = json!({"id":id,"type":"overlay","slot":"main","action":"show"});
        }
        app.project.stories.get_mut(&app.current).unwrap()["nodes"][0] = node;
        app.track();
        app.flush();
        let before = snapshot(&app.project);
        app.image_import_target = Some((app.current.clone(), id));
        app.asset_import_dialog = Some(AssetImportDialog {
            extends: String::new(),
            kind: 0,
            name: "图片".into(),
            paths: vec![file.clone()],
            error: None,
        });
        app.commit_asset_import().unwrap();
        let field = if kind == "overlay" { "image" } else { "key" };
        assert!(app.story().clone()["nodes"][0][field]
            .as_str()
            .unwrap()
            .starts_with("user:"));
        assert!(kind == "overlay" || app.story().clone()["nodes"][0].get("image").is_none());
        assert!(!app.project.assets.is_empty());
        app.undo();
        assert!(snapshot(&app.project) == before);
    }
}

#[test]
#[ignore = "set LOM_CG_GIF and LOM_CG_PNG to an animation over 256 MiB decoded and a large PNG"]
fn large_cg_import_keeps_both_original_files_and_reopens() {
    let gif = PathBuf::from(std::env::var_os("LOM_CG_GIF").expect("LOM_CG_GIF"));
    let png = PathBuf::from(std::env::var_os("LOM_CG_PNG").expect("LOM_CG_PNG"));
    let temp = tempfile::tempdir().unwrap();
    let mut editor = app();
    editor.recovery_dir = temp.path().join("recovery");
    editor
        .import_assets(vec![gif.clone()], "test.motion", "动画", 0)
        .unwrap();
    editor
        .import_assets(vec![png.clone()], "test.cover", "封面", 0)
        .unwrap();
    editor.project.stories.insert(
        "main".into(),
        json!({
            "id":"main","story_schema":2,"title":"动图与静图","start":"play","nodes":[
                {"id":"play","type":"custom_cg","action":"show","image":"user:test.motion"},
                {"id":"hold","type":"wait","seconds":7.2},
                {"id":"cover","type":"custom_cg","action":"show","image":"user:test.cover"},
                {"id":"hide","type":"custom_cg","action":"hide"},
                {"id":"done","type":"end"}
            ]
        }),
    );
    let project_dir = temp.path().join("source");
    editor.project.save_to(&project_dir).unwrap();
    let saved = open_project(&project_dir).unwrap();
    let package = temp.path().join("export.lommod");
    saved.export(&package).unwrap();
    let reopened = open_project(&package).unwrap();
    assert_eq!(reopened.manifest["min_host_version"], "1.8.0");
    assert_eq!(reopened.stories, saved.stories);
    for (id, path) in [("test.motion", gif), ("test.cover", png)] {
        let key = format!(
            "assets/user/image/{id}/{}",
            path.file_name().unwrap().to_str().unwrap()
        );
        let bytes = std::fs::read(&path).unwrap();
        if id == "test.motion" {
            let timing = lom_core::gif_image::timing(&bytes).unwrap();
            assert!(timing.needs_new_host());
            println!(
                "{}x{}, {} frames",
                timing.width,
                timing.height,
                timing.delays_cs.len()
            );
        } else {
            assert!(bytes.len() > 8 * 1024 * 1024);
        }
        assert_eq!(
            reopened.assets[&key].read().unwrap().as_ref(),
            bytes.as_slice()
        );
        println!("{id} preserved {} bytes", bytes.len());
    }
}

#[test]
fn development_library_flow_can_switch_sections_and_undo_without_losing_drafts() {
    let mut app = app();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    app.center = Center::Assets;
    app.development_panel.open = true;
    let frame = |app: &mut App, width: f32, events: Vec<egui::Event>| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(width, 1400.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.assets(ui));
            },
        )
    };
    let mut output = frame(&mut app, 1200., vec![]);
    let event = click_named_option(&output, "＋ 新建项目");
    frame(&mut app, 1200., vec![event]);
    assert_eq!(app.development_panel.key, "project1");
    let original = app.project.manifest["development_library"]["project1"].clone();
    for width in [1200., 620.] {
        for label in ["等级与奖励", "前置与返还", "C# 扩展", "基础属性"] {
            output = frame(&mut app, width, vec![]);
            let event = click_named_option(&output, label);
            frame(&mut app, width, vec![event]);
            assert_eq!(
                app.project.manifest["development_library"]["project1"], original,
                "{label}"
            );
        }
        assert_eq!(app.development_panel.section, 0);
    }
    output = frame(&mut app, 1200., vec![]);
    let event = click_named_option(&output, "在游戏开发列表中显示");
    frame(&mut app, 1200., vec![event]);
    app.track();
    app.flush();
    assert_eq!(
        app.project.manifest["development_library"]["project1"]["enabled"],
        false
    );
    app.undo();
    assert_eq!(
        app.project.manifest["development_library"]["project1"],
        original
    );
    app.redo();
    assert_eq!(
        app.catalog.development_library["project1"]["enabled"],
        false
    );
    output = frame(&mut app, 1200., vec![]);
    let event = click_named_option(&output, "插入解锁步骤");
    frame(&mut app, 1200., vec![event]);
    let node = &app.story()["nodes"][app.selected];
    assert_eq!(node["type"], "develop");
    assert_eq!(node["key"], "project1");
    assert_eq!(node["library"], true);
    assert!(node.get("template").is_none());
}

#[test]
fn development_library_conversion_preserves_flow_and_refuses_conflicting_definitions() {
    let mut app = app();
    let mut a = app.catalog.new_node("develop", "a".into());
    a["goto"] = json!("b");
    a["_editor"] = json!({"note":"保留"});
    let mut b = app.catalog.new_node("develop", "b".into());
    b["key"] = json!("a");
    b["money"] = json!(25);
    let original = json!({"story_schema":2,"id":"main","title":"测试","start":"a","nodes":[a,b,{"type":"end","id":"done"}]});
    app.project.stories.insert("main".into(), original.clone());
    let def = lom_core::development::definition(&a);
    app.store_development("a", def.clone(), true);
    assert!(app.error.take().is_some());
    assert_eq!(app.project.stories["main"], original);
    assert!(app.project.manifest["development_library"]
        .get("a")
        .is_none());
    app.project.stories.get_mut("main").unwrap()["nodes"][1]["money"] = a["money"].clone();
    app.track();
    app.flush();
    app.store_development("a", def.clone(), true);
    let story = &app.project.stories["main"];
    assert_eq!(story["nodes"][0]["_editor"], a["_editor"]);
    assert_eq!(story["nodes"][0]["goto"], "b");
    assert_eq!(story["nodes"][1]["library"], true);
    assert_eq!(app.project.manifest["development_library"]["a"], def);
    app.undo();
    assert_eq!(app.project.stories["main"]["nodes"][0], a);
    assert!(app.project.manifest["development_library"]
        .get("a")
        .is_none());
}

#[test]
fn inventory_form_limits_width_and_keeps_the_usage_editable_after_resize() {
    use egui::accesskit::{Action, ActionRequest, Role};
    let mut app = app();
    let mut project = Project::new();
    let k = "assets/user/item/ui.test/content.json";
    project.assets.insert(
        k.into(),
        serde_json::to_vec(&json!({
            "schema":1,"content_schema":1,"id":"ui.test","type":"item","name":"信物",
            "category":"special","description":"家传信物","cost":120,"files":{"main":"icon.png"}
        }))
        .unwrap(),
    );
    project.assets.insert(
        "assets/user/item/ui.test/icon.png".into(),
        include_bytes!(
            "../../../../../samples/showcase3/assets/user/item/showcase.courier_token/icon.png"
        )
        .to_vec(),
    );
    app.install(project);
    app.center = Center::Assets;
    app.asset_selection = k.into();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let frame = |app: &mut App, width, events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 960.),
                )),
                events,
                ..Default::default()
            },
            |ctx| app.center(ctx),
        )
        .platform_output
        .accesskit_update
        .unwrap()
    };
    for width in [720., 920., 1366., 1660., 2560.] {
        frame(&mut app, width, vec![]);
        let tree = frame(&mut app, width, vec![]);
        let fields = tree
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::MultilineTextInput)
            .map(|(_, n)| n.bounds().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(fields.len(), 2, "{width} px");
        let first = fields[0];
        assert!(
            first.x1 - first.x0 <= 740. && first.x1 - first.x0 >= 300.,
            "{width} {fields:?}"
        );
        assert!(
            first.x0 >= 0. && first.x1 <= f64::from(width),
            "{width} {fields:?}"
        );
        let preview = tree
            .nodes
            .iter()
            .find_map(|(_, n)| {
                (n.value() == Some(&crate::i18n::key("dev.item_preview"))
                    || n.label() == Some(&crate::i18n::key("dev.item_preview")))
                .then(|| n.bounds())
                .flatten()
            })
            .expect("visible title for the native inventory text preview");
        if width >= 1366. {
            assert!(preview.x0 > first.x1, "{width} {first:?} {preview:?}");
        } else {
            assert!(preview.y0 > fields[1].y1, "{width} {fields:?} {preview:?}");
        }
        println!(
            "inventory {width} body={:.0} preview_x={:.0} preview_y={:.0}",
            first.x1 - first.x0,
            preview.x0,
            preview.y0
        );
    }
    let tree = frame(&mut app, 1366., vec![]);
    let target = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::MultilineTextInput)
        .nth(1)
        .unwrap()
        .0;
    frame(
        &mut app,
        1366.,
        vec![egui::Event::AccessKitActionRequest(ActionRequest {
            action: Action::Focus,
            target,
            data: None,
        })],
    );
    frame(&mut app, 1366., vec![egui::Event::Text("拿给掌门".into())]);
    frame(&mut app, 720., vec![]);
    assert!(app.apply_pending_drafts());
    assert_eq!(
        app.project.assets[k].json().unwrap()["description"],
        "家传信物\n\n用途：拿给掌门"
    );
}

#[test]
#[ignore = "manual wall-clock comparison of the original and optimized asset panel"]
fn measure_author_asset_frames() {
    let mut app = app();
    let ctx = egui::Context::default();
    for n in [20, 1000] {
        for i in 0..n {
            let id = format!("demo.item{i:04}");
            app.project.assets.insert(format!("assets/user/item/{id}/content.json"),
                serde_json::to_vec(&json!({"id":id, "type":"item", "name":format!("行囊信物 {i}"), "description":"客人留下的信物","category":"special", "files":{"main":"icon.png"}})).unwrap());
        }
        app.asset_selection = "assets/user/item/demo.item0000/content.json".into();
        app.catalog.sync_assets(&app.project.assets);
        let mut measurements = Vec::new();
        for i in 0..32 {
            let start = std::time::Instant::now();
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(820., 950.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| app.assets(ui));
                },
            );
            assert!(!output.shapes.is_empty());
            if i >= 2 {
                measurements.push(start.elapsed().as_micros());
            }
        }
        measurements.sort();
        println!(
            "panel size={n} count=30 median_us={} p95_us={}",
            measurements[15], measurements[28]
        );
    }
}

#[test]
#[ignore = "release comparison with a complete project and visible item icons"]
fn measure_author_asset_frames_with_icons() {
    let mut project = Project::new();
    // Identical, reproducible input across release tags. Every item has its
    // own file and ID. No dependency on a game install or a missing-file path.
    let icons = (0..32u8)
        .map(|index| {
            let rgba = image::RgbaImage::from_fn(96, 96, |x, y| {
                image::Rgba([x as u8, y as u8, index * 8, 255])
            });
            let mut bytes = std::io::Cursor::new(Vec::new());
            rgba.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
            bytes.into_inner()
        })
        .collect::<Vec<_>>();
    for i in 0..1000 {
        let id = format!("demo.item{i:04}");
        let folder = format!("assets/user/item/{id}");
        let item = json!({
            "schema":1, "content_schema":1, "id":id, "type":"item",
            "name":format!("行囊信物 {i}"), "description":"客人留下的信物。\n\n用途：交给掌门。",
            "category":"misc", "cost":120, "files":{"main":"icon.png"}
        });
        project.assets.insert(
            format!("{folder}/content.json"),
            serde_json::to_vec(&item).unwrap(),
        );
        project
            .assets
            .insert(format!("{folder}/icon.png"), icons[i % icons.len()].clone());
    }
    let mut app = app();
    app.install(project);
    app.asset_selection = "assets/user/item/demo.item0000/content.json".into();
    let ctx = egui::Context::default();
    let mut timings = Vec::new();
    let mut first_us = 0;
    let mut uploaded = false;
    for i in 0..240 {
        let start = std::time::Instant::now();
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1660., 980.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.assets(ui));
            },
        );
        let elapsed = start.elapsed().as_micros();
        assert!(!output.shapes.is_empty());
        assert_eq!(
            app.asset_selection,
            "assets/user/item/demo.item0000/content.json"
        );
        assert!(app.error.is_none(), "{:?}", app.error);
        if i == 0 {
            first_us = elapsed;
        }
        if i >= 8 && uploaded {
            timings.push(elapsed);
            if timings.len() == 30 {
                break;
            }
        } else {
            uploaded |= output
                .textures_delta
                .set
                .iter()
                .any(|(_, d)| d.image.size() == [96, 96]);
            // Give the asynchronous thumbnail worker time to upload the icon.
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    assert!(uploaded, "the selected item's icon did not load");
    assert_eq!(timings.len(), 30);
    timings.sort_unstable();
    println!(
        "panel_icons size=1000 count=30 first_us={first_us} median_us={} p95_us={}",
        timings[15], timings[28]
    );
}
