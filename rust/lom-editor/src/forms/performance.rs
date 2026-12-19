//! Local, opt-in motion and music controls for single or parallel steps.
use super::*;
use crate::i18n::key;
use egui::{Pos2, Vec2};
fn t(k: &str) -> String {
    key(&format!("desk.{k}"))
}
pub(super) fn fields(n: &Value) -> &'static [&'static str] {
    match n["type"].as_str() {
        Some("move" | "offset") => &["curve", "arc_x", "arc_y"],
        Some("music") => &["crossfade"],
        _ => &[],
    }
}
fn clear(n: &mut Value, keys: &[&str]) -> bool {
    let mut changed = false;
    if let Some(map) = n.as_object_mut() {
        for &k in keys {
            changed |= map.remove(k).is_some();
        }
    }
    changed
}
fn write(n: &mut Value, k: &str, value: f64) {
    if value.abs() < 0.001 {
        clear(n, &[k]);
    } else {
        n[k] = json!((value * 100.).round() / 100.);
    }
}
fn crossfade(ui: &mut Ui, n: &mut Value) -> bool {
    let play = n["op"].as_str().unwrap_or("play") == "play";
    if !play && n.get("crossfade").is_none() {
        return false;
    }
    let mut seconds = n["crossfade"].as_f64().unwrap_or_default();
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        let mut on = seconds > 0.;
        if ui
            .add_enabled(play, egui::Checkbox::new(&mut on, t("crossfade")))
            .changed()
        {
            seconds = if on { 1.5 } else { 0. };
            changed = true;
        }
        if play && on {
            changed |= ui
                .add(
                    egui::DragValue::new(&mut seconds)
                        .speed(0.05)
                        .range(0.05..=60.)
                        .suffix(" s"),
                )
                .changed();
        }
        if !play && ui.button(t("cancel_mix")).clicked() {
            changed = true;
            seconds = 0.;
        }
    });
    if changed {
        write(n, "crossfade", seconds);
    }
    if seconds > 0. {
        if !play {
            ui.colored_label(ui.visuals().warn_fg_color, t("mix_play"));
        } else if !n["name"].as_str().unwrap_or("").starts_with("user:") {
            ui.weak(t("bus"));
        } else {
            ui.weak(t("mix_note"));
        }
    }
    changed
}
fn chart(ui: &mut Ui, n: &mut Value) -> bool {
    let (canvas, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().max(95.), 112.),
        egui::Sense::click_and_drag(),
    );
    let response = response.on_hover_cursor(egui::CursorIcon::Crosshair);
    let space = canvas.shrink(9.);
    let brush = ui.painter_at(canvas);
    let color = crate::shell::accent_for(ui.ctx());
    let colors = ui.style().interact(&response);
    brush.rect(
        canvas,
        4,
        ui.visuals().extreme_bg_color,
        colors.bg_stroke,
        egui::StrokeKind::Inside,
    );
    let end = crate::preview::path_displacement(n);
    let arc = Vec2::new(
        n["arc_x"].as_f64().unwrap_or(0.) as f32,
        -n["arc_y"].as_f64().unwrap_or(0.) as f32,
    );
    let max = end.abs() * 0.5 + arc.abs();
    // Keep the coordinate transform stable while the pointer moves the bend.
    let fit = (space.width() * 0.5 / max.x.max(190.)).min(space.height() * 0.5 / max.y.max(110.));
    let scale = ui.data_mut(|data| {
        let id = response.id.with("drag_scale");
        if response.drag_started() {
            data.insert_temp(id, fit);
        }
        if response.dragged() {
            data.get_temp::<f32>(id).unwrap_or(fit)
        } else {
            data.remove::<f32>(id);
            fit
        }
    });
    let start = space.center() - end * scale * 0.5;
    let stop = space.center() + end * scale * 0.5;
    brush.line_segment(
        [start, stop],
        egui::Stroke::new(1.0_f32, ui.visuals().weak_text_color()),
    );
    let at = |raw: f64| {
        let (t, x, y) = crate::preview::path_progress(n, raw);
        start + (end * (t as f32) + Vec2::new(x as f32, -y as f32)) * scale
    };
    let pts = (0..=48).map(|i| at(i as f64 / 48.)).collect::<Vec<Pos2>>();
    brush.add(egui::Shape::line(pts, egui::Stroke::new(1.5_f32, color)));
    for i in 0..=10 {
        brush.circle_filled(
            at(i as f64 / 10.),
            if i == 0 || i == 10 { 4. } else { 2.3 },
            color,
        );
    }
    brush.circle_stroke(
        space.center() + arc * scale,
        6.,
        egui::Stroke::new(1.8_f32, color),
    );
    if let Some(p) = response
        .interact_pointer_pos()
        .filter(|_| response.clicked() || response.dragged())
    {
        let value = (p - space.center()) / scale;
        write(n, "arc_x", value.x.round().clamp(-3840., 3840.) as f64);
        write(n, "arc_y", -value.y.round().clamp(-2160., 2160.) as f64);
        return true;
    }
    false
}
pub(super) fn controls(ui: &mut Ui, n: &mut Value) -> bool {
    if n["type"] == "music" {
        return crossfade(ui, n);
    }
    if !matches!(n["type"].as_str(), Some("move" | "offset")) {
        return false;
    }
    let mut changed = false;
    let mut curve = n["curve"].as_str().unwrap_or("linear").to_owned();
    let mut reset = false;
    let was = curve.clone();
    ui.horizontal_wrapped(|ui| {
        ui.strong(t("motion"));
        egui::ComboBox::from_id_salt("movement-curve")
            .selected_text(t(&curve))
            .show_ui(ui, |ui| {
                for item in ["linear", "ease_in", "ease_out", "smooth", "brake"] {
                    if ui.selectable_label(curve == item, t(item)).clicked() {
                        curve = item.into();
                        ui.close();
                    }
                }
            });
        if lom_core::validate::motion_path(n) {
            reset = ui.button(t("straight")).clicked();
        }
    });
    if reset {
        return clear(n, &["curve", "arc_x", "arc_y"]);
    }
    if curve != was {
        if curve == "linear" {
            clear(n, &["curve"]);
        } else {
            n["curve"] = json!(curve);
        }
        changed = true;
    }
    ui.horizontal_wrapped(|ui| {
        for (k, label, lim) in [("arc_x", "X", 3840.), ("arc_y", "Y", 2160.)] {
            let mut value = n[k].as_f64().unwrap_or_default();
            if ui
                .add(
                    egui::DragValue::new(&mut value)
                        .range(-lim..=lim)
                        .prefix(format!("{label} ")),
                )
                .changed()
            {
                write(n, k, value);
                changed = true;
            }
        }
    });
    changed |= chart(ui, n);
    if n["duration"] == 0 || n["duration"].as_f64() == Some(0.) {
        ui.weak(t("instant"));
    } else {
        ui.weak(t("arc_note"));
    }
    changed
}
