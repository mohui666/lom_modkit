//! Shared controls for the editor themes. All motion is input driven and stops when settled.
use super::Theme;
use eframe::egui::{self, *};

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}
pub const INDIGO: Color32 = rgb(69, 83, 111);
const CINNABAR: Color32 = rgb(161, 66, 45);
const GRAPHITE_ACTION: Color32 = rgb(53, 103, 147);
pub const INK: Color32 = rgb(33, 40, 58);
pub fn theme(ctx: &Context) -> Theme {
    ctx.data(|data| {
        data.get_temp::<Theme>(Id::new("editor-theme"))
            .unwrap_or_default()
    })
}

pub fn active(ctx: &Context) -> bool {
    theme(ctx).is_studio()
}
pub fn combined(ctx: &Context) -> bool {
    active(ctx) && ctx.content_rect().width() >= 1100.
}

pub fn header_color(theme: Theme) -> Color32 {
    match theme {
        Theme::Christmas => rgb(13, 67, 54),
        Theme::Sky => rgb(22, 108, 200),
        Theme::Graphite => rgb(29, 29, 30),
        Theme::Dusk => rgb(255, 253, 255),
        Theme::Cloud => rgb(246, 247, 248),
        Theme::Rose => rgb(251, 231, 236),
        Theme::Sand => rgb(131, 69, 47),
        Theme::Amber => rgb(33, 30, 26),
        Theme::Harbor => rgb(21, 32, 42),
        Theme::Midnight => rgb(14, 14, 16),
        _ => INK,
    }
}

pub fn header_frame(ctx: &Context) -> Frame {
    let theme = theme(ctx);
    if !theme.is_studio() {
        return super::surface_for(ctx, false);
    }
    let padding = if theme.compact() { 5 } else { 9 };
    Frame::NONE
        .fill(header_color(theme))
        .inner_margin(Margin::symmetric(12, padding))
}

pub fn holiday_lights(ui: &Ui) {
    if theme(ui.ctx()) != Theme::Christmas {
        return;
    }
    let gap = ui.available_rect_before_wrap().shrink2(vec2(16., 0.));
    if gap.width() < 90. || gap.height() < 16. {
        return;
    }
    let p = ui.painter_at(gap);
    let n = (gap.width() / 32.).clamp(3., 17.) as usize;
    let width = gap.width().min(n as f32 * 38.);
    let at = |t: f32| {
        gap.center()
            + vec2(
                width * (t - 0.5),
                -8. + 6. * (t * std::f32::consts::PI).sin(),
            )
    };
    let gold = rgb(255, 216, 131);
    p.add(Shape::line(
        (0..=32).map(|i| at(i as f32 / 32.)).collect(),
        Stroke::new(1_f32, rgb(179, 161, 99)),
    ));
    for i in 0..n {
        let a = at((i as f32 + 0.5) / n as f32);
        let b = a + vec2(0., if i % 2 == 0 { 5. } else { 8. });
        p.line_segment([a, b], Stroke::new(1_f32, gold));
        if i % 3 == 1 {
            for j in 0..3 {
                let v = Vec2::angled(j as f32 * std::f32::consts::PI / 3.) * 4.5;
                p.line_segment([b - v, b + v], Stroke::new(1.3_f32, Color32::WHITE));
            }
        } else {
            p.circle_filled(b, 3.8, if i % 3 == 0 { rgb(249, 85, 90) } else { gold });
            p.circle_filled(b - vec2(1., 1.), 1., Color32::WHITE);
        }
    }
}

pub fn menu_style(ui: &mut Ui) {
    let theme = theme(ui.ctx());
    let light = matches!(theme, Theme::Dusk | Theme::Rose | Theme::Cloud);
    let text = if light || theme.is_dark() {
        ui.visuals().text_color()
    } else {
        rgb(246, 248, 253)
    };
    let v = ui.visuals_mut();
    v.override_text_color = Some(text);
    v.weak_text_color = Some(text.gamma_multiply(0.8));
    for (w, alpha) in [
        (&mut v.widgets.inactive, 0),
        (&mut v.widgets.hovered, 28),
        (&mut v.widgets.open, 42),
        (&mut v.widgets.active, 54),
    ] {
        w.weak_bg_fill = if light {
            Color32::from_black_alpha(alpha / 2)
        } else {
            Color32::from_white_alpha(alpha)
        };
        w.bg_fill = w.weak_bg_fill;
        w.bg_stroke = egui::Stroke::NONE;
        w.fg_stroke.color = text;
    }
}

pub(super) fn action_colors(theme: Theme, accent: Color32, toolbar: bool) -> (Color32, Color32) {
    match theme {
        Theme::Christmas if toolbar => (rgb(255, 220, 151), header_color(theme)),
        Theme::Sky if toolbar => (Color32::WHITE, rgb(16, 85, 165)),
        Theme::Mist if toolbar => (rgb(239, 209, 162), INK),
        Theme::Sand if toolbar => (rgb(255, 243, 222), header_color(theme)),
        Theme::Graphite => (GRAPHITE_ACTION, Color32::WHITE),
        _ if theme.is_dark() => (accent, header_color(theme)),
        _ => (accent, Color32::WHITE),
    }
}

pub fn primary_button(ctx: &Context, label: String) -> Button<'static> {
    let (bg, fg) = action_colors(theme(ctx), super::accent_for(ctx), true);
    Button::new(RichText::new(label).color(fg))
        .fill(bg)
        .min_size(vec2(108., if theme(ctx).compact() { 26. } else { 32. }))
}

pub fn character_icon(kind: &str) -> bool {
    matches!(kind, "show" | "hide" | "move" | "portrait" | "character" | "face" | "offset"
        | "shock" | "intro" | "character_profile")
}

pub fn icon(p: &Painter, center: Pos2, kind: &str, c: Color32) {
    let s = Stroke::new(1.45_f32, c);
    let pt = |x, y| center + vec2(x, y);
    let path = |coords: &[(f32, f32)]| {
        p.add(Shape::line(
            coords.iter().map(|&(x, y)| pt(x, y)).collect(),
            s,
        ));
    };
    let box_at = |x, y, w, h| {
        p.rect_stroke(
            Rect::from_min_size(pt(x, y), vec2(w, h)),
            2,
            s,
            StrokeKind::Middle,
        );
    };
    match kind {
        "edit" | "story" => {
            path(&[
                (-7., 6.),
                (-6., 2.),
                (3., -7.),
                (7., -3.),
                (-2., 6.),
                (-7., 6.),
            ]);
            path(&[(1., -5.), (5., -1.)]);
            path(&[(1., 7.), (7., 7.)]);
        }
        "image" | "scene" | "background" | "cg" => {
            box_at(-7., -6., 14., 12.);
            path(&[(-7., 3.), (-3., -1.), (1., 3.), (4., 0.), (7., 3.)]);
            p.circle_filled(pt(2., -3.), 1.3, c);
        }
        "box" => {
            path(&[
                (0., -7.5),
                (6.5, -4.),
                (6.5, 3.5),
                (0., 7.5),
                (-6.5, 3.5),
                (-6.5, -4.),
                (0., -7.5),
            ]);
            path(&[(-6.5, -4.), (0., -0.5), (6.5, -4.)]);
            path(&[(0., -0.5), (0., 7.5)]);
        }
        "game" => {
            path(&[
                (-5., -4.),
                (5., -4.),
                (7., -2.),
                (8., 5.),
                (6., 6.),
                (3., 3.),
                (-3., 3.),
                (-6., 6.),
                (-8., 5.),
                (-7., -2.),
                (-5., -4.),
            ]);
            path(&[(-5., 0.), (-1., 0.)]);
            path(&[(-3., -2.), (-3., 2.)]);
            p.circle_filled(pt(4., -1.), 1.2, c);
        }
        "upload" => {
            path(&[(-7., 1.), (-7., 6.), (7., 6.), (7., 1.)]);
            path(&[(0., 2.), (0., -7.)]);
            path(&[(-4., -3.), (0., -7.), (4., -3.)]);
        }
        kind if character_icon(kind) => {
            p.circle_stroke(pt(0., -4.), 3., s);
            path(&[
                (-6., 7.),
                (-6., 5.),
                (-4., 2.),
                (4., 2.),
                (6., 5.),
                (6., 7.),
            ]);
        }
        "say" | "message" => {
            path(&[
                (-7., -6.),
                (7., -6.),
                (7., 4.),
                (-1., 4.),
                (-5., 7.),
                (-5., 4.),
                (-7., 4.),
                (-7., -6.),
            ]);
            path(&[(-4., -2.), (4., -2.)]);
            path(&[(-4., 1.), (1., 1.)]);
        }
        "check" => path(&[(-6., 0.), (-2., 4.), (6., -5.)]),
        "warn" => {
            p.circle_stroke(center, 7., s);
            path(&[(0., -3.), (0., 0.5)]);
            p.circle_filled(pt(0., 3.5), 0.9, c);
        }
        "wait" => {
            p.circle_stroke(center, 7., s);
            path(&[(0., -4.), (0., 0.), (3., 2.)]);
        }
        "music" | "sound" | "bgm" => {
            path(&[(-4., 4.), (-4., -5.), (6., -7.), (6., 3.)]);
            p.circle_filled(pt(-6., 4.), 2.5, c);
            p.circle_filled(pt(4., 3.), 2.5, c);
        }
        "camera" | "video" => {
            box_at(-8., -5., 11., 10.);
            path(&[(3., -2.), (8., -5.), (8., 5.), (3., 2.)]);
        }
        "play" => {
            p.add(Shape::convex_polygon(
                vec![pt(-4., -6.), pt(6., 0.), pt(-4., 6.)],
                c,
                Stroke::NONE,
            ));
        }
        "list" => {
            for y in [-5., 0., 5.] {
                p.circle_filled(pt(-6., y), 1.3, c);
                path(&[(-2., y), (7., y)]);
            }
        }
        "grid" => {
            for (x, y) in [(-7., -7.), (1., -7.), (-7., 1.), (1., 1.)] {
                box_at(x, y, 5.5, 5.5);
            }
        }
        "monitor" => {
            box_at(-8., -6., 16., 10.);
            path(&[(0., 4.), (0., 7.)]);
            path(&[(-4., 7.), (4., 7.)]);
        }
        "code" => {
            path(&[(-3., -5.), (-8., 0.), (-3., 5.)]);
            path(&[(3., -5.), (8., 0.), (3., 5.)]);
        }
        "graph" | "choice" | "branch" => {
            box_at(-3., -8., 6., 5.);
            path(&[(0., -3.), (0., 0.), (-6., 0.), (-6., 3.)]);
            path(&[(0., 0.), (6., 0.), (6., 3.)]);
            box_at(-8., 3., 4., 4.);
            box_at(4., 3., 4., 4.);
        }
        _ => {
            path(&[
                (0., -8.),
                (2., -2.),
                (7., 0.),
                (2., 2.),
                (0., 8.),
                (-2., 2.),
                (-7., 0.),
                (-2., -2.),
                (0., -8.),
            ]);
        }
    }
}
pub fn tab(ui: &mut Ui, label: String, kind: &str, selected: bool, wide: bool) -> Response {
    let theme = theme(ui.ctx());
    let accent = if theme == Theme::Mist {
        CINNABAR
    } else {
        ui.visuals().hyperlink_color
    };
    let color = if selected {
        accent
    } else {
        ui.visuals().weak_text_color()
    };
    let compact = theme.compact();
    let font = FontId::proportional(14.);
    let text = ui.painter().layout_no_wrap(label.clone(), font, color);
    let (r, response) = ui.allocate_exact_size(
        vec2(
            text.size().x + if wide { 51. } else { 26. },
            if compact { 28. } else { 32. },
        ),
        Sense::click(),
    );
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            &label,
        )
    });
    let k = ui.ctx().animate_bool_with_time(
        response.id.with("tint"),
        response.hovered() || selected,
        0.16,
    );
    ui.painter().rect_filled(
        r,
        if compact { 2 } else { 7 },
        accent.gamma_multiply(k * if compact { 0.13 } else { 0.08 }),
    );
    if wide {
        icon(ui.painter(), r.left_center() + vec2(18., 0.), kind, color);
    }
    let x = r.left() + if wide { 33. } else { 13. };
    ui.painter()
        .galley(pos2(x, r.center().y - text.size().y / 2.), text, color);
    let t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("line"), selected, 0.22);
    if t > 0. {
        ui.painter().rect_filled(
            Rect::from_center_size(
                r.center_bottom() + vec2(0., 1.),
                vec2(t * (r.width() - 18.), 2.5),
            ),
            2,
            accent,
        );
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn badge_size(ui: &Ui) -> Vec2 {
    Vec2::splat(if theme(ui.ctx()).compact() { 20. } else { 28. })
}
pub fn badge(ui: &mut Ui, kind: &str) {
    let (r, _) = ui.allocate_exact_size(badge_size(ui), Sense::hover());
    if !theme(ui.ctx()).compact() {
        ui.painter().rect_filled(r, 7, ui.visuals().faint_bg_color);
    }
    icon(ui.painter(), r.center(), kind, ui.visuals().hyperlink_color);
}
pub fn step(
    ui: &mut Ui,
    label: std::sync::Arc<egui::Galley>,
    height: f32,
    selected: bool,
    kind: &str,
) -> Response {
    let (r, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), selected, label.text())
    });
    let p = ui.painter();
    let k = ui
        .ctx()
        .animate_bool_with_time(response.id.with("selected"), selected, 0.19);
    let hover =
        ui.ctx()
            .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.14);
    let theme = theme(ui.ctx());
    let v = ui.visuals();
    let compact = theme.compact();
    let accent = v.hyperlink_color;
    let color = match kind {
        "scene" | "background" | "cg" => rgb(80, 145, 191),
        "choice" | "branch" => rgb(200, 139, 75),
        "say" | "message" => accent,
        kind if character_icon(kind) => rgb(163, 110, 150),
        _ => v.weak_text_color(),
    };
    let (selected_fill, marker) = match theme {
        _ if theme.is_dark() => (v.selection.bg_fill, accent),
        Theme::Mist => (rgb(49, 60, 83), rgb(239, 209, 162)),
        _ => (accent, Color32::from_white_alpha(200)),
    };
    let base = if compact {
        v.window_fill
    } else {
        v.faint_bg_color
    };
    let fill = if selected {
        selected_fill
    } else {
        base.lerp_to_gamma(v.widgets.hovered.bg_fill, hover)
    };
    p.rect_filled(r, if compact { 2 } else { 8 }, fill);
    p.rect_filled(
        Rect::from_center_size(r.left_center() + vec2(2., 0.), vec2(3., 16. + k * 14.)),
        2,
        if selected { marker } else { color },
    );
    p.with_clip_rect(ui.clip_rect().intersect(r)).galley(
        r.left_center() + vec2(10. + k * 3., -label.size().y / 2.),
        label,
        v.text_color(),
    );
    response
}
pub fn progress(ui: &mut Ui, index: usize, total: usize) -> Option<usize> {
    let (r, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 16.), Sense::click_and_drag());
    let p = ui.painter();
    let a = r.left_center() + vec2(6., 0.);
    let b = r.right_center() - vec2(6., 0.);
    let last = total.saturating_sub(1);
    let target = response
        .interact_pointer_pos()
        .filter(|_| last > 0 && (response.clicked() || response.dragged()))
        .map(|pos| (egui::remap_clamp(pos.x, a.x..=b.x, 0.0..=1.0) * last as f32).round() as usize);
    let fraction = target.unwrap_or(index).min(last) as f32 / last.max(1) as f32;
    let t = ui.ctx().animate_value_with_time(
        ui.id().with("preview-step"),
        fraction,
        if response.dragged() { 0.0 } else { 0.22 },
    );
    let accent = ui.visuals().hyperlink_color;
    let thumb = a.lerp(b, t);
    p.line_segment(
        [a, b],
        Stroke::new(3.0_f32, ui.visuals().window_stroke.color),
    );
    p.line_segment([a, thumb], Stroke::new(3.0_f32, accent));
    if (2..=42).contains(&total) {
        for i in 0..total {
            let pt = a.lerp(b, i as f32 / (total - 1) as f32);
            p.circle_filled(
                pt,
                2.4,
                if pt.x < thumb.x {
                    accent
                } else {
                    ui.visuals().weak_text_color().gamma_multiply(0.58)
                },
            );
        }
    }
    p.circle_filled(thumb, 6., accent);
    p.circle_filled(thumb, 2.5, Color32::WHITE);
    if last > 0 {
        response.on_hover_cursor(CursorIcon::PointingHand);
    }
    target
}
pub(crate) fn tool_tab<T: PartialEq>(
    ui: &mut egui::Ui,
    value: &mut T,
    next: T,
    label: String,
) -> egui::Response {
    let selected = *value == next;
    let mut button = egui::Button::new(label).selected(selected);
    if selected {
        let accent = super::accent_for(ui.ctx());
        button = button
            .stroke(egui::Stroke::new(1.0_f32, accent))
            .fill(ui.visuals().window_fill.lerp_to_gamma(accent, 0.14));
    }
    let mut response = ui.add(button);
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_selected(selected));
    if response.clicked() && !selected {
        *value = next;
        response.mark_changed();
    }
    response
}

pub fn play_button(ctx: &Context, label: String) -> Button<'static> {
    if active(ctx) {
        let (fill, text) = action_colors(theme(ctx), super::accent_for(ctx), false);
        Button::new(RichText::new(label).color(text))
            .fill(fill)
            .min_size(vec2(62., 30.))
    } else {
        Button::new(label)
    }
}

pub fn palette_row(ui: &mut Ui, kind: &str, label: String) -> Response {
    let compact = theme(ui.ctx()).compact();
    let (r, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), if compact { 26. } else { 31. }),
        Sense::click(),
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), &label));
    if ui.is_rect_visible(r) {
        let p = ui.painter();
        let v = ui.visuals();
        let plain = if compact {
            v.window_fill
        } else {
            v.faint_bg_color
        };
        let t = ui
            .ctx()
            .animate_bool_with_time(response.id.with(kind), response.hovered(), 0.16);
        p.rect_filled(r, 6, plain.lerp_to_gamma(v.widgets.hovered.bg_fill, t));
        let x = 9. + t * 3.;
        let icon_color = if v.dark_mode {
            v.weak_text_color().lerp_to_gamma(v.hyperlink_color, t)
        } else {
            v.hyperlink_color
        };
        icon(p, r.left_center() + vec2(x + 6., 0.), kind, icon_color);
        let mut job = egui::text::LayoutJob::simple_singleline(
            label,
            FontId::proportional(13.),
            v.text_color(),
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width((r.width() - x - 25.).max(10.));
        let text = ui.fonts_mut(|fonts| fonts.layout_job(job));
        p.with_clip_rect(r.intersect(ui.clip_rect())).galley(
            r.left_center() + vec2(x + 21., -text.size().y / 2.),
            text.clone(),
            v.text_color(),
        );
        if t > 0. && text.size().x + 56. < r.width() {
            p.text(
                r.right_center() - vec2(12., 0.),
                Align2::CENTER_CENTER,
                "+",
                FontId::proportional(18.),
                v.hyperlink_color.gamma_multiply(t),
            );
        }
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeline_animates_then_settles_and_seeks_without_overflow() {
        let ctx = Context::default();
        super::super::apply_theme(&ctx, Theme::Mist);
        let frame = |time, index, total, events| {
            let mut clicked = None;
            let out = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(500., 100.))),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        clicked = progress(ui, index, total);
                    });
                },
            );
            let thumb = out
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    Shape::Circle(c) if c.fill == INDIGO && c.radius == 6. => Some(c.center),
                    _ => None,
                })
                .unwrap();
            (thumb, clicked)
        };
        let start = frame(0., 0, 9, vec![]).0;
        frame(0.1, 8, 9, vec![]);
        let mid = frame(0.2, 8, 9, vec![]).0;
        let end = frame(0.4, 8, 9, vec![]).0;
        assert!(start.x < mid.x && mid.x < end.x);
        assert_eq!(end, frame(0.6, 8, 9, vec![]).0);
        let press = |pressed| Event::PointerButton {
            pos: start.lerp(end, 0.5),
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let click = || {
            vec![
                Event::PointerMoved(start.lerp(end, 0.5)),
                press(true),
                press(false),
            ]
        };
        assert_eq!(frame(0.7, 8, 9, click()).1, Some(4));
        assert_eq!(frame(0.8, 0, 1, click()).1, None);
        assert_eq!(frame(1.1, 0, 0, click()), (start, None));
    }
}
