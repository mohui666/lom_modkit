use super::*;

const CARD_HEIGHT: f32 = 172.;
const ACTION_TOP: f32 = CARD_HEIGHT - 30.;

fn check_echo(app: &App, a: usize, b: usize) -> Result<()> {
    let selected = app.story()["nodes"]
        .as_array()
        .and_then(|v| v.get(a..=b))
        .context(crate::i18n::key("authoring.branch.pick"))?;
    if let Some(err) = echo::removing(&app.project, &app.current, selected.iter(), None) {
        anyhow::bail!("{err}");
    }
    Ok(())
}
pub(super) fn toggle(app: &mut App, skip: &str) -> Result<()> {
    let restore = lab::is_disabled(&app.story()["nodes"][app.selected]);
    let next = if restore {
        lab::restore(app.story(), app.selected)?
    } else {
        let (a, b) = range(app)?;
        check_echo(app, a, b)?;
        lab::suspend(app.story(), a, b, skip)?
    };
    app.apply_story_edit(next)?;
    message(
        app,
        if restore {
            crate::i18n::key("authoring.branch.restored")
        } else {
            crate::i18n::key("authoring.branch.disabled")
        },
    );
    Ok(())
}
pub(super) fn park(app: &mut App, a: usize, b: usize, name: &str) -> Result<()> {
    check_echo(app, a, b)?;
    let next = lab::park(app.story(), a, b, name)?;
    app.apply_story_edit(next)?;
    app.select_step(a, false, false);
    message(
        app,
        crate::i18n::message(
            "authoring.branch.parked",
            &[("v0", (b - a + 1).to_string())],
        ),
    );
    Ok(())
}

#[derive(Default)]
pub(super) struct Branch {
    pub(super) mode: usize,
    gate_kind: String,
    gate: Value,
    alternative: String,
    anchor: Option<(u64, usize, usize)>,
    anchor_chapter: String,
    exits: Vec<String>,
    skip: String,
    pub(super) compare: split::Compare,
    parked_name: String,
    suggestions: Option<(String, u64, Vec<lab::Simplification>)>,
    checked: BTreeSet<usize>,
}
pub(super) const GATES: &[&str] = &[
    "custom_flag_check",
    "stat_check",
    "affinity_check",
    "flag_check",
    "item_check",
    "quest_check",
    "talent_check",
    "persistent_check",
    "choice",
    "branch",
];

fn gate_node(cat: &Catalog, kind: &str) -> Value {
    match kind {
        "branch" => {
            json!({"type":"branch","source":"multiple","match":"all","conditions":[{"source":"mod","flag":""}]})
        }
        _ => cat.new_node(kind, String::new()),
    }
}
pub(super) fn condition(ui: &mut egui::Ui, cat: &Catalog, n: &mut Value) {
    if n["type"] == "choice" {
        let len = n["options"].as_array().map_or(0, Vec::len);
        for i in 0..len {
            let caption = match i {
                0 => "进入选段",
                1 => "走备用路线",
                _ => "选项",
            };
            ui.push_id(i, |ui| {
                cat.field(
                    ui,
                    &mut n["options"][i],
                    "text",
                    &tr(caption),
                    "line",
                    false,
                    &[],
                    &[],
                )
            });
        }
    } else if n["type"] == "branch" {
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(
                    n["match"] == "all",
                    crate::i18n::key("authoring.branch.all"),
                )
                .clicked()
            {
                n["match"] = json!("all");
            }
            if ui
                .selectable_label(
                    n["match"] == "any",
                    crate::i18n::key("authoring.branch.any"),
                )
                .clicked()
            {
                n["match"] = json!("any");
            }
            if ui
                .small_button(crate::i18n::key("authoring.branch.add"))
                .clicked()
            {
                if let Some(rows) = n["conditions"].as_array_mut() {
                    rows.push(json!({"source":"mod","flag":""}));
                }
            }
        });
        if let Some(rows) = n["conditions"].as_array_mut() {
            let many = rows.len() > 1;
            let mut remove = None;
            for (i, row) in rows.iter_mut().enumerate() {
                ui.push_id(("cond", i), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.small(crate::i18n::message(
                            "authoring.branch.condition",
                            &[("v0", (i + 1).to_string())],
                        ));
                        if many
                            && ui
                                .small_button(crate::i18n::key("authoring.batch.remove"))
                                .clicked()
                        {
                            remove = Some(i);
                        }
                    });
                    if cat.field(ui, row, "source", "来源", "branch_source", false, &[], &[]) {
                        *row = match txt(row, "source") {
                            "stat" => json!({"source":"stat","stat":crate::forms::DEFAULT_BRANCH_STAT,"op":">=","value":0}),
                            "game" | "flag_value" => {
                                json!({"source":row["source"],"flag":"","op":"==","value":0})
                            }
                            _ => json!({"source":row["source"],"flag":""}),
                        };
                    }
                    if row["source"] == "stat" {
                        cat.field(ui, row, "stat", "属性", "stat", false, &[], &[]);
                    } else {
                        cat.field(ui, row, "flag", "标记或条件", "line", false, &[], &[]);
                    }
                    if matches!(txt(row, "source"), "mod" | "condition") {
                        let mut flip = row["invert"] == true;
                        if ui
                            .checkbox(&mut flip, crate::i18n::key("authoring.branch.invert"))
                            .changed()
                        {
                            row["invert"] = json!(flip);
                        }
                    } else {
                        cat.field(ui, row, "op", "比较", "enum:check_op", false, &[], &[]);
                        cat.field(ui, row, "value", "数值", "int", false, &[], &[]);
                    }
                });
            }
            if let Some(i) = remove {
                rows.remove(i);
            }
        }
    } else {
        for f in fields(cat, kind(n)) {
            let Some(k) = f[0].as_str() else {
                continue;
            };
            if matches!(k, "success" | "failure") {
                continue;
            }
            if n["type"] == "flag_check" {
                let numeric = matches!(txt(n, "source"), "game" | "flag_value");
                if matches!(k, "op" | "value") && !numeric || k == "invert" && numeric {
                    continue;
                }
            }
            field_ui(ui, cat, n, k, None, f[3] == true);
        }
    }
}
impl Branch {
    pub(super) fn show(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<()> {
        match self.mode {
            0 => self.wrap(app, ui),
            1 => chrome::pane(ui, |ui| self.compare.show(app, ui)),
            2 => chrome::pane(ui, |ui| self.stash(app, ui)),
            _ => chrome::pane(ui, |ui| self.simplify(app, ui)),
        }
    }
    fn selection(
        &mut self,
        ui: &mut egui::Ui,
        app: &App,
        a: usize,
        b: usize,
        default: &str,
        compact: bool,
    ) -> (bool, bool) {
        chrome::pane(ui, |ui| {
            let start = ui.cursor().top();
            let first = &app.story()["nodes"][a];
            let span = if a == b {
                crate::i18n::message("authoring.branch.single", &[("at", (a + 1).to_string())])
            } else {
                crate::i18n::message(
                    "authoring.branch.range",
                    &[("v0", (a + 1).to_string()), ("v1", (b + 1).to_string())],
                )
            };
            let mut disable = false;
            let mut generate = false;
            let mut controls = |ui: &mut egui::Ui| {
                ui.label(crate::i18n::key("authoring.branch.skip"));
                step_choice(ui, app, &app.current, &mut self.skip, default, Some((a, b)));
                if compact {
                    disable = ui
                        .button(crate::i18n::key("authoring.branch.toggle"))
                        .on_hover_text(crate::i18n::key("authoring.branch.toggle_hint"))
                        .clicked();
                }
            };
            if compact {
                ui.horizontal_wrapped(|ui| {
                    crate::forms::gallery::step_avatar(
                        ui,
                        first,
                        Vec2::splat(26.),
                        egui::Sense::hover(),
                    );
                    ui.strong(format!("{span} · {}", short(&label(app, first), 22)));
                    controls(ui);
                    generate = ui
                        .add(chrome::primary(
                            ui,
                            crate::i18n::key("authoring.branch.generate"),
                        ))
                        .clicked();
                });
            } else {
                ui.set_min_height(CARD_HEIGHT);
                ui.horizontal_wrapped(|ui| {
                    chrome::title(ui, crate::i18n::key("authoring.branch.original"));
                    ui.weak(span);
                });
                ui.horizontal(|ui| {
                    crate::forms::gallery::step_avatar(
                        ui,
                        first,
                        Vec2::splat(28.),
                        egui::Sense::hover(),
                    );
                    let line = label(app, first);
                    ui.add(egui::Label::new(&line).truncate())
                        .on_hover_text(line);
                });
                if b > a {
                    let last = &app.story()["nodes"][b];
                    ui.horizontal(|ui| {
                        crate::forms::gallery::step_avatar(
                            ui,
                            last,
                            Vec2::splat(28.),
                            egui::Sense::hover(),
                        );
                        let line = label(app, last);
                        ui.add(egui::Label::new(&line).truncate())
                            .on_hover_text(line);
                    });
                } else {
                    let summary = screenplay::summary(app.story(), a).unwrap_or_else(|| {
                        if let [next] = self.exits.as_slice() {
                            format!("{}  →  {next}", id(first))
                        } else {
                            id(first).to_owned()
                        }
                    });
                    ui.add(egui::Label::new(egui::RichText::new(&summary).weak()).truncate())
                        .on_hover_text(summary);
                }
                ui.horizontal_wrapped(controls);
                ui.add_space((start + ACTION_TOP - ui.cursor().top()).max(0.));
                disable = ui
                    .add(
                        egui::Button::new(crate::i18n::key("authoring.branch.toggle"))
                            .min_size(egui::vec2(0., 30.)),
                    )
                    .on_hover_text(crate::i18n::key("authoring.branch.toggle_hint"))
                    .clicked();
            }
            (disable, generate)
        })
    }
    fn rule(&mut self, ui: &mut egui::Ui, app: &App, compact: bool) {
        chrome::pane(ui, |ui| {
            if compact {
                ui.spacing_mut().item_spacing.y = 4.;
                ui.set_min_height(98.);
            } else {
                ui.set_min_height(CARD_HEIGHT);
            }
            ui.horizontal_wrapped(|ui| {
                chrome::title(ui, crate::i18n::key("authoring.branch.rule"));
                let names = GATES
                    .iter()
                    .map(|&kind| {
                        let name = if kind == "branch" {
                            crate::i18n::key("authoring.branch.multi")
                        } else {
                            app.catalog.label(kind)
                        };
                        (kind.to_owned(), name)
                    })
                    .collect::<Vec<_>>();
                if choices(ui, "wrap-kind", &mut self.gate_kind, &names, "", 175.) {
                    self.gate = gate_node(&app.catalog, &self.gate_kind);
                }
            });
            if !compact {
                chrome::note(ui, crate::i18n::key("authoring.branch.yes"));
            }
            if matches!(
                self.gate_kind.as_str(),
                "custom_flag_check" | "persistent_check"
            ) {
                let mut key = txt(&self.gate, "key").to_owned();
                let hint = if self.gate_kind == "custom_flag_check" {
                    crate::i18n::key("authoring.branch.key_hint")
                } else {
                    crate::i18n::key("authoring.branch.value_hint")
                };
                let edit_key = |ui: &mut egui::Ui| {
                    ui.label(tr(field_name(&app.catalog, &self.gate, "key")));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut key)
                                .desired_width((ui.available_width() - 8.).clamp(90., 442.))
                                .hint_text(hint),
                        )
                        .changed()
                    {
                        self.gate["key"] = json!(key);
                    }
                };
                if compact {
                    ui.horizontal(edit_key);
                } else {
                    edit_key(ui);
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label(crate::i18n::key("authoring.branch.compare"));
                    egui::ComboBox::from_id_salt("gate-op")
                        .width(72.)
                        .selected_text(txt(&self.gate, "op"))
                        .show_ui(ui, |ui| {
                            for op in [">=", ">", "==", "<=", "<"] {
                                ui.selectable_value(&mut self.gate["op"], json!(op), op);
                            }
                        });
                    ui.label(tr(field_name(&app.catalog, &self.gate, "value")));
                    let mut value = self.gate["value"].as_i64().unwrap_or(1);
                    if ui
                        .add(
                            egui::DragValue::new(&mut value)
                                .range(i32::MIN as i64..=i32::MAX as i64),
                        )
                        .changed()
                    {
                        self.gate["value"] = json!(value);
                    }
                });
            } else {
                condition(ui, &app.catalog, &mut self.gate);
            }
        });
    }
    fn fallback(&mut self, ui: &mut egui::Ui, compact: bool) -> bool {
        chrome::pane(ui, |ui| {
            if compact {
                ui.spacing_mut().item_spacing.y = 4.;
                ui.set_min_height(98.);
            } else {
                ui.set_min_height(CARD_HEIGHT);
            }
            let start = ui.cursor().top();
            chrome::title(ui, crate::i18n::key("authoring.branch.else"));
            chrome::note(
                ui,
                crate::i18n::key(if compact {
                    "authoring.branch.short_help"
                } else {
                    "authoring.branch.else_help"
                }),
            );
            ui.add(
                egui::TextEdit::multiline(&mut self.alternative)
                    .desired_rows(3)
                    .desired_width(ui.available_width())
                    .hint_text(crate::i18n::key("authoring.branch.example")),
            );
            if compact {
                return false;
            }
            ui.add_space((start + ACTION_TOP - ui.cursor().top()).max(0.));
            ui.add(chrome::primary(
                ui,
                crate::i18n::key("authoring.branch.generate"),
            ))
            .clicked()
        })
    }
    fn wrap(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<()> {
        if lab::is_disabled(&app.story()["nodes"][app.selected]) {
            let n = &app.story()["nodes"][app.selected];
            ui.label(crate::i18n::message(
                "authoring.branch.off",
                &[
                    (
                        "v0",
                        (label(app, &n["_editor"]["suspended"]["original"])).to_string(),
                    ),
                    (
                        "v1",
                        n["goto"]
                            .as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| crate::i18n::key("authoring.extra.end")),
                    ),
                ],
            ));
            if ui
                .add(chrome::primary(
                    ui,
                    crate::i18n::key("authoring.branch.enable"),
                ))
                .clicked()
            {
                toggle(app, "")?;
            }
            return Ok(());
        }
        let Ok((a, b)) = range(app) else {
            ui.label(crate::i18n::key("authoring.branch.selection"));
            return Ok(());
        };
        let anchor = Some((app.document_revision, a, b));
        if anchor != self.anchor || app.current != self.anchor_chapter {
            self.exits = lab::exits(app.story(), a, b)?;
            self.anchor = anchor;
            self.anchor_chapter.clone_from(&app.current);
            self.skip.clear();
        }
        let exits = &self.exits;
        let default = if exits.is_empty() {
            crate::i18n::key("authoring.extra.end")
        } else if let [to] = exits.as_slice() {
            crate::i18n::message("authoring.branch.default", &[("to", (to).to_string())])
        } else {
            crate::i18n::message(
                "authoring.branch.choose",
                &[("v0", (exits.len()).to_string())],
            )
        };
        if self.gate_kind.is_empty() {
            self.gate_kind = "custom_flag_check".into();
            self.gate = gate_node(&app.catalog, &self.gate_kind);
        }
        let width = ui.available_width();
        let (disable, make) = if width >= 1000. {
            ui.columns(3, |columns| {
                let (disable, _) = self.selection(&mut columns[0], app, a, b, &default, false);
                self.rule(&mut columns[1], app, false);
                let make = self.fallback(&mut columns[2], false);
                (disable, make)
            })
        } else {
            let actions = self.selection(ui, app, a, b, &default, true);
            if width >= 656. {
                ui.columns(2, |columns| {
                    self.rule(&mut columns[0], app, true);
                    self.fallback(&mut columns[1], true);
                });
            } else {
                self.rule(ui, app, true);
                self.fallback(ui, true);
            }
            actions
        };
        if disable {
            return toggle(app, &self.skip);
        }
        if make {
            ensure!(
                self.exits.len() <= 1 || !self.skip.is_empty(),
                crate::i18n::key("authoring.branch.targets")
            );
            let alternate = if self.alternative.trim().is_empty() {
                vec![]
            } else {
                lab::ScriptCatalog::new(&app.catalog.data).parse(&self.alternative)?
            };
            let next = lab::wrap(app.story(), a, b, self.gate.clone(), alternate, &self.skip)?;
            app.apply_story_edit(next)?;
            app.select_step(a, false, false);
            self.alternative.clear();
            if self.compare.use_current(app).is_ok() {
                self.mode = 1;
            }
            message(app, crate::i18n::key("authoring.branch.generated"));
        }
        Ok(())
    }
    fn stash(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<()> {
        let (button, drop) =
            ui.dnd_drop_zone::<StepDrag, _>(egui::Frame::group(ui.style()), |ui| {
                ui.set_min_width((ui.available_width() - 4.).max(20.));
                ui.horizontal_wrapped(|ui| {
                    ui.strong(crate::i18n::key("authoring.branch.drag"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.parked_name)
                            .desired_width(156.)
                            .hint_text(crate::i18n::key("authoring.branch.note")),
                    );
                    ui.add(chrome::primary(
                        ui,
                        crate::i18n::key("authoring.branch.store"),
                    ))
                    .clicked()
                })
                .inner
            });
        let selected = if let Some(payload) = drop {
            ensure!(
                payload.chapter == app.current,
                crate::i18n::key("authoring.branch.same_chapter")
            );
            Some(check_range(&payload.indices)?)
        } else if button.inner {
            Some(range(app)?)
        } else {
            None
        };
        if let Some((a, b)) = selected {
            park(app, a, b, &self.parked_name)?;
            self.parked_name.clear();
        }
        ui.small(crate::i18n::key("authoring.branch.stash_help"));
        let mut restore = None;
        let mut copy = None;
        for (slot, row) in app.story()["_editor"]["parked"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let Some(ns) = row["nodes"].as_array() else {
                continue;
            };
            ui.push_id(slot, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(crate::i18n::message(
                        "authoring.branch.count",
                        &[
                            ("v0", (txt(row, "name")).to_string()),
                            ("v1", (ns.len()).to_string()),
                        ],
                    ));
                    if let Some(n) = ns.first() {
                        ui.label(short(&label(app, n), 36));
                    }
                    ui.small(crate::i18n::message(
                        "authoring.panel.rejoin",
                        &[("v0", (txt(row, "after")).to_string())],
                    ));
                    if ui
                        .button(crate::i18n::key("authoring.branch.put_back"))
                        .clicked()
                    {
                        restore = Some(slot);
                    }
                    if ui
                        .small_button(crate::i18n::key("authoring.branch.duplicate"))
                        .clicked()
                    {
                        copy = Some(ns.clone());
                    }
                });
            });
        }
        if let Some(slot) = restore {
            let (s, at) = lab::unpark(app.story(), slot)?;
            app.apply_story_edit(s)?;
            app.select_step(at, false, false);
            message(app, crate::i18n::key("authoring.branch.returned"));
        }
        if let Some(nodes) = copy {
            ensure!(
                nodes.iter().all(lab::simple_step),
                crate::i18n::key("authoring.branch.logic")
            );
            ensure!(
                flow_edit::ports(app.story(), app.selected).len() == 1,
                crate::i18n::key("authoring.branch.one_port")
            );
            let block = nodes
                .into_iter()
                .map(|mut n| {
                    if let Some(obj) = n.as_object_mut() {
                        obj.remove("id");
                        obj.remove("goto");
                    }
                    n
                })
                .collect();
            Insert::default().run(app, block)?;
        }
        Ok(())
    }
    fn simplify(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<()> {
        ui.small(crate::i18n::key("authoring.branch.clean_hint"));
        if ui
            .add(chrome::primary(
                ui,
                crate::i18n::key("authoring.branch.check"),
            ))
            .clicked()
        {
            let rows = lab::simplifications(app.story())?;
            self.checked = rows.iter().map(|r| r.remove).collect();
            self.suggestions = Some((app.current.clone(), app.document_revision, rows));
        }
        let Some((sid, revision, rows)) = &self.suggestions else {
            return Ok(());
        };
        if sid != &app.current || *revision != app.document_revision {
            ui.small(crate::i18n::key("authoring.branch.recheck"));
            return Ok(());
        }
        if rows.is_empty() {
            ui.small(crate::i18n::key("authoring.branch.clean"));
            return Ok(());
        }
        let apply = ui
            .horizontal_wrapped(|ui| {
                if ui
                    .small_button(crate::i18n::key("authoring.batch.all"))
                    .clicked()
                {
                    self.checked = rows.iter().map(|s| s.remove).collect();
                }
                if ui
                    .small_button(crate::i18n::key("authoring.branch.clear"))
                    .clicked()
                {
                    self.checked.clear();
                }
                ui.add_enabled(
                    !self.checked.is_empty(),
                    egui::Button::new(crate::i18n::message(
                        "authoring.branch.apply",
                        &[("v0", (self.checked.len()).to_string())],
                    )),
                )
                .clicked()
            })
            .inner;
        let row_height = list_row_height(ui);
        egui::ScrollArea::vertical()
            .id_salt("clean")
            .max_height(256.)
            .show_rows(ui, row_height, rows.len(), |ui, range| {
                for i in range {
                    let row = &rows[i];
                    let mut yes = self.checked.contains(&row.remove);
                    if ui
                        .checkbox(
                            &mut yes,
                            crate::i18n::message(
                                "authoring.branch.pair",
                                &[
                                    ("v0", (row.keep + 1).to_string()),
                                    ("v1", (row.remove + 1).to_string()),
                                    (
                                        "v2",
                                        if row.seconds.is_some() {
                                            let steps = &app.story()["nodes"];
                                            crate::i18n::message(
                                                "authoring.extra.merge",
                                                &[
                                                    ("v0", steps[row.keep]["seconds"].to_string()),
                                                    (
                                                        "v1",
                                                        steps[row.remove]["seconds"].to_string(),
                                                    ),
                                                ],
                                            )
                                        } else {
                                            tr(&row.reason)
                                        },
                                    ),
                                ],
                            ),
                        )
                        .changed()
                    {
                        if yes {
                            self.checked.insert(row.remove);
                        } else {
                            self.checked.remove(&row.remove);
                        }
                    }
                }
            });
        if apply {
            let next = lab::simplify(app.story(), &self.checked)?;
            app.apply_story_edit(next)?;
            message(
                app,
                crate::i18n::message(
                    "authoring.branch.done",
                    &[("v0", (self.checked.len()).to_string())],
                ),
            );
            self.suggestions = None;
        }
        Ok(())
    }
}
