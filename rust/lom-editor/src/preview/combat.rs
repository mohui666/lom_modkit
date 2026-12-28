use super::*;
use crate::i18n::key;

fn pct(node: &Value, field: &str, fallback: i64) -> f32 {
    node[field].as_i64().unwrap_or(fallback) as f32 * 0.01
}

fn layer(original: Rect, node: &Value, prefix: &str) -> Rect {
    let value = |suffix, fallback| pct(node, &format!("{prefix}_{suffix}"), fallback);
    let delta = Vec2::new(value("x", 0), -value("y", 0)) * original.size();
    Rect::from_center_size(
        original.center() + delta,
        original.size() * Vec2::new(value("width", 100), value("height", 100)),
    )
}

fn fit(canvas: Rect, image: Vec2, scale: f32) -> Rect {
    let factor = (canvas.width() / image.x).min(canvas.height() / image.y);
    Rect::from_center_size(canvas.center(), image * factor * scale)
}

fn fighter_uv(meta: &Value, player: bool) -> Rect {
    let mut rect = uv();
    if (meta["art_facing"] == "right") != player {
        std::mem::swap(&mut rect.min.x, &mut rect.max.x);
    }
    rect
}

impl Preview {
    pub(super) fn show_combat(&mut self, ui: &mut egui::Ui, p: &Project, node: &Value) {
        let actor = text(node, "character");
        let player = text(node, "player_character");
        let custom = actor.starts_with("user:");
        let bg = node["background"].as_str().unwrap_or("center");
        let missing_bg =
            bg.starts_with("combat:") && !self.mapping["combat_backgrounds"][bg].is_string();
        let id = ui.make_persistent_id(("combat-frame", text(node, "id"), actor, player));
        let mut frame = ui
            .data(|data| data.get_temp::<usize>(id))
            .unwrap_or_default()
            .min(3);
        let names = ["idle", "attack", "hurt", "defence"];
        if !self.stage_only {
            if custom || player.starts_with("user:") {
                ui.horizontal_wrapped(|ui| {
                    for (i, name) in names.iter().enumerate() {
                        ui.selectable_value(&mut frame, i, key(&format!("combat.{name}")));
                    }
                });
                ui.data_mut(|data| data.insert_temp(id, frame));
            }
            ui.small(key("combat.layer_hint"));
            if missing_bg && self.mapping["views"].is_object() {
                ui.horizontal_wrapped(|ui| {
                    ui.small(key("combat.extract_hint"));
                    if ui
                        .small_button(crate::i18n::tr("从游戏提取预览素材…"))
                        .clicked()
                    {
                        self.extract_requested = true;
                    }
                });
            }
        }
        let space = ui.available_size().max(Vec2::new(120., 90.));
        let (outer, _) = ui.allocate_exact_size(space, egui::Sense::hover());
        let screen = viewport::fit(outer, self.resolution);
        let painter = ui.painter_at(screen);
        painter.rect_filled(screen, 0., Color32::from_rgb(29, 35, 42));
        if let Some((tex, _)) = self.texture(ui.ctx(), p, bg, false, "") {
            let original = viewport::background(screen, tex.size_vec2(), false);
            painter.image(
                tex.id(),
                layer(original, node, "background"),
                uv(),
                Color32::WHITE,
            );
        } else if !missing_bg {
            painter.text(
                screen.left_top(),
                egui::Align2::LEFT_TOP,
                bg,
                FontId::proportional(12.),
                Color32::WHITE,
            );
        }
        // Reference pose observed in the 16:9 Combat scene. Native camera
        // perspective varies across moves, so this is a framing aid only.
        let unit = screen.height();
        let frame_id = format!("@combat:{}", names[frame]);
        if player.starts_with("user:") {
            if let Some((tex, meta)) = self.texture(ui.ctx(), p, player, true, &frame_id) {
                let left = Rect::from_center_size(
                    screen.center() + unit * Vec2::new(-0.397, -0.069),
                    Vec2::new(0.424, 0.475) * unit,
                );
                painter.image(
                    tex.id(),
                    fit(left, tex.size_vec2(), 1.),
                    fighter_uv(&meta, true),
                    Color32::WHITE,
                );
            }
        }
        if !custom {
            return;
        }
        let base = Rect::from_center_size(
            screen.center() + unit * Vec2::new(0.397, -0.069),
            Vec2::new(0.424, 0.475) * unit,
        );
        let canvas = layer(base, node, "enemy");
        let mut overflow = false;
        if let Some((tex, meta)) = self.texture(ui.ctx(), p, actor, true, &frame_id) {
            let image = fit(canvas, tex.size_vec2(), pct(node, "enemy_scale", 100));
            painter.image(tex.id(), image, fighter_uv(&meta, false), Color32::WHITE);
            overflow = !screen.expand(0.5).contains_rect(image)
                || !canvas.expand(0.5).contains_rect(image);
        }
        if !self.stage_only {
            let corners = [
                canvas.left_top(),
                canvas.right_top(),
                canvas.right_bottom(),
                canvas.left_bottom(),
                canvas.left_top(),
            ];
            painter.extend(egui::Shape::dashed_line(
                &corners,
                Stroke::new(1.5_f32, Color32::WHITE),
                6.,
                4.,
            ));
            if overflow {
                let bar = Rect::from_min_size(screen.left_top(), Vec2::new(screen.width(), 42.));
                painter.rect_filled(bar, 0., Color32::from_black_alpha(210));
                paint_text(
                    &painter,
                    bar.shrink(3.),
                    &key("combat.bounds"),
                    13.,
                    Color32::LIGHT_YELLOW,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duel_art_faces_the_opponent_on_either_side() {
        for right in [false, true] {
            let meta = json!({"art_facing": if right { "right" } else { "left" }});
            let left_slot = fighter_uv(&meta, true);
            let right_slot = fighter_uv(&meta, false);
            assert_eq!(left_slot.min.x < left_slot.max.x, right);
            assert_eq!(right_slot.min.x < right_slot.max.x, !right);
        }
    }

    #[test]
    fn frames_retain_their_own_size_and_shared_center() {
        let original = Rect::from_min_size(Pos2::ZERO, Vec2::new(450., 504.));
        let node = json!({"enemy_width":125,"enemy_y":10,"background_x":-20});
        let canvas = layer(original, &node, "enemy");
        assert!((canvas.width() - 562.5).abs() < 0.001);
        assert!(canvas.center().y < original.center().y);
        for size in [(960., 300.), (260., 950.), (400., 400.), (600., 320.)] {
            let rect = fit(canvas, size.into(), 1.);
            assert!(canvas.expand(0.01).contains_rect(rect));
            assert!(rect.center().distance(canvas.center()) < 0.01);
            assert!(!canvas.contains_rect(fit(canvas, size.into(), 1.5)));
        }
        assert!(layer(original, &node, "background").left() < original.left());
    }
}
