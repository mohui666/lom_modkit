use super::*;

#[test]
fn streamed_sidebar_preview_matches_both_layouts_and_unicode_boundaries() {
    for modern in [true, false] {
        for note in [None, Some(" 复核\t文本 ")] {
            for summary in [
                "",
                " ",
                "甲\u{3000} 乙\r\n\t丙 🐱",
                "12345678901234567890123456 ",
                "1234567890123456789012345  终",
                &"长".repeat(4096),
            ] {
                let full = match (note, summary.is_empty()) {
                    (Some(note), false) => format!("{note} · {summary}"),
                    (Some(note), true) => note.to_owned(),
                    (None, false) if modern => summary.to_owned(),
                    (None, false) => format!("{summary} · n0"),
                    (None, true) => "n0".to_owned(),
                };
                let expected = full.split_whitespace().collect::<Vec<_>>().join(" ");
                assert_eq!(
                    step_preview(note, summary, "n0", modern),
                    short(&expected, 26)
                );
            }
        }
    }
}

#[test]
fn chapter_picker_reuses_labels_until_ids_or_titles_change() {
    let ctx = egui::Context::default();
    let read = |p: &Project| {
        let mut saved = None;
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                saved = Some(chapter_labels(ui, &p.stories));
            });
        });
        saved.unwrap()
    };
    let mut p = Project::new();
    p.stories.get_mut("main").unwrap()["title"] = json!("同名");
    p.stories.insert("next".into(), json!({"title":"同名"}));
    p.stories.insert("other".into(), json!({"title":"同名 1"}));
    let first = read(&p);
    assert_eq!(first.options[0].1, "同名 2");
    assert_eq!(first.options[1].1, "同名 3");
    p.stories.get_mut("next").unwrap()["nodes"] =
        json!([{"id":"n1","type":"parallel","actions":[{"type":"wait","seconds":0.25}]}]);
    assert!(Arc::ptr_eq(&first, &read(&p)));
    p.stories.get_mut("next").unwrap()["title"] = json!("新章");
    let second = read(&p);
    assert_eq!(second.options[0].1, "同名");
    assert_eq!(second.options[1].1, "新章");
    let chapter = p.stories.remove("next").unwrap();
    p.stories.insert("replaced".into(), chapter);
    let third = read(&p);
    assert!(third
        .options
        .iter()
        .any(|(id, title)| id == "replaced" && title == "新章"));
}

#[test]
fn virtual_sidebar_updates_live_rows_and_handles_gutter_and_context_menu_clicks() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = App::from_context(&ctx, None, None);
    app.auto_save_project = false;
    app.recovery_candidates.clear();
    let mut p = Project::new();
    let story = p.stories.get_mut("main").unwrap();
    story["start"] = json!("s0");
    story["nodes"] = Value::Array((0..10_000).map(|i| {
        json!({"id":format!("s{i}"),"type":"say","mode":"narrative","text":format!("step_{i}")})
    }).collect());
    app.install(p);
    app.selected = 9_999;
    let draw = |app: &mut App, events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400., 900.),
                )),
                events,
                ..Default::default()
            },
            |ctx| app.sidebar(ctx),
        )
    };
    let _ = draw(&mut app, vec![]);
    let _ = draw(&mut app, vec![]);
    app.project.stories.get_mut("main").unwrap()["nodes"][9_998]["text"] = json!("fresh_line");
    app.track();
    let frame = draw(&mut app, vec![]);
    let nodes = frame.platform_output.accesskit_update.unwrap().nodes;
    let painted = nodes
        .iter()
        .filter(|(_, n)| n.label().is_some_and(|s| s.contains("step_")))
        .count();
    assert!((1..30).contains(&painted));
    let row = nodes
        .iter()
        .find_map(|(_, n)| {
            n.label()
                .is_some_and(|s| s.contains("fresh_line"))
                .then(|| n.bounds())
                .flatten()
        })
        .expect("edited row");
    let center = egui::pos2(
        ((row.x0 + row.x1) * 0.5) as f32,
        ((row.y0 + row.y1) * 0.5) as f32,
    );
    let dot = frame
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::epaint::Shape::Circle(circle)
                if circle.radius == 2.5
                    && (circle.center.y - center.y).abs() < 2.0
                    && circle.center.x < center.x =>
            {
                Some(circle.center)
            }
            _ => None,
        })
        .expect("breakpoint control on the same row");
    let click = |app: &mut App, pos, button| {
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = draw(app, vec![egui::Event::PointerMoved(pos), press(true)]);
        let _ = draw(app, vec![press(false)]);
    };
    assert!(app.debug_launch().unwrap().is_none());
    click(&mut app, dot, egui::PointerButton::Primary);
    assert!(app.debug_launch().unwrap().is_some());
    assert_eq!(app.selected, 9_999);
    click(&mut app, center, egui::PointerButton::Secondary);
    let menu = draw(&mut app, vec![]);
    assert_eq!(app.selected, 9_998);
    assert!(menu
        .platform_output
        .accesskit_update
        .unwrap()
        .nodes
        .iter()
        .any(|(_, n)| n.label() == Some(tr("删除").as_str())));
    assert_eq!(app.story()["nodes"][9_998]["text"], "fresh_line");
}
