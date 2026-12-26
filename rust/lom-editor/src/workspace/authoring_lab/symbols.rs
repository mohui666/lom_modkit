use super::*;

#[derive(Default)]
pub(super) struct Variables {
    index: lab::VariableIndex,
    revision: Option<u64>,
    filter: String,
    keys: Vec<lab::Symbol>,
    selected: Option<lab::Symbol>,
    note: String,
    story_note: Option<String>,
    new_name: String,
    rename: Option<(String, u64, lab::Edits)>,
    pub(super) inspect: bool,
    impact: Option<(String, u64, Vec<usize>, lab::Impact)>,
}
fn note_home<'a>(project: &'a Project, symbol: &lab::Symbol) -> Option<(&'a str, &'a str)> {
    project.stories.iter().find_map(|(sid, s)| {
        s["_editor"]["variable_notes"][symbol.domain.code()][&symbol.name]
            .as_str()
            .map(|v| (sid.as_str(), v))
    })
}
fn update_note(app: &mut App, symbol: &lab::Symbol, text: &str) -> Result<()> {
    let sid = note_home(&app.project, symbol)
        .map(|(sid, _)| sid)
        .or_else(|| {
            app.project.manifest["entry"]
                .as_str()
                .filter(|sid| app.project.stories.contains_key(*sid))
        })
        .unwrap_or(&app.current);
    let mut edits = lab::Edits::default();
    let chapter = edits.chapter(&app.project, sid)?;
    for part in [
        &chapter["_editor"],
        &chapter["_editor"]["variable_notes"],
        &chapter["_editor"]["variable_notes"][symbol.domain.code()],
    ] {
        ensure!(
            part.is_null() || part.is_object(),
            crate::i18n::key("authoring.symbols.invalid")
        );
    }
    let table = &mut chapter["_editor"]["variable_notes"][symbol.domain.code()];
    if text.trim().is_empty() {
        if let Some(o) = table.as_object_mut() {
            o.remove(&symbol.name);
        }
    } else {
        table[&symbol.name] = json!(text.trim());
    }
    commit(app, edits, &crate::i18n::key("authoring.symbols.saved"))
}
fn site_label(site: &lab::Site) -> String {
    let doc = match &site.doc {
        lab::Document::Chapter(s) => s.as_str(),
        lab::Document::Manifest => "作品设置",
        lab::Document::Scenario => "事件与任务",
    };
    let doc = if matches!(site.doc, lab::Document::Chapter(_)) {
        doc.to_owned()
    } else {
        tr(doc)
    };
    format!(
        "{}{}  {doc} / {}  ·  {}",
        if site.write {
            crate::i18n::key("authoring.symbols.write")
        } else {
            crate::i18n::key("authoring.symbols.read")
        },
        if site.dormant {
            tr("（停用）")
        } else {
            String::new()
        },
        site.node,
        site.path
    )
}
fn visit_site(app: &mut App, site: &lab::Site) {
    match &site.doc {
        lab::Document::Chapter(sid) => {
            if site.node.is_empty() || !go(app, sid, &site.node) {
                if let Some(s) = app.project.stories.get(sid) {
                    let start = txt(s, "start").to_owned();
                    go(app, sid, &start);
                }
                if site.path.starts_with("/_editor/parked") {
                    message(app, crate::i18n::key("authoring.symbols.held"));
                } else {
                    message(
                        app,
                        crate::i18n::message(
                            "authoring.symbols.reference",
                            &[("sid", (sid).to_string()), ("v0", (site.path).to_string())],
                        ),
                    );
                }
            }
        }
        lab::Document::Manifest => {
            app.open_center(Center::Manifest);
        }
        lab::Document::Scenario => {
            if site.path.starts_with("/tasks/") {
                if app.open_center(Center::Tasks) {
                    app.scenario_selection.task = Some(site.node.clone());
                }
            } else if app.open_center(Center::Events) {
                app.scenario_selection.event = Some(site.node.clone());
            }
        }
    }
}
fn site_list(app: &mut App, ui: &mut egui::Ui, refs: &[lab::Site]) {
    let row_height = list_row_height(ui);
    egui::ScrollArea::vertical()
        .id_salt("refs")
        .max_height(232.)
        .show_rows(ui, row_height, refs.len(), |ui, rows| {
            for i in rows {
                let ref_ = &refs[i];
                let line = site_label(ref_);
                if ui
                    .add(egui::Button::new(&line).frame(false).truncate())
                    .on_hover_text(line)
                    .clicked()
                {
                    visit_site(app, ref_);
                }
            }
        });
}
impl Variables {
    fn label(&self, key: &lab::Symbol) -> String {
        let mut value = tr(key.domain.label());
        if self.index.shares_story_key(key) {
            value.push_str(" + ");
            value.push_str(&tr(lab::Domain::EventFlag.label()));
        }
        value
    }
    fn lifetime(&self, key: &lab::Symbol) -> String {
        let mut value = tr(key.domain.lifetime());
        if self.index.shares_story_key(key) {
            value.push_str(" + ");
            value.push_str(&tr(lab::Domain::EventFlag.lifetime()));
        }
        value
    }
    pub(super) fn choose(&mut self, p: &Project, symbol: lab::Symbol) {
        self.note = note_home(p, &symbol)
            .map(|(_, s)| s.to_owned())
            .unwrap_or_default();
        // A standalone StoryKeyList entry can already have its own note
        // before the author adds the first matching MOD award.
        self.story_note = if self.index.shares_story_key(&symbol) {
            note_home(p, &lab::Symbol::new(lab::Domain::EventFlag, &symbol.name))
                .map(|(_, text)| text.to_owned())
        } else {
            None
        };
        self.new_name.clear();
        self.rename = None;
        self.selected = Some(symbol);
    }
    fn filter_keys(&mut self) {
        let filter = self.filter.trim().to_lowercase();
        self.keys = self
            .index
            .all
            .keys()
            .filter(|key| {
                filter.is_empty()
                    || key.name.to_lowercase().contains(&filter)
                    || self.label(key).to_lowercase().contains(&filter)
            })
            .cloned()
            .collect();
    }
    fn scan(&mut self, app: &App) {
        self.index = lab::VariableIndex::scan(&app.project);
        self.revision = Some(app.document_revision);
        self.rename = None;
        self.filter_keys();
        if let Some(key) = self
            .selected
            .as_ref()
            .filter(|s| self.index.all.contains_key(*s))
            .cloned()
            .or_else(|| self.keys.first().cloned())
        {
            self.choose(&app.project, key);
        } else {
            self.selected = None;
        }
    }
    pub(super) fn show(
        &mut self,
        app: &mut App,
        ui: &mut egui::Ui,
        history: &mut actions::History,
    ) -> Result<()> {
        let rescan = ui
            .horizontal_wrapped(|ui| {
                ui.strong(crate::i18n::key("authoring.symbols.variables"));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.filter)
                            .desired_width(186.)
                            .hint_text(crate::i18n::key("authoring.symbols.find")),
                    )
                    .changed()
                {
                    self.filter_keys();
                }
                if ui
                    .add(chrome::primary(
                        ui,
                        crate::i18n::key("authoring.symbols.analyze"),
                    ))
                    .clicked()
                {
                    self.inspect = true;
                }
                ui.small_button(crate::i18n::key("authoring.symbols.rescan"))
                    .clicked()
            })
            .inner;
        if self.revision != Some(app.document_revision) || rescan {
            self.scan(app);
        }
        if self.inspect {
            let indices = app.selected_indices();
            let ids = indices
                .iter()
                .map(|i| id(&app.story()["nodes"][*i]).to_owned())
                .collect();
            self.impact = Some((
                app.current.clone(),
                app.document_revision,
                indices,
                lab::impact(&app.project, &self.index, &app.current, &ids),
            ));
            self.inspect = false;
        }
        if let Some((sid, rev, positions, report)) = &self.impact {
            if app.document_revision == *rev {
                let close = ui
                    .horizontal_wrapped(|ui| {
                        ui.strong(crate::i18n::message(
                            "authoring.symbols.scope",
                            &[
                                ("v0", (sid).to_string()),
                                ("v1", (positions.len()).to_string()),
                                ("v2", (report.affected.len()).to_string()),
                            ],
                        ));
                        ui.small_button(crate::i18n::key("authoring.symbols.close"))
                            .clicked()
                    })
                    .inner;
                show_report(app, ui, report);
                if close {
                    self.impact = None;
                }
            } else {
                ui.small(crate::i18n::key("authoring.symbols.stale"));
            }
            ui.separator();
        }
        if self.index.has_script {
            ui.small(crate::i18n::key("authoring.symbols.scripts"));
        }
        if self.keys.is_empty() {
            ui.label(crate::i18n::key("authoring.symbols.empty"));
            return Ok(());
        }
        let mut choose = None;
        ui.columns(2, |cols| -> Result<()> {
            let ui = &mut cols[0];
            ui.small(crate::i18n::message(
                "authoring.symbols.columns",
                &[("v0", (self.keys.len()).to_string())],
            ));
            let row_height = list_row_height(ui);
            egui::ScrollArea::vertical()
                .id_salt("symbols")
                .max_height(308.)
                .show_rows(ui, row_height, self.keys.len(), |ui, rows| {
                    for i in rows {
                        let key = &self.keys[i];
                        let refs = &self.index.all[key];
                        let writes = refs.iter().filter(|s| s.write).count();
                        let line = crate::i18n::message(
                            "authoring.symbols.counts",
                            &[
                                ("v0", (key.name).to_string()),
                                ("v1", self.label(key)),
                                ("v2", (writes).to_string()),
                                ("v3", (refs.len() - writes).to_string()),
                            ],
                        );
                        if ui
                            .add(
                                egui::Button::selectable(self.selected.as_ref() == Some(key), line)
                                    .truncate(),
                            )
                            .on_hover_text(self.lifetime(key))
                            .clicked()
                        {
                            choose = Some(key.clone());
                        }
                    }
                });
            if let Some(key) = choose.take() {
                history.variable(app, &key);
                self.choose(&app.project, key);
            }
            self.details(app, &mut cols[1])
        })
    }
    fn details(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<()> {
        let Some(key) = self.selected.clone() else {
            return Ok(());
        };
        let Some(refs) = self.index.all.get(&key) else {
            ui.label(crate::i18n::key("authoring.symbols.missing"));
            return Ok(());
        };
        ui.strong(format!(
            "{} · {} · {}",
            key.name,
            self.label(&key),
            self.lifetime(&key)
        ));
        if let Some(note) = &self.story_note {
            ui.small(format!("{} · {note}", tr(lab::Domain::EventFlag.label())));
        }
        let save = ui
            .horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.note)
                        .desired_width(210.)
                        .hint_text(crate::i18n::key("authoring.symbols.note")),
                );
                ui.button(crate::i18n::key("authoring.symbols.save"))
                    .clicked()
            })
            .inner;
        if save {
            update_note(app, &key, &self.note)?;
            return Ok(());
        }
        if key.domain.renameable() {
            let plan = ui
                .horizontal_wrapped(|ui| {
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut self.new_name)
                                .desired_width(160.)
                                .hint_text(crate::i18n::key("authoring.symbols.name")),
                        )
                        .changed()
                    {
                        self.rename = None;
                    }
                    ui.button(crate::i18n::key("authoring.symbols.preview"))
                        .clicked()
                })
                .inner;
            if plan {
                let edits = lab::rename_symbol(&app.project, &key, &self.new_name)?;
                edits.check(&app.project, &app.catalog.data)?;
                self.rename = Some((self.new_name.trim().into(), app.document_revision, edits));
            }
            if let Some((name, revision, _)) = &self.rename {
                if *revision == app.document_revision {
                    ui.label(crate::i18n::message(
                        "authoring.symbols.changes",
                        &[
                            ("v0", (key.name).to_string()),
                            ("v1", (name).to_string()),
                            ("v2", (refs.len()).to_string()),
                        ],
                    ));
                    if ui
                        .add(chrome::primary(
                            ui,
                            crate::i18n::key("authoring.symbols.confirm"),
                        ))
                        .clicked()
                    {
                        let (name, _, edits) = self
                            .rename
                            .take()
                            .context(crate::i18n::key("authoring.symbols.expired"))?;
                        commit(app, edits, &crate::i18n::key("authoring.symbols.updated"))?;
                        self.choose(&app.project, lab::Symbol::new(key.domain, &name));
                        return Ok(());
                    }
                }
            }
        }
        site_list(app, ui, refs);
        Ok(())
    }
}
fn show_report(app: &mut App, ui: &mut egui::Ui, r: &lab::Impact) {
    ui.small(crate::i18n::key("authoring.symbols.estimate"));
    if r.uncertain {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            crate::i18n::key("authoring.symbols.dynamic"),
        );
    }
    for (title, rows) in [("下游分支", &r.decisions), ("结局与停点", &r.outputs)] {
        ui.collapsing(format!("{} · {}", tr(title), rows.len()), |ui| {
            let row_height = list_row_height(ui);
            egui::ScrollArea::vertical()
                .id_salt(title)
                .max_height(150.)
                .show_rows(ui, row_height, rows.len(), |ui, visible| {
                    for i in visible {
                        let (sid, nid) = &rows[i];
                        if ui.small_button(format!("{sid} / {nid}")).clicked() {
                            go(app, sid, nid);
                        }
                    }
                });
        });
    }
    for (key, sites) in &r.users {
        ui.collapsing(
            crate::i18n::message(
                "authoring.symbols.reads",
                &[
                    ("v0", (key.name).to_string()),
                    ("v1", (sites.len()).to_string()),
                ],
            ),
            |ui| site_list(app, ui, sites),
        );
    }
    ui.collapsing(
        crate::i18n::message(
            "authoring.symbols.related",
            &[
                ("v0", (r.events.len()).to_string()),
                ("v1", (r.tasks.len()).to_string()),
                ("v2", (r.tests.len()).to_string()),
            ],
        ),
        |ui| {
            for key in &r.events {
                if ui
                    .small_button(crate::i18n::message(
                        "authoring.symbols.event",
                        &[("key", (key).to_string())],
                    ))
                    .clicked()
                    && app.open_center(Center::Events)
                {
                    app.scenario_selection.event = Some(key.clone());
                }
            }
            for key in &r.tasks {
                if ui
                    .small_button(crate::i18n::message(
                        "authoring.symbols.task",
                        &[("key", (key).to_string())],
                    ))
                    .clicked()
                    && app.open_center(Center::Tasks)
                {
                    app.scenario_selection.task = Some(key.clone());
                }
            }
            for (sid, case) in &r.tests {
                ui.label(crate::i18n::message(
                    "authoring.symbols.test",
                    &[("sid", (sid).to_string()), ("case", (case).to_string())],
                ));
            }
        },
    );
}

#[cfg(test)]
#[test]
fn linked_flag_preview_lists_all_references_and_commits_one_undo() {
    let ctx = egui::Context::default();
    let mut app = super::tests::app(&ctx);
    let mut p = Project::new();
    p.stories.get_mut("main").unwrap()["nodes"] = json!([
        {"id":"say1","type":"flag","flag":"visit"},
        {"id":"end1","type":"end"},
        {"id":"gate","type":"free_trigger","script":"main","position":"Center","when_flag_clear":"visit"}
    ]);
    p.manifest["campaign"]["triggers"] = json!([
        {"type":"position","script":"main","position":"Secret","when_flag_set":"visit"}
    ]);
    app.install(p);
    let mut panel = Variables::default();
    panel.scan(&app);
    panel.filter = tr(lab::Domain::EventFlag.label());
    panel.filter_keys();
    let key = lab::Symbol::new(lab::Domain::Flag, "visit");
    assert_eq!(panel.keys.as_slice(), std::slice::from_ref(&key));
    assert_eq!(panel.index.all[&key].len(), 3);
    assert!(panel
        .lifetime(&key)
        .contains(&tr(lab::Domain::EventFlag.lifetime())));
    panel.choose(&app.project, key.clone());
    let edits = lab::rename_symbol(&app.project, &key, "visited").unwrap();
    panel.rename = Some(("visited".into(), app.document_revision, edits));
    let output = ctx.run(Default::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| panel.details(&mut app, ui).unwrap());
    });
    assert!(!output.shapes.is_empty());
    assert_eq!(app.story()["nodes"][0]["flag"], "visit");
    let (_, _, plan) = panel.rename.take().unwrap();
    commit(&mut app, plan, "rename").unwrap();
    assert_eq!(app.story()["nodes"][2]["when_flag_clear"], "visited");
    assert_eq!(
        app.project.manifest["campaign"]["triggers"][0]["when_flag_set"],
        "visited"
    );
    app.undo();
    assert_eq!(app.story()["nodes"][0]["flag"], "visit");
    assert_eq!(app.story()["nodes"][2]["when_flag_clear"], "visit");
    assert_eq!(
        app.project.manifest["campaign"]["triggers"][0]["when_flag_set"],
        "visit"
    );
}
