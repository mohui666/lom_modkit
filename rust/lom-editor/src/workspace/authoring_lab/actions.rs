use super::*;

#[derive(Debug, PartialEq)]
struct Place {
    center: Center,
    chapter: String,
    node: String,
    asset: String,
    variable: Option<lab::Symbol>,
}
impl Place {
    fn from_app(app: &App) -> Self {
        Self {
            center: app.center,
            chapter: app.current.clone(),
            node: id(&app.story()["nodes"][app.selected]).to_owned(),
            asset: if app.center == Center::Assets {
                app.asset_selection.clone()
            } else {
                String::new()
            },
            variable: None,
        }
    }
    fn matches(&self, app: &App) -> bool {
        self.center == app.center
            && self.chapter == app.current
            && self.node == id(&app.story()["nodes"][app.selected])
            && (app.center != Center::Assets || self.asset == app.asset_selection)
    }
}

#[derive(Default)]
pub(super) struct History {
    places: VecDeque<Place>,
    at: usize,
}
impl History {
    pub(super) fn visit(&mut self, app: &App) {
        if app.auto
            || !matches!(
                app.center,
                Center::Node
                    | Center::Chapter
                    | Center::Assets
                    | Center::Events
                    | Center::Tasks
                    | Center::Manifest
                    | Center::Initial
            )
        {
            return;
        }
        if self.places.get(self.at).is_some_and(|p| p.matches(app)) {
            return;
        }
        self.push(Place::from_app(app));
    }
    pub(super) fn variable(&mut self, app: &App, symbol: &lab::Symbol) {
        let mut place = Place::from_app(app);
        place.variable = Some(symbol.clone());
        self.push(place);
    }
    fn push(&mut self, place: Place) {
        if self.places.get(self.at) == Some(&place) {
            return;
        }
        self.places.truncate(self.at + 1);
        self.places.push_back(place);
        if self.places.len() > 128 {
            self.places.pop_front();
        }
        self.at = self.places.len() - 1;
    }
    pub(super) fn can_go(&self, forward: bool) -> bool {
        if forward {
            self.at + 1 < self.places.len()
        } else {
            self.at > 0
        }
    }
}

pub(super) struct Clip {
    pub(super) chapter: String,
    pub(super) steps: Vec<Value>,
    pub(super) actors: Vec<(String, String)>,
}
impl Clip {
    fn new(chapter: &str, steps: &[Value]) -> Self {
        let mut actors = Vec::new();
        let mut seen = BTreeSet::new();
        for step in steps {
            let step = if lab::is_disabled(step) {
                &step["_editor"]["suspended"]["original"]
            } else {
                step
            };
            for n in lom_core::parallel::actions(step)
                .iter()
                .chain(step["cues"].as_array().into_iter().flatten())
            {
                if let Some((id, portrait)) = crate::forms::gallery::step_face(n) {
                    if seen.insert(id) {
                        actors.push((id.to_owned(), portrait.to_owned()));
                    }
                }
            }
        }
        Self {
            chapter: chapter.into(),
            steps: steps.to_vec(),
            actors,
        }
    }
}
pub(super) enum Repeat {
    Cue {
        actor: String,
        value: Value,
    },
    Add {
        chapter: String,
        node: Value,
    },
    Patch {
        kind: String,
        fields: Vec<(String, Option<Value>)>,
    },
}
impl Repeat {
    pub(super) fn title(&self, cat: &Catalog) -> String {
        match self {
            Self::Cue { value, .. } => crate::i18n::message(
                "authoring.extra.cue",
                &[("v0", (cat.node_label(value)).to_string())],
            ),
            Self::Add { node, .. } => crate::i18n::message(
                "authoring.actions.again",
                &[("v0", (cat.node_label(node)).to_string())],
            ),
            Self::Patch { kind, fields } => format!(
                "{} · {}",
                cat.label(kind),
                fields
                    .iter()
                    .map(|(k, _)| super::fields(cat, kind)
                        .iter()
                        .find(|r| r[0] == *k)
                        .and_then(|r| r[1].as_str())
                        .unwrap_or(k))
                    .collect::<Vec<_>>()
                    .join("、")
            ),
        }
    }
}

impl AuthoringLab {
    pub(super) fn navigate(&mut self, app: &mut App, forward: bool) {
        let mut cursor = self.history.at;
        while let Some(index) = if forward {
            cursor.checked_add(1)
        } else {
            cursor.checked_sub(1)
        } {
            let Some(place) = self.history.places.get(index) else {
                break;
            };
            cursor = index;
            let Some(pos) = locate(&app.project, &place.chapter, &place.node) else {
                continue;
            };
            if !app.open_center(place.center) {
                return;
            }
            app.current.clone_from(&place.chapter);
            app.auto = false;
            app.search.clear();
            app.reveal_for_reading(pos, place.node.clone());
            app.center = place.center;
            if place.center == Center::Assets {
                app.development_panel.open = false;
                app.asset_selection.clone_from(&place.asset);
            }
            if let Some(symbol) = &place.variable {
                self.variables.choose(&app.project, symbol.clone());
                self.page = PAGES.iter().position(|v| v.0 == "impact").unwrap_or(0);
                app.open_dev_authoring();
            }
            app.sync_preview_selection();
            self.history.at = index;
            return;
        }
    }
    pub(in super::super) fn remember_clip(&mut self, chapter: &str, steps: &[Value]) {
        if steps.is_empty() {
            return;
        }
        if let Some(old) = self
            .clips
            .iter()
            .position(|c| c.chapter == chapter && c.steps == steps)
        {
            if let Some(clip) = self.clips.remove(old) {
                self.clips.push_front(clip);
            }
            return;
        }
        self.clips.push_front(Clip::new(chapter, steps));
        self.clips.truncate(30);
    }
    pub(in super::super) fn inherit_line(&self, s: &Value, index: usize, node: &mut Value) {
        if self.recipes.inherit.is_empty() {
            return;
        }
        let Some(ns) = s["nodes"].as_array() else {
            return;
        };
        if let Some(old) = ns
            .iter()
            .take(index.saturating_add(1))
            .rev()
            .find(|n| kind(n) == "say")
        {
            lab::inherit(old, node, &self.recipes.inherit);
        }
    }
    pub(in super::super) fn remember_add(&mut self, chapter: &str, n: &Value) {
        if lab::simple_step(n) && !matches!(kind(n), "say" | "develop" | "event_result") {
            self.repeat = Some(Repeat::Add {
                chapter: chapter.into(),
                node: n.clone(),
            });
        }
    }
    pub(in super::super) fn remember_edit(&mut self, chapter: &str, old: &Value, new: &Value) {
        if kind(old) != kind(new) || id(old) != id(new) || lab::is_disabled(old) || old == new {
            return;
        }
        if kind(new) == "say" && old["cues"] != new["cues"] {
            let before = old["cues"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            let after = new["cues"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            if before.len() <= after.len() {
                if let Some((_, cue)) = after
                    .iter()
                    .enumerate()
                    .find(|(i, cue)| before.get(*i) != Some(*cue))
                {
                    self.repeat = Some(Repeat::Cue {
                        actor: txt(new, "character").to_owned(),
                        value: cue.clone(),
                    });
                    return;
                }
            }
        }
        if let Some(Repeat::Add {
            chapter: source,
            node,
        }) = &mut self.repeat
        {
            if source == chapter
                && id(node) == id(old)
                && kind(node) == kind(old)
                && lab::simple_step(new)
            {
                *node = new.clone();
                return;
            }
        }
        let keys = old
            .as_object()
            .into_iter()
            .chain(new.as_object())
            .flat_map(|o| o.keys())
            .collect::<BTreeSet<_>>();
        let fields = keys
            .into_iter()
            .filter(|k| {
                !matches!(k.as_str(), "text" | "speaker_name" | "voice" | "recording")
                    && old.get(*k) != new.get(*k)
                    && lab::editable_scalar(kind(new), k)
                    && !new[*k].is_object()
                    && !new[*k].is_array()
            })
            .map(|k| (k.clone(), new.get(k).cloned()))
            .collect::<Vec<_>>();
        if !fields.is_empty() {
            self.repeat = Some(Repeat::Patch {
                kind: kind(new).into(),
                fields,
            });
        }
    }
    pub(super) fn repeat_last(&mut self, app: &mut App) -> Result<()> {
        let repeat = self
            .repeat
            .as_mut()
            .context(crate::i18n::key("authoring.actions.first"))?;
        match repeat {
            Repeat::Cue { actor, value } => {
                let mut next = app.story().clone();
                for i in app.selected_indices() {
                    let row = next["nodes"]
                        .get_mut(i)
                        .context(crate::i18n::key("authoring.actions.changed"))?;
                    ensure!(
                        kind(row) == "say",
                        crate::i18n::message("authoring.extra.say", &[("v0", (i + 1).to_string())])
                    );
                    let mut cue = value.clone();
                    if cue["character"] == *actor && row["character"].is_string() {
                        cue["character"] = row["character"].clone();
                    }
                    // Reuse an exact matching phrase only at the original position.
                    // Otherwise use the first valid glyph, avoiding tags, addresses
                    // and partial graphemes in the destination line.
                    if lom_core::cues::prefix(row, &cue).is_none() {
                        let (at, word) = lom_core::cues::grapheme_positions(row)
                            .find_map(|(_, word, at)| Some((at?, word)))
                            .context(crate::i18n::key("authoring.extra.anchor"))?;
                        cue["word"] = json!(word);
                        cue["at"] = json!(at);
                    }
                    if row.get("cues").is_none() {
                        row["cues"] = json!([]);
                    }
                    let cues = row["cues"]
                        .as_array_mut()
                        .context(crate::i18n::key("authoring.extra.invalid"))?;
                    ensure!(
                        cues.len() < lom_core::cues::MAX,
                        crate::i18n::key("authoring.extra.full")
                    );
                    cues.push(cue);
                }
                app.apply_story_edit(next)?;
                message(app, crate::i18n::key("authoring.extra.cue_hint"));
            }
            Repeat::Add { node, chapter } => {
                let mut next = node.clone();
                if let Some(o) = next.as_object_mut() {
                    o.remove("id");
                    o.remove("goto");
                    o.remove("_editor");
                }
                let ports = flow_edit::ports(app.story(), app.selected);
                ensure!(
                    ports.len() == 1,
                    crate::i18n::key("authoring.actions.single")
                );
                let pos = Insert::default().run(app, vec![next])?;
                chapter.clone_from(&app.current);
                *node = app.story()["nodes"][pos].clone();
            }
            Repeat::Patch { kind: ty, fields } => {
                let mut story = app.story().clone();
                let indices = app.selected_indices();
                for i in &indices {
                    let n = story["nodes"]
                        .get_mut(*i)
                        .context(crate::i18n::key("authoring.actions.changed"))?;
                    ensure!(
                        kind(n) == ty && !lab::is_disabled(n),
                        crate::i18n::message(
                            "authoring.actions.mismatch",
                            &[("v0", (i + 1).to_string()), ("v1", app.catalog.label(ty))]
                        )
                    );
                    let original = n.clone();
                    for (field, value) in fields.iter() {
                        if let Some(value) = value {
                            n[field] = value.clone();
                        } else if let Some(o) = n.as_object_mut() {
                            o.remove(field);
                        }
                    }
                    recordings::reconcile(&original, n);
                }
                let title = repeat.title(&app.catalog);
                app.apply_story_edit(story)?;
                message(
                    app,
                    crate::i18n::message(
                        "authoring.actions.repeated",
                        &[
                            ("title", (title).to_string()),
                            ("v0", (indices.len()).to_string()),
                        ],
                    ),
                );
            }
        }
        Ok(())
    }
}

impl App {
    pub(in super::super) fn authoring_shortcuts(&mut self, ctx: &egui::Context) -> bool {
        if ctx.memory(|m| m.top_modal_layer().is_some()) {
            return false;
        }
        let Some(repeat) = ctx.input_mut(|input| {
            let (index, repeat) = input.events.iter().enumerate().find_map(|(index, e)| {
                let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    repeat: false,
                    ..
                } = e
                else {
                    return None;
                };
                if modifiers.is_none() && *key == egui::Key::F4 {
                    Some((index, true))
                } else if modifiers.matches_exact(egui::Modifiers::COMMAND)
                    && *key == egui::Key::Slash
                {
                    Some((index, false))
                } else {
                    None
                }
            })?;
            input.events.remove(index);
            Some(repeat)
        }) else {
            return false;
        };
        let result = if repeat {
            let mut dock = std::mem::take(&mut self.authoring_lab);
            let result = dock.repeat_last(self);
            self.authoring_lab = dock;
            result
        } else {
            branch::toggle(self, "")
        };
        if let Err(err) = result {
            if repeat {
                self.error = Some(crate::error_ui::capture(err));
            } else {
                self.authoring_lab.select("branch");
                self.authoring_lab.error = Some(format!("{err:#}"));
                self.open_dev_authoring();
            }
        }
        true
    }
    pub(in super::super) fn authoring_context(&mut self, ui: &mut egui::Ui, index: usize) {
        let disabled = lab::is_disabled(&self.story()["nodes"][index]);
        if !disabled
            && ui
                .button(crate::i18n::key("authoring.extra.wrap"))
                .clicked()
        {
            self.authoring_lab.select("branch");
            self.open_dev_authoring();
            ui.close();
        }
        if ui
            .button(crate::i18n::key("authoring.extra.impact"))
            .clicked()
        {
            self.authoring_lab.variables.inspect = true;
            self.authoring_lab.select("impact");
            self.open_dev_authoring();
            ui.close();
        }
        ui.menu_button(crate::i18n::key("authoring.actions.tools"), |ui| {
            let mut page = None;
            if ui
                .button(if disabled {
                    crate::i18n::key("authoring.actions.restore")
                } else {
                    crate::i18n::key("authoring.actions.disable")
                })
                .clicked()
            {
                ui.close();
                if let Err(err) = branch::toggle(self, "") {
                    self.authoring_lab.select("branch");
                    self.authoring_lab.error = Some(format!("{err:#}"));
                    self.open_dev_authoring();
                }
                return;
            }
            if ui
                .button(crate::i18n::key("authoring.actions.park"))
                .clicked()
            {
                ui.close();
                if let Err(err) = range(self).and_then(|(a, b)| branch::park(self, a, b, "")) {
                    self.error = Some(crate::error_ui::capture(err));
                }
                return;
            }
            if ui
                .button(crate::i18n::key("authoring.actions.pin"))
                .clicked()
            {
                self.authoring_lab
                    .split
                    .pin(&self.project, &self.current, index);
                page = Some("split");
            }
            if ui
                .button(crate::i18n::key("authoring.actions.save"))
                .clicked()
            {
                self.authoring_lab.library.mode = 1;
                page = Some("library");
            }
            if ui
                .button(crate::i18n::key("authoring.actions.cycle"))
                .clicked()
            {
                self.authoring_lab.dialogue.pasted = false;
                page = Some("dialogue");
            }
            if let Some(page) = page {
                self.authoring_lab.select(page);
                self.open_dev_authoring();
                ui.close();
            }
        });
    }
    pub(in super::super) fn disabled_properties(&mut self, ui: &mut egui::Ui) -> bool {
        let n = &self.story()["nodes"][self.selected];
        if !lab::is_disabled(n) {
            return false;
        }
        ui.heading(crate::i18n::key("authoring.actions.off"));
        ui.label(label(self, &n["_editor"]["suspended"]["original"]));
        ui.small(crate::i18n::message(
            "authoring.actions.resume",
            &[(
                "v0",
                n["goto"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| crate::i18n::key("authoring.extra.end")),
            )],
        ));
        if ui
            .button(crate::i18n::key("authoring.actions.restore"))
            .clicked()
        {
            if let Err(err) = branch::toggle(self, "") {
                self.error = Some(crate::error_ui::capture(err));
            }
        }
        true
    }
}

impl App {
    pub(in super::super) fn authoring_group_context(
        &mut self,
        ui: &mut egui::Ui,
        section: usize,
        group: Option<usize>,
    ) {
        let parent = &self.story()["_editor"]["sections"][section];
        let item = group.map(|g| &parent["groups"][g]).unwrap_or(parent);
        let Some((a, b)) = authoring::bounds(self.story(), item) else {
            return;
        };
        let disabled = (a..=b).all(|i| lab::is_disabled(&self.story()["nodes"][i]));
        let selected = ui
            .button(crate::i18n::key("authoring.extra.select_group"))
            .clicked();
        let toggle = ui
            .button(if disabled {
                crate::i18n::key("authoring.extra.restore_group")
            } else {
                crate::i18n::key("authoring.extra.disable_group")
            })
            .clicked();
        let branch = ui
            .button(crate::i18n::key("authoring.extra.wrap"))
            .clicked();
        let clipboard = ui
            .button(crate::i18n::key("authoring.extra.copy_group"))
            .clicked();
        let park = ui
            .button(crate::i18n::key("authoring.actions.park"))
            .clicked();
        if !(selected || toggle || branch || clipboard || park) {
            return;
        }
        let title = txt(item, "title").to_owned();
        ui.close();
        self.select_step(a, false, false);
        self.multiselect = (a..=b).collect();
        if clipboard {
            self.copy_to_system(ui.ctx());
        } else if branch {
            self.authoring_lab.select("branch");
            self.open_dev_authoring();
        } else if toggle || park {
            let result = if park {
                branch::park(self, a, b, &title)
            } else if disabled {
                lab::restore_range(self.story(), a, b).and_then(|next| self.apply_story_edit(next))
            } else if (a..=b).any(|i| lab::is_disabled(&self.story()["nodes"][i])) {
                Err(anyhow::anyhow!(crate::i18n::key("authoring.extra.nested")))
            } else {
                branch::toggle(self, "")
            };
            if let Err(err) = result {
                self.authoring_lab.select("branch");
                self.authoring_lab.error = Some(format!("{err:#}"));
                self.open_dev_authoring();
            }
        }
    }
}
