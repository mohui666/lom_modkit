//! Use the same holder, pivot, canvas alignment, alpha bounds and flip as
//! the stage. A missing portrait permits only a coarse location estimate.
use super::*;

impl Preview {
    pub(super) fn holder(&self, a: &Value, rect: Rect) -> (Vec2, Pos2) {
        let (x, feet) = self.anchor(text(a, "position"));
        let slot = slot_size(&self.positions, actor_slot(a), rect.size());
        let x = number(a, "preview_x", x as f64) as f32;
        let feet = number(a, "preview_feet", feet as f64) as f32;
        let dx = number(a, "offset_x", 0.) + number(a, "preview_shock_x", 0.);
        let dy = number(a, "offset_y", 0.) + number(a, "preview_shock_y", 0.);
        let base = Pos2::new(
            rect.left() + rect.width() * x + dx as f32 * rect.width() / 1920.,
            rect.top() + rect.height() * feet - dy as f32 * rect.height() / 1080.,
        );
        (slot, base)
    }

    pub(crate) fn actor_bounds(
        &mut self,
        ctx: &egui::Context,
        p: &Project,
        id: &str,
        a: &Value,
    ) -> (Rect, bool) {
        let [w, h] = self.resolution;
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(w as f32, h as f32));
        let canvas = viewport::character_canvas(screen);
        let (slot, pivot) = self.holder(a, canvas);
        let scale = number(a, "layout_scale", 100.) as f32 / 100.;
        let name = if id == "player" && a["appearance"] == "beautified" {
            "player_beautified"
        } else {
            id
        };
        let portrait = text(a, "portrait");
        let (bounds, approx) = if let Some((tex, meta)) = self.texture(ctx, p, name, true, portrait)
        {
            let flipped = (text(a, "facing") == "left")
                != (meta["art_facing"].as_str().unwrap_or("left") != "right");
            let body = number(&meta, "scale", 100.) as f32 / 100. * scale;
            let calibration = lom_core::portrait_alignment::layout(&meta, portrait);
            let dest = portrait_rect(
                slot,
                pivot,
                tex.size_vec2(),
                body,
                calibration,
                if flipped { -1. } else { 1. },
                &meta,
            );
            (self.opaque_rect(&tex, dest, flipped), false)
        } else {
            let size = Vec2::new(
                slot.x.min(canvas.width() * 0.21),
                slot.y.min(canvas.height() * 0.74),
            ) * scale;
            (
                Rect::from_min_size(pivot - Vec2::new(size.x * 0.5, size.y), size),
                true,
            )
        };
        let angle = self
            .character_rotation(number(a, "rotation", 0.) as f32)
            .to_radians();
        let rot = egui::emath::Rot2::from_angle(angle);
        let corners = [
            bounds.left_top(),
            bounds.right_top(),
            bounds.right_bottom(),
            bounds.left_bottom(),
        ];
        (
            Rect::from_points(&corners.map(|pt| pivot + rot * (pt - pivot))),
            approx,
        )
    }
}
