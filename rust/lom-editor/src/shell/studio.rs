//! Qinglan chrome. All motion is input driven and stops when settled.
use eframe::egui::{self, *};

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}
pub const JADE: Color32 = rgb(24, 111, 98);
pub const INK: Color32 = rgb(23, 52, 57);
pub const CLOUD: Color32 = rgb(231, 241, 233);
const GOLD: Color32 = rgb(241, 205, 145);

pub fn active(ctx: &Context) -> bool {
    ctx.data(|data| {
        data.get_temp::<bool>(Id::new("qinglan-active"))
            .unwrap_or(false)
    })
}
pub fn combined(ctx: &Context) -> bool {
    active(ctx) && ctx.content_rect().width() >= 1100.
}
pub fn header_frame(ctx: &Context) -> Frame {
    if !active(ctx) {
        return super::surface_for(ctx, false);
    }
    Frame::NONE
        .fill(INK)
        .inner_margin(Margin::symmetric(16, 11))
}
fn landscape(ui: &Ui, rect: Rect) {
    let paint = ui.painter().with_clip_rect(rect);
    let width = rect.width();
    let moon = rect.center() + vec2(25., -5.);
    let mut mesh = Mesh::default();
    // Soft reflected light behind layers of cut ink wash.
    for i in 0..=80 {
        let x = i as f32 / 80.;
        let t = (1. - (x - 0.54).abs() * 2.25).max(0.);
        mesh.colored_vertex(
            pos2(rect.left() + width * x, rect.top()),
            INK.lerp_to_gamma(rgb(61, 102, 102), t),
        );
        mesh.colored_vertex(
            pos2(rect.left() + width * x, rect.bottom()),
            INK.lerp_to_gamma(rgb(149, 181, 157), t),
        );
        if i > 0 {
            let a = i * 2;
            mesh.add_triangle(a - 2, a - 1, a);
            mesh.add_triangle(a - 1, a, a + 1);
        }
    }
    paint.add(Shape::mesh(mesh));
    for r in [34., 26., 20.] {
        paint.circle_filled(moon, r, Color32::from_rgba_unmultiplied(255, 220, 144, 12));
    }
    paint.circle_filled(moon, 13.5, rgb(249, 221, 166));
    for layer in 0..4 {
        let mut hills = Mesh::default();
        let mut outline = Vec::new();
        let n = (width / 2.).ceil() as u32;
        for i in 0..=n {
            let x = width * i as f32 / n as f32;
            let px = x + layer as f32 * 75.;
            let wave = (px * 0.049).sin() * 4.8
                + (px * 0.094).cos() * 2.2
                + (px * 0.27).sin() * 1.2
                + (px * 0.82).sin() * 0.54;
            let side = ((x - width * 0.55).abs() / 110.).min(1.);
            let depth = (width * 0.5 - (x - width * 0.5).abs()).min(70.) / 70.;
            let y = rect.top() + rect.height() * (0.60 + 0.118 * layer as f32)
                - side * (14. + (px * 0.034).sin() * 8.)
                + wave;
            let pt = pos2(rect.left() + x, y);
            outline.push(pt);
            let color = [
                rgb(102, 144, 134),
                rgb(66, 114, 109),
                rgb(40, 81, 82),
                rgb(18, 47, 52),
            ][layer];
            hills.colored_vertex(pt, INK.lerp_to_gamma(color, depth));
            hills.colored_vertex(
                pos2(pt.x, rect.bottom() + 1.),
                INK.lerp_to_gamma(color, depth * 0.62),
            );
            if i > 0 {
                let a = i * 2;
                hills.add_triangle(a - 2, a - 1, a);
                hills.add_triangle(a - 1, a, a + 1);
            }
        }
        paint.add(Shape::mesh(hills));
        if layer == 2 {
            paint.add(Shape::line(
                outline,
                Stroke::new(0.7_f32, Color32::from_rgba_unmultiplied(204, 184, 126, 115)),
            ));
        }
    }
    let hover = ui.rect_contains_pointer(rect);
    let fly = ui
        .ctx()
        .animate_bool_with_time(ui.id().with("flock"), hover, 0.65);
    for (dx, dy, s) in [
        (-52., -3., 1.),
        (-63., -9., 0.58),
        (-78., -5., 0.75),
        (-36., -10., 0.6),
    ] {
        let p = moon + vec2(dx + fly * 10. * s, dy - fly * 4.);
        let wing = 3.3 + 1.5 * (fly * std::f32::consts::TAU).sin();
        paint.add(Shape::line(
            vec![
                p + vec2(-6., -wing) * s,
                p + vec2(-2., -2.) * s,
                p,
                p + vec2(2., -wing) * s,
                p + vec2(5., -wing - 0.6) * s,
            ],
            Stroke::new(1.1_f32, INK),
        ));
    }
    for (x, y, w) in [
        (1., -5., 22.),
        (10., -2., 35.),
        (-22., 7., 24.),
        (-40., 9., 29.),
    ] {
        paint.line_segment(
            [moon + vec2(x, y), moon + vec2(x + w, y)],
            Stroke::new(0.8_f32, GOLD.gamma_multiply(0.72)),
        );
    }
}
pub fn brand(ui: &mut Ui) {
    let area = ui.max_rect();
    let width = area.width();
    if width > 1140. && matches!(crate::i18n::locale(), "chs" | "cht") {
        let rect = Rect::from_min_max(
            pos2(area.left() + 536., area.top() - 11.),
            pos2(area.right() - 502., area.top() + 45.),
        );
        if rect.width() > 100. {
            landscape(ui, rect);
        }
    }
    if width < 1024. {
        return;
    }
    let (rect, _) = ui.allocate_exact_size(vec2(195., 34.), Sense::hover());
    let p = ui.painter();
    let mark = Rect::from_min_size(rect.min, Vec2::splat(34.));
    p.rect_filled(mark, 7, rgb(192, 73, 50));
    p.rect_stroke(
        mark.shrink(3.),
        5,
        Stroke::new(1.0_f32, rgb(251, 189, 141)),
        StrokeKind::Inside,
    );
    let font = if ui
        .ctx()
        .data(|d| d.get_temp::<bool>(Id::new("preview-kai")).unwrap_or(false))
    {
        FontFamily::Name("preview-kai".into())
    } else {
        FontFamily::Proportional
    };
    p.text(
        mark.center(),
        Align2::CENTER_CENTER,
        "侠",
        FontId::new(24., font.clone()),
        Color32::WHITE,
    );
    p.text(
        rect.left_center() + vec2(45., 0.),
        Align2::LEFT_CENTER,
        "活侠传",
        FontId::new(24., font),
        rgb(255, 247, 222),
    );
    p.vline(
        rect.left() + 126.,
        rect.top() + 9.0..=rect.bottom() - 9.,
        Stroke::new(1.0_f32, GOLD.gamma_multiply(0.52)),
    );
    p.text(
        rect.left_center() + vec2(137., 0.),
        Align2::LEFT_CENTER,
        "MODKIT",
        FontId::proportional(13.),
        GOLD,
    );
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
        "show" | "hide" | "move" | "portrait" | "character" => {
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
    let color = if selected { JADE } else { rgb(81, 101, 100) };
    let font = FontId::proportional(14.);
    let text = ui.painter().layout_no_wrap(label.clone(), font, color);
    let (r, response) = ui.allocate_exact_size(
        vec2(text.size().x + if wide { 51. } else { 26. }, 32.),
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
    ui.painter()
        .rect_filled(r, 7, JADE.gamma_multiply(k * 0.08));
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
            JADE,
        );
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn badge(ui: &mut Ui, kind: &str) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(30.), Sense::hover());
    ui.painter().rect_filled(r, 8, rgb(220, 239, 230));
    icon(ui.painter(), r.center(), kind, JADE);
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
    let c = match kind {
        "scene" | "background" | "cg" => rgb(55, 113, 155),
        "choice" | "branch" => rgb(173, 104, 38),
        "say" | "message" => JADE,
        "show" | "hide" | "move" => rgb(134, 86, 120),
        _ => rgb(89, 128, 129),
    };
    let fill = if selected {
        JADE.lerp_to_gamma(rgb(22, 91, 82), k)
    } else {
        rgb(247, 249, 246).lerp_to_gamma(rgb(227, 242, 234), hover)
    };
    p.rect_filled(r, 8, fill);
    p.rect_filled(
        Rect::from_center_size(r.left_center() + vec2(2., 0.), vec2(3., 16. + k * 14.)),
        2,
        if selected { GOLD } else { c },
    );
    p.with_clip_rect(ui.clip_rect().intersect(r)).galley(
        r.left_center() + vec2(10. + k * 3., -label.size().y / 2.),
        label,
        INK,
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
    let thumb = a.lerp(b, t);
    p.line_segment([a, b], Stroke::new(3.0_f32, rgb(218, 230, 223)));
    p.line_segment([a, thumb], Stroke::new(3.0_f32, JADE));
    if (2..=42).contains(&total) {
        for i in 0..total {
            let pt = a.lerp(b, i as f32 / (total - 1) as f32);
            p.circle_filled(
                pt,
                2.4,
                if pt.x < thumb.x {
                    JADE
                } else {
                    rgb(174, 199, 187)
                },
            );
        }
    }
    p.circle_filled(thumb, 6., JADE);
    p.circle_filled(thumb, 2.5, Color32::WHITE);
    if last > 0 {
        response.on_hover_cursor(CursorIcon::PointingHand);
    }
    target
}
pub fn play_button(ctx: &Context, label: String) -> Button<'static> {
    if active(ctx) {
        Button::new(RichText::new(label).color(Color32::WHITE))
            .fill(JADE)
            .min_size(vec2(62., 30.))
    } else {
        Button::new(label)
    }
}

/// Tapered brush strokes in the inspector's spare header space.
pub fn bamboo(ui: &Ui) {
    if ui.available_width() < 405. {
        return;
    }
    let area = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 34.));
    let p = ui
        .painter()
        .with_clip_rect(area.expand(6.).intersect(ui.clip_rect()));
    let end = area.right_top() + vec2(5., -5.);
    let tint = |a| Color32::from_rgba_unmultiplied(31, 107, 85, a);
    for (i, (x, y)) in [
        (0., 0.),
        (-14., 7.),
        (-27., 11.),
        (-51., 13.),
        (-70., 22.),
        (-99., 25.),
        (-116., 31.),
    ]
    .into_iter()
    .enumerate()
    {
        let start = end + vec2(x, y);
        let v = if i % 2 == 0 {
            vec2(-21., 13.)
        } else {
            vec2(-23., -2.)
        };
        p.line_segment([start, start + v], Stroke::new(1.0_f32, tint(64)));
    }
    p.add(Shape::line(
        vec![
            end,
            end + vec2(-47., 13.),
            end + vec2(-75., 23.),
            end + vec2(-104., 26.),
            end + vec2(-126., 36.),
        ],
        Stroke::new(1.4_f32, tint(73)),
    ));
    for (x, y, dx, dy, w) in [
        (-1., 2., -9., 31., 4.),
        (-12., 5., -19., 24., 3.),
        (-24., 9., -26., -12., 3.),
        (-27., 10., -20., -1., 2.),
        (-39., 12., -26., -8., 3.),
        (-38., 13., -10., 24., 3.),
        (-36., 13., -2., 29., 3.5),
        (-53., 16., -23., 12., 3.),
        (-52., 15., -10., 28., 4.),
        (-68., 22., -26., -10., 3.),
        (-72., 22., -27., 0., 2.),
        (-94., 25., -21., -9., 2.),
        (-97., 25., -28., -2., 2.),
        (-100., 25., -12., 21., 3.),
        (-111., 30., -26., 10., 2.),
    ] {
        let a = end + vec2(x, y);
        let v = vec2(dx, dy);
        let n = v.normalized().rot90() * w;
        p.add(Shape::convex_polygon(
            vec![
                a,
                a + v * 0.38 + n,
                a + v * 0.7 + n * 0.8,
                a + v,
                a + v * 0.47 - n * 0.55,
            ],
            tint(68),
            Stroke::NONE,
        ));
    }
}

pub fn palette_row(ui: &mut Ui, kind: &str, label: String) -> Response {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 31.), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), &label));
    if ui.is_rect_visible(r) {
        let p = ui.painter();
        let t = ui
            .ctx()
            .animate_bool_with_time(response.id.with(kind), response.hovered(), 0.16);
        p.rect_filled(
            r,
            6,
            rgb(243, 247, 245).lerp_to_gamma(rgb(212, 235, 225), t),
        );
        let x = 9. + t * 3.;
        icon(p, r.left_center() + vec2(x + 6., 0.), kind, JADE);
        let mut job =
            egui::text::LayoutJob::simple_singleline(label, FontId::proportional(13.), INK);
        job.wrap = egui::text::TextWrapping::truncate_at_width((r.width() - x - 25.).max(10.));
        let text = ui.fonts_mut(|fonts| fonts.layout_job(job));
        p.with_clip_rect(r.intersect(ui.clip_rect())).galley(
            r.left_center() + vec2(x + 21., -text.size().y / 2.),
            text.clone(),
            INK,
        );
        if t > 0. && text.size().x + 56. < r.width() {
            p.text(
                r.right_center() - vec2(12., 0.),
                Align2::CENTER_CENTER,
                "+",
                FontId::proportional(18.),
                JADE.gamma_multiply(t),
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
                    Shape::Circle(c) if c.fill == JADE && c.radius == 6. => Some(c.center),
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
