//! A private linear scratch story drives both preview and the eventual insert.
//! Only explicit presentation fields survive copying or loading a preset.
use super::*;
use crate::preview_audio::Timeline;
use lom_core::parallel::{ACTION_TYPES, MAX_ACTIONS};

const KEY: &str = "media_scene_presets";
const ID: &str = "media_rehearsal";
const LIMIT: usize = 512;
fn supported(n: &Value, child: bool) -> bool {
    let kind = field(n, "type");
    ACTION_TYPES.contains(&kind)
        || (!child
            && (matches!(kind, "parallel" | "hide_all") || (kind == "cg" && n["kind"] != "march")))
}

fn clean(catalog: &Catalog, n: &Value, child: bool) -> Result<Value> {
    let kind = field(n, "type");
    ensure!(
        supported(n, child),
        "{} · {kind}",
        key_ref("media_lab.presentation_only")
    );
    let mut action = json!({"type":kind});
    if kind == "parallel" {
        let list = n["actions"]
            .as_array()
            .context(key_ref("media_lab.parallel_invalid"))?;
        ensure!(
            (2..=MAX_ACTIONS).contains(&list.len()),
            "{}",
            key_ref("media_lab.parallel_count")
        );
        let mut children = Vec::with_capacity(list.len());
        for action in list {
            children.push(clean(catalog, action, true)?);
        }
        action["actions"] = Value::Array(children);
    } else {
        ensure!(
            catalog.schema["NODE_SCHEMAS"][kind].is_object(),
            "{}",
            key_ref("media_lab.no_form")
        );
        // Some optional runtime fields (e.g. motion curves and crossfades)
        // are edited outside the standard form. Retain the full schema.
        let spec = &lom_core::validate::node_schema()["nodes"][kind];
        for (key, value) in n.as_object().into_iter().flatten() {
            if spec["required"].get(key).is_some() || spec["optional"].get(key).is_some() {
                action[key] = value.clone();
            }
        }
    }
    if kind == "wait" {
        ensure!(
            action["seconds"].as_f64().is_some_and(|s| s >= 0.),
            "{}",
            key_ref("media_lab.negative_wait")
        );
    }
    if child && n.get("start_delay").is_some() {
        action["start_delay"] = n["start_delay"].clone();
    }
    Ok(action)
}

fn sanitize(c: &Catalog, items: &[Value]) -> Result<Vec<Value>> {
    ensure!(!items.is_empty(), "{}", key_ref("media_lab.need_actions"));
    ensure!(items.len() <= LIMIT, "{}", key_ref("media_lab.scene_limit"));
    items.iter().map(|n| clean(c, n, false)).collect()
}

fn rehearse(ops: &[Value]) -> Value {
    let mut list = ops.to_vec();
    if list.is_empty() {
        list.push(json!({"type":"wait","seconds":0.1}));
    }
    for (i, n) in list.iter_mut().enumerate() {
        n["id"] = json!(format!("a{i}"));
    }
    list.push(json!({"id":"finish","type":"end"}));
    json!({"id":ID,"title":ID,"story_schema":2,"start":"a0","nodes":list})
}

fn capture(app: &mut App) -> Result<Vec<Value>> {
    let story = app
        .project
        .stories
        .get(&app.current)
        .context(key_ref("media_lab.no_chapter"))?;
    let id = field(&story["nodes"][app.selected], "id");
    ensure!(!id.is_empty(), "{}", key_ref("media_lab.select_step"));
    let state = app
        .preview
        .state_versioned(story, id, app.document_revision);
    ensure!(
        state["reached"] == true,
        "{}",
        key_ref("media_lab.unreached")
    );
    let mut ops = preview::stage_steps(story, state.clone(), "")
        .into_iter()
        .filter(|n| supported(n, false))
        .collect::<Vec<_>>();
    // stage_steps restores loops but deliberately omits one-shot VFX. Take
    // only still-emitting weather/effects and retain the unelapsed timer.
    for effect in state["effects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v["emitting"] == true)
    {
        let mut action = clean(&app.catalog, effect, false)?;
        if let Some(seconds) = effect["stop_after"].as_f64().filter(|s| *s > 0.) {
            let left = seconds - effect["age"].as_f64().unwrap_or_default();
            if left <= 0. {
                continue;
            }
            action["stop_after"] = json!(left);
        }
        if let Some(o) = action.as_object_mut() {
            o.remove("wait_after");
        }
        ops.push(action);
    }
    sanitize(&app.catalog, &ops)
}
fn selected(app: &App) -> Result<Vec<Value>> {
    let mut result = Vec::new();
    for i in app.selected_indices() {
        let n = &app.story()["nodes"][i];
        ensure!(
            supported(n, false),
            "{} · {} / {}",
            key_ref("media_lab.presentation_only"),
            app.current,
            field(n, "id")
        );
        result.push(clean(&app.catalog, n, false)?);
        ensure!(
            result.len() <= LIMIT,
            "{}",
            key_ref("media_lab.scene_limit")
        );
    }
    ensure!(!result.is_empty(), "{}", key_ref("media_lab.select_step"));
    Ok(result)
}

fn switch_actor(app: &App, ops: &[Value], old: &str, new: &str) -> Result<Vec<Value>> {
    ensure!(
        !old.is_empty() && !new.is_empty() && old != new,
        "{}",
        key_ref("media_lab.different_actors")
    );
    let mut result = ops.to_vec();
    let mut changed = false;
    let mut transfer = None;
    let mut available = BTreeSet::new();
    let mut replace = |n: &mut Value| -> Result<()> {
        if n["character"] == old {
            changed = true;
            n["character"] = json!(new);
            if let Some(o) = n.as_object_mut() {
                o.remove("appearance");
            }
            let face = field(n, "portrait");
            if !face.is_empty() {
                if transfer.is_none() {
                    transfer = Some(aliases::Transfer::new(app, old, new)?);
                    available.extend(
                        app.catalog
                            .options("portrait", n, &[], &[])
                            .into_iter()
                            .map(|(key, _)| key),
                    );
                }
                let target = transfer
                    .as_ref()
                    .map(|map| map.remap(face))
                    .transpose()?
                    .flatten()
                    .unwrap_or(face);
                ensure!(
                    available.contains(target),
                    "{} · {old} / {face} → {new}",
                    key_ref("media_lab.need_alias")
                );
                n["portrait"] = json!(target);
            }
        }
        for id in n
            .get_mut("exclude_characters")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            if *id == old {
                changed = true;
                *id = json!(new);
            }
        }
        Ok(())
    };
    for node in &mut result {
        replace(node)?;
        for action in node
            .get_mut("actions")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            replace(action)?;
        }
    }
    ensure!(changed, "{}", key_ref("media_lab.missing_source_actor"));
    Ok(result)
}

fn store(app: &mut App, name: &str, ops: Option<&[Value]>) -> Result<()> {
    let name = name.trim();
    let mut presets = library(app, KEY)?.clone();
    if let Some(ops) = ops {
        validate_name(name)?;
        let ops = sanitize(&app.catalog, ops)?;
        compile_with_assets(&app.project, &rehearse(&ops))?;
        presets[name] = Value::Array(ops);
    } else {
        let obj = presets
            .as_object_mut()
            .context(key_ref("media_lab.no_preset"))?;
        ensure!(
            obj.remove(name).is_some(),
            "{}",
            key_ref("media_lab.no_preset")
        );
    }
    save_library(app, KEY, presets)
}

fn insert(app: &mut App, ops: &[Value]) -> Result<()> {
    let block = sanitize(&app.catalog, ops)?;
    let mut story = app.story().clone();
    for n in &block {
        lom_core::vanilla_import::check_inserted_gameplay(&story, field(n, "type"))?;
    }
    desk::insert_before(&mut story, app.selected, block)?;
    apply_story(app, story)
}

#[derive(Default)]
pub(super) struct Scene {
    ops: Vec<Value>,
    story: Value,
    name: String,
    kind: String,
    from: String,
    to: String,
    revision: u64,
    at: usize,
    elapsed: Option<f64>,
    playing: bool,
    listen: bool,
    audio: Timeline,
    started: bool,
    view: Option<Preview>,
    layout: bool,
    show_form: bool,
    last_check: Option<(u64, u64, String)>,
    assets: Option<Arc<Assets>>,
}

impl Scene {
    pub(super) fn suspend(&mut self) {
        self.stop();
        self.view = None;
        self.assets = None;
    }
    pub(super) fn stop(&mut self) {
        if self.started {
            self.audio.stop();
            self.started = false;
        }
        self.playing = false;
    }

    fn select(&mut self, at: usize) {
        self.stop();
        self.elapsed = None;
        self.at = at.min(self.ops.len().saturating_sub(1));
        if let Some(view) = &mut self.view {
            view.cancel_layout_drag();
        }
    }

    fn update(&mut self, at: usize) {
        self.select(at);
        self.revision = self.revision.wrapping_add(1);
        self.story = rehearse(&self.ops);
    }

    fn reset(&mut self, ops: Vec<Value>) {
        self.ops = ops;
        self.show_form = !self.ops.is_empty();
        self.update(self.ops.len().saturating_sub(1));
    }

    fn add(&mut self, n: Value) -> Result<()> {
        ensure!(
            self.ops.len() < LIMIT,
            "{}",
            key_ref("media_lab.scene_limit")
        );
        let idx = (self.at + 1).min(self.ops.len());
        self.ops.insert(idx, n);
        self.show_form = true;
        self.update(idx);
        Ok(())
    }

    fn play(&mut self, app: &mut App) {
        self.layout = false;
        if self.listen {
            app.stop_preview();
            app.audio.stop();
        }
        self.elapsed.get_or_insert(0.);
        self.playing = true;
    }
    fn tick(&mut self, app: &App, ui: &egui::Ui) {
        if !self.playing {
            return;
        }
        let Some(node) = self.ops.get(self.at) else {
            self.stop();
            return;
        };
        ui.ctx().request_repaint_after(Duration::from_millis(16));
        let elapsed = self.elapsed.get_or_insert(0.);
        if self.listen {
            if !self.started {
                let path: Vec<_> = (0..=self.at).map(Some).collect();
                self.audio
                    .begin_line(ID, &self.story, &self.story["nodes"][self.at], &path);
                self.started = true;
            }
            self.audio.update_at(
                &app.project,
                &app.tools_panel.game_directory(),
                true,
                *elapsed,
            );
            if self.audio.buffering() {
                return;
            }
        }
        let duration = duration(node);
        *elapsed = (*elapsed + ui.input(|i| i.stable_dt).clamp(0., 0.12) as f64).min(duration);
        if *elapsed >= duration {
            if self.at + 1 < self.ops.len() {
                self.at += 1;
                *elapsed = 0.;
                if self.started {
                    self.audio.enter(ID, &self.story["nodes"][self.at]);
                }
            } else {
                self.playing = false;
                self.started = false;
                self.audio.finish();
            }
        }
    }

    fn library(&mut self, app: &mut App, ui: &mut egui::Ui, message: &mut String) -> Result<()> {
        let saved = library(app, KEY)?;
        let mut load = false;
        let mut remove = false;
        let mut save = false;
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.name)
                    .hint_text(key_ref("media_lab.preset_name"))
                    .desired_width(162.),
            );
            let exists = saved.get(self.name.trim()).is_some();
            if let Some(map) = saved.as_object().filter(|m| !m.is_empty()) {
                egui::ComboBox::from_id_salt("presets")
                    .selected_text(key_ref("media_lab.load_preset"))
                    .show_ui(ui, |ui| {
                        for (name, ops) in map {
                            if ui
                                .selectable_label(
                                    name == &self.name,
                                    format!("{name} · {}", ops.as_array().map_or(0, Vec::len)),
                                )
                                .clicked()
                            {
                                self.name = name.clone();
                                load = true;
                            }
                        }
                    });
            }
            save = ui
                .add_enabled(
                    !self.ops.is_empty() && !self.name.trim().is_empty(),
                    egui::Button::new(if exists {
                        key_ref("media_lab.overwrite_preset")
                    } else {
                        key_ref("media_lab.save_preset")
                    }),
                )
                .clicked();
            if exists {
                remove = ui
                    .small_button(key_ref("media_lab.remove_preset"))
                    .clicked();
            }
        });
        let name = self.name.trim();
        if load {
            let list = saved[name]
                .as_array()
                .context(key_ref("media_lab.preset_invalid"))?;
            let next = sanitize(&app.catalog, list)?;
            self.reset(next);
        } else if save || remove {
            store(app, name, save.then_some(self.ops.as_slice()))?;
            *message = format!(
                "{} · {name}",
                if save {
                    key_ref("media_lab.saved")
                } else {
                    key_ref("media_lab.preset_deleted")
                }
            );
        }
        Ok(())
    }

    fn params(&mut self, app: &App, ui: &mut egui::Ui) -> Result<()> {
        let mut replace = false;
        ui.collapsing(key_ref("media_lab.recast"), |ui| {
            let actors: BTreeSet<_> = self
                .ops
                .iter()
                .flat_map(lom_core::parallel::actions)
                .map(|n| field(n, "character"))
                .filter(|a| !a.is_empty())
                .collect();
            if actors.is_empty() {
                ui.weak(key_ref("media_lab.need_actor"));
                return;
            }
            let choices = app.catalog.options("character", &Value::Null, &[], &[]);
            let current = choices
                .iter()
                .filter(|(id, _)| actors.contains(id.as_str()))
                .cloned()
                .collect::<Vec<_>>();
            if !actors.contains(self.from.as_str()) {
                self.from = actors.first().copied().unwrap_or_default().to_owned();
            }
            ui.horizontal_wrapped(|ui| {
                choose(ui, "old", &mut self.from, &current, 178.);
                ui.label("→");
                choose(ui, "new", &mut self.to, &choices, 178.);
                replace = ui
                    .add_enabled(
                        !self.to.is_empty() && self.to != self.from,
                        egui::Button::new(key_ref("media_lab.replace_actor")),
                    )
                    .clicked();
            });
        });
        if replace {
            self.ops = switch_actor(app, &self.ops, &self.from, &self.to)?;
            self.update(self.at);
        }
        Ok(())
    }

    fn palette(&mut self, app: &App, ui: &mut egui::Ui) -> Result<()> {
        if self.kind.is_empty() {
            self.kind = "show".into();
        }
        let frequent = [
            ("show", "media_lab.actor"),
            ("scene", "media_lab.background"),
            ("effect", "media_lab.weather"),
            ("camera", "media_lab.filter"),
            ("music", "media_lab.music"),
            ("env", "media_lab.ambience"),
        ];
        let label = frequent
            .iter()
            .find(|(k, _)| *k == self.kind)
            .map(|(_, key)| key_ref(key).to_owned())
            .unwrap_or_else(|| app.catalog.label(&self.kind));
        egui::ComboBox::from_id_salt("kind")
            .width(158.)
            .selected_text(label)
            .show_ui(ui, |ui| {
                for (k, key) in frequent {
                    ui.selectable_value(&mut self.kind, k.to_owned(), key_ref(key));
                }
                ui.separator();
                for &k in ACTION_TYPES
                    .iter()
                    .chain(["hide_all", "cg", "parallel"].iter())
                {
                    if frequent.iter().any(|(id, _)| *id == k) {
                        continue;
                    }
                    ui.selectable_value(&mut self.kind, k.to_owned(), app.catalog.label(k));
                }
            });
        let add = key_ref("media_lab.add_action");
        let button = if self.ops.is_empty() {
            chrome::primary(ui, add)
        } else {
            egui::Button::new(add)
        };
        if ui.add_enabled(self.ops.len() < LIMIT, button).clicked() {
            let kind = self.kind.clone();
            let mut n = app.catalog.new_node(
                if kind == "env" {
                    "sound"
                } else {
                    kind.as_str()
                },
                String::new(),
            );
            if kind == "env" {
                n["kind"] = json!("env");
            }
            if kind == "effect" && field(&n, "name").is_empty() {
                let options = app.catalog.options("effect", &n, &[], &[]);
                if let Some((name, _)) = options
                    .iter()
                    .find(|(id, _)| id.to_lowercase().contains("rain"))
                {
                    n["name"] = json!(name);
                }
            }
            self.add(clean(&app.catalog, &n, false)?)?;
        }
        Ok(())
    }

    fn list(&mut self, ui: &mut egui::Ui, app: &App) {
        if self.ops.is_empty() {
            ui.weak(key_ref("media_lab.empty_stage"));
            return;
        }
        let mut selected = None;
        egui::ScrollArea::vertical()
            .id_salt("sequence")
            .max_height(225.)
            .auto_shrink([false, false])
            .show_rows(ui, 27., self.ops.len(), |ui, range| {
                for i in range {
                    let n = &self.ops[i];
                    let label = ["character", "view", "name", "image", "slot"]
                        .iter()
                        .map(|k| field(n, k))
                        .find(|s| !s.is_empty())
                        .unwrap_or("");
                    let title = format!(
                        "{:02}    {}  ·  {}    {:.2}s",
                        i + 1,
                        app.catalog.node_label(n),
                        label,
                        duration(n)
                    );
                    if ui
                        .add_sized(
                            [ui.available_width(), 26.],
                            egui::Button::selectable(i == self.at, &title).truncate(),
                        )
                        .on_hover_text(&title)
                        .clicked()
                    {
                        selected = Some(i);
                    }
                }
            });
        if let Some(i) = selected {
            self.select(i);
            self.show_form = true;
        }
    }

    fn edit(&mut self, ui: &mut egui::Ui, app: &mut App) -> Result<()> {
        if self.ops.is_empty() {
            return Ok(());
        }
        let i = self.at;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{}/{}", i + 1, self.ops.len()));
            if ui
                .add_enabled(i > 0, egui::Button::new(key_ref("media_lab.up")))
                .clicked()
            {
                self.ops.swap(i, i - 1);
                self.update(i - 1);
            }
            if ui
                .add_enabled(
                    i + 1 < self.ops.len(),
                    egui::Button::new(key_ref("media_lab.down")),
                )
                .clicked()
            {
                self.ops.swap(i, i + 1);
                self.update(i + 1);
            }
            if ui
                .add_enabled(
                    self.ops.len() < LIMIT,
                    egui::Button::new(key_ref("media_lab.copy_action")),
                )
                .clicked()
            {
                self.ops.insert(i + 1, self.ops[i].clone());
                self.update(i + 1);
            }
            if ui.button(key_ref("media_lab.remove_action")).clicked() {
                self.ops.remove(i);
                self.update(i);
            }
            ui.toggle_value(&mut self.show_form, key_ref("media_lab.parameters"));
        });
        if self.show_form && self.at < self.ops.len() {
            let mut node = self.story["nodes"][self.at].clone();
            let original = node.clone();
            ui.push_id(("rehearsal", self.at, field(&original, "type")), |ui| {
                crate::forms::set_preview_scope(ui.ctx(), ID, field(&original, "id"));
                let response = app.catalog.node_form(ui, &mut node, &[], &[]);
                if let Some(kind) = response.help {
                    app.tools_panel.open_node_help(&kind);
                }
                crate::forms::set_preview_scope(
                    ui.ctx(),
                    &app.current,
                    field(&app.story()["nodes"][app.selected], "id"),
                );
            });
            if node != original {
                self.ops[self.at] = clean(&app.catalog, &node, false)?;
                self.update(self.at);
            }
        }
        Ok(())
    }

    fn controls(&mut self, ui: &mut egui::Ui, app: &mut App) {
        if self.ops.is_empty() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button(key_ref("media_lab.rehearse")).clicked() {
                self.select(0);
                self.play(app);
            }
            if self.playing {
                if ui.button(key_ref("media_lab.pause")).clicked() {
                    self.playing = false;
                    self.audio.pause();
                }
            } else if ui.button(key_ref("media_lab.play_from")).clicked() {
                if self
                    .elapsed
                    .is_some_and(|s| s >= duration(&self.ops[self.at]))
                {
                    self.select(self.at);
                }
                self.play(app);
            }
            if ui.button(key_ref("media_lab.stop")).clicked() {
                self.select(self.at);
            }
            if ui
                .checkbox(&mut self.listen, key_ref("media_lab.listen"))
                .changed()
            {
                self.stop();
            }
            if ui
                .checkbox(&mut self.layout, key_ref("media_lab.drag_stage"))
                .changed()
            {
                self.select(self.at);
            }
            let max = duration(&self.ops[self.at]);
            let mut s = self.elapsed.unwrap_or(max);
            if ui
                .add_enabled(
                    !self.playing,
                    egui::Slider::new(&mut s, 0.0..=max)
                        .suffix(" s")
                        .fixed_decimals(2),
                )
                .changed()
            {
                self.stop();
                self.layout = false;
                self.elapsed = Some(s);
            }
        });
        if let Some(reason) = self.audio.warnings().last() {
            ui.weak(reason);
        }
    }

    fn draw(&mut self, ui: &mut egui::Ui, app: &mut App) -> Result<()> {
        let view = self.view.get_or_insert_with(|| still(app));
        view.resolution = app.preview.resolution;
        view.prepare_images(&app.last.assets, app.screenshot.is_none());
        view.stage_only = !self.layout;
        view.layout_mode = self.layout;
        let height = if self.layout { 515. } else { 325. };
        stage(
            ui,
            view,
            &app.project,
            &self.story,
            (self.at, self.elapsed),
            self.revision,
            height,
        );
        if view.extract_requested {
            app.preview.extract_requested = true;
            view.extract_requested = false;
        }
        if let Some(names) = view.effect_extract_requested.take() {
            app.preview.effect_extract_requested = Some(names);
        }
        if let Some(edit) = view.mood_edit.take() {
            let n = self
                .ops
                .get_mut(self.at)
                .context(key_ref("media_lab.select_step"))?;
            let target = if let Some(index) = edit.action {
                n.get_mut("actions")
                    .and_then(|list| list.get_mut(index))
                    .context(key_ref("media_lab.select_step"))?
            } else {
                n
            };
            ensure!(
                target["type"] == "mood",
                "{}",
                key_ref("media_lab.select_step")
            );
            target["offset_x"] = json!(edit.x);
            target["offset_y"] = json!(edit.y);
            self.update(self.at);
        } else if let Some(change) = view.layout_edit.take() {
            let mut next = self.story.clone();
            let at = crate::preview_layout::apply_preview(
                &mut next,
                self.at,
                &change,
                view,
                self.revision,
            )?;
            let steps = nodes(&next);
            let remaining = steps
                .strip_suffix(&[json!({"id":"finish","type":"end"})])
                .context(key_ref("media_lab.preview_changed"))?;
            self.ops = sanitize(&app.catalog, remaining)?;
            self.update(at);
        }
        Ok(())
    }

    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        app: &mut App,
        message: &mut String,
    ) -> Result<()> {
        if self
            .assets
            .as_ref()
            .is_none_or(|old| !Arc::ptr_eq(old, &app.last.assets))
        {
            self.stop();
            self.assets = Some(app.last.assets.clone());
        }
        if self.story.is_null() {
            self.update(0);
        }
        if self.ops.is_empty() {
            let mut capture_now = false;
            let mut import = false;
            split(ui, 0.43, |ui, preview| {
                if preview {
                    // A blank stage doubles as the affordance to import the current frame.
                    capture_now |= empty_stage(ui, app.preview.resolution);
                } else {
                    chrome::title(ui, key_ref("media_lab.scene_menu"));
                    chrome::note(ui, key_ref("media_lab.stage_empty"));
                    ui.horizontal_wrapped(|ui| self.palette(app, ui)).inner?;
                    ui.horizontal_wrapped(|ui| {
                        capture_now |= ui.button(key_ref("media_lab.capture")).clicked();
                        import = ui.button(key_ref("media_lab.load_selected")).clicked();
                    });
                    ui.collapsing(key_ref("media_lab.scene_setup"), |ui| {
                        self.library(app, ui, message)
                    })
                    .body_returned
                    .transpose()?;
                    chrome::note(ui, key_ref("media_lab.scratch_help"));
                }
                Ok(())
            })?;
            if capture_now {
                self.reset(capture(app)?);
            }
            if import {
                self.reset(selected(app)?);
            }
            return Ok(());
        }
        let mut capture_now = false;
        let mut import = false;
        let mut commit = false;
        let mut check = false;
        ui.horizontal_wrapped(|ui| -> Result<()> {
            self.palette(app, ui)?;
            ui.menu_button(key_ref("media_lab.scene_menu"), |ui| {
                capture_now = ui.button(key_ref("media_lab.capture")).clicked();
                import = ui.button(key_ref("media_lab.load_selected")).clicked();
                if ui.button(key_ref("media_lab.clear_stage")).clicked() {
                    self.reset(Vec::new());
                    ui.close();
                }
                if capture_now || import {
                    ui.close();
                }
            });
            check = ui
                .add_enabled(
                    !self.ops.is_empty(),
                    egui::Button::new(key_ref("media_lab.validate_stage")),
                )
                .clicked();
            commit = ui
                .add_enabled(
                    !self.ops.is_empty(),
                    chrome::primary(
                        ui,
                        format!(
                            "{} · {}",
                            key_ref("media_lab.insert_before"),
                            self.ops.len()
                        ),
                    ),
                )
                .clicked();
            Ok(())
        })
        .inner?;
        if capture_now {
            self.reset(capture(app)?);
        }
        if import {
            self.reset(selected(app)?);
        }
        if commit {
            self.stop();
            insert(app, &self.ops)?;
            *message = format!(
                "{} · {} / {}",
                key_ref("media_lab.inserted"),
                app.current,
                self.ops.len()
            );
        }
        if check {
            let clean = sanitize(&app.catalog, &self.ops)?;
            compile_with_assets(&app.project, &rehearse(&clean))?;
            self.last_check = Some((self.revision, app.document_revision, app.current.clone()));
            *message = key_ref("media_lab.stage_valid").into();
        } else if self.last_check.as_ref().is_some_and(|(r, d, c)| {
            *r != self.revision || *d != app.document_revision || c != &app.current
        }) {
            self.last_check = None;
            if message == key_ref("media_lab.stage_valid") {
                message.clear();
            }
        }
        if self.ops.is_empty() {
            return Ok(());
        }
        self.controls(ui, app);
        self.tick(app, ui);
        if self.layout {
            self.draw(ui, app)?;
            self.list(ui, app);
        } else {
            split(ui, 0.61, |ui, list| {
                if list {
                    self.list(ui, app);
                } else {
                    self.draw(ui, app)?;
                }
                Ok(())
            })?;
        }
        ui.collapsing(key_ref("media_lab.scene_setup"), |ui| {
            self.library(app, ui, message)
        })
        .body_returned
        .transpose()?;
        if !self.ops.is_empty() {
            self.params(app, ui)?;
        }
        self.edit(ui, app)
    }
}

fn empty_stage(ui: &mut egui::Ui, resolution: [u32; 2]) -> bool {
    let w = ui.available_width().max(120.);
    let h = (w * resolution[1] as f32 / resolution[0].max(1) as f32).clamp(160., 250.);
    let width = (h * resolution[0] as f32 / resolution[1].max(1) as f32).min(w);
    let (bounds, response) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
    let title = key_ref("media_lab.capture");
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(title);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
    if ui.is_rect_visible(bounds) {
        let painter = ui.painter();
        let rect = egui::Rect::from_center_size(bounds.center(), egui::vec2(width.max(1.), h));
        let ink = shell::studio::INK;
        let paper = egui::Color32::WHITE;
        let bg = ink.lerp_to_gamma(paper, if response.hovered() { 0.115 } else { 0.03 });
        let rule = egui::Stroke::new(1.0_f32, bg.lerp_to_gamma(paper, 0.12));
        painter.rect_filled(bounds, 6, bg);
        let guide = rect.shrink(5.);
        painter.rect_stroke(guide, 3, rule, egui::StrokeKind::Inside);
        for f in [1. / 3., 2. / 3.] {
            painter.hline(guide.x_range(), guide.top() + f * guide.height(), rule);
            painter.vline(guide.left() + f * guide.width(), guide.y_range(), rule);
        }
        shell::studio::icon(painter, rect.center() - egui::vec2(0., 12.), "scene", paper);
        let font = egui::TextStyle::Body.resolve(ui.style());
        painter.text(
            rect.center() + egui::vec2(0., 12.),
            egui::Align2::CENTER_CENTER,
            title,
            font,
            paper,
        );
        painter.text(
            rect.left_bottom() + egui::vec2(12., -10.),
            egui::Align2::LEFT_BOTTOM,
            format!("{} × {}", resolution[0], resolution[1]),
            egui::TextStyle::Small.resolve(ui.style()),
            paper.gamma_multiply(0.72),
        );
    }
    response.clicked()
}

fn duration(n: &Value) -> f64 {
    // action_duration already includes wait_after. Keep launch-only cues
    // visible for one frame even when they have no hold time.
    match field(n, "type") {
        "parallel" => preview::playback_duration(n),
        _ => preview::action_duration(n).max(0.04),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staging_uses_the_same_preview_and_never_copies_logic_or_links() {
        let mut app = super::super::tests::fixture(&egui::Context::default());
        let mut story = app.story().clone();
        story["nodes"] = json!([
            {"id":"line","type":"custom_flag","key":"nothing","value":1,"op":"set"},
            {"id":"rain","type":"effect","name":"Rain_001","tag":"weather","play":true},
            {"id":"night","type":"dayenv","day_type":2},
            {"id":"pos","type":"show","position":"M","character":"player","portrait":"normal"},
            {"id":"filter","type":"camera","name":"stage-memory","active":true},
            {"id":"hold","type":"wait","seconds":0.3},
            {"id":"end","type":"end"}
        ]);
        apply_story(&mut app, story).unwrap();
        app.selected = 5;
        let before = app.project.clone();
        let ops = capture(&mut app).unwrap();
        assert!(ops
            .iter()
            .all(|n| !matches!(field(n, "type"), "wait" | "custom_flag")
                && n.get("id").is_none()
                && n.get("goto").is_none()));
        for kind in ["show", "camera", "dayenv", "effect"] {
            assert!(ops.iter().any(|n| n["type"] == kind), "{kind} / {ops:?}");
        }
        let mut scene = Scene::default();
        scene.reset(ops);
        scene
            .add(json!({"type":"move","from":"M","to":"L1","duration":0.6,"character":"player"}))
            .unwrap();
        assert_eq!(
            preview::simulate(&scene.story, "finish")["actors"]["player"]["position"],
            "L1"
        );
        assert_eq!(app.project, before);
        app.selected = 0;
        insert(&mut app, &scene.ops).unwrap();
        assert_ne!(app.story()["start"], "line");
        assert_eq!(app.story()["nodes"][scene.ops.len() - 1]["goto"], "line");
        assert_eq!(app.story()["nodes"][scene.ops.len()]["type"], "custom_flag");
        app.undo();
        assert_eq!(app.project, before);
    }

    #[test]
    fn captured_preset_keeps_all_six_layers_and_can_reposition_without_mutating_the_source() {
        let mut app = super::super::tests::fixture(&egui::Context::default());
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(16, 9, image::Rgba([65, 120, 180, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        assets::insert(
            &mut app.project.assets,
            json!({"schema":1,"type":"image","id":"demo.bg","name":"blue","files":{"main":"bg.png"}}),
            BTreeMap::from([("bg.png".into(), Asset::from(png.into_inner()))]),
        )
        .unwrap();
        for kind in ["music", "env", "sound"] {
            assets::insert(
                &mut app.project.assets,
                json!({"schema":1,"type":"audio","id":format!("demo.{kind}"),"name":kind,
                    "audio_kind":kind,"files":{"main":"silence.wav"}}),
                BTreeMap::from([(
                    "silence.wav".into(),
                    Asset::from(assets::silence(200).unwrap()),
                )]),
            )
            .unwrap();
        }
        let mut story = app.story().clone();
        story["nodes"] = json!([
            {"id":"line","type":"background","action":"set","image":"user:demo.bg"},
            {"id":"sky","type":"effect","name":"Rain_001","tag":"weather","play":true},
            {"id":"cam","type":"camera","name":"stage-memory","active":true},
            {"id":"m","type":"music","name":"user:demo.music"},
            {"id":"a","type":"sound","kind":"env","name":"user:demo.env"},
            {"id":"fx","type":"sound","kind":"sound","name":"user:demo.sound"},
            {"id":"p","type":"show","position":"M","character":"player","portrait":"normal"},
            {"id":"gap","type":"wait","seconds":0.1},
            {"id":"end","type":"end"}
        ]);
        apply_story(&mut app, story).unwrap();
        app.selected = 7;
        let before = app.story()["nodes"].clone();
        let mut ops = capture(&mut app).unwrap();
        let actor = ops.iter_mut().find(|n| n["type"] == "show").unwrap();
        assert_eq!(actor["position"], "M");
        actor["position"] = json!("L1");
        store(&mut app, "layered", Some(&ops)).unwrap();
        let preset = &library(&app, KEY).unwrap()["layered"];
        // The chapter end clears particles. Inspect the last stage action
        // exactly as the rehearsal player does, before entering that end.
        let actions = preset.as_array().unwrap();
        let target = format!("a{}", actions.len() - 1);
        let state = preview::simulate(&rehearse(actions), &target);
        assert_eq!(state["background"], "user:demo.bg");
        assert_eq!(state["effects"][0]["tag"], "weather");
        assert_eq!(state["camera_filters"]["stage-memory"], true);
        assert_eq!(state["music"]["name"], "user:demo.music");
        assert_eq!(state["env_sound"]["name"], "user:demo.env");
        assert_eq!(state["actors"]["player"]["position"], "L1");
        assert!(!actions.iter().any(|n| n["name"] == "user:demo.sound"));
        assert_eq!(app.story()["nodes"], before);
    }

    #[test]
    fn presets_roundtrip_in_project_and_package_with_group_timing_and_no_editor_links() {
        let mut app = super::super::tests::fixture(&egui::Context::default());
        let actions = vec![
            json!({"id":"old","type":"show","position":"M","character":"player","portrait":"normal","goto":"other","_editor":{"note":"skip"}}),
            json!({"type":"parallel","actions":[
                {"type":"wait","seconds":2},
                {"type":"move","character":"player","from":"M","to":"L1","duration":0.6,"start_delay":0.2}
            ]}),
        ];
        store(&mut app, "舞台一", Some(&actions)).unwrap();
        let preset = library(&app, KEY).unwrap()["舞台一"].clone();
        assert!(
            preset[0].get("id").is_none()
                && preset[0].get("goto").is_none()
                && preset[0].get("_editor").is_none()
        );
        assert_eq!(preset[1]["actions"][1]["start_delay"], 0.2);
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("test");
        app.project.save_to(&root).unwrap();
        let project = Project::open(&root).unwrap();
        assert_eq!(project.stories["main"]["_editor"][KEY]["舞台一"], preset);
        let package = project.export(&tmp.path().join("test.lommod")).unwrap();
        let reopened = Project::open(&package).unwrap();
        assert_eq!(reopened.stories["main"]["_editor"][KEY]["舞台一"], preset);
        store(&mut app, "舞台一", None).unwrap();
        assert!(library(&app, KEY).unwrap().get("舞台一").is_none());
    }

    #[test]
    fn rejects_gameplay_and_nested_raw_without_a_partial_insert() {
        let mut app = super::super::tests::fixture(&egui::Context::default());
        let before = app.project.clone();
        for bad in [
            json!({"type":"custom_flag","key":"bad","value":1}),
            json!({"type":"parallel","actions":[{"type":"wait","seconds":2},{"type":"raw","code":"x()"}]}),
            json!({"type":"wait","seconds":-2}),
        ] {
            assert!(insert(&mut app, std::slice::from_ref(&bad)).is_err());
            assert!(store(&mut app, "bad", Some(&[bad])).is_err());
        }
        assert_eq!(app.project, before);
    }

    #[test]
    fn scratch_ui_edits_and_plays_privately_with_layout_mode() {
        let ctx = egui::Context::default();
        let mut app = super::super::tests::fixture(&ctx);
        let before = app.project.clone();
        let mut scene = Scene::default();
        scene.reset(vec![
            json!({"type":"show","position":"M","character":"player","portrait":"normal"}),
            json!({"type":"wait","seconds":0.2}),
        ]);
        scene.select(0);
        for i in 0..6 {
            scene.layout = i < 3;
            if i == 3 {
                scene.play(&mut app);
            }
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(980., 720.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        egui::ScrollArea::vertical()
                            .show(ui, |ui| scene.ui(ui, &mut app, &mut String::new()).unwrap());
                    });
                },
            );
        }
        assert!(scene.elapsed.unwrap_or(0.) > 0.);
        assert_eq!(app.project, before);
    }
}
