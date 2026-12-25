use super::*;
use egui::{pos2, vec2, Event, PointerButton, Shape};
use std::path::Path;

fn image(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../samples/showcase3/assets/user/image")
        .join(name)
}
fn gif() -> PathBuf {
    image("showcase.gif_lantern/lantern.gif")
}
fn png() -> PathBuf {
    image("showcase.lantern_overlay/lantern_overlay.png")
}

fn setup() -> (tempfile::TempDir, egui::Context, Studio) {
    let folder = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    shell::apply_theme(&ctx, Theme::Mist);
    let studio = Studio::load(&ctx, folder.path().into(), Theme::Mist, true);
    (folder, ctx, studio)
}

#[test]
fn portable_skin_round_trip_and_restore_without_the_originals() {
    let (dir, ctx, mut s) = setup();
    for path in [gif(), png(), gif()] {
        s.skin.add(&ctx, &mut s.pictures, &path).unwrap();
    }
    assert_eq!(s.skin.images.len(), 2);
    s.skin.stickers[0].opacity = 123;
    s.skin.stickers[2].rotation = -65.;
    s.skin.stickers[1].target = Target::Panel(egui::Id::new("chapters").value());
    s.skin.set(
        Target::Window,
        State::Disabled,
        Slot::Ink,
        Some([10, 23, 32, 84]),
    );
    s.skin.set(
        Target::Window,
        State::Normal,
        Slot::Replace([1, 2, 3, 255]),
        Some([4, 5, 6, 255]),
    );
    s.save(false).unwrap();
    let original = s.active.unwrap();
    let export = dir.path().join("portable.lomtheme");
    s.skin.write(&export).unwrap();
    s.import(&ctx, &export).unwrap();
    assert_ne!(s.active, Some(original));
    assert_eq!(s.themes.len(), 2);
    assert_eq!(s.pictures.len(), 2);
    s.skin.remove(&mut s.pictures, 2);
    assert_eq!(s.pictures.len(), 2);
    s.skin.remove(&mut s.pictures, 0);
    assert_eq!(s.pictures.len(), 1);
    s.save(false).unwrap();
    let other = Studio::load(
        &egui::Context::default(),
        dir.path().into(),
        Theme::Dark,
        true,
    );
    assert_eq!(s.skin, other.skin);
    s.switch(&ctx, original, true).unwrap();
    assert_eq!(s.skin.stickers.len(), 3);
    assert_eq!(s.skin, Skin::read(&ctx, &export).unwrap().0);
    s.disable();
    assert_eq!(s.library.active(), None);
    assert_eq!(s.library.list().len(), 2);
}

#[test]
fn broken_theme_does_not_replace_current_configuration() {
    let (dir, ctx, mut studio) = setup();
    studio.skin.add(&ctx, &mut studio.pictures, &gif()).unwrap();
    studio.save(false).unwrap();
    let id = studio.active;
    let path = dir.path().join("broken.lomtheme");
    let original = serde_json::to_value(&studio.skin).unwrap();
    for key in ["missing", "data", "version", "position", "name", "path"] {
        let mut value = original.clone();
        match key {
            "missing" => value["images"] = serde_json::json!({}),
            "data" => value["images"]["0"] = "Zm9v".into(),
            "position" => value["stickers"][0]["center"][0] = 1e12.into(),
            "version" => value["version"] = 2.into(),
            "name" => value["name"] = "".into(),
            _ => value["script"] = "../../extraneous".into(),
        }
        std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
        assert!(studio.import(&ctx, &path).is_err(), "{key}");
        assert_eq!(id, studio.library.active());
        assert_eq!(serde_json::to_value(&studio.skin).unwrap(), original);
    }
}

struct Pass {
    scene: Scene,
    output: egui::FullOutput,
    clicked: bool,
}

fn frame(ctx: &egui::Context, s: &mut Studio, width: f32, events: Vec<Event>, side: bool) -> Pass {
    let mut scene = None;
    let mut clicked = false;
    ctx.enable_accesskit();
    let output = ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 820.))),
            events,
            ..Default::default()
        },
        |ctx| {
            let mut theme = Theme::Mist;
            s.begin(ctx, &mut theme);
            egui::TopBottomPanel::top("commands").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    clicked |= ui.button("Apply").clicked();
                    let _ = ui.selectable_label(true, "Selected");
                    ui.add_enabled(false, egui::Button::new("Disabled"));
                    let _ = ui.button("Other");
                });
            });
            if side {
                egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
                    ui.label("Status");
                });
                egui::SidePanel::right("preview")
                    .exact_width(175.)
                    .show(ctx, |ui| {
                        ui.label("Preview");
                    });
                egui::SidePanel::left("chapters")
                    .exact_width(180.)
                    .show(ctx, |ui| {
                        let _ = ui.button("Side");
                    });
            }
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                    let _ = ui.button("Anchor");
                });
            });
            scene = Some(Scene::read(ctx, true));
            s.finish(ctx, false);
        },
    );
    Pass {
        scene: scene.unwrap(),
        output,
        clicked,
    }
}

fn button<'a>(f: &'a Pass, name: &str) -> &'a scene::Element {
    f.scene
        .controls
        .iter()
        .find(|w| w.name == name)
        .unwrap_or_else(|| panic!("could not resolve {name}"))
}

fn mouse(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    }
}

fn button_color(f: &Pass, name: &str, c: Rgba) -> bool {
    let pos = button(f, name).rect.center();
    f.output.shapes.iter().any(|item|matches!(&item.shape,Shape::Rect(r) if r.rect.contains(pos)&&r.fill==paint::color(c)))
}

#[test]
fn visible_panels_control_states_and_specificity() {
    let (_dir, ctx, mut s) = setup();
    s.open = true;
    let f = frame(&ctx, &mut s, 1300., vec![], true);
    let toolbar = button(&f, "Apply");
    let point = toolbar.rect.center();
    let panel = f.scene.pick(point, false).unwrap();
    assert_eq!(panel.name, "菜单栏");
    assert_eq!(f.scene.pick(point, true).unwrap().target, toolbar.target);
    assert_eq!(button(&f, "Disabled").state, State::Disabled);
    assert_eq!(button(&f, "Selected").state, State::Selected);
    assert_eq!(
        f.scene.pick(pos2(98., 230.), false).unwrap().name,
        "章节与步骤"
    );
    assert_eq!(
        f.scene.pick(pos2(500., 350.), false).unwrap().name,
        "主工作区"
    );
    assert_eq!(
        f.scene
            .pick(button(&f, "Preview").rect.center(), false)
            .unwrap()
            .name,
        "舞台预览"
    );
    assert_eq!(
        f.scene
            .pick(button(&f, "Status").rect.center(), false)
            .unwrap()
            .name,
        "状态栏"
    );
    let normal = [21, 56, 88, 255];
    let hover = [77, 88, 6, 255];
    let pressed = [34, 53, 65, 255];
    let disabled = [11, 22, 33, 255];
    let selected = [99, 21, 7, 255];
    s.skin
        .set(toolbar.target, State::Normal, Slot::Fill, Some(normal));
    s.skin.set(
        Target::Window,
        State::Normal,
        Slot::Fill,
        Some([111, 110, 109, 255]),
    );
    s.skin.set(
        panel.target,
        State::Normal,
        Slot::Fill,
        Some([32, 42, 52, 255]),
    );
    s.skin
        .set(panel.target, State::Hover, Slot::Fill, Some(hover));
    s.skin
        .set(toolbar.target, State::Pressed, Slot::Fill, Some(pressed));
    s.skin
        .set(Target::Window, State::Selected, Slot::Fill, Some(selected));
    s.skin
        .set(Target::Window, State::Disabled, Slot::Fill, Some(disabled));
    let f = frame(&ctx, &mut s, 1300., vec![], true);
    assert!(button_color(&f, "Apply", normal));
    assert!(button_color(&f, "Disabled", disabled));
    assert!(button_color(&f, "Selected", selected));
    assert!(button_color(&f, "Other", [32, 42, 52, 255]));
    assert!(button_color(&f, "Side", [111, 110, 109, 255]));
    let f = frame(&ctx, &mut s, 1300., vec![Event::PointerMoved(point)], true);
    assert!(button_color(&f, "Apply", hover));
    let f = frame(&ctx, &mut s, 1300., vec![mouse(point, true)], true);
    assert!(button_color(&f, "Apply", pressed));
}

#[test]
fn anchored_sticker_follows_resize_and_is_click_through_outside_edit_mode() {
    let (_dir, ctx, mut s) = setup();
    s.skin.add(&ctx, &mut s.pictures, &gif()).unwrap();
    s.active = Some(Uuid::new_v4());
    let first = frame(&ctx, &mut s, 1200., vec![], true);
    let anchor = button(&first, "Anchor");
    let center = anchor.rect.center();
    s.bind(anchor.target);
    let changed = frame(&ctx, &mut s, 920., vec![], true);
    let id = s.pictures[&0].texture.id();
    let new_center = button(&changed, "Anchor").rect.center();
    assert!(center.x - new_center.x > 240.);
    assert!(changed.output.shapes.iter().any(|c|matches!(&c.shape,Shape::Mesh(m) if m.texture_id==id && m.calc_bounds().center().distance(new_center)<0.5)));
    s.bind(button(&first, "Side").target);
    let hidden = frame(&ctx, &mut s, 920., vec![], false);
    assert!(!hidden.scene.panels.iter().any(|e| e.name == "章节与步骤"));
    assert!(!hidden
        .output
        .shapes
        .iter()
        .any(|c| matches!(&c.shape,Shape::Mesh(m) if m.texture_id==id)));
    let pos = button(&first, "Apply").rect.center();
    s.bind(button(&first, "Apply").target);
    frame(
        &ctx,
        &mut s,
        920.,
        vec![Event::PointerMoved(pos), mouse(pos, true)],
        false,
    );
    let clicked = frame(&ctx, &mut s, 920., vec![mouse(pos, false)], false);
    assert!(clicked.clicked);
    s.open = true;
    s.pick = Some(Pick::Bind(true));
    frame(&ctx, &mut s, 920., vec![], false);
    let pos = button(&clicked, "Other").rect.center();
    frame(
        &ctx,
        &mut s,
        920.,
        vec![Event::PointerMoved(pos), mouse(pos, true)],
        false,
    );
    let picked = frame(&ctx, &mut s, 920., vec![mouse(pos, false)], false);
    assert!(!picked.clicked);
    assert_eq!(s.skin.stickers[0].target, button(&picked, "Other").target);
    assert!(s.pick.is_none());
}

#[test]
fn display_alone_never_changes_imported_positions_or_opacity() {
    let (_dir, ctx, mut s) = setup();
    s.skin.add(&ctx, &mut s.pictures, &gif()).unwrap();
    s.skin.stickers[0].opacity = 218;
    s.skin.stickers[0].size = [144.33, 213.87];
    let original = serde_json::to_string(&s.skin).unwrap();
    s.open = true;
    s.page = Page::Stickers;
    for _ in 0..3 {
        frame(&ctx, &mut s, 820., vec![], true);
    }
    assert_eq!(
        serde_json::to_string(&s.skin)
            .unwrap()
            .split("images")
            .next(),
        original.split("images").next()
    );
    assert!(!s.dirty);
}

#[test]
fn dragging_cancel_release_and_emergency_reset_preserve_library() {
    let (_dir, ctx, mut s) = setup();
    s.skin.add(&ctx, &mut s.pictures, &gif()).unwrap();
    s.save(false).unwrap();
    let id = s.active;
    s.open = true;
    let original = s.skin.stickers[0].center;
    s.pick = Some(Pick::Move(original));
    frame(&ctx, &mut s, 1000., vec![], false);
    let p = pos2(250., 205.);
    frame(
        &ctx,
        &mut s,
        1000.,
        vec![Event::PointerMoved(p), mouse(p, true)],
        false,
    );
    assert_eq!(s.skin.stickers[0].center, [0.25, 0.25]);
    let key = |key, modifiers| Event::Key {
        key,
        physical_key: None,
        modifiers,
        pressed: true,
        repeat: false,
    };
    frame(
        &ctx,
        &mut s,
        1000.,
        vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
        false,
    );
    assert_eq!(s.skin.stickers[0].center, original);
    assert!(!s.dirty);
    s.pick = Some(Pick::Move(original));
    frame(&ctx, &mut s, 1000., vec![], false);
    frame(
        &ctx,
        &mut s,
        1000.,
        vec![mouse(p, true), mouse(p, false)],
        false,
    );
    assert!(s.dirty && s.pick.is_none());
    assert_eq!(s.skin.stickers[0].center, [0.25, 0.25]);
    let shortcut = egui::Modifiers::CTRL | egui::Modifiers::ALT;
    frame(
        &ctx,
        &mut s,
        1000.,
        vec![key(egui::Key::T, shortcut | egui::Modifiers::SHIFT)],
        false,
    );
    assert!(s.active.is_none() && s.library.active().is_none() && !s.open);
    assert!(s.library.path(id.unwrap()).is_file());
    frame(
        &ctx,
        &mut s,
        1000.,
        vec![key(egui::Key::T, shortcut)],
        false,
    );
    assert!(s.open);
}

#[test]
fn foreground_background_rotation_and_animation_are_rendered_in_order() {
    let (_dir, ctx, mut s) = setup();
    s.skin.add(&ctx, &mut s.pictures, &gif()).unwrap();
    s.skin.stickers[0].size = [24., 12.];
    s.skin.stickers[0].rotation = 90.;
    s.skin.stickers[0].opacity = 126;
    s.active = Some(Uuid::new_v4());
    let f = frame(&ctx, &mut s, 1000., vec![], true);
    s.bind(button(&f, "Apply").target);
    let mut bg = s.skin.stickers[0].clone();
    bg.behind = true;
    s.skin.stickers.push(bg);
    let displayed = frame(&ctx, &mut s, 1000., vec![], true);
    let id = s.pictures[&0].texture.id();
    let mut indices = vec![];
    let mut label = None;
    for (idx, item) in displayed.output.shapes.iter().enumerate() {
        match &item.shape {
            Shape::Mesh(m) if m.texture_id == id => {
                indices.push(idx);
                assert!((m.calc_bounds().size() - vec2(12., 24.)).length() < 0.5);
                assert_eq!(m.vertices[0].color.a(), 126);
            }
            Shape::Text(t) if t.galley.text() == "Apply" => label = Some(idx),
            _ => {}
        }
    }
    assert_eq!(indices.len(), 2);
    assert!(indices[0] < label.unwrap() && indices[1] > label.unwrap());
    let mut uploaded = 0;
    for _ in 0..45 {
        let f = frame(&ctx, &mut s, 1000., vec![], true);
        uploaded += f
            .output
            .textures_delta
            .set
            .iter()
            .filter(|(t, _)| *t == id)
            .count();
    }
    assert!(
        uploaded >= 3,
        "expected several GIF transitions, saw {uploaded}"
    );
}

#[test]
fn editor_color_hex_accepts_alpha_and_rejects_incomplete_values() {
    assert_eq!(editor::parse("#12AbF8"), Some([18, 171, 248, 255]));
    assert_eq!(editor::parse("12AbF855"), Some([18, 171, 248, 85]));
    assert_eq!(editor::parse("ABCDE"), None);
    assert_eq!(editor::parse("#12345G"), None);
}

#[test]
fn cli_layout_color_sticker_workflow_and_atomic_failure() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let op = |mut r: serde_json::Value| {
        r["library"] = json!("skins");
        crate::automation::execute("appearance", &r, dir.path())
    };
    let query = op(json!({"action":"targets","base":"mist"})).unwrap();
    let rows = query["targets"].as_array().unwrap();
    for panel in [
        "commands",
        "project-tabs",
        "chapters",
        "preview",
        "status",
        "central_panel",
    ] {
        assert!(rows.iter().any(|e| e["target"] == panel), "missing {panel}");
    }
    let target = rows.iter().find(|e| e["panel"] == "commands").unwrap()["target"].clone();
    std::fs::copy(gif(), dir.path().join("test.gif")).unwrap();
    let a=op(json!({"action":"create","name":"青岚测试","base":"mist","apply":true,
        "colors":[{"slot":"fill","state":"hover","color":"#035AFE","target":target},
            {"slot":"replace:#122334FF","color":"#050505CC","target":"preview"}],
        "stickers":[{"op":"add","path":"test.gif","target":"preview","center":[0.25,0.75]},
            {"op":"copy","index":0,"target":target,"rotation":45.0,"layer":"back","opacity":160}]
    })).unwrap();
    assert_eq!(a["theme"]["colors"][0]["target"], target);
    assert_eq!(a["theme"]["colors"][0]["color"], "#035AFEFF");
    assert_eq!(a["theme"]["stickers"][1]["target"], target);
    assert_eq!(a["theme"]["image_count"], 1);
    let id = &a["id"];
    assert!(op(json!({"action":"delete","id":id})).is_err());
    for bad in [
        json!({"action":"edit","id":id,"name":"bad","stickers":[{"op":"remove","index":0},{"op":"set","index":7}]}),
        json!({"action":"edit","id":id,"colors":[{"slot":"text","state":"disabled","color":"#fff000"}]}),
        json!({"action":"edit","id":id,"colors":[{"slot":"fill","target":"bad","color":"#000000"}]}),
        json!({"action":"edit","id":id,"base":"unknown"}),
        json!({"action":"edit","id":id,"stickers":[{"op":"set","index":0,"size":[-1,3]}]}),
        json!({"action":"edit","id":id,"stickers":[{"op":"set","index":0,"typo":true}]}),
    ] {
        assert!(op(bad).is_err());
        assert_eq!(op(json!({"action":"get"})).unwrap(), a);
    }
    let b=op(json!({"action":"edit","id":"青岚测试","colors":[{"slot":"fill","state":"hover","target":target,"color":"inherit"}],
        "stickers":[{"op":"move","index":1,"to":0},{"op":"set","index":0,"size":[123,321]},{"op":"remove","index":1}]})).unwrap();
    assert_eq!(b["theme"]["stickers"][0]["size"], json!([123., 321.]));
    assert_eq!(b["theme"]["colors"].as_array().unwrap().len(), 1);
    let c = op(json!({"action":"copy","id":id,"name":"复制"})).unwrap();
    assert!(!c["active"].as_bool().unwrap());
    let export = json!({"action":"export","output":"a.lomtheme"});
    op(export.clone()).unwrap();
    assert!(op(export).is_err());
    let checked = op(json!({"action":"check","input":"a.lomtheme"})).unwrap();
    assert_eq!(b["theme"], checked["theme"]);
    let imported = op(json!({"action":"import","input":"a.lomtheme","apply":true})).unwrap();
    assert_eq!(imported["theme"]["name"], "青岚测试 (2)");
    op(json!({"action":"apply","id":id})).unwrap();
    op(json!({"action":"reset"})).unwrap();
    op(json!({"action":"delete","id":id})).unwrap();
    assert_eq!(
        op(json!({"action":"list"})).unwrap()["themes"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn designer_buttons_save_copy_and_switch_themes_in_place() {
    let (_dir, ctx, mut s) = setup();
    s.open = true;
    s.skin.name = "Alpha".into();
    s.dirty = true;
    let click = |s: &mut Studio, label: &str| {
        frame(&ctx, s, 1200., vec![], true);
        let f = frame(&ctx, s, 1200., vec![], true);
        let nodes = f.output.platform_output.accesskit_update.unwrap().nodes;
        let target = nodes
            .iter()
            .find(|(_, n)| {
                n.label() == Some(label) && n.supports_action(egui::accesskit::Action::Click)
            })
            .unwrap_or_else(|| panic!("missing {label}"))
            .0;
        let event = Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
            action: egui::accesskit::Action::Click,
            target,
            data: None,
        });
        frame(&ctx, s, 1200., vec![event], true);
    };
    click(&mut s, "保存并应用");
    let first = s.active.unwrap();
    assert_eq!(s.library.active(), Some(first));
    assert!(!s.dirty);
    s.skin.name = "Beta".into();
    s.skin.base = "dark".into();
    s.dirty = true;
    click(&mut s, "另存为");
    assert_ne!(s.active, Some(first));
    click(&mut s, "主题库");
    assert!(s.page == Page::Library);
    click(&mut s, "Alpha");
    assert_eq!(s.active, Some(first));
    assert_eq!(s.skin.base(), Theme::Mist);
    click(&mut s, "Beta");
    assert_eq!(s.skin.base(), Theme::Dark);
    assert_eq!(s.library.active(), s.active);
    click(&mut s, "恢复内置外观");
    assert!(s.library.active().is_none());
    assert_eq!(s.library.list().len(), 2);
}
