use super::*;

#[derive(Default)]
pub(super) struct Library {
    pub(super) mode: usize,
    insert: Insert,
    name: String,
    template: Option<lab::Template>,
    published: String,
    args: BTreeMap<String, Value>,
    source: String,
    sync: Option<SyncPlan>,
}
struct SyncPlan {
    revision: u64,
    source: lab::Link,
    body: Vec<Value>,
    targets: Vec<lab::SyncTarget>,
    checked: BTreeSet<(String, String)>,
}
impl Library {
    pub(super) fn show(
        &mut self,
        app: &mut App,
        ui: &mut egui::Ui,
        recipes: &mut Recipes,
        clips: &mut VecDeque<actions::Clip>,
    ) -> Result<()> {
        self.insert.picker(ui, app);
        match self.mode {
            1 => self.templates(app, ui, recipes),
            2 => self.links(app, ui),
            _ => self.history(app, ui, clips),
        }
    }
    fn history(
        &mut self,
        app: &mut App,
        ui: &mut egui::Ui,
        clips: &mut VecDeque<actions::Clip>,
    ) -> Result<()> {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(chrome::primary(
                    ui,
                    crate::i18n::key("authoring.library.copy_selection"),
                ))
                .clicked()
            {
                // The outer dock is temporarily detached during drawing.
                // Use the same copy path and de-duplication as Ctrl+C.
                std::mem::swap(&mut app.authoring_lab.clips, clips);
                app.copy_to_system(ui.ctx());
                std::mem::swap(&mut app.authoring_lab.clips, clips);
            }
            if ui
                .button(crate::i18n::key("authoring.library.template"))
                .clicked()
            {
                self.mode = 1;
            }
            if ui
                .button(crate::i18n::key("authoring.library.linked"))
                .clicked()
            {
                self.mode = 2;
            }
            if !clips.is_empty()
                && ui
                    .small_button(crate::i18n::key("authoring.library.clear"))
                    .clicked()
            {
                clips.clear();
            }
        });
        if clips.is_empty() {
            let current = &app.story()["nodes"][app.selected];
            ui.separator();
            chrome::title(ui, crate::i18n::key("authoring.library.empty"));
            chrome::note(ui, crate::i18n::key("authoring.library.clipboard_help"));
            if current.is_object() {
                ui.horizontal_wrapped(|ui| {
                    crate::forms::gallery::step_avatar(
                        ui,
                        current,
                        Vec2::splat(32.),
                        egui::Sense::hover(),
                    );
                    ui.strong(crate::i18n::key("authoring.branch.original"));
                    ui.label(short(&label(app, current), 48));
                });
            }
            return Ok(());
        }
        chrome::note(ui, crate::i18n::key("authoring.library.clipboard_help"));
        let mut paste = None;
        let mut remove = None;
        egui::ScrollArea::vertical()
            .id_salt("copied-steps")
            .max_height(330.)
            .show(ui, |ui| {
                for (i, entry) in clips.iter().enumerate() {
                    ui.push_id(i, |ui| {
                        let Some(first) = entry.steps.first() else {
                            return;
                        };
                        ui.horizontal_wrapped(|ui| {
                            for (actor, face) in entry.actors.iter().take(3) {
                                let (rect, response) =
                                    ui.allocate_exact_size(Vec2::splat(32.), egui::Sense::hover());
                                crate::forms::gallery::thumbnail(ui, rect, actor, Some(face), true);
                                response.on_hover_text(preview::character_display_name(
                                    &app.project,
                                    actor,
                                ));
                            }
                            ui.strong(crate::i18n::message(
                                "authoring.library.count",
                                &[
                                    ("v0", (entry.chapter).to_string()),
                                    ("v1", (entry.steps.len()).to_string()),
                                ],
                            ));
                            if !entry.actors.is_empty() {
                                let names = entry
                                    .actors
                                    .iter()
                                    .map(|(actor, _)| {
                                        preview::character_display_name(&app.project, actor)
                                    })
                                    .collect::<Vec<_>>()
                                    .join("、");
                                ui.label(format!(
                                    "{} · {}",
                                    crate::i18n::key("authoring.library.actors"),
                                    short(&names, 23)
                                ))
                                .on_hover_text(names);
                            }
                            ui.label(short(&label(app, first), 34));
                            if ui
                                .button(crate::i18n::key("authoring.library.paste"))
                                .clicked()
                            {
                                paste = Some(i);
                            }
                            if ui
                                .small_button(crate::i18n::key("authoring.batch.remove"))
                                .clicked()
                            {
                                remove = Some(i);
                            }
                        });
                        if entry.steps.len() > 1 {
                            ui.collapsing(crate::i18n::key("authoring.library.expand"), |ui| {
                                row_preview(ui, app, &entry.steps, 144.)
                            });
                        }
                        ui.separator();
                    });
                }
            });
        if let Some(index) = paste {
            let block = &clips[index].steps;
            ensure!(
                !block.iter().any(lab::is_disabled),
                crate::i18n::key("authoring.library.inactive")
            );
            if block.iter().all(lab::simple_step)
                && block
                    .windows(2)
                    .all(|pair| pair[0].get("goto").is_none() || pair[0]["goto"] == pair[1]["id"])
            {
                self.insert.run(app, block.clone())?;
            } else {
                ensure!(
                    flow_edit::ports(app.story(), app.selected).len() <= 1,
                    crate::i18n::key("authoring.library.normal")
                );
                let old = std::mem::replace(&mut app.clipboard, block.clone());
                app.paste();
                app.clipboard = old;
            }
        }
        if let Some(i) = remove {
            clips.remove(i);
        }
        Ok(())
    }
    fn templates(&mut self, app: &mut App, ui: &mut egui::Ui, recipes: &mut Recipes) -> Result<()> {
        let mut capture = false;
        let mut load = false;
        let mut delete = false;
        ui.horizontal_wrapped(|ui| {
            capture = ui
                .add(chrome::primary(
                    ui,
                    crate::i18n::key("authoring.library.capture"),
                ))
                .clicked();
            ui.separator();
            let saved = recipes
                .templates
                .keys()
                .map(|k| (k.clone(), k.clone()))
                .collect::<Vec<_>>();
            load = choices(
                ui,
                "template",
                &mut self.published,
                &saved,
                "本机模板",
                155.,
            );
            if !self.published.is_empty() {
                delete = ui
                    .small_button(crate::i18n::key("authoring.library.remove_local"))
                    .clicked();
            }
        });
        if capture {
            let (a, b) = range(app)?;
            self.template = Some(lab::Template {
                steps: lab::fragment_content(app.story(), a, b)?,
                params: Vec::new(),
            });
            self.name.clear();
            self.published.clear();
            self.args.clear();
        }
        if delete {
            recipes.templates.remove(&self.published);
            recipes.save()?;
            self.published.clear();
            message(app, crate::i18n::key("authoring.library.removed"));
        }
        if load {
            self.template = recipes.templates.get(&self.published).cloned();
            self.name.clone_from(&self.published);
            self.args.clear();
        }
        let Some(template) = &mut self.template else {
            ui.small(crate::i18n::key("authoring.library.template_help"));
            return Ok(());
        };
        let save = ui
            .horizontal_wrapped(|ui| {
                ui.label(crate::i18n::key("authoring.library.name"));
                ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(175.));
                ui.button(if self.published == self.name && !self.name.is_empty() {
                    crate::i18n::key("authoring.library.update")
                } else {
                    crate::i18n::key("authoring.library.save")
                })
                .clicked()
            })
            .inner;
        if ui
            .collapsing(crate::i18n::key("authoring.library.params"), |ui| {
                let mut changed = false;
                egui::ScrollArea::vertical()
                    .id_salt("params")
                    .max_height(200.)
                    .show(ui, |ui| {
                        for (i, step) in template.steps.iter().enumerate() {
                            ui.push_id(i, |ui| {
                                ui.strong(format!("{} · {}", i + 1, label(app, step)));
                                ui.horizontal_wrapped(|ui| {
                                    for f in fields(&app.catalog, kind(step)) {
                                        let Some(k) = f[0].as_str() else {
                                            continue;
                                        };
                                        if !lab::editable_scalar(kind(step), k)
                                            || !(step[k].is_string()
                                                || step[k].is_number()
                                                || step[k].is_boolean())
                                        {
                                            continue;
                                        }
                                        let title = tr(field_name(&app.catalog, step, k));
                                        let pos = template
                                            .params
                                            .iter()
                                            .position(|p| p.row == i && p.key == k);
                                        let mut active = pos.is_some();
                                        if ui
                                            .checkbox(&mut active, &title)
                                            .on_hover_text(short(&step[k].to_string(), 52))
                                            .changed()
                                        {
                                            if let Some(index) = pos {
                                                template.params.remove(index);
                                            } else {
                                                template.params.push(lab::Parameter {
                                                    row: i,
                                                    key: k.into(),
                                                    name: format!("{} · {title}", i + 1),
                                                });
                                            }
                                            changed = true;
                                        } else if let Some(index) = pos {
                                            changed |= ui
                                                .add(
                                                    egui::TextEdit::singleline(
                                                        &mut template.params[index].name,
                                                    )
                                                    .desired_width(126.),
                                                )
                                                .changed();
                                        }
                                    }
                                });
                            });
                        }
                    });
                changed
            })
            .body_returned
            .unwrap_or(false)
        {
            self.args.clear();
        }
        let defaults = template.options()?;
        if save {
            let title = self.name.trim();
            ensure!(
                !title.is_empty() && title.chars().count() <= 64,
                crate::i18n::key("authoring.library.name_len")
            );
            ensure!(
                title == self.published || !recipes.templates.contains_key(title),
                crate::i18n::key("authoring.library.duplicate")
            );
            recipes.templates.insert(title.to_owned(), template.clone());
            recipes.save()?;
            self.published = title.to_owned();
            message(app, crate::i18n::key("authoring.library.saved"));
        }
        if self.args.keys().ne(defaults.keys()) {
            self.args = defaults;
        }
        let mut shown = BTreeSet::new();
        for p in &template.params {
            let name = p.name.trim();
            if !shown.insert(name) {
                continue;
            }
            let mut step = template.steps[p.row].clone();
            for param in template.params.iter().filter(|param| param.row == p.row) {
                step[&param.key] = self.args[param.name.trim()].clone();
            }
            if ui
                .push_id(name, |ui| {
                    field_ui(ui, &app.catalog, &mut step, &p.key, Some(name), false)
                })
                .inner
            {
                self.args.insert(name.to_owned(), step[&p.key].clone());
            }
        }
        let block = template.bind(&self.args)?;
        row_preview(ui, app, &block, 140.);
        if ui
            .button(crate::i18n::message(
                "authoring.library.insert",
                &[("v0", (block.len()).to_string())],
            ))
            .clicked()
        {
            self.insert.run(app, block)?;
        }
        Ok(())
    }
    fn links(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<()> {
        let links = lab::fragments(&app.project);
        let mut create = false;
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.name)
                    .desired_width(178.)
                    .hint_text(crate::i18n::key("authoring.library.link_name")),
            );
            create = ui
                .add(chrome::primary(
                    ui,
                    crate::i18n::key("authoring.library.source"),
                ))
                .clicked();
        });
        if create {
            let (a, b) = range(app)?;
            let mut next = app.story().clone();
            let key = lab::link(&mut next, a, b, &self.name, "")?;
            app.apply_story_edit(next)?;
            self.source = key;
            self.name.clear();
            self.sync = None;
            message(app, crate::i18n::key("authoring.library.made"));
            return Ok(());
        }
        ui.small(crate::i18n::key("authoring.library.link_help"));
        let opts = links
            .iter()
            .filter(|l| l.original())
            .map(|l| {
                (
                    l.key.clone(),
                    format!("{} · {} / {}", l.data.name, l.chapter, l.data.first),
                )
            })
            .collect::<Vec<_>>();
        if choices(ui, "source", &mut self.source, &opts, "选择来源", 300.) {
            self.sync = None;
        }
        let mut detach = None;
        if let Some(source) = links.iter().find(|l| l.key == self.source && l.original()) {
            let mut insert = false;
            let mut review = false;
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(crate::i18n::key("authoring.library.locate_source"))
                    .clicked()
                {
                    go(app, &source.chapter, &source.data.first);
                }
                insert = ui
                    .button(crate::i18n::key("authoring.library.instance"))
                    .clicked();
                review = ui
                    .button(crate::i18n::key("authoring.library.preview"))
                    .clicked();
            });
            if insert {
                let block = source.read(&app.project)?;
                let len = block.len();
                let (mut next, at) = self.insert.build(app, block)?;
                lab::link(&mut next, at, at + len - 1, &source.data.name, &source.key)?;
                app.apply_story_edit(next)?;
                app.select_step(at, false, false);
                self.sync = None;
                message(app, crate::i18n::key("authoring.library.inserted"));
                return Ok(());
            }
            if review {
                let targets = lab::sync_targets(&app.project, source)?;
                let checked = targets
                    .iter()
                    .filter(|t| !t.up_to_date && !t.local_changes)
                    .map(|t| (t.link.chapter.clone(), t.link.key.clone()))
                    .collect();
                self.sync = Some(SyncPlan {
                    revision: app.document_revision,
                    source: source.clone(),
                    body: source.read(&app.project)?,
                    targets,
                    checked,
                });
            }
        }
        if let Some(plan) = &mut self.sync {
            if plan.revision != app.document_revision {
                ui.weak(crate::i18n::key("authoring.library.stale"));
            } else {
                ui.label(crate::i18n::message(
                    "authoring.library.instances",
                    &[
                        ("v0", (plan.body.len()).to_string()),
                        ("v1", (plan.targets.len()).to_string()),
                    ],
                ));
                row_preview(ui, app, &plan.body, 144.);
                for target in &plan.targets {
                    let link = &target.link;
                    let key = (link.chapter.clone(), link.key.clone());
                    let mut checked = plan.checked.contains(&key);
                    let suffix = if target.up_to_date {
                        crate::i18n::key("authoring.library.synced")
                    } else if target.local_changes {
                        crate::i18n::key("authoring.library.local_edit")
                    } else {
                        crate::i18n::key("authoring.library.unsynced")
                    };
                    let desc = crate::i18n::message(
                        "authoring.library.row",
                        &[
                            ("v0", (link.chapter).to_string()),
                            ("v1", (link.data.first).to_string()),
                            ("v2", (target.count).to_string()),
                            ("v3", (plan.body.len()).to_string()),
                            ("suffix", (suffix).to_string()),
                        ],
                    );
                    if ui
                        .add_enabled(
                            !target.local_changes && !target.up_to_date,
                            egui::Checkbox::new(&mut checked, desc),
                        )
                        .changed()
                    {
                        if checked {
                            plan.checked.insert(key);
                        } else {
                            plan.checked.remove(&key);
                        }
                    }
                    ui.push_id(&link.key, |ui| {
                        ui.collapsing(crate::i18n::key("authoring.library.compare"), |ui| {
                            if let Ok(existing) = link.read(&app.project) {
                                row_preview(ui, app, &existing, 134.);
                            }
                        });
                    });
                }
                if ui
                    .add_enabled(
                        !plan.checked.is_empty(),
                        egui::Button::new(crate::i18n::message(
                            "authoring.library.sync",
                            &[("v0", (plan.checked.len()).to_string())],
                        )),
                    )
                    .clicked()
                {
                    let mut edits = lab::sync(&app.project, &plan.source, &plan.checked)?;
                    reconcile_all(&app.project, &mut edits);
                    commit(app, edits, &crate::i18n::key("authoring.library.updated"))?;
                    self.sync = None;
                }
            }
        }
        ui.collapsing(
            crate::i18n::message(
                "authoring.library.manage",
                &[("v0", (links.len()).to_string())],
            ),
            |ui| {
                for link in &links {
                    ui.horizontal_wrapped(|ui| {
                        let title = if link.original() {
                            tr("来源")
                        } else {
                            crate::i18n::key("authoring.library.copy")
                        };
                        ui.label(format!(
                            "{} · {title} · {} / {}",
                            link.data.name, link.chapter, link.data.first
                        ));
                        if ui
                            .small_button(crate::i18n::key("authoring.library.locate"))
                            .clicked()
                        {
                            go(app, &link.chapter, &link.data.first);
                        }
                        if ui
                            .small_button(crate::i18n::key("authoring.library.unlink"))
                            .clicked()
                        {
                            detach = Some(link);
                        }
                    });
                }
            },
        );
        if let Some(link) = detach {
            let mut edits = lab::Edits::default();
            lab::unlink(edits.chapter(&app.project, &link.chapter)?, &link.key)?;
            if link.original()
                && links
                    .iter()
                    .filter(|l| l.original() && l.key == link.key)
                    .count()
                    == 1
            {
                for item in links.iter().filter(|l| l.data.source == link.key) {
                    lab::unlink(edits.chapter(&app.project, &item.chapter)?, &item.key)?;
                }
            }
            commit(app, edits, &crate::i18n::key("authoring.library.unlinked"))?;
            self.sync = None;
        }
        Ok(())
    }
}

fn reconcile_all(p: &Project, edits: &mut lab::Edits) {
    for (sid, s) in &mut edits.stories {
        let Some(prev) = p.stories.get(sid) else {
            continue;
        };
        let refs = prev["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|n| n["type"] == "say")
            .map(|n| (id(n), n))
            .collect::<BTreeMap<_, _>>();
        for n in s["nodes"].as_array_mut().into_iter().flatten() {
            if let Some(old) = refs.get(id(n)) {
                recordings::reconcile(old, n);
            }
        }
    }
}
