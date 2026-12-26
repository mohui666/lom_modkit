use super::*;

pub(super) struct Outline {
    pub(super) creating: bool,
    names: String,
    prefix: String,
    start: usize,
    padding: usize,
    group: String,
    chain: bool,
    pending: Option<(u64, Vec<(String, Value)>)>,
    chapter: String,
    revision: Option<u64>,
    sections: Vec<lab::Section>,
    expanded: BTreeSet<usize>,
    rows: Vec<Row>,
    rename: Option<(usize, String)>,
}
#[derive(Clone, Copy)]
enum Row {
    Title(usize),
    Link(usize, usize),
    Step(usize),
}
impl Default for Outline {
    fn default() -> Self {
        Self {
            creating: false,
            names: String::new(),
            prefix: "chapter".into(),
            start: 1,
            padding: 2,
            group: String::new(),
            chain: true,
            pending: None,
            chapter: String::new(),
            revision: None,
            sections: vec![],
            expanded: BTreeSet::new(),
            rows: vec![],
            rename: None,
        }
    }
}
impl Outline {
    fn count(section: &lab::Section) -> String {
        crate::i18n::message(
            "authoring.outline.steps",
            &[("count", (section.end - section.start + 1).to_string())],
        )
    }

    fn target(&self, name: &str, at: usize) -> String {
        let mut label = crate::i18n::message(
            "authoring.outline.target",
            &[("v0", short(name, 32)), ("v1", (at + 1).to_string())],
        );
        if let Ok(i) = self.sections.binary_search_by_key(&at, |s| s.start) {
            label.push_str("  ·  ");
            label.push_str(&Self::count(&self.sections[i]));
        }
        label
    }

    fn refresh(&mut self) {
        self.rows.clear();
        for (i, section) in self.sections.iter().enumerate() {
            self.rows.push(Row::Title(i));
            if self.expanded.contains(&section.start) {
                self.rows
                    .extend((0..section.branches.len()).map(|j| Row::Link(i, j)));
                self.rows
                    .extend((section.start..=section.end).map(Row::Step));
            }
        }
    }
    pub(super) fn show(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<()> {
        if self.creating {
            return self.create(app, ui);
        }
        if self.chapter != app.current || self.revision != Some(app.document_revision) {
            if self.chapter != app.current {
                self.expanded.clear();
            }
            self.chapter.clone_from(&app.current);
            self.sections = lab::outline(app.story())?;
            self.revision = Some(app.document_revision);
            self.rename = None;
            self.refresh();
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong(crate::i18n::message(
                "authoring.outline.count",
                &[
                    ("v0", (self.chapter).to_string()),
                    ("v1", (self.sections.len()).to_string()),
                ],
            ));
            if ui
                .small_button(crate::i18n::key("authoring.outline.collapse"))
                .clicked()
            {
                self.expanded.clear();
                self.refresh();
            }
            if ui
                .small_button(crate::i18n::key("authoring.outline.expand"))
                .clicked()
            {
                self.expanded = self.sections.iter().map(|s| s.start).collect();
                self.refresh();
            }
            if ui
                .small_button(crate::i18n::key("authoring.outline.split_at"))
                .clicked()
            {
                self.rename = Some((
                    app.selected,
                    txt(
                        &app.story()["nodes"][app.selected]["_editor"],
                        "outline_title",
                    )
                    .to_owned(),
                ));
            }
            ui.small(crate::i18n::key("authoring.outline.hint"));
        });
        if let Some((i, name)) = &mut self.rename {
            let (save, cancel) = ui
                .horizontal_wrapped(|ui| {
                    ui.label(crate::i18n::message(
                        "authoring.outline.start",
                        &[("v0", (*i + 1).to_string())],
                    ));
                    ui.add(
                        egui::TextEdit::singleline(name)
                            .desired_width(216.)
                            .hint_text(crate::i18n::key("authoring.outline.auto")),
                    );
                    (
                        ui.button(crate::i18n::key("authoring.outline.save"))
                            .clicked(),
                        ui.small_button(crate::i18n::key("authoring.outline.cancel"))
                            .clicked(),
                    )
                })
                .inner;
            if save {
                ensure!(
                    name.chars().count() <= 80,
                    crate::i18n::key("authoring.outline.length")
                );
                let mut s = app.story().clone();
                let n = s["nodes"]
                    .get_mut(*i)
                    .context(crate::i18n::key("authoring.outline.missing"))?;
                ensure!(
                    !lab::is_disabled(n)
                        && n.is_object()
                        && (n["_editor"].is_object() || n["_editor"].is_null()),
                    crate::i18n::key("authoring.outline.restore")
                );
                if name.trim().is_empty() {
                    if let Some(o) = n["_editor"].as_object_mut() {
                        o.remove("outline_title");
                    }
                } else {
                    n["_editor"]["outline_title"] = json!(name.trim());
                }
                app.apply_story_edit(s)?;
            }
            if save || cancel {
                self.rename = None;
            }
        }
        let jump = if ui.available_width() >= 800. {
            ui.columns(2, |columns| {
                let jump = self.table(app, &mut columns[0]);
                self.selected_section(app, &mut columns[1]).or(jump)
            })
        } else {
            self.table(app, ui)
        };
        if let Some(i) = jump {
            if app.open_center(Center::Node) {
                app.search.clear();
                app.reveal_for_reading(i, id(&app.story()["nodes"][i]).to_owned());
            }
        }
        Ok(())
    }
    fn selected_section(&self, app: &mut App, ui: &mut egui::Ui) -> Option<usize> {
        let index = self
            .sections
            .partition_point(|s| s.start <= app.selected)
            .checked_sub(1)?;
        let current = self.sections.get(index)?;
        let start = current.start;
        let end = current.end;
        let n = end.checked_sub(start)?.checked_add(1)?;
        ui.horizontal_wrapped(|ui| {
            chrome::title(ui, crate::i18n::key("authoring.outline.selected"));
            let range = if start == end {
                crate::i18n::message(
                    "authoring.branch.single",
                    &[("at", (start + 1).to_string())],
                )
            } else {
                crate::i18n::message(
                    "authoring.branch.range",
                    &[
                        ("v0", (start + 1).to_string()),
                        ("v1", (end + 1).to_string()),
                    ],
                )
            };
            ui.label(range);
            if ui
                .button(crate::i18n::key("authoring.outline.select_segment"))
                .clicked()
                && app.open_center(Center::Node)
            {
                app.search.clear();
                app.select_step(start, false, false);
                app.select_step(end, true, false);
            }
        });
        let mut jump = None;
        let row_height = list_row_height(ui);
        egui::ScrollArea::vertical()
            .id_salt(("outline-selection", &self.chapter, start))
            .max_height(292.)
            .show_rows(ui, row_height, n + current.branches.len(), |ui, visible| {
                for row in visible {
                    if let Some((name, target)) = current.branches.get(row) {
                        let name = self.target(name, *target);
                        if ui
                            .add_sized(
                                [ui.available_width(), row_height],
                                egui::Button::new(name).truncate(),
                            )
                            .clicked()
                        {
                            jump = Some(*target);
                        }
                    } else {
                        let at = start + row - current.branches.len();
                        let node = &app.story()["nodes"][at];
                        let text = format!("{:02}  {}", at + 1, label(app, node));
                        if ui
                            .add_sized(
                                [ui.available_width(), row_height],
                                egui::Button::selectable(at == app.selected, &text).truncate(),
                            )
                            .on_hover_text(&text)
                            .clicked()
                        {
                            jump = Some(at);
                        }
                    }
                }
            });
        jump
    }
    fn table(&mut self, app: &App, ui: &mut egui::Ui) -> Option<usize> {
        let mut refresh = false;
        let mut jump = None;
        let row_height = list_row_height(ui);
        egui::ScrollArea::vertical()
            .id_salt(("outline", &self.chapter))
            .max_height(356.)
            .show_rows(ui, row_height, self.rows.len(), |ui, visible| {
                for row in visible {
                    ui.push_id(row, |ui| {
                        ui.horizontal(|ui| match self.rows[row] {
                            Row::Title(i) => {
                                let section = &self.sections[i];
                                let open = self.expanded.contains(&section.start);
                                if ui
                                    .small_button(if open {
                                        crate::i18n::key("authoring.outline.fold")
                                    } else {
                                        crate::i18n::key("authoring.outline.open")
                                    })
                                    .clicked()
                                {
                                    if open {
                                        self.expanded.remove(&section.start);
                                    } else {
                                        self.expanded.insert(section.start);
                                    }
                                    refresh = true;
                                }
                                if ui
                                    .small_button(crate::i18n::key("authoring.outline.rename"))
                                    .clicked()
                                {
                                    self.rename = Some((section.start, section.title.clone()));
                                }
                                let step = &app.story()["nodes"][section.start];
                                let title = if section.title.is_empty() {
                                    label(app, step)
                                } else {
                                    section.title.clone()
                                };
                                let line = format!(
                                    "{:02}  ·  {}  ·  {}  {}",
                                    section.start + 1,
                                    Self::count(section),
                                    app.catalog.node_label(step),
                                    title
                                );
                                if ui
                                    .add(
                                        egui::Button::selectable(
                                            (section.start..=section.end).contains(&app.selected),
                                            line,
                                        )
                                        .truncate(),
                                    )
                                    .clicked()
                                {
                                    jump = Some(section.start);
                                }
                            }
                            Row::Link(i, j) => {
                                let (name, target) = &self.sections[i].branches[j];
                                ui.add_space(32.);
                                if ui
                                    .add(
                                        egui::Button::new(self.target(name, *target))
                                            .frame(false)
                                            .truncate(),
                                    )
                                    .clicked()
                                {
                                    jump = Some(*target);
                                }
                            }
                            Row::Step(i) => {
                                ui.add_space(48.);
                                let n = &app.story()["nodes"][i];
                                if ui
                                    .add(
                                        egui::Button::selectable(
                                            app.selected == i,
                                            format!("{:02}  ·  {}", i + 1, label(app, n)),
                                        )
                                        .truncate(),
                                    )
                                    .clicked()
                                {
                                    jump = Some(i);
                                }
                            }
                        })
                    });
                }
            });
        if refresh {
            self.refresh();
        }
        jump
    }
    fn create(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<()> {
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::i18n::key("authoring.outline.prefix"));
            changed |= ui
                .add(egui::TextEdit::singleline(&mut self.prefix).desired_width(96.))
                .changed();
            ui.label(crate::i18n::key("authoring.outline.from"));
            changed |= ui.add(egui::DragValue::new(&mut self.start)).changed();
            ui.label(crate::i18n::key("authoring.outline.digits"));
            changed |= ui
                .add(egui::DragValue::new(&mut self.padding).range(1..=16))
                .changed();
            ui.label(crate::i18n::key("authoring.outline.group"));
            changed |= ui
                .add(egui::TextEdit::singleline(&mut self.group).desired_width(133.))
                .changed();
            changed |= ui
                .checkbox(&mut self.chain, crate::i18n::key("authoring.outline.chain"))
                .changed();
        });
        changed |= ui
            .add(
                egui::TextEdit::multiline(&mut self.names)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY)
                    .hint_text(crate::i18n::key("authoring.outline.titles")),
            )
            .changed();
        if changed {
            self.pending = None;
        }
        if ui
            .add(chrome::primary(
                ui,
                crate::i18n::key("authoring.outline.preview"),
            ))
            .clicked()
        {
            self.pending = Some((
                app.document_revision,
                lab::chapters(
                    &app.project,
                    &self.names,
                    self.prefix.trim(),
                    self.start,
                    self.padding,
                    &self.group,
                    self.chain,
                )?,
            ));
        }
        if let Some((revision, chapters)) = &self.pending {
            if *revision != app.document_revision {
                ui.small(crate::i18n::key("authoring.outline.stale"));
                return Ok(());
            }
            let row_height = list_row_height(ui);
            egui::ScrollArea::vertical()
                .id_salt("new-chapters")
                .max_height(170.)
                .show_rows(ui, row_height, chapters.len(), |ui, range| {
                    for i in range {
                        let (sid, s) = &chapters[i];
                        let to = s["nodes"][1]["next_script"]
                            .as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| crate::i18n::key("authoring.outline.end"));
                        ui.label(format!("{sid}  ·  {} → {to}", txt(s, "title")));
                    }
                });
            if ui
                .button(crate::i18n::message(
                    "authoring.outline.make",
                    &[("v0", (chapters.len()).to_string())],
                ))
                .clicked()
            {
                let first = chapters
                    .first()
                    .context(crate::i18n::key("authoring.outline.need"))?
                    .0
                    .clone();
                ensure!(
                    chapters
                        .iter()
                        .all(|(k, _)| !app.project.stories.contains_key(k)),
                    crate::i18n::key("authoring.outline.conflict")
                );
                let edits = lab::Edits {
                    stories: chapters.iter().cloned().collect(),
                    ..Default::default()
                };
                commit(
                    app,
                    edits,
                    &crate::i18n::message(
                        "authoring.outline.created",
                        &[("v0", (chapters.len()).to_string())],
                    ),
                )?;
                go(app, &first, "say1");
                self.pending = None;
                self.names.clear();
                self.creating = false;
            }
        }
        Ok(())
    }
}
