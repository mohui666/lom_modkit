use super::*;

pub(super) fn fixture(ctx: &egui::Context) -> App {
    let mut app = App::from_context(ctx, None, None);
    let mut project = Project::new();
    project.stories.insert(
        "main".into(),
        json!({"id":"main","story_schema":2,"title":"素材","start":"line","nodes":[
        {"type":"say","id":"line","mode":"narrative","text":"天亮了。"},
        {"type":"wait","id":"gap","seconds":0.8},
        {"type":"end","id":"finish"}]}),
    );
    app.install(project);
    app.auto_save_project = false;
    app.recovery_candidates.clear();
    ctx.enable_accesskit();
    app
}

#[test]
fn all_tabs_can_draw_in_a_docked_editor_without_dirtying_a_project() {
    let ctx = egui::Context::default();
    let mut a = fixture(&ctx);
    let initial = a.project.clone();
    for width in [465., 680., 930., 1260.] {
        for (i, tab) in TABS.iter().enumerate() {
            a.media_lab_select(i);
            for _ in 0..2 {
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            Vec2::new(width, 580.),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        a.media_lab_frame(ctx);
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let area =
                                egui::ScrollArea::vertical().show(ui, |ui| a.media_lab_ui(ui));
                            assert!(
                                area.content_size.x <= width + 1.0,
                                "{tab} overflow at {width}: {:?}",
                                area.content_size
                            );
                        });
                    },
                );
                assert!(!out.shapes.is_empty());
                let studio = a.media_lab.session.as_ref().unwrap();
                assert!(studio.error.is_empty(), "{tab} {}", studio.error);
            }
        }
    }
    assert_eq!(a.project, initial);
}

use egui::accesskit::{Action, ActionRequest, NodeId, Role, TreeUpdate};

fn draw(ctx: &egui::Context, app: &mut App, events: Vec<egui::Event>) -> TreeUpdate {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            Vec2::new(954., 720.),
        )),
        events,
        ..Default::default()
    };
    let output = ctx.run(raw, |ctx| {
        app.media_lab_frame(ctx);
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| app.media_lab_ui(ui));
        });
    });
    let studio = app.media_lab.session.as_ref().unwrap();
    assert!(
        studio.error.is_empty(),
        "{}: {}",
        TABS[app.media_lab.page],
        studio.error
    );
    output.platform_output.accesskit_update.unwrap()
}
fn action(target: NodeId, action: Action) -> egui::Event {
    egui::Event::AccessKitActionRequest(ActionRequest {
        target,
        action,
        data: None,
    })
}
fn button(tree: &TreeUpdate, key: &str) -> egui::Event {
    let label = key_ref(key);
    let target = tree
        .nodes
        .iter()
        .rev()
        .find_map(|(id, n)| {
            (n.role() == Role::Button && n.label().is_some_and(|s| s.starts_with(label)))
                .then_some(*id)
        })
        .unwrap_or_else(|| {
            panic!(
                "missing {label} in {:?}",
                tree.nodes
                    .iter()
                    .filter_map(|(_, n)| n.label())
                    .collect::<Vec<_>>()
            )
        });
    action(target, Action::Click)
}

#[test]
fn empty_project_has_live_shortcuts_to_creating_a_placeholder_and_managing_it() {
    let ctx = egui::Context::default();
    let mut app = fixture(&ctx);
    let original = app.project.clone();
    let tree = draw(&ctx, &mut app, vec![]);
    draw(
        &ctx,
        &mut app,
        vec![button(&tree, "media_lab.placeholders")],
    );
    assert_eq!(app.media_lab.page, 1);
    let tree = draw(&ctx, &mut app, vec![]);
    let target = tree
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::TextInput)
        .unwrap()
        .0;
    draw(
        &ctx,
        &mut app,
        vec![
            action(target, Action::Focus),
            egui::Event::Text("Demo".into()),
        ],
    );
    let tree = draw(&ctx, &mut app, vec![]);
    draw(&ctx, &mut app, vec![button(&tree, "media_lab.add_asset")]);
    assert_eq!(placeholders(&app.project).len(), 1);
    let tree = draw(&ctx, &mut app, vec![]);
    let _ = button(&tree, "media_lab.preview_replace");
    draw(&ctx, &mut app, vec![button(&tree, "media_lab.updates")]);
    assert_eq!(app.media_lab.page, 0);
    let tree = draw(&ctx, &mut app, vec![]);
    let _ = button(&tree, "media_lab.choose_file");
    let _ = button(&tree, "media_lab.watch");
    app.undo();
    assert_eq!(app.project, original);
}

#[test]
fn rehearsal_buttons_add_validate_and_insert_with_one_undo() {
    let ctx = egui::Context::default();
    let mut app = fixture(&ctx);
    let original = app.project.clone();
    app.media_lab_select(4);
    let tree = draw(&ctx, &mut app, vec![]);
    draw(&ctx, &mut app, vec![button(&tree, "media_lab.add_action")]);
    let tree = draw(&ctx, &mut app, vec![]);
    draw(
        &ctx,
        &mut app,
        vec![button(&tree, "media_lab.validate_stage")],
    );
    assert_eq!(
        app.media_lab.session.as_ref().unwrap().message,
        key_ref("media_lab.stage_valid")
    );
    assert_eq!(app.project, original);
    let tree = draw(&ctx, &mut app, vec![]);
    draw(
        &ctx,
        &mut app,
        vec![button(&tree, "media_lab.insert_before")],
    );
    assert_eq!(nodes(app.story()).len(), 4);
    assert_eq!(nodes(app.story())[0]["type"], "show");
    app.undo();
    assert_eq!(app.project, original);
}
