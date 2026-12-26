use super::*;
use egui::{pos2, vec2, Align2, FontId, Rect, Sense, Stroke};

const GUTTER: f32 = 66.;
const ROW: f32 = 23.;
const BAR: f32 = 20.;
const HEAD: f32 = 24.;
const MIN_BAR: f32 = 28.;

#[derive(Default)]
pub(super) struct Cursor {
    pub selected: Option<usize>,
    pub edit: Option<Edit>,
    pub dragging: bool,
    #[cfg(test)]
    pub boxes: Vec<(usize, Handle, Rect)>,
}
pub(super) struct Window {
    pub offset: f64,
    pub span: f64,
    pub snap: bool,
    pub show_empty: bool,
}
impl Default for Window {
    fn default() -> Self {
        Self {
            offset: 0.,
            span: 14.,
            snap: true,
            show_empty: false,
        }
    }
}
impl Window {
    pub fn reveal(&mut self, time: f64, extent: f64) {
        self.offset = (time - self.span * 0.25).clamp(0., (extent - self.span + 0.25).max(0.));
    }
    pub fn headers(&mut self, ui: &mut egui::Ui, m: &Model) {
        let max = (m.extent - self.span + 0.25).max(0.);
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("‹")
                .on_hover_text(key_ref("media_lab.previous"))
                .clicked()
            {
                self.offset -= self.span * 0.8;
            }
            if ui
                .button("›")
                .on_hover_text(key_ref("media_lab.next"))
                .clicked()
            {
                self.offset += self.span * 0.8;
            }
            if ui.button(key_ref("media_lab.current_step")).clicked() {
                self.reveal(m.selected_time(), m.extent);
            }
            ui.label(key_ref("media_lab.span"));
            let old = self.span;
            if ui
                .add(
                    egui::Slider::new(&mut self.span, 2.0..=120.)
                        .logarithmic(true)
                        .suffix(" s")
                        .fixed_decimals(1),
                )
                .changed()
            {
                self.offset += (old - self.span) * 0.5;
            }
            ui.checkbox(&mut self.snap, key_ref("media_lab.snap"));
            if m.used.contains(&false) {
                ui.checkbox(&mut self.show_empty, key_ref("media_lab.empty_lanes"));
            }
        });
        self.offset = self.offset.clamp(0., max);
        if max > 0. {
            ui.horizontal(|ui| {
                ui.spacing_mut().slider_width = (ui.available_width() - 190.).max(130.);
                ui.label(key_ref("media_lab.origin"));
                ui.add(
                    egui::Slider::new(&mut self.offset, 0.0..=max)
                        .suffix(" s")
                        .fixed_decimals(2),
                );
            });
        }
    }
}

struct Area {
    index: usize,
    x: f32,
    end: f32,
    row: usize,
}
struct LaneArea {
    lane: Lane,
    top: f32,
    bottom: f32,
    bars: Vec<Area>,
}

fn pack(model: &Model, view: &Window, width: f32) -> (f32, f32, Vec<LaneArea>) {
    let scale = ((width - GUTTER - 9.) / view.span as f32).max(0.1);
    let mut y = HEAD;
    let mut layout = Vec::new();
    let mut by_lane: [Vec<_>; 6] = Default::default();
    for (index, c) in model.visible(view.offset, view.offset + view.span) {
        by_lane[c.lane as usize].push((index, c));
    }
    for (lane, items) in LANES.into_iter().zip(by_lane) {
        if !view.show_empty && !model.used[lane as usize] {
            continue;
        }
        let mut bars = Vec::with_capacity(items.len());
        let mut occupied = BTreeSet::new();
        let mut count = 0;
        for (index, c) in items {
            let x = (GUTTER + (c.start - view.offset) as f32 * scale)
                .clamp(GUTTER, width - MIN_BAR - 3.);
            let end =
                (GUTTER + (c.end - view.offset) as f32 * scale).clamp(x + MIN_BAR, width - 2.);
            let row = if occupied
                .first()
                .is_some_and(|&(edge, _)| edge <= x.ceil() as i32)
            {
                occupied.pop_first().map(|(_, row)| row).unwrap_or_default()
            } else {
                let id = count;
                count += 1;
                id
            };
            occupied.insert((end.ceil() as i32, row));
            bars.push(Area { index, x, end, row });
        }
        let next = y + count.max(1) as f32 * ROW + 3.;
        layout.push(LaneArea {
            lane,
            top: y,
            bottom: next,
            bars,
        });
        y = next;
    }
    (scale, y, layout)
}

fn text(c: &Clip, s: &Value) -> String {
    let id = field(&s["nodes"][c.index], "id");
    let a = c.start;
    let b = c.end;
    let mut note = format!(
        "#{} · {id}\n{}\n{a:.3} → {b:.3} s   ({:.3} s)",
        c.index + 1,
        c.label,
        b - a
    );
    if c.unknown {
        note.push_str(&format!("\n{}", key_ref("media_lab.unknown_duration")));
    }
    if c.persists {
        note.push_str(&format!("\n{}", key_ref("media_lab.persistent")));
    }
    if c.hold > 0. {
        note.push_str(&format!("\n{} · {:.3}s", key_ref("media_lab.hold"), c.hold));
    }
    note
}

struct Interaction<'a> {
    story: &'a Value,
    model: &'a Model,
    snap: bool,
    scale: f32,
}

fn hit(
    ui: &mut egui::Ui,
    cursor: &mut Cursor,
    track: &Interaction<'_>,
    bar: Rect,
    index: usize,
    handle: Handle,
) -> Option<Edit> {
    let clip = &track.model.clips[index];
    let edit = Edit::new(track.story, track.model, index, handle);
    let response = ui.interact(
        bar,
        ui.id().with(("cue", index, handle as u8)),
        if edit.is_some() {
            Sense::click_and_drag()
        } else {
            Sense::click()
        },
    );
    #[cfg(test)]
    cursor.boxes.push((index, handle, bar));
    if response.clicked() {
        cursor.selected = Some(index);
        cursor.edit = edit;
    }
    if let Some(mut e) = edit {
        if response.drag_started() {
            cursor.selected = Some(index);
            cursor.dragging = true;
        }
        if response.dragged() {
            e.adjust(
                response.total_drag_delta().unwrap_or_default().x as f64 / track.scale as f64,
                track.snap,
            );
            cursor.edit = Some(e);
        }
        if response.drag_stopped() && cursor.dragging {
            cursor.dragging = false;
            return cursor
                .edit
                .filter(|old| old.clip == index && old.handle == handle && old.changed());
        }
        response
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
            .on_hover_ui(|ui| {
                ui.label(text(clip, track.story));
                ui.strong(format!(
                    "{} · {}",
                    key_ref("media_lab.drag"),
                    e.label(track.story)
                ));
            });
    } else {
        response.on_hover_ui(|ui| {
            ui.label(text(clip, track.story));
        });
    }
    None
}

pub(super) fn draw(
    ui: &mut egui::Ui,
    m: &Model,
    s: &Value,
    view: &Window,
    cursor: &mut Cursor,
) -> Option<Edit> {
    let width = (ui.available_width() - 4.).max(240.);
    let (scale, height, layout) = pack(m, view, width);
    let track = Interaction {
        story: s,
        model: m,
        snap: view.snap,
        scale,
    };
    let (area, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let painter = ui.painter_at(area);
    let top = area.min;
    let clip_rect = ui.clip_rect().intersect(area);
    let faint = ui.visuals().widgets.noninteractive.bg_stroke.color;
    let ink = ui.visuals().text_color();
    let minor = ui.visuals().weak_text_color();
    #[cfg(test)]
    cursor.boxes.clear();
    painter.rect_filled(area, 6., ui.visuals().extreme_bg_color);
    for lane in &layout {
        let y = top.y + lane.top;
        painter.hline(area.x_range(), y, Stroke::new(1.0_f32, faint));
        painter.text(
            pos2(top.x + 8., y + 13.),
            Align2::LEFT_CENTER,
            lane.lane.label(),
            FontId::proportional(13.),
            ink,
        );
    }
    let tick = [0.1, 0.2, 0.5, 1., 2., 5., 10., 20., 30., 60.]
        .into_iter()
        .find(|n| *n * scale as f64 >= 48.)
        .unwrap_or(120.);
    let mut time = (view.offset / tick).ceil() * tick;
    while time <= view.offset + view.span {
        let x = top.x + GUTTER + (time - view.offset) as f32 * scale;
        painter.vline(x, area.y_range(), Stroke::new(0.8_f32, faint));
        let tick_label = format!("{time:.1}");
        if x + 8. + tick_label.len() as f32 * 7. <= area.right() {
            painter.text(
                pos2(x + 4., top.y + 12.),
                Align2::LEFT_CENTER,
                tick_label,
                FontId::monospace(11.),
                minor,
            );
        }
        time += tick;
    }
    painter.text(
        top + vec2(8., 13.),
        Align2::LEFT_CENTER,
        "s",
        FontId::monospace(12.),
        minor,
    );
    let mut result = None;
    for lane in layout {
        if top.y + lane.bottom < clip_rect.top() || top.y + lane.top > clip_rect.bottom() {
            continue;
        }
        for b in lane.bars {
            let y = top.y + lane.top + 3. + b.row as f32 * ROW;
            if y + BAR < clip_rect.top() || y > clip_rect.bottom() {
                continue;
            }
            let bar = Rect::from_min_max(pos2(top.x + b.x, y), pos2(top.x + b.end, y + BAR));
            let c = &m.clips[b.index];
            let selected = cursor.selected == Some(b.index);
            painter.rect_filled(bar, 4., c.lane.color());
            if selected || c.index == m.route.selected {
                painter.rect_stroke(
                    bar,
                    4.,
                    Stroke::new(
                        if selected { 2.0_f32 } else { 1.0_f32 },
                        if selected {
                            Color32::WHITE
                        } else {
                            Color32::from_rgb(245, 195, 96)
                        },
                    ),
                    egui::StrokeKind::Inside,
                );
            }
            let edge =
                Edit::new(s, m, b.index, Handle::End).is_some() && c.end <= view.offset + view.span;
            let mut body = bar;
            if edge {
                body.max.x -= 10.;
            }
            if body.width() >= 45. {
                let mut job = egui::text::LayoutJob::simple_singleline(
                    c.label.replace('\n', " "),
                    FontId::proportional(12.),
                    Color32::WHITE,
                );
                job.wrap = egui::text::TextWrapping::truncate_at_width(body.width() - 10.);
                let galley = painter.layout_job(job);
                painter.galley(
                    body.left_center() + vec2(4., -galley.size().y * 0.5),
                    galley,
                    Color32::WHITE,
                );
            } else {
                let number = format!("#{}", c.index + 1);
                let mark = if c.unknown {
                    "?"
                } else if number.len() as f32 * 6.6 + 4. <= body.width() {
                    &number
                } else {
                    "·"
                };
                painter.text(
                    body.center(),
                    Align2::CENTER_CENTER,
                    mark,
                    FontId::monospace(11.),
                    Color32::WHITE,
                );
            }
            if let Some(edit) = hit(ui, cursor, &track, body, b.index, Handle::Start) {
                result = Some(edit);
            }
            if edge {
                let rect = Rect::from_min_max(bar.min + vec2(body.width(), 0.), bar.max);
                painter.vline(
                    rect.center().x,
                    rect.shrink(4.).y_range(),
                    Stroke::new(2.0_f32, Color32::WHITE),
                );
                if let Some(edit) = hit(ui, cursor, &track, rect, b.index, Handle::End) {
                    result = Some(edit);
                }
            }
            if let Some(edit) = cursor.edit.filter(|e| e.clip == b.index && e.changed()) {
                let dx = (edit.value - edit.original) as f32 * scale;
                let x = if edit.handle == Handle::Start {
                    bar.left()
                } else {
                    bar.right()
                };
                painter.vline(
                    (x + dx).clamp(top.x + GUTTER, area.right()),
                    bar.expand(4.).y_range(),
                    Stroke::new(2.0_f32, Color32::YELLOW),
                );
            }
        }
    }
    if cursor.dragging
        && ui.input(|i| !i.pointer.primary_down() || i.key_pressed(egui::Key::Escape))
    {
        cursor.dragging = false;
        cursor.edit = None;
    }
    result
}
pub(super) fn describe(c: &Clip, s: &Value) -> String {
    text(c, s)
}
