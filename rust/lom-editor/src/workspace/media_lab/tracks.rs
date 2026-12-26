//! Timing along one reachable route. Amounts shown as estimates are never
//! substituted for script fields. The editor writes only the adjusted value.
mod canvas;
mod edit;
mod model;
#[cfg(test)]
mod tests;

use super::*;
use canvas::{Cursor, Window};
use edit::{Edit, Handle};
use model::{step_seconds, Clip, Lane, Lengths, Model, Part, Route, LANES};

#[derive(Default)]
pub(super) struct Tracks {
    cursor: Cursor,
    window: Window,
    model: Option<Model>,
    probe: Probe,
}

#[derive(Default)]
struct Probe {
    assets: Option<Arc<Assets>>,
    names: BTreeSet<String>,
    seconds: Lengths,
    pending: Option<Job<Lengths>>,
    waiting: Option<Lengths>,
}
impl Probe {
    fn request(
        &mut self,
        ctx: &egui::Context,
        app: &App,
        route: &Route,
        index: &assets::Index,
    ) -> Result<()> {
        if self
            .assets
            .as_ref()
            .is_none_or(|a| !Arc::ptr_eq(a, &app.last.assets))
        {
            self.assets = Some(app.last.assets.clone());
            self.seconds.clear();
            self.names.clear();
            self.pending = None;
            self.waiting = None;
        }
        let mut wanted = BTreeSet::new();
        let mut inspect = |n: &Value| {
            let name = match field(n, "type") {
                "say" => field(n, "voice"),
                "sound" if n["kind"] != "env" && n["op"] != "fadeout" => field(n, "name"),
                _ => return,
            };
            if name.starts_with("user:") && !self.names.contains(name) {
                wanted.insert(name.to_owned());
            }
        };
        let story = app.story();
        for &at in &route.steps {
            let step = &story["nodes"][at];
            for n in lom_core::parallel::actions(step) {
                inspect(n);
            }
            for cue in step["cues"].as_array().into_iter().flatten() {
                inspect(cue);
            }
        }
        if wanted.is_empty() || self.pending.is_some() {
            return Ok(());
        }
        let mut input = Vec::new();
        for row in index.files.iter().filter(|r| r.audio() && r.primary) {
            let name = row.reference();
            if wanted.contains(name.as_str()) {
                if let Some(asset) = app.project.assets.get(&row.path) {
                    input.push((name, asset.clone()));
                }
            }
        }
        let batch = wanted;
        if !input.is_empty() {
            self.pending = Some(Job::spawn(ctx, move |flag| {
                let mut out = Lengths::new();
                for (name, asset) in input {
                    running(flag)?;
                    if let Ok(seconds) = audio::duration(&asset, flag) {
                        out.insert(name, seconds);
                    }
                }
                Ok(out)
            })?);
        }
        self.names.extend(batch);
        Ok(())
    }

    fn update(&mut self, dragging: bool) -> Result<bool> {
        if let Some(values) = Job::poll(&mut self.pending)? {
            self.waiting = Some(values);
        }
        if dragging {
            return Ok(false);
        }
        if let Some(values) = self.waiting.take() {
            self.seconds.extend(values);
            return Ok(true);
        }
        Ok(false)
    }
}

impl Tracks {
    fn refresh(&mut self, app: &mut App, ui: &egui::Ui, index: &assets::Index) -> Result<()> {
        let changed = self.model.as_ref().is_none_or(|m| !m.route.current(app));
        let timed = self.probe.update(self.cursor.dragging)?;
        if changed || timed {
            let route = Route::read(app)?;
            self.probe.request(ui.ctx(), app, &route, index)?;
            let model = Model::build(app, route, &self.probe.seconds);
            if changed {
                self.cursor = Cursor::default();
                if self
                    .model
                    .as_ref()
                    .is_none_or(|m| m.route.chapter != model.route.chapter)
                {
                    // Give short scenes usable bars without losing the familiar
                    // initial timescale for chapters spanning many seconds.
                    self.window.span = (((model.extent + 0.4) * 2.).ceil() * 0.5).clamp(2., 14.);
                }
                self.window.reveal(model.selected_time(), model.extent);
                self.cursor.selected = model.clips.iter().position(|c| c.index == app.selected);
            }
            self.model = Some(model);
        }
        Ok(())
    }
    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        app: &mut App,
        index: &assets::Index,
        message: &mut String,
    ) -> Result<()> {
        self.refresh(app, ui, index)?;
        let Some(m) = self.model.as_ref() else {
            return Ok(());
        };
        let s = app.story();
        let mut jump = None;
        let full_hint = ui.available_width() > 896.;
        ui.horizontal_wrapped(|ui| {
            chrome::title(
                ui,
                format!(
                    "{}   ·   {} {}   ·   {:.2} s",
                    m.route.chapter,
                    m.route.steps.len(),
                    key_ref("media_lab.steps"),
                    m.duration
                ),
            );
            if self.probe.pending.is_some() {
                ui.spinner();
                ui.weak(key_ref("media_lab.reading_length"));
            }
            if m.route.cycle {
                ui.weak(key_ref("media_lab.cycle"));
            }
            if m.route.disconnected {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    key_ref("media_lab.disconnected"),
                );
            }
            if !m.route.exits.is_empty() {
                egui::ComboBox::from_id_salt("route")
                    .selected_text(key_ref("media_lab.follow_branch"))
                    .show_ui(ui, |ui| {
                        for id in &m.route.exits {
                            if ui.button(id).clicked() {
                                jump = Some(id.clone());
                            }
                        }
                    });
            }
            if full_hint {
                chrome::note(ui, key_ref("media_lab.drag_help"))
                    .on_hover_text(key_ref("media_lab.estimate_help"));
            } else {
                ui.weak("ⓘ").on_hover_text(format!(
                    "{}\n{}",
                    key_ref("media_lab.drag_help"),
                    key_ref("media_lab.estimate_help")
                ));
            }
        });
        self.window.headers(ui, m);
        let mut commit = egui::ScrollArea::vertical()
            .max_height(340.)
            .auto_shrink([false, true])
            .id_salt("tracks")
            .show(ui, |ui| {
                canvas::draw(ui, m, s, &self.window, &mut self.cursor)
            })
            .inner;
        if let Some((idx, c)) = self
            .cursor
            .selected
            .and_then(|i| m.clips.get(i).map(|c| (i, c)))
        {
            ui.horizontal_wrapped(|ui| {
                ui.label(canvas::describe(c, s).replace('\n', "    "));
                if ui
                    .small_button(key_ref("media_lab.locate_original"))
                    .clicked()
                {
                    jump = Some(field(&s["nodes"][c.index], "id").to_owned());
                }
            });
            let start = Edit::new(s, m, idx, Handle::Start);
            let resize = Edit::new(s, m, idx, Handle::End);
            if start.is_some() || resize.is_some() {
                ui.horizontal_wrapped(|ui| {
                    for (e, label) in [
                        (start, key_ref("media_lab.start_time")),
                        (resize, key_ref("media_lab.length_or_hold")),
                    ] {
                        if let Some(e) = e {
                            let selected = self
                                .cursor
                                .edit
                                .is_some_and(|a| a.handle == e.handle && a.clip == idx);
                            if ui.selectable_label(selected, label).clicked() {
                                self.cursor.edit = Some(e);
                            }
                        }
                    }
                });
            }
            if let Some(e) = &mut self.cursor.edit {
                ui.horizontal_wrapped(|ui| {
                    ui.label(e.label(s));
                    ui.label(format!("{:.3} →", e.original));
                    ui.add_enabled(
                        !self.cursor.dragging,
                        egui::DragValue::new(&mut e.value)
                            .range(e.floor..=8640000.)
                            .fixed_decimals(3)
                            .speed(0.01)
                            .suffix("s"),
                    );
                    ui.label(format!(
                        "{} {:+.3}s",
                        key_ref("media_lab.shift"),
                        e.following_shift(s, &self.probe.seconds)
                    ));
                    if ui
                        .add_enabled(
                            e.changed() && !self.cursor.dragging,
                            chrome::primary(ui, key_ref("media_lab.apply_time")),
                        )
                        .clicked()
                    {
                        commit = Some(*e);
                    }
                    if ui.small_button(key_ref("media_lab.reset_value")).clicked() {
                        e.value = e.original;
                    }
                });
                if e.key() == "wait_after"
                    && e.handle == Handle::End
                    && matches!(field(c.node(s), "type"), "sound" | "music" | "transition")
                {
                    ui.weak(key_ref("media_lab.hold_help"));
                }
            }
        }
        if let Some(edit) = commit {
            self.cursor.edit = None;
            if edit.apply(app, m)? {
                *message = format!(
                    "{} · {}   {:.3} → {:.3} s",
                    key_ref("media_lab.adjusted_undo"),
                    edit.key(),
                    edit.original,
                    edit.value
                );
                self.model = None;
            }
        } else if let Some(id) = jump {
            goto(app, ui, &m.route.chapter, &id);
        }
        Ok(())
    }
}
