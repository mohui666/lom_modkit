use super::{resource_matches, Catalog, SearchCombo, Value};
use crate::i18n::{key, message, tr};
use eframe::egui::{self, Ui};

#[derive(Clone, Default, Debug, PartialEq, Eq)]
struct CardState {
    initialized: bool,
    expanded: Option<usize>,
    observed: Option<usize>,
}

impl CardState {
    fn sync(&mut self, count: usize, requested: Option<usize>) -> Option<usize> {
        let requested = requested.filter(|index| *index < count);
        self.expanded = self.expanded.filter(|index| *index < count);
        if !self.initialized {
            self.initialized = true;
            self.expanded = requested.or((count > 0).then_some(0));
            self.observed = requested;
            None
        } else if requested != self.observed {
            self.observed = requested;
            if let Some(index) = requested {
                self.expanded = Some(index);
            }
            requested
        } else {
            None
        }
    }

    fn choose(&mut self, index: usize) {
        self.expanded = Some(index);
        self.observed = Some(index);
    }

    fn remove(&mut self, index: usize, count: usize) {
        let remap = |selected: Option<usize>| {
            selected.and_then(|selected| {
                if selected == index {
                    (count > 0).then_some(index.min(count.saturating_sub(1)))
                } else {
                    Some(selected - usize::from(selected > index))
                }
            })
        };
        self.expanded = remap(self.expanded);
        self.observed = remap(self.observed);
    }

    fn swap(&mut self, a: usize, b: usize) {
        let remap = |selected: Option<usize>| {
            selected.map(|index| match index {
                index if index == a => b,
                index if index == b => a,
                index => index,
            })
        };
        self.expanded = remap(self.expanded);
        self.observed = remap(self.observed);
    }
}

fn select_preview(ctx: &egui::Context, parent: &str, index: Option<usize>) {
    let id = egui::Id::new("preview-character-action");
    ctx.data_mut(|data| {
        if let Some(index) = index {
            data.insert_temp(id, (parent.to_owned(), index));
        } else {
            data.remove::<(String, usize)>(id);
        }
    });
}

/// A click is also a request to reveal the card when this action was already selected.
pub(crate) fn reveal_parallel_action(ctx: &egui::Context, parent: &str, index: usize) {
    select_preview(ctx, parent, Some(index));
    ctx.data_mut(|data| {
        data.insert_temp(
            egui::Id::new("reveal-parallel-action"),
            (parent.to_owned(), index),
        );
    });
    ctx.request_repaint();
}

fn seconds(duration: f64) -> String {
    format!("{duration:.2}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

fn timing_label(duration: f64) -> String {
    if duration > 0.0 {
        message("editor.parallel.seconds", &[("seconds", seconds(duration))])
    } else {
        key("editor.parallel.started")
    }
}

fn title(
    catalog: &Catalog,
    characters: &[(String, String)],
    action: &Value,
    index: usize,
    duration: f64,
) -> String {
    let kind = action["type"].as_str().unwrap_or("");
    let character = action["character"].as_str().unwrap_or("");
    let target = if character.is_empty() {
        ["image", "name", "slot"]
            .into_iter()
            .find_map(|key| action[key].as_str().filter(|value| !value.is_empty()))
            .unwrap_or("")
            .to_owned()
    } else {
        characters
            .iter()
            .find_map(|(id, name)| (id == character).then(|| name.clone()))
            .unwrap_or_else(|| character.to_owned())
    };
    let target = if target.is_empty() {
        String::new()
    } else {
        format!("{} · ", target)
    };
    let title = format!(
        "{} · {}{} · {}",
        index + 1,
        target,
        catalog.label(kind),
        timing_label(duration)
    );
    let delay = lom_core::parallel::start_delay(action);
    if delay > 0.0 {
        format!("{title} · {} {}s", tr("延迟"), seconds(delay))
    } else {
        title
    }
}

fn card_frame(ui: &Ui, selected: bool) -> egui::Frame {
    let visuals = ui.visuals();
    egui::Frame::new()
        .fill(if selected {
            visuals.selection.bg_fill
        } else {
            visuals.window_fill
        })
        .stroke(egui::Stroke::new(
            if selected { 3.0_f32 } else { 2.0_f32 },
            if selected {
                visuals.widgets.active.bg_stroke.color
            } else {
                visuals.text_color().gamma_multiply(0.85)
            },
        ))
        .corner_radius(8)
        .inner_margin(12)
}

fn delay_editor(ui: &mut Ui, action: &mut Value) -> bool {
    let mut delay = action["start_delay"].as_f64().unwrap_or(0.0);
    let changed = ui
        .horizontal(|ui| {
            let label = ui.label(tr("开始延迟（秒）"));
            ui.add(
                egui::DragValue::new(&mut delay)
                    .speed(0.05)
                    .range(0.0..=f64::MAX)
                    .clamp_existing_to_range(false)
                    .suffix(" s"),
            )
            .labelled_by(label.id)
            .changed()
        })
        .inner;
    if changed {
        action["start_delay"] = serde_json::json!(delay.max(0.0));
    }
    changed
}

// The display order is independent of the action start time. Only mouse
// release commits an edit, so an entire drag is one undo operation.
use serde_json::json;
#[derive(Clone)]
struct Drag {
    original: Value,
    start: f32,
    resize: bool,
    index: usize,
}
struct CardDrop(egui::Id, usize);

fn move_card(actions: &mut Vec<Value>, from: usize, boundary: usize) -> Option<usize> {
    if from >= actions.len() || boundary > actions.len() {
        return None;
    }
    let to = boundary - usize::from(boundary > from);
    if to == from {
        return None;
    }
    let action = actions.remove(from);
    actions.insert(to, action);
    Some(to)
}
fn copy_card(actions: &mut Vec<Value>, index: usize) -> bool {
    if index >= actions.len() || actions.len() >= lom_core::parallel::MAX_ACTIONS {
        return false;
    }
    actions.insert(index + 1, actions[index].clone());
    true
}
fn track_name(action: &Value, people: &[(String, String)]) -> (u8, String) {
    if let Some(cid) = action["character"].as_str().filter(|s| !s.is_empty()) {
        return (
            0,
            people
                .iter()
                .find(|(id, _)| id == cid)
                .map(|p| p.1.clone())
                .unwrap_or_else(|| cid.to_owned()),
        );
    }
    let (i, label) = match action["type"].as_str().unwrap_or("") {
        "sound" | "music" => (1, "tracks.audio"),
        "camera" | "shock" => (2, "tracks.camera"),
        "transition" | "scene" | "mask" | "background" => (3, "tracks.transitions"),
        _ => (4, "tracks.other"),
    };
    (i, key(label))
}
fn duration_field(n: &Value) -> Option<&'static str> {
    match n["type"].as_str()? {
        "move" | "offset" | "rotate" | "camera" | "shock" => Some("duration"),
        "wait" => Some("seconds"),
        "sound" | "music" if n["op"] == "fadeout" => Some("seconds"),
        "background" | "custom_cg" | "overlay" => Some("fade"),
        "hide" | "show" => Some("fadeDuration"),
        "portrait" => Some("fade_in"),
        _ => None,
    }
}
fn retime(n: &Value, dx: f64, resize: bool) -> Value {
    let mut out = n.clone();
    if !dx.is_finite() || dx.abs() < 0.00001 {
        return out;
    }
    let round = |v: f64| ((v.max(0.) * 100.).round() / 100.).min(86_400.);
    if !resize {
        out["start_delay"] = json!(round(lom_core::parallel::start_delay(n) + dx));
        return out;
    }
    let Some(field) = duration_field(n) else {
        return out;
    };
    let mut action = n.clone();
    if let Some(o) = action.as_object_mut() {
        o.remove("wait_after");
    }
    let before = crate::preview::action_duration(&action);
    let after = round(before + dx);
    if n["type"] == "portrait" {
        let fade = if before > 0. {
            n["fade_out"].as_f64().unwrap_or(0.5) / before
        } else {
            0.25
        };
        let start = round(after * fade);
        out["fade_out"] = json!(start);
        out["fade_in"] = json!(round(after - start));
    } else if n["type"] == "show" && before > 0. {
        for k in ["fadeDuration", "moveDuration"] {
            if let Some(value) = n[k].as_f64() {
                out[k] = json!(round(value / before * after));
            }
        }
    } else {
        out[field] = json!(after);
    }
    out
}
pub(crate) fn take_parallel_seek(ctx: &egui::Context) -> Option<(String, f64, bool)> {
    ctx.data_mut(|d| d.remove_temp::<(String, f64, bool)>(egui::Id::new("parallel-seek")))
}
pub(crate) fn seek(ctx: &egui::Context, parent: &str, t: f64, play: bool) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("parallel-seek"), (parent.to_owned(), t, play)));
    ctx.request_repaint();
}
struct TrackInfo<'a> {
    characters: &'a [(String, String)],
    labels: &'a [String],
    total: f64,
}

fn timeline(
    ui: &mut Ui,
    parent: &str,
    actions: &mut [Value],
    info: TrackInfo<'_>,
    state: &mut CardState,
    scroll_to: &mut Option<usize>,
) -> bool {
    let mut changed = false;
    let TrackInfo {
        characters,
        labels,
        total,
    } = info;
    let cid = ui.id().with(("sequence", parent));
    let cursor_id = cid.with("time");
    let mut cursor = ui
        .ctx()
        .data(|d| d.get_temp::<f64>(cursor_id))
        .unwrap_or(0.)
        .min(total);
    let span = (total.max(2.) * 1.25).min(86400.);
    ui.label(key("tracks.hint"));
    ui.horizontal_wrapped(|ui| {
        if ui.button(key("tracks.play")).clicked() {
            cursor = 0.;
            seek(ui.ctx(), parent, 0., true);
        }
        ui.monospace(format!("{cursor:.2} / {total:.2} s"));
    });
    ui.scope(|ui| {
        ui.spacing_mut().slider_width = (ui.available_width() - 4.).max(45.);
        if ui
            .add(
                egui::Slider::new(&mut cursor, 0.0..=span)
                    .show_value(false)
                    .trailing_fill(true)
                    .fixed_decimals(2),
            )
            .changed()
        {
            seek(ui.ctx(), parent, cursor.min(total), false);
        }
    });
    let mut rows = (0..actions.len())
        .map(|i| (track_name(&actions[i], characters), i))
        .collect::<Vec<_>>();
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    let mut prev = None;
    egui::ScrollArea::vertical()
        .id_salt(cid)
        .max_height(285.)
        .show(ui, |ui| {
            for (track, index) in rows {
                let action = &mut actions[index];
                if Some(&track) != prev.as_ref() {
                    ui.strong(&track.1);
                    prev = Some(track);
                }
                ui.horizontal(|ui| {
                    let width = ui.available_width();
                    if ui
                        .add_sized(
                            [(width * 0.36).clamp(50., 155.), 22.],
                            egui::Button::selectable(state.expanded == Some(index), &labels[index])
                                .truncate(),
                        )
                        .on_hover_text(&labels[index])
                        .clicked()
                    {
                        state.choose(index);
                        *scroll_to = Some(index);
                        select_preview(ui.ctx(), parent, Some(index));
                    }
                    let (row, response) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width().max(35.), 25.),
                        egui::Sense::click_and_drag(),
                    );
                    let p = ui.painter().with_clip_rect(row.intersect(ui.clip_rect()));
                    p.rect_filled(row, 3, ui.visuals().extreme_bg_color);
                    let unit = row.width() as f64 / span;
                    let pos = |t: f64| row.left() + (t * unit) as f32;
                    let time = |x: f32| ((x - row.left()) as f64 / unit).clamp(0., span);
                    let rect = |a: &Value| {
                        let start = lom_core::parallel::start_delay(a);
                        let left = pos(start).min(row.right() - 10.);
                        egui::Rect::from_min_max(
                            egui::pos2(left, row.top() + 2.),
                            egui::pos2(
                                pos(start + crate::preview::action_duration(a)).max(left + 10.),
                                row.bottom() - 2.,
                            ),
                        )
                    };
                    let block = rect(action);
                    let pointer = response.interact_pointer_pos();
                    let over = pointer.is_some_and(|p| block.contains(p));
                    let resize = duration_field(action).is_some()
                        && pointer.is_some_and(|p| p.x >= block.right() - 5.);
                    if response.drag_started() {
                        if let Some(origin) = ui
                            .input(|i| i.pointer.press_origin())
                            .filter(|o| block.contains(*o))
                        {
                            let drag = Drag {
                                original: action.clone(),
                                start: origin.x,
                                resize: duration_field(action).is_some()
                                    && origin.x >= block.right() - 5.,
                                index,
                            };
                            ui.ctx().data_mut(|d| d.insert_temp(cid, drag));
                        } else {
                            ui.ctx().data_mut(|d| d.remove::<Drag>(cid));
                        }
                    }
                    let drag = ui
                        .ctx()
                        .data(|d| d.get_temp::<Drag>(cid))
                        .filter(|d| d.index == index && d.original == *action);
                    let mut next = action.clone();
                    if (response.dragged() || response.drag_stopped()) && pointer.is_some() {
                        if let Some(pos) = pointer {
                            if let Some(drag) = drag {
                                next = retime(
                                    &drag.original,
                                    (pos.x - drag.start) as f64 / unit,
                                    drag.resize,
                                );
                                if response.drag_stopped() && next != *action {
                                    *action = next.clone();
                                    changed = true;
                                    state.choose(index);
                                    select_preview(ui.ctx(), parent, Some(index));
                                }
                            } else {
                                cursor = time(pos.x);
                                seek(ui.ctx(), parent, cursor.min(total), false);
                            }
                        }
                    } else if response.clicked() {
                        if over {
                            state.choose(index);
                            select_preview(ui.ctx(), parent, Some(index));
                            *scroll_to = Some(index);
                        } else if let Some(pt) = pointer {
                            cursor = time(pt.x);
                            seek(ui.ctx(), parent, cursor.min(total), false);
                        }
                    }
                    if response.drag_stopped() {
                        ui.ctx().data_mut(|d| d.remove::<Drag>(cid));
                    }
                    if response.hovered() && over {
                        ui.ctx().set_cursor_icon(if resize {
                            egui::CursorIcon::ResizeHorizontal
                        } else {
                            egui::CursorIcon::Grab
                        });
                    }
                    let current = rect(&next);
                    let color = if state.expanded == Some(index) {
                        egui::Color32::from_rgb(45, 86, 175)
                    } else {
                        egui::Color32::from_rgb(83, 99, 131)
                    };
                    p.rect_filled(current, 3, color);
                    if duration_field(action).is_some() {
                        p.vline(
                            current.right() - 3.,
                            current.y_range().shrink(3.),
                            egui::Stroke::new(2.0_f32, egui::Color32::WHITE),
                        );
                    }
                    p.vline(
                        pos(cursor),
                        row.y_range(),
                        egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(250, 155, 53)),
                    );
                    let times = format!(
                        "{} – {} s",
                        seconds(lom_core::parallel::start_delay(&next)),
                        seconds(crate::preview::parallel_action_duration(&next))
                    );
                    if current.width() > 88. {
                        p.text(
                            current.center(),
                            egui::Align2::CENTER_CENTER,
                            &times,
                            egui::FontId::proportional(11.),
                            egui::Color32::WHITE,
                        );
                    }
                    response.on_hover_text(format!("{}\n{times}", labels[index]));
                });
            }
        });
    ui.ctx().data_mut(|d| d.insert_temp(cursor_id, cursor));
    changed
}

pub(super) fn show(catalog: &Catalog, ui: &mut Ui, node: &mut Value) -> bool {
    ui.label(tr("这些动作按各自的开始延迟启动，全部完成后才继续下一步。"));
    ui.small(tr(
        "音乐、音效和循环特效在启动后即视为完成；可添加“等待”控制整组停留时间。",
    ));
    let Some(actions) = node.get("actions").and_then(Value::as_array) else {
        ui.colored_label(
            ui.visuals().error_fg_color,
            tr("同时动作数据不是数组，请先修正原始数据。"),
        );
        return false;
    };
    let parent = node["id"].as_str().unwrap_or("").to_owned();
    let state_id = ui.id().with(("parallel-cards", &parent));
    let mut state = ui
        .ctx()
        .data(|data| data.get_temp::<CardState>(state_id))
        .unwrap_or_default();
    let requested = ui
        .ctx()
        .data(|data| data.get_temp::<(String, usize)>(egui::Id::new("preview-character-action")))
        .filter(|(id, _)| id == &parent)
        .map(|(_, index)| index);
    let mut scroll_to = state.sync(actions.len(), requested);
    let reveal = ui.ctx().data_mut(|data| {
        let id = egui::Id::new("reveal-parallel-action");
        let request = data
            .get_temp::<(String, usize)>(id)
            .filter(|(id, index)| id == &parent && *index < actions.len());
        if request.is_some() {
            data.remove::<(String, usize)>(id);
        }
        request.map(|(_, index)| index)
    });
    if let Some(index) = reveal {
        state.choose(index);
        scroll_to = Some(index);
    }
    let durations: Vec<_> = actions
        .iter()
        .map(crate::preview::action_duration)
        .collect();
    let total = actions
        .iter()
        .map(crate::preview::parallel_action_duration)
        .fold(0.0, f64::max);
    let characters = if actions.iter().any(|action| action["character"].is_string()) {
        catalog.options("character", &Value::Null, &[], &[])
    } else {
        Vec::new()
    };
    let labels: Vec<_> = actions
        .iter()
        .enumerate()
        .map(|(index, action)| title(catalog, &characters, action, index, durations[index]))
        .collect();
    let mut actions = actions.clone();
    let mut changed = false;
    egui::CollapsingHeader::new(message(
        "editor.parallel.timeline",
        &[("seconds", seconds(total))],
    ))
    .id_salt(("parallel-timeline", &parent))
    .default_open(actions.len() <= 6)
    .show(ui, |ui| {
        changed |= timeline(
            ui,
            &parent,
            &mut actions,
            TrackInfo { characters: &characters, labels: &labels, total },
            &mut state,
            &mut scroll_to,
        );
    });
    let mut copy = None;
    let mut drop = None;
    let can_copy = actions.len() < lom_core::parallel::MAX_ACTIONS;
    let mut remove = None;
    let mut swap = None;
    for (index, action) in actions.iter_mut().enumerate() {
        if index > 0 {
            ui.add_space(10.0);
        }
        ui.push_id(index, |ui| {
            let mut action_changed = false;
            let response = card_frame(
                ui,
                state.observed == Some(index) || state.expanded == Some(index),
            )
            .show(ui, |ui| {
                let header = ui.horizontal_wrapped(|ui| {
                    let (grip, response) =
                        ui.allocate_exact_size(egui::vec2(16., 21.), egui::Sense::drag());
                    let tint = ui.style().interact(&response).fg_stroke.color;
                    for x in [-2.5, 2.5] {
                        for y in [-5., 0., 5.] {
                            ui.painter()
                                .circle_filled(grip.center() + egui::vec2(x, y), 1.4, tint);
                        }
                    }
                    let drag = response
                        .on_hover_text(key("tracks.order"))
                        .on_hover_cursor(egui::CursorIcon::Grab);
                    if drag.drag_started() {
                        drag.dnd_set_drag_payload(CardDrop(state_id, index));
                    }
                    let expanded = state.expanded == Some(index);
                    let toggle = key(if expanded {
                        "editor.parallel.collapse_details"
                    } else {
                        "editor.parallel.expand_details"
                    });
                    if ui
                        .add(
                            egui::Button::new(format!("{toggle} · {}", labels[index]))
                                .frame(false)
                                .wrap(),
                        )
                        .clicked()
                    {
                        state.expanded = if expanded { None } else { Some(index) };
                        state.observed = Some(index);
                        select_preview(ui.ctx(), &parent, Some(index));
                        if !expanded {
                            scroll_to = Some(index);
                        }
                    }
                    if ui
                        .add_enabled(index > 0, egui::Button::new(tr("上移")))
                        .clicked()
                    {
                        swap = Some((index, index - 1));
                    }
                    if ui
                        .add_enabled(can_copy, egui::Button::new(key("tracks.copy")).small())
                        .on_disabled_hover_text(key("tracks.limit"))
                        .clicked()
                    {
                        copy = Some(index);
                    }
                    if ui.small_button(tr("移除")).clicked() {
                        remove = Some(index);
                    }
                });
                if scroll_to == Some(index) {
                    header.response.scroll_to_me(Some(egui::Align::Min));
                }
                if state.expanded != Some(index) {
                    return;
                }
                let old = action["type"].as_str().unwrap_or("").to_owned();
                let mut selected = old.clone();
                SearchCombo::from_id_salt("parallel-action-type")
                    .selected_text(catalog.label(&old))
                    .show_ui(ui, |ui, query| {
                        for kind in lom_core::parallel::ACTION_TYPES {
                            if !resource_matches(kind, &catalog.label(kind), query) {
                                continue;
                            }
                            if ui
                                .selectable_value(
                                    &mut selected,
                                    (*kind).into(),
                                    catalog.label(kind),
                                )
                                .clicked()
                            {
                                ui.close();
                            }
                        }
                    });
                if selected != old {
                    let delay = action.get("start_delay").cloned();
                    *action = catalog.new_node(&selected, String::new());
                    action.as_object_mut().unwrap().remove("id");
                    if let Some(delay) = delay {
                        action["start_delay"] = delay;
                    }
                    changed = true;
                    action_changed = true;
                }
                let kind = action["type"].as_str().unwrap_or("");
                if !lom_core::parallel::ACTION_TYPES.contains(&kind) {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        tr("这个步骤不能同时执行，请改为演出动作或移到组外。"),
                    );
                    return;
                }
                let fields = catalog.schema["NODE_SCHEMAS"][kind]["fields"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                let delay_changed = delay_editor(ui, action);
                changed |= delay_changed;
                action_changed |= delay_changed;
                catalog.parameter_defaults.editor(catalog, ui, action);
                super::set_preview_action(ui.ctx(), Some(index));
                for field in fields {
                    if field[0] == "appearance"
                        || field[0] == "wait_for_completion"
                        || field[0] == "start_delay"
                    {
                        continue;
                    }
                    if let (Some(key), Some(label), Some(field_kind)) =
                        (field[0].as_str(), field[1].as_str(), field[2].as_str())
                    {
                        let field_changed = catalog.field(
                            ui,
                            action,
                            key,
                            label,
                            field_kind,
                            field[3].as_bool().unwrap_or(false),
                            &[],
                            &[],
                        );
                        changed |= field_changed;
                        action_changed |= field_changed;
                    }
                }
                let path_changed = super::performance::controls(ui, action);
                changed |= path_changed;
                action_changed |= path_changed;
                super::set_preview_action(ui.ctx(), None);
                for key in ["id", "goto"] {
                    if action.get(key).is_some() {
                        ui.colored_label(
                            ui.visuals().error_fg_color,
                            format!("{}: {key}", tr("组内不支持此字段")),
                        );
                        if ui
                            .small_button(format!("{} {key}", tr("移除非法字段")))
                            .clicked()
                        {
                            action.as_object_mut().unwrap().remove(key);
                            changed = true;
                            action_changed = true;
                        }
                    }
                }
            });
            if response
                .response
                .dnd_hover_payload::<CardDrop>()
                .is_some_and(|d| d.0 == state_id)
            {
                let rect = response.response.rect;
                let after = ui
                    .input(|i| i.pointer.hover_pos())
                    .is_some_and(|p| p.y > rect.center().y);
                ui.painter().hline(
                    rect.x_range(),
                    if after { rect.bottom() } else { rect.top() },
                    egui::Stroke::new(2.0_f32, crate::shell::accent_for(ui.ctx())),
                );
                if let Some(d) = response.response.dnd_release_payload::<CardDrop>() {
                    drop = Some((d.1, index + usize::from(after)));
                }
            }
            if action_changed
                || response.response.contains_pointer() && ui.input(|i| i.pointer.any_pressed())
            {
                state.observed = Some(index);
                select_preview(ui.ctx(), &parent, Some(index));
            }
        });
    }
    if let Some(index) = remove {
        actions.remove(index);
        state.remove(index, actions.len());
        select_preview(ui.ctx(), &parent, state.observed);
        changed = true;
    } else if let Some((a, b)) = drop {
        if let Some(to) = move_card(&mut actions, a, b) {
            state.choose(to);
            select_preview(ui.ctx(), &parent, Some(to));
            changed = true;
        }
    } else if let Some(i) = copy {
        if copy_card(&mut actions, i) {
            state.choose(i + 1);
            select_preview(ui.ctx(), &parent, Some(i + 1));
            changed = true;
        }
    } else if let Some((a, b)) = swap {
        actions.swap(a, b);
        state.swap(a, b);
        select_preview(ui.ctx(), &parent, state.observed);
        changed = true;
    }
    ui.add_enabled_ui(actions.len() < lom_core::parallel::MAX_ACTIONS, |ui| {
        ui.menu_button(tr("添加同时动作"), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("parallel-add-actions")
                .max_height((ui.ctx().content_rect().height() * 0.6).max(1.0))
                .show(ui, |ui| {
                    for kind in lom_core::parallel::ACTION_TYPES {
                        if ui.button(catalog.label(kind)).clicked() {
                            let mut action = catalog.new_node(kind, String::new());
                            action.as_object_mut().unwrap().remove("id");
                            actions.push(action);
                            let index = actions.len() - 1;
                            state.choose(index);
                            select_preview(ui.ctx(), &parent, Some(index));
                            changed = true;
                            ui.close();
                        }
                    }
                });
        });
    });
    ui.ctx().data_mut(|data| data.insert_temp(state_id, state));
    if changed {
        node["actions"] = Value::Array(actions);
    }
    if let Err(error) = lom_core::parallel::validate_group(node) {
        crate::error_ui::show_with_actions(ui, &crate::error_ui::capture(error));
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copied_action_can_retarget_then_move_without_retiming_or_overflow() {
        let orig = json!({"type":"portrait","character":"girl5","portrait":"normal","fade_out":0.5,"fade_in":1.5,"start_delay":0.7});
        let mut v = vec![orig.clone(), json!({"type":"wait","seconds":3})];
        assert!(copy_card(&mut v, 0));
        let conflict = lom_core::parallel::validate_group(&json!({"actions":v}))
            .unwrap_err()
            .to_string();
        assert!(conflict.contains('1') && conflict.contains('2'));
        v[1]["character"] = json!("player");
        assert_eq!(move_card(&mut v, 1, 3), Some(2));
        assert_eq!(v[0], orig);
        assert_eq!(v[2]["start_delay"], 0.7);
        assert_eq!(v[2]["fade_in"], 1.5);
        lom_core::parallel::validate_group(&json!({"actions":v})).unwrap();
        v.resize(32, orig);
        assert!(!copy_card(&mut v, 2));
        assert_eq!(v.len(), 32);
    }
    #[test]
    fn dragging_blocks_moves_only_delay_or_proportionally_stretches_duration() {
        let move_line =
            json!({"type":"move","character":"player","duration":1.4,"start_delay":0.2});
        let moved = retime(&move_line, 0.3, false);
        assert_eq!(moved["start_delay"], 0.5);
        assert_eq!(moved["duration"], 1.4);
        let long = retime(&moved, 1.0, true);
        assert_eq!(long["duration"], 2.4);
        assert_eq!(long["start_delay"], 0.5);
        let face = json!({"type":"portrait","fade_in":1.5,"fade_out":0.5,"start_delay":0.8});
        let change = retime(&face, 2., true);
        assert_eq!(change["fade_out"], 1.0);
        assert_eq!(change["fade_in"], 3.0);
        let song = json!({"type":"sound","name":"rain","start_delay":1.2});
        assert_eq!(retime(&song, 5., true), song);
        assert_eq!(retime(&song, -3., false)["start_delay"], 0.0);
        let ctx = egui::Context::default();
        seek(&ctx, "group", 1.23, false);
        assert_eq!(
            take_parallel_seek(&ctx),
            Some(("group".into(), 1.23, false))
        );
        assert!(take_parallel_seek(&ctx).is_none());
    }

    #[test]
    fn cards_keep_strong_borders_in_every_theme_without_inserting_default_delays() {
        let catalog = Catalog::new();
        let original = json!({"id":"group","type":"parallel","actions":[
            {"type":"wait","seconds":1.0},
            {"type":"wait","seconds":2.0,"start_delay":0.5}
        ]});
        for theme in crate::shell::Theme::ALL {
            let ctx = egui::Context::default();
            crate::shell::apply_theme(&ctx, theme);
            let mut node = original.clone();
            let (output, changed) = frame(&catalog, &ctx, &mut node);
            assert!(!changed);
            assert_eq!(node, original);
            let visuals = &ctx.style().visuals;
            assert!(output.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Rect(rect)
                if rect.stroke.width == 2.0 && rect.stroke.color == visuals.text_color().gamma_multiply(0.85))));
            assert!(output.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Rect(rect)
                if rect.stroke.width == 3.0 && rect.stroke.color == visuals.widgets.active.bg_stroke.color)));
            assert!(title(&catalog, &[], &node["actions"][1], 1, 2.0).contains("0.5"));
        }
    }

    #[test]
    fn editing_delay_changes_only_that_action_and_clamps_new_negative_values() {
        use egui::accesskit::{Action, ActionData, ActionRequest};
        let catalog = Catalog::new();
        let ctx = egui::Context::default();
        let mut node = json!({"id":"group","type":"parallel","actions":[
            {"type":"wait","seconds":1.0}, {"type":"wait","seconds":2.0}
        ]});
        let other = node["actions"][1].clone();
        let (output, changed) = frame(&catalog, &ctx, &mut node);
        assert!(!changed);
        assert!(node["actions"][0].get("start_delay").is_none());
        let mut output = output;
        for (value, expected) in [(0.75, 0.75), (-1.0, 0.0)] {
            let target = output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .find_map(|(id, field)| field.numeric_value().is_some().then_some(*id))
                .unwrap();
            let (next, changed) = frame_with_events(
                &catalog,
                &ctx,
                &mut node,
                vec![egui::Event::AccessKitActionRequest(ActionRequest {
                    action: Action::SetValue,
                    target,
                    data: Some(ActionData::NumericValue(value)),
                })],
            );
            assert!(changed);
            assert_eq!(node["actions"][0]["start_delay"], expected);
            assert_eq!(node["actions"][0]["seconds"], 1.0);
            assert_eq!(node["actions"][1], other);
            output = next;
        }
    }

    #[test]
    fn focus_opens_one_card_without_undoing_a_deliberate_collapse() {
        let mut state = CardState::default();
        assert_eq!(state.sync(3, None), None);
        assert_eq!(state.expanded, Some(0));
        assert_eq!(state.sync(3, Some(2)), Some(2));
        assert_eq!(state.expanded, Some(2));
        state.expanded = None;
        assert_eq!(state.sync(3, Some(2)), None);
        assert_eq!(state.expanded, None);
        assert_eq!(state.sync(3, Some(1)), Some(1));
        assert_eq!(state.expanded, Some(1));
        assert_eq!(state.sync(3, Some(99)), None);
        assert_eq!(state.expanded, Some(1));
    }

    #[test]
    fn selected_action_tracks_moves_and_removal() {
        let mut state = CardState::default();
        state.sync(4, Some(2));
        state.swap(2, 1);
        assert_eq!(state.expanded, Some(1));
        assert_eq!(state.observed, Some(1));
        state.remove(0, 3);
        assert_eq!(state.expanded, Some(0));
        assert_eq!(state.observed, Some(0));
        state.remove(0, 2);
        assert_eq!(state.expanded, Some(0));
        state.remove(0, 0);
        assert_eq!(state.expanded, None);
        assert_eq!(state.observed, None);
    }

    #[test]
    fn dimming_choices_edit_brightness_instead_of_disabling_the_action() {
        use egui::accesskit::{Action, ActionRequest, Role};
        let catalog = Catalog::new();
        let context = egui::Context::default();
        let mut node = serde_json::json!({"id":"group","type":"parallel","actions":[
            {"type":"dim","character":"player","dimmed":false,"mode":"until_dialogue"},
            {"type":"wait","seconds":1}
        ]});
        let untouched = node["actions"][1].clone();
        let click = |output: &egui::FullOutput, role: Role, label: &str| {
            let target = output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .find_map(|(id, node)| {
                    (node.role() == role
                        && (node.label() == Some(label) || node.value() == Some(label)))
                    .then_some(*id)
                })
                .unwrap_or_else(|| panic!("missing {role:?}: {label}"));
            vec![egui::Event::AccessKitActionRequest(ActionRequest {
                action: Action::Click,
                target,
                data: None,
            })]
        };
        for (before, after, expected) in [
            ("editor.form.bright", "editor.form.dimmed", true),
            ("editor.form.dimmed", "editor.form.bright", false),
        ] {
            let (output, changed) = frame(&catalog, &context, &mut node);
            assert!(!changed);
            let events = click(&output, Role::ComboBox, &key(before));
            let (output, _) = frame_with_events(&catalog, &context, &mut node, events);
            let events = click(&output, Role::Button, &key(after));
            let (_, changed) = frame_with_events(&catalog, &context, &mut node, events);
            assert!(changed);
            assert_eq!(node["actions"][0]["dimmed"], expected);
            assert_eq!(node["actions"][1], untouched);
        }
        for (label, expected) in [
            ("editor.form.dim_all_dark", true),
            ("editor.form.dim_all_bright", false),
        ] {
            let (output, _) = frame(&catalog, &context, &mut node);
            let events = click(&output, Role::Button, &key(label));
            let (_, changed) = frame_with_events(&catalog, &context, &mut node, events);
            assert!(changed);
            assert_eq!(node["actions"][0]["all"], true);
            assert_eq!(node["actions"][0]["dimmed"], expected);
            assert_eq!(node["actions"][0]["mode"], "until_dialogue");
            assert!(node["actions"][0].get("character").is_none());
            assert_eq!(node["actions"][1], untouched);
        }
    }

    fn frame(
        catalog: &Catalog,
        context: &egui::Context,
        node: &mut Value,
    ) -> (egui::FullOutput, bool) {
        frame_with_events(catalog, context, node, vec![])
    }

    fn frame_with_events(
        catalog: &Catalog,
        context: &egui::Context,
        node: &mut Value,
        events: Vec<egui::Event>,
    ) -> (egui::FullOutput, bool) {
        context.enable_accesskit();
        let mut changed = false;
        let output = context.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000.0, 900.0),
                )),
                events,
                ..Default::default()
            },
            |context| {
                egui::CentralPanel::default().show(context, |ui| {
                    changed = show(catalog, ui, node);
                });
            },
        );
        (output, changed)
    }

    #[test]
    fn parallel_player_arrival_can_select_beautified_without_changing_other_actions() {
        use egui::accesskit::{Action, ActionRequest, Role};
        let catalog = Catalog::new();
        let context = egui::Context::default();
        let mut node = json!({"id":"group","type":"parallel","actions":[
            {"type":"show","character":"player","position":"L1","portrait":"normal"},
            {"type":"show","character":"brother1","position":"R1","portrait":"normal"}
        ]});
        let original = node.clone();
        frame(&catalog, &context, &mut node);
        let (output, changed) = frame(&catalog, &context, &mut node);
        assert!(!changed);
        assert_eq!(node, original);
        let click = |output: egui::FullOutput, role, text: &str| {
            let target = output
                .platform_output
                .accesskit_update
                .unwrap()
                .nodes
                .into_iter()
                .find_map(|(id, node)| {
                    (node.role() == role
                        && (node.value() == Some(text) || node.label() == Some(text)))
                    .then_some(id)
                })
                .unwrap_or_else(|| panic!("missing {text}"));
            vec![egui::Event::AccessKitActionRequest(ActionRequest {
                action: Action::Click,
                target,
                data: None,
            })]
        };
        let events = click(output, Role::ComboBox, &tr("跟随游戏"));
        let (output, _) = frame_with_events(&catalog, &context, &mut node, events);
        let events = click(output, Role::Button, &tr("美颜"));
        let (_, changed) = frame_with_events(&catalog, &context, &mut node, events);
        assert!(changed);
        assert_eq!(node["actions"][0]["character"], "player");
        assert_eq!(node["actions"][0]["appearance"], "beautified");
        assert!(node["actions"][0].get("id").is_none());
        assert_eq!(node["actions"][1], original["actions"][1]);
        lom_core::parallel::validate_group(&node).unwrap();
        assert!(!frame(&catalog, &context, &mut node).1);
    }

    #[test]
    fn external_preview_selection_only_changes_visible_form_not_the_story() {
        use egui::accesskit::Role;
        let catalog = Catalog::new();
        let context = egui::Context::default();
        let mut node = json!({"id":"group","type":"parallel","actions":[
            {"type":"wait","seconds":1.5},
            {"type":"portrait","character":"player","portrait":"angry1"},
            {"type":"move","character":"brother1","from":"M","to":"R1","duration":2.0}
        ]});
        let original = node.clone();
        let (output, changed) = frame(&catalog, &context, &mut node);
        assert!(!changed);
        assert_eq!(node, original);
        let nodes = output.platform_output.accesskit_update.unwrap().nodes;
        let combos: Vec<_> = nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::ComboBox)
            .collect();
        assert_eq!(
            combos.len(),
            1,
            "Only the first action's type selector is expanded"
        );
        assert_eq!(combos[0].1.value(), Some(catalog.label("wait").as_str()));
        select_preview(&context, "group", Some(2));
        let (output, changed) = frame(&catalog, &context, &mut node);
        assert!(!changed);
        assert_eq!(node, original);
        let nodes = output.platform_output.accesskit_update.unwrap().nodes;
        assert!(nodes.iter().any(|(_, node)| node.role() == Role::ComboBox
            && node.value() == Some(catalog.label("move").as_str())));
        assert!(!nodes.iter().any(|(_, node)| node.role() == Role::ComboBox
            && node.value() == Some(catalog.label("wait").as_str())));

        let header = format!(
            "{} · {}",
            key("editor.parallel.collapse_details"),
            title(
                &catalog,
                &catalog.options("character", &Value::Null, &[], &[]),
                &node["actions"][2],
                2,
                crate::preview::action_duration(&node["actions"][2]),
            )
        );
        let target = nodes
            .iter()
            .find_map(|(id, node)| {
                (node.role() == Role::Button && node.label() == Some(header.as_str()))
                    .then_some(*id)
            })
            .unwrap();
        let (output, changed) = frame_with_events(
            &catalog,
            &context,
            &mut node,
            vec![egui::Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::Click,
                    target,
                    data: None,
                },
            )],
        );
        assert!(!changed);
        assert!(!output
            .platform_output
            .accesskit_update
            .unwrap()
            .nodes
            .iter()
            .any(|(_, node)| node.role() == Role::ComboBox));
        reveal_parallel_action(&context, "group", 2);
        let (output, changed) = frame(&catalog, &context, &mut node);
        assert!(!changed);
        assert_eq!(node, original);
        assert!(output
            .platform_output
            .accesskit_update
            .unwrap()
            .nodes
            .iter()
            .any(|(_, node)| node.role() == Role::ComboBox
                && node.value() == Some(catalog.label("move").as_str())));
    }
}
