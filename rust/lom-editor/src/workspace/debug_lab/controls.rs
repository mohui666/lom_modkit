use super::*;
use model::{Profiles, Source};

const BASIC_WATCH: [(&str, &str); 4] = [
    ("sister", "affinity:sister1"),
    ("money", "stat:money"),
    ("mental", "stat:mental"),
    ("date", "date:current"),
];

#[derive(Default)]
pub(super) struct Controls {
    pub focused: Option<Source>,
    pub last_step: Option<(String, usize, u32)>,
    new_watch: String,
    live: BTreeMap<String, String>,
    profiles: Option<(PathBuf, Profiles)>,
    profile: String,
    delete: bool,
    pub notice: String,
}

pub(super) enum Action {
    None,
    Play,
    RunTo,
    Jump(Source),
}

fn button(ui: &mut egui::Ui, id: &str, enabled: bool) -> bool {
    ui.add_enabled(enabled, egui::Button::new(t(id))).clicked()
}

fn value_input(ui: &mut egui::Ui, key: &str, value: &mut String, hint: &str, width: f32) {
    if key.starts_with("quest:") {
        let current = if value.is_empty() {
            t(hint)
        } else {
            session::display(key, value)
        };
        egui::ComboBox::from_id_salt(("quest-state", key, hint))
            .selected_text(current)
            .width(width)
            .show_ui(ui, |ui| {
                if hint == "unchanged" {
                    ui.selectable_value(value, String::new(), t(hint));
                }
                for state in model::QUEST_STATES {
                    ui.selectable_value(value, state.into(), t(state))
                        .on_hover_text(state);
                }
            });
    } else {
        let placeholder = if key == "date:current" {
            "2-3-1".into()
        } else {
            t(hint)
        };
        ui.add(
            egui::TextEdit::singleline(value)
                .hint_text(placeholder)
                .desired_width(width),
        );
    }
}

impl DebugLab {
    pub(super) fn toolbar(&mut self, ui: &mut egui::Ui, at: &Source, disabled: bool) -> Action {
        let mut action = Action::None;
        let client = &mut self.client;
        ui.horizontal_wrapped(|ui| {
            let active = client.fresh() && client.status["state"] == "running";
            if active {
                if client.status["paused"] == true {
                    if ui
                        .add_enabled(client.paused(), chrome::primary(ui, t("continue")))
                        .on_hover_text(t("continue_help"))
                        .clicked()
                    {
                        client.command("continue", "", "");
                    }
                    if button(ui, "step", client.paused()) {
                        client.command("step", "", "");
                    }
                } else {
                    let waiting = client.status["pending"] == true;
                    if ui
                        .add_enabled(client.ready() && !waiting, chrome::primary(ui, t("pause")))
                        .clicked()
                    {
                        client.command("pause", "", "");
                    }
                }
                if client.status["until"] == true && button(ui, "cancel", client.ready()) {
                    client.command("cancel", "", "");
                }
            } else {
                let playable = !disabled && !at.1.is_empty();
                if ui
                    .add_enabled(playable, chrome::primary(ui, t("launch")))
                    .on_hover_text(t("scope"))
                    .clicked()
                {
                    self.enabled = true;
                    action = Action::Play;
                }
                let label = self
                    .entry
                    .as_ref()
                    .filter(|(script, _)| script == &at.0)
                    .map(|(_, node)| t("run_entry").replace("{id}", &short(node, 18)))
                    .unwrap_or_else(|| t("run_to"));
                if ui
                    .add_enabled(playable, egui::Button::new(label))
                    .on_hover_text(t("run_help"))
                    .clicked()
                {
                    self.enabled = true;
                    action = Action::RunTo;
                }
                ui.separator();
                ui.checkbox(&mut self.enabled, t("enable"))
                    .on_hover_text(t("scope"));
            }
            if client.request.is_empty() {
                chrome::note(ui, t("isolated")).on_hover_text(t("scope"));
            }
        });
        if disabled {
            chrome::note(ui, t("disabled"));
        }
        if !client.request.is_empty() {
            ui.horizontal_wrapped(|ui| {
                let state = if client.finished {
                    "closed"
                } else if !client.connected {
                    "waiting"
                } else if !client.fresh() {
                    "disconnected"
                } else if client.status["state"] == "callbacks" {
                    "callbacks"
                } else if client.status["paused"] == true {
                    "paused"
                } else if client.status["pending"] == true {
                    "pending"
                } else {
                    "running"
                };
                ui.strong(t(state)).on_hover_text(&client.request);
                if let Some((script, node)) = source(&client.status) {
                    let pos = format!(
                        "{script}/{node} · {} #{}",
                        field(&client.status, "type"),
                        session::number(&client.status, "occurrence")
                    );
                    if ui.link(short(&pos, 56)).on_hover_text(pos).clicked() {
                        action = Action::Jump((script, node));
                    }
                    let reason = field(&client.status, "reason");
                    if client.status["paused"] == true && !reason.is_empty() {
                        ui.label(t(reason));
                    }
                    ui.small(format!("Host {}", field(&client.status, "host")));
                }
                if !client.notice.is_empty() {
                    ui.label(&client.notice);
                }
                if client.journal.capped {
                    ui.weak(t("limit"));
                }
            });
        }
        for warning in [&client.error, &self.controls.notice] {
            if !warning.is_empty() {
                ui.colored_label(ui.visuals().warn_fg_color, warning);
            }
        }
        action
    }

    pub(super) fn stops(
        &mut self,
        ui: &mut egui::Ui,
        at: &Source,
        disabled: bool,
        jump: &mut Option<Source>,
    ) {
        let count = self
            .settings
            .stops
            .values()
            .map(BTreeMap::len)
            .sum::<usize>();
        let active = self.settings.active(&at.0, &at.1);
        ui.horizontal_wrapped(|ui| {
            chrome::title(ui, t("stops"));
            chrome::note(ui, format!("{count} / 512"));
            if count != 0
                && button(
                    ui,
                    if active { "remove_stop" } else { "add_stop" },
                    !at.1.is_empty() && (active || !disabled),
                )
            {
                self.toggle(at.clone());
            }
        });
        if self.settings.stops.is_empty() {
            ui.add_space(3.);
            ui.strong(t("no_stops"));
            chrome::note(ui, t("gutter_help"));
            ui.horizontal_wrapped(|ui| {
                if button(ui, "add_stop", !disabled && !at.1.is_empty()) {
                    self.toggle(at.clone());
                }
                chrome::note(ui, short(&format!("{}/{}", at.0, at.1), 34));
            });
            return;
        }
        let focus = self.controls.focused.get_or_insert_with(|| at.clone());
        if !self.settings.active(&focus.0, &focus.1) {
            if let Some((script, id)) = self
                .settings
                .stops
                .iter()
                .find_map(|(s, rows)| rows.first_key_value().map(|(n, _)| (s, n)))
            {
                *focus = (script.clone(), id.clone());
            }
        }
        let Some(stop) = self
            .settings
            .stops
            .get_mut(&focus.0)
            .and_then(|m| m.get_mut(&focus.1))
        else {
            return;
        };
        let mut remove = None;
        let mut watch = None;
        ui.horizontal_wrapped(|ui| {
            let label = format!("{}/{}", focus.0, focus.1);
            if ui.link(short(&label, 30)).on_hover_text(label).clicked() {
                *jump = Some(focus.clone());
            }
            ui.label(t("hit"));
            ui.add(
                egui::DragValue::new(&mut stop.hit)
                    .range(0..=50_000)
                    .speed(0.15),
            );
            ui.small(t("each"));
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t("condition"));
            let prior = stop.key.clone();
            ui.add(
                egui::TextEdit::singleline(&mut stop.key)
                    .desired_width(168.)
                    .hint_text(t("always")),
            );
            egui::ComboBox::from_id_salt("condition-key")
                .width(72.)
                .selected_text(t("watch"))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut stop.key, String::new(), t("always"));
                    for key in self.settings.watch.keys() {
                        ui.selectable_value(&mut stop.key, key.clone(), key);
                    }
                    if self.settings.watch.is_empty() {
                        for key in [
                            "stat:mental",
                            "affinity:sister1",
                            "custom_flag:count",
                            "date:current",
                        ] {
                            ui.selectable_value(&mut stop.key, key.into(), key);
                        }
                    }
                });
            if !stop.key.is_empty() {
                if prior != stop.key {
                    if stop.key == "date:current" {
                        stop.value = "1-1-1".into();
                    } else if stop.key.starts_with("quest:") {
                        stop.value = "active".into();
                    } else if prior == "date:current" || prior.starts_with("quest:") {
                        stop.value = "1".into();
                    }
                }
                let text = stop.key.starts_with("quest:")
                    || stop.key.starts_with("event_task:")
                    || stop.key == "date:current";
                if text && !matches!(stop.op.as_str(), "==" | "!=") {
                    stop.op = "==".into();
                }
                egui::ComboBox::from_id_salt("condition-op")
                    .width(58.)
                    .selected_text(&stop.op)
                    .show_ui(ui, |ui| {
                        for op in model::OPS.iter().take(if text { 2 } else { 6 }) {
                            ui.selectable_value(&mut stop.op, (*op).into(), *op);
                        }
                    });
                value_input(ui, &stop.key, &mut stop.value, "condition", 98.);
            }
            if !stop.key.is_empty() && ui.small_button(t("add_watch")).clicked() {
                watch = Some(stop.key.trim().to_owned());
            }
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("f5-stops")
            .max_height(130.)
            .show(ui, |ui| {
                for (script, nodes) in &self.settings.stops {
                    for (id, stop) in nodes {
                        ui.push_id((script, id), |ui| {
                            ui.horizontal(|ui| {
                                if ui.small_button("×").on_hover_text(t("remove")).clicked() {
                                    remove = Some((script.clone(), id.clone()));
                                }
                                let hit = if stop.hit == 0 {
                                    String::new()
                                } else {
                                    format!("#{} ", stop.hit)
                                };
                                let term = if stop.key.is_empty() {
                                    String::new()
                                } else {
                                    format!("{} {} {}", stop.key, stop.op, stop.value)
                                };
                                let label = format!("{script}/{id}  {hit}{term}");
                                if ui
                                    .add(
                                        egui::Button::selectable(
                                            focus.0 == *script && focus.1 == *id,
                                            &label,
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&label)
                                    .clicked()
                                {
                                    *focus = (script.clone(), id.clone());
                                    *jump = Some(focus.clone());
                                }
                            });
                        });
                    }
                }
            });
        chrome::note(ui, t("next_run"));
        if let Some((s, n)) = remove {
            self.settings.toggle(&s, &n);
        }
        if let Some(key) = watch {
            self.add_watch(&key);
            if self.controls.notice.is_empty() {
                self.page = Page::Watch;
            }
        }
    }

    fn add_watch(&mut self, key: &str) {
        self.controls.notice.clear();
        if let Err(e) = model::check_key(key) {
            self.controls.notice = e.to_string();
            return;
        }
        if self.settings.watch.len() >= 32 && !self.settings.watch.contains_key(key) {
            self.controls.notice = t("max_watch");
            return;
        }
        self.settings.watch.entry(key.into()).or_default();
        self.enabled = true;
        self.controls.new_watch.clear();
    }

    pub(super) fn watchers(&mut self, ui: &mut egui::Ui, selected: Option<&str>) {
        ui.horizontal_wrapped(|ui| {
            chrome::title(ui, t("watch_items"));
            chrome::note(ui, format!("{} / 32", self.settings.watch.len()));
            if !self.settings.watch.is_empty() && ui.link(t("presets")).clicked() {
                self.page = Page::Presets;
            }
        });
        ui.horizontal_wrapped(|ui| {
            let input = ui.add(
                egui::TextEdit::singleline(&mut self.controls.new_watch)
                    .hint_text("custom_flag:count")
                    .desired_width(192.),
            );
            if ui.button(t("add_watch")).clicked()
                || input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
            {
                let key = self.controls.new_watch.trim().to_owned();
                self.add_watch(&key);
            }
            ui.menu_button(t("examples"), |ui| {
                for value in [
                    "date:current",
                    "stat:money",
                    "stat:mental",
                    "affinity:sister1",
                    "item:misc:2001",
                    "item:book:user:showcase.lantern_breath",
                    "custom_flag:count",
                    "flag:INTRO",
                    "game_flag:M20008",
                    "quest:showcase3_manual",
                    "persistent:showcase3_runs",
                    "talent:user:showcase.awakening",
                    "event_task:task",
                    "event_var:visits",
                ] {
                    if ui.button(value).clicked() {
                        self.controls.new_watch = value.into();
                        ui.close();
                    }
                }
            });
            if let Some(key) = selected {
                if ui.button(t("from_step")).on_hover_text(key).clicked() {
                    self.add_watch(key);
                }
            }
            if self.client.paused()
                && self.client.status["watch"].as_object().is_some_and(|m| {
                    m.keys()
                        .any(|k| !k.starts_with("talent:") && k != "date:current")
                })
                && ui.button(t("restore")).clicked()
            {
                self.client.command("restore", "", "");
            }
        });
        if self.settings.watch.is_empty() {
            ui.horizontal_wrapped(|ui| {
                chrome::note(ui, t("quick_add"));
                for (name, key) in BASIC_WATCH {
                    if ui.button(t(name)).on_hover_text(key).clicked() {
                        self.add_watch(key);
                    }
                }
            });
        }
        chrome::note(ui, t("watch_help"));
        let client = &mut self.client;
        let mut cmd = None;
        let mut drop = None;
        let cfg = &mut self.settings;
        let mut keys: BTreeSet<&str> = cfg.watch.keys().map(String::as_str).collect();
        for list in ["watch", "unknown"] {
            let more = client.status[list]
                .as_object()
                .into_iter()
                .flat_map(|m| m.keys())
                .take(32);
            keys.extend(more.map(String::as_str));
        }
        for key in keys {
            let current = field(&client.status["watch"], key);
            let issue = field(&client.status["unknown"], key);
            let readonly = key.starts_with("talent:") || key == "date:current";
            ui.push_id(key, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if cfg.watch.contains_key(key) {
                        if ui.small_button("×").on_hover_text(t("remove")).clicked() {
                            drop = Some(key.to_owned());
                        }
                    } else {
                        ui.weak("·").on_hover_text(t("bound"));
                    }
                    let name = BASIC_WATCH
                        .iter()
                        .find(|&&(_, k)| k == key)
                        .map_or_else(|| key.to_owned(), |(id, _)| t(id));
                    let response = ui
                        .link(name)
                        .on_hover_text(format!("{key}\n{}", t("history")));
                    if response.clicked() || response.secondary_clicked() {
                        self.records.history(key);
                        self.page = Page::Changes;
                    }
                    let old = client.journal.before.get(key);
                    if let Some(old) = old {
                        ui.weak(format!("{} →", session::display(key, old)));
                    }
                    if !issue.is_empty() {
                        ui.colored_label(ui.visuals().warn_fg_color, issue);
                    } else if !current.is_empty() {
                        let mut text = RichText::new(format!(
                            "{}{}",
                            session::display(key, current),
                            old.map(|v| session::delta(v, current)).unwrap_or_default()
                        ))
                        .strong();
                        if let Some(age) = client
                            .journal
                            .flash
                            .get(key)
                            .map(Instant::elapsed)
                            .filter(|age| *age < Duration::from_secs(2))
                        {
                            text = text
                                .background_color(ui.visuals().selection.bg_fill)
                                .color(ui.visuals().selection.stroke.color);
                            ui.ctx().request_repaint_after(Duration::from_secs(2) - age);
                        }
                        ui.label(text);
                    } else {
                        ui.weak(t("next"));
                    }
                    if readonly {
                        ui.weak(t("readonly"));
                        return;
                    }
                    if client.status["paused"] == true && !current.is_empty() {
                        let input = self.controls.live.entry(key.into()).or_default();
                        value_input(ui, key, input, "temporary", 98.);
                        if button(ui, "set", client.paused() && !input.trim().is_empty()) {
                            cmd = Some((key.to_owned(), input.trim().to_owned()));
                        }
                    }
                });
            });
        }
        if let Some(key) = drop {
            if cfg.watch.remove(&key).is_none() {
                self.controls.notice = t("bound");
            }
            self.controls.live.remove(&key);
        }
        if let Some((key, value)) = cmd {
            client.command("set", &key, &value);
        }
    }

    pub(super) fn presets(&mut self, ui: &mut egui::Ui, project: &Project) {
        let path = model::profile_path(project);
        if self
            .controls
            .profiles
            .as_ref()
            .is_none_or(|(p, _)| *p != path)
        {
            match model::read_profiles(&path) {
                Ok(rows) => self.controls.profiles = Some((path.clone(), rows)),
                Err(e) => {
                    self.controls.notice = e.to_string();
                    self.controls.profiles = Some((path.clone(), Profiles::new()));
                }
            }
        }
        let Some((_, profiles)) = &mut self.controls.profiles else {
            return;
        };
        let name = &mut self.controls.profile;
        let mut save = None;
        ui.horizontal_wrapped(|ui| {
            chrome::title(ui, t("profiles"));
            chrome::note(ui, format!("{} / 64", profiles.len()));
        });
        ui.horizontal_wrapped(|ui| {
            if !profiles.is_empty() {
                egui::ComboBox::from_id_salt("f5-profile")
                    .selected_text(t("profiles"))
                    .show_ui(ui, |ui| {
                        for id in profiles.keys() {
                            if ui.selectable_value(name, id.clone(), id).changed() {
                                self.controls.delete = false;
                            }
                        }
                    });
            }
            if ui
                .add(
                    egui::TextEdit::singleline(name)
                        .desired_width(144.)
                        .hint_text(t("preset_name")),
                )
                .changed()
            {
                self.controls.delete = false;
            }
            let id = name.trim();
            let exists = profiles.contains_key(id);
            if exists && ui.button(t("load")).clicked() {
                self.settings = profiles[id].clone();
                self.enabled = true;
                self.controls.notice.clear();
                self.controls.focused = None;
                self.controls.delete = false;
            }
            if button(
                ui,
                if exists { "overwrite" } else { "save" },
                !id.is_empty(),
            ) {
                save = Some(true);
            }
            if exists
                && ui
                    .button(t(if self.controls.delete {
                        "confirm_remove"
                    } else {
                        "remove"
                    }))
                    .clicked()
            {
                if self.controls.delete {
                    save = Some(false);
                } else {
                    self.controls.delete = true;
                }
            }
            if self.settings.watch.values().any(|s| !s.is_empty())
                && ui.small_button(t("reset")).clicked()
            {
                for value in self.settings.watch.values_mut() {
                    value.clear();
                }
            }
        });
        if let Some(keep) = save {
            match model::save_profile(&path, name.trim(), keep.then_some(&self.settings)) {
                Ok(rows) => {
                    *profiles = rows;
                    self.controls.notice = t(if keep { "saved" } else { "removed" });
                    if !keep {
                        name.clear();
                    }
                }
                Err(e) => self.controls.notice = e.to_string(),
            }
            self.controls.delete = false;
        }
        chrome::note(ui, t("presets_help"));
        if self.settings.watch.is_empty() && ui.link(t("first_watch")).clicked() {
            self.page = Page::Watch;
        }
        for (key, initial) in &mut self.settings.watch {
            ui.push_id(key, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.monospace(key);
                    if key.starts_with("talent:") || key == "date:current" {
                        ui.weak(t("readonly"));
                        return;
                    }
                    value_input(ui, key, initial, "unchanged", 144.);
                    if let Some(current) = self.client.status["watch"][key.as_str()].as_str() {
                        if ui.small_button(t("capture")).clicked() {
                            *initial = current.into();
                        }
                    }
                    if !initial.is_empty() && ui.small_button("×").clicked() {
                        initial.clear();
                    }
                });
            });
        }
    }
}
