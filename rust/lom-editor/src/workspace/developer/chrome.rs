//! Shared visual hierarchy for the developer dock and project assets.
//! Derive every surface and action from the active editor theme.
use crate::shell;
use eframe::egui::{self, *};

pub(crate) fn accent(ui: &Ui) -> Color32 {
    ui.visuals().widgets.active.bg_stroke.color
}
pub(crate) fn border(ui: &Ui) -> Stroke {
    let color = ui.visuals().widgets.noninteractive.bg_stroke.color;
    Stroke::new(
        1.0_f32,
        if color == Color32::TRANSPARENT {
            ui.visuals().window_stroke.color
        } else {
            color
        },
    )
}
pub(crate) fn canvas(ui: &Ui) -> Color32 {
    let v = ui.visuals();
    let panel = if v.panel_fill == Color32::TRANSPARENT {
        v.faint_bg_color
    } else {
        v.panel_fill
    };
    v.window_fill.lerp_to_gamma(panel, 0.44)
}
pub(crate) fn surface(ui: &Ui) -> Frame {
    Frame::NONE
        .fill(ui.visuals().window_fill)
        .stroke(border(ui))
        .corner_radius(8)
        .inner_margin(Margin::same(12))
}
pub(crate) fn pane<R>(ui: &mut Ui, body: impl FnOnce(&mut Ui) -> R) -> R {
    surface(ui)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.;
            // egui columns justify every child by default. Keep full-width
            // frames, but size the controls inside to their content.
            if ui.layout().horizontal_justify() {
                ui.vertical(body).inner
            } else {
                body(ui)
            }
        })
        .inner
}
pub(crate) fn title(ui: &mut Ui, label: impl Into<String>) -> Response {
    let size = ui.text_style_height(&TextStyle::Body).clamp(14., 22.);
    ui.label(RichText::new(label.into()).strong().size(size))
}
pub(crate) fn note(ui: &mut Ui, label: impl Into<String>) -> Response {
    ui.add(Label::new(RichText::new(label.into()).weak()).wrap())
}
pub(crate) fn primary(ui: &Ui, label: impl Into<String>) -> Button<'static> {
    let fill = accent(ui);
    let ink = if fill.intensity() > 0.60 {
        shell::studio::INK
    } else {
        Color32::WHITE
    };
    Button::new(RichText::new(label.into()).color(ink).strong())
        .fill(fill)
        .stroke(Stroke::NONE)
        .corner_radius(6)
        .min_size(vec2(92., ui.spacing().interact_size.y.max(30.)))
}
pub(crate) fn tabs<T: Copy + PartialEq>(
    ui: &mut Ui,
    current: &mut T,
    entries: &[(T, String)],
) -> bool {
    let before = *current;
    let color = accent(ui);
    let line = border(ui);
    let mut marks = Vec::new();
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(6., 2.);
        ui.spacing_mut().button_padding = vec2(10., 5.);
        ui.horizontal_wrapped(|ui| {
            for (page, label) in entries {
                let selected = *page == *current;
                let text = RichText::new(label).color(if selected {
                    color
                } else {
                    ui.visuals().text_color()
                });
                let r = ui.add(
                    Button::new(if selected { text.strong() } else { text })
                        .frame_when_inactive(false)
                        .min_size(vec2(0., 31.)),
                );
                if selected {
                    marks.push(r.rect);
                }
                if r.clicked() {
                    *current = *page;
                }
            }
        });
        let bounds = ui.max_rect();
        let y = ui.min_rect().bottom() + 1.;
        ui.painter().hline(bounds.x_range(), y, line);
        for rect in marks {
            let inner = rect.shrink2(vec2(7., 0.));
            ui.painter().hline(
                inner.x_range(),
                rect.bottom() + 0.5,
                Stroke::new(2.5_f32, color),
            );
        }
        ui.add_space(6.);
    });
    before != *current
}

// The width belongs to the form, not the screen. Allow narrow panels to wrap.
pub(crate) fn limit<R>(ui: &mut Ui, max: f32, body: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.set_max_width(ui.available_width().min(max));
        body(ui)
    })
    .inner
}

pub(crate) fn tune(ui: &mut egui::Ui) {
    let spacing = ui.spacing_mut();
    spacing.item_spacing = vec2(9., 8.);
    spacing.button_padding = vec2(10., 5.);
    spacing.interact_size.y = spacing.interact_size.y.max(27.);
}

pub(crate) fn nav_row(
    ui: &mut Ui,
    name: &str,
    tag: &str,
    icon: &str,
    selected: bool,
    height: f32,
) -> Response {
    let width = ui.available_width().max(16.);
    let (r, res) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    res.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            if tag.is_empty() {
                name.to_owned()
            } else {
                format!("{name} {tag}")
            },
        )
    });
    if !ui.is_rect_visible(r) {
        return res;
    }
    let v = ui.visuals();
    let p = ui.painter_at(r);
    let active = accent(ui);
    let main = if selected {
        v.selection.stroke.color
    } else {
        v.text_color()
    };
    let soft = if selected {
        active
    } else {
        v.weak_text_color()
    };
    if selected || res.hovered() || res.has_focus() {
        p.rect_filled(
            r,
            6,
            if selected {
                v.selection.bg_fill
            } else {
                v.widgets.hovered.weak_bg_fill
            },
        );
    }
    if selected {
        p.rect_filled(
            Rect::from_min_size(r.min + vec2(0., 6.), vec2(3., height - 12.)),
            2,
            active,
        );
    }
    if res.has_focus() {
        p.rect_stroke(r, 6, Stroke::new(1.0_f32, active), StrokeKind::Inside);
    }
    shell::studio::icon(&p, r.left_center() + vec2(20., 0.), icon, soft);
    if width > 68. {
        let mut available = width - 48.;
        if !tag.is_empty() {
            let label = p.layout_no_wrap(tag.into(), TextStyle::Small.resolve(ui.style()), soft);
            if label.size().x + 44. < available {
                available -= label.size().x + 13.;
                p.galley(
                    r.right_center() - vec2(label.size().x + 11., label.size().y * 0.5),
                    label,
                    soft,
                );
            }
        }
        let mut job = text::LayoutJob::simple_singleline(
            name.into(),
            TextStyle::Body.resolve(ui.style()),
            main,
        );
        job.wrap = epaint::text::TextWrapping::truncate_at_width(available);
        let name = p.layout_job(job);
        p.galley(
            r.left_center() + vec2(37., -name.size().y * 0.5),
            name,
            main,
        );
    }
    res.on_hover_cursor(CursorIcon::PointingHand)
}

pub(crate) fn column<R>(ui: &mut Ui, width: f32, body: impl FnOnce(&mut Ui) -> R) -> R {
    ui.allocate_ui_with_layout(vec2(width, 0.), Layout::top_down(Align::Min), |ui| {
        ui.set_width(width);
        body(ui)
    })
    .inner
}
pub(crate) fn centered<R>(ui: &mut Ui, max: f32, body: impl FnOnce(&mut Ui) -> R) -> R {
    let width = ui.available_width();
    let usable = width.min(max);
    ui.horizontal_top(|ui| {
        if width > usable {
            ui.add_space((width - usable) * 0.5);
        }
        column(ui, usable, body)
    })
    .inner
}
