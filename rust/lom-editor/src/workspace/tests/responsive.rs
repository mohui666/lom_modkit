use super::*;
use crate::i18n::key;

fn bounds(frame: &egui::FullOutput, label: &str) -> egui::Rect {
    let r = frame
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find_map(|(_, n)| {
            (n.label() == Some(label) || n.value() == Some(label))
                .then(|| n.bounds())
                .flatten()
        })
        .unwrap_or_else(|| panic!("missing {label}"));
    egui::Rect::from_min_max(
        egui::pos2(r.x0 as f32, r.y0 as f32),
        egui::pos2(r.x1 as f32, r.y1 as f32),
    )
}

#[test]
fn writing_actions_keep_a_compact_hit_target_even_in_wide_columns() {
    let mut app = app();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    for (panel, label) in [
        ("dev-authoring-batch", "authoring.batch.preview"),
        ("dev-authoring-branch", "authoring.branch.generate"),
    ] {
        app.dev_capture(panel);
        for width in [1660., 1280., 2400.] {
            let frame = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 980.),
                    )),
                    ..Default::default()
                },
                |ctx| app.developer_frame(ctx),
            );
            let action = bounds(&frame, &key(label));
            assert!(
                (80.0..=235.0).contains(&action.width()) && action.right() < width,
                "{panel} {width}: {action:?}"
            );
        }
    }
}

#[test]
fn small_header_uses_overflow_instead_of_painting_over_the_menus() {
    let mut app = app();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    for width in [720., 860., 980., 1160., 1280., 1660., 720.] {
        let frame = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 840.),
                )),
                ..Default::default()
            },
            |ctx| app.menu_toolbar(ctx),
        );
        let help = bounds(&frame, &key("menu.help_item"));
        let play = bounds(&frame, &key("usability.testing.story"));
        assert!(
            play.right() <= width && play.left() > help.right(),
            "{width}: {play:?}, {help:?}"
        );
        if width == 720. {
            let overflow = bounds(&frame, &key("dev.more"));
            assert!(overflow.left() > play.right(), "{overflow:?},{play:?}");
        } else if width >= 1160. {
            let export = bounds(&frame, &key("usability.export.title"));
            assert!(
                export.left() > help.right(),
                "{width}: {export:?}, {help:?}"
            );
        }
    }
}

#[test]
fn compact_preview_switch_preserves_form_space_selection_and_saved_split_width() {
    let mut app = app();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let original = snapshot(&app.project);
    let selected = app.selected;
    let wide = app.usability.widths[1];
    app.dev_capture("dev-project");
    let draw = |app: &mut App, events: Vec<egui::Event>| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(720., 840.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                app.toolbar(ctx);
                app.status_bar(ctx);
                app.developer_frame(ctx);
                app.sidebar(ctx);
                app.step_palette(ctx);
                if app.compact_view_switch(ctx) {
                    app.right(ctx);
                } else {
                    assert!(
                        ctx.available_rect().width() > 380.,
                        "{:?}",
                        ctx.available_rect()
                    );
                    app.center(ctx);
                }
            },
        )
    };
    for _ in 0..3 {
        draw(&mut app, vec![]);
    }
    let frame = draw(&mut app, vec![]);
    let click = click_named_option(&frame, &key("dev.preview_tab"));
    draw(&mut app, vec![click]);
    assert!(app.compact_preview);
    for _ in 0..3 {
        draw(&mut app, vec![]);
    }
    let frame = draw(&mut app, vec![]);
    let play = bounds(&frame, &key("stage.play"));
    let dock = bounds(&frame, &key("dev.difference"));
    assert!(
        play.bottom() < dock.top() && play.left() > 176. && play.right() <= 720.,
        "{play:?} {dock:?}"
    );
    let click = click_named_option(&frame, &key("dev.properties"));
    draw(&mut app, vec![click]);
    assert!(!app.compact_preview);
    assert_eq!(app.selected, selected);
    assert_eq!(app.usability.widths[1], wide);
    assert!(snapshot(&app.project) == original);
}
