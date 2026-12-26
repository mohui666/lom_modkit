use super::*;

fn diff(before: &Value, after: &Value) -> String {
    fn clipped(v: &Value) -> String {
        if v.is_null() {
            crate::i18n::key("authoring.batch.default")
        } else if let Some(s) = v.as_str() {
            short(s, 32)
        } else {
            short(&v.to_string(), 32)
        }
    }
    fn visit(path: &str, a: &Value, b: &Value, out: &mut Vec<String>) {
        if a == b || out.len() >= 12 {
            return;
        }
        if a.is_object() && b.is_object() {
            let keys = a
                .as_object()
                .into_iter()
                .chain(b.as_object())
                .flat_map(|o| o.keys())
                .collect::<BTreeSet<_>>();
            for k in keys {
                visit(&format!("{path}/{k}"), &a[k], &b[k], out);
            }
        } else if let Some((aa, bb)) = a.as_array().zip(b.as_array()) {
            for i in 0..aa.len().max(bb.len()) {
                visit(&format!("{path}/{}", i + 1), &a[i], &b[i], out);
            }
        } else {
            out.push(format!(
                "{}  {} → {}",
                path.trim_start_matches('/'),
                clipped(a),
                clipped(b)
            ));
        }
    }
    let mut rows = vec![];
    visit("", before, after, &mut rows);
    rows.join("  ·  ")
}

struct Review {
    changes: Vec<lab::Change>,
    chosen: Vec<bool>,
    count: usize,
    revision: u64,
}
impl Review {
    fn new(mut changes: Vec<lab::Change>, revision: u64) -> Self {
        for c in &mut changes {
            recordings::reconcile(&c.before, &mut c.after);
        }
        let count = changes.len();
        Self {
            changes,
            chosen: vec![true; count],
            count,
            revision,
        }
    }
    fn show(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<bool> {
        if self.revision != app.document_revision {
            // Following a result into another chapter also invalidates the
            // preview revision. Preserve the user's checked rows when all
            // reviewed source rows are still identical.
            if self.changes.iter().any(|change| {
                app.project
                    .stories
                    .get(&change.chapter)
                    .and_then(|story| story["nodes"].get(change.index))
                    != Some(&change.before)
            }) {
                ui.weak(crate::i18n::key("authoring.batch.stale"));
                return Ok(false);
            }
            self.revision = app.document_revision;
        }
        if self.changes.is_empty() {
            ui.label(crate::i18n::key("authoring.batch.none"));
            return Ok(false);
        }
        let accept = ui
            .horizontal_wrapped(|ui| {
                ui.strong(crate::i18n::message(
                    "authoring.batch.selected",
                    &[
                        ("v0", (self.count).to_string()),
                        ("v1", (self.changes.len()).to_string()),
                    ],
                ));
                if ui
                    .small_button(crate::i18n::key("authoring.batch.all"))
                    .clicked()
                {
                    self.chosen.fill(true);
                    self.count = self.chosen.len();
                }
                if ui
                    .small_button(crate::i18n::key("authoring.batch.none_selected"))
                    .clicked()
                {
                    self.chosen.fill(false);
                    self.count = 0;
                }
                ui.add_enabled(
                    self.count > 0,
                    chrome::primary(ui, crate::i18n::key("authoring.batch.apply")),
                )
                .on_hover_text(crate::i18n::key("authoring.batch.apply_hint"))
                .clicked()
            })
            .inner;
        let row_height = list_row_height(ui);
        egui::ScrollArea::vertical()
            .id_salt("review")
            .max_height(288.)
            .show_rows(ui, row_height, self.changes.len(), |ui, rows| {
                for i in rows {
                    let change = &self.changes[i];
                    ui.push_id(i, |ui| {
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut self.chosen[i], "").changed() {
                                if self.chosen[i] {
                                    self.count += 1;
                                } else {
                                    self.count = self.count.saturating_sub(1);
                                }
                            }
                            if ui
                                .small_button(format!("{} / {}", change.chapter, change.index + 1))
                                .on_hover_text(change.key())
                                .clicked()
                            {
                                go(app, &change.chapter, change.key());
                            }
                            let text = diff(&change.before, &change.after);
                            ui.add(
                                egui::Label::new(format!(
                                    "{} · {text}",
                                    short(&label(app, &change.before), 24)
                                ))
                                .truncate(),
                            )
                            .on_hover_text(text);
                        })
                    });
                }
            });
        if accept {
            let edits = lab::apply_changes(
                &app.project,
                self.changes
                    .iter()
                    .enumerate()
                    .filter_map(|(i, c)| self.chosen[i].then_some(c)),
            )?;
            commit(
                app,
                edits,
                &crate::i18n::message(
                    "authoring.batch.applied",
                    &[("v0", (self.count).to_string())],
                ),
            )?;
            return Ok(true);
        }
        Ok(false)
    }
}

fn editable(cat: &Catalog, kind: &str) -> Vec<(String, String)> {
    fields(cat, kind)
        .iter()
        .filter_map(|f| {
            let key = f[0].as_str()?;
            if !lab::editable_scalar(kind, key) {
                return None;
            }
            Some((
                key.into(),
                format!("{} · {key}", f[1].as_str().unwrap_or(key)),
            ))
        })
        .collect()
}
fn start_value(cat: &Catalog, kind: &str, key: &str) -> Value {
    let default = cat.new_node(kind, String::new());
    if let Some(v) = default.get(key) {
        return v.clone();
    }
    let t = fields(cat, kind)
        .iter()
        .find(|f| f[0] == key)
        .and_then(|f| f[2].as_str())
        .unwrap_or_default();
    match (key, t) {
        ("font_size", _) => json!(30),
        (_, "int" | "float" | "percent_scale") => json!(0),
        (_, "bool") => json!(false),
        _ => json!(""),
    }
}
pub(super) struct Batch {
    query: lab::Query,
    name: String,
    saved: String,
    field: String,
    value: Value,
    reset: bool,
    review: Option<Review>,
}
impl Default for Batch {
    fn default() -> Self {
        Self {
            query: lab::Query {
                kind: "say".into(),
                ..Default::default()
            },
            name: String::new(),
            saved: String::new(),
            field: "font_size".into(),
            value: json!(30),
            reset: false,
            review: None,
        }
    }
}
impl Batch {
    pub(super) fn show(
        &mut self,
        app: &mut App,
        ui: &mut egui::Ui,
        recipes: &mut Recipes,
    ) -> Result<()> {
        if ui.available_width() >= 656. {
            ui.columns(2, |cols| -> Result<()> {
                let keys = chrome::pane(&mut cols[0], |ui| self.filter(app, ui, recipes))?;
                chrome::pane(&mut cols[1], |ui| self.write(app, ui, &keys))
            })?;
        } else {
            let keys = chrome::pane(ui, |ui| self.filter(app, ui, recipes))?;
            chrome::pane(ui, |ui| self.write(app, ui, &keys))?;
        }
        if let Some(review) = &mut self.review {
            if chrome::pane(ui, |ui| review.show(app, ui))? {
                self.review = None;
            }
        }
        Ok(())
    }
    fn filter(
        &mut self,
        app: &App,
        ui: &mut egui::Ui,
        recipes: &mut Recipes,
    ) -> Result<Vec<(String, String)>> {
        let cat = &app.catalog;
        let old = self.query.clone();
        if ui.available_width() < 370. {
            ui.spacing_mut().item_spacing.y = 4.;
        }
        ui.set_min_height(188.);
        chrome::title(ui, crate::i18n::key("authoring.batch.filter_title"));
        chrome::note(ui, crate::i18n::key("authoring.batch.define"));
        let mut save = false;
        let mut remove = false;
        ui.collapsing(crate::i18n::key("authoring.batch.saved"), |ui| {
            ui.horizontal_wrapped(|ui| {
                let saved = recipes
                    .queries
                    .keys()
                    .map(|k| (k.clone(), k.clone()))
                    .collect::<Vec<_>>();
                if choices(ui, "saved", &mut self.saved, &saved, "常用筛选", 165.) {
                    if let Some(q) = recipes.queries.get(&self.saved) {
                        self.query = q.clone();
                        self.name.clone_from(&self.saved);
                    }
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.name)
                        .desired_width(138.)
                        .hint_text(crate::i18n::key("authoring.batch.name")),
                );
                save = ui
                    .small_button(crate::i18n::key("authoring.batch.save"))
                    .clicked();
                if !self.saved.is_empty() {
                    remove = ui
                        .small_button(crate::i18n::key("authoring.batch.remove"))
                        .clicked();
                }
            })
        });
        if save {
            let name = self.name.trim();
            ensure!(
                !name.is_empty() && name.chars().count() <= 64,
                crate::i18n::key("authoring.batch.name_length")
            );
            ensure!(
                name == self.saved || !recipes.queries.contains_key(name),
                crate::i18n::key("authoring.batch.duplicate")
            );
            recipes.queries.insert(name.to_owned(), self.query.clone());
            recipes.save()?;
            self.saved = name.to_owned();
        }
        if remove {
            recipes.queries.remove(&self.saved);
            recipes.save()?;
            self.saved.clear();
            self.name.clear();
        }

        let q = &mut self.query;
        ui.horizontal_wrapped(|ui| {
            chapter_choice(ui, app, &mut q.chapter, true);
            let types = cat.schema["NODE_SCHEMAS"]
                .as_object()
                .into_iter()
                .flat_map(|m| m.keys())
                .filter(|k| {
                    fields(cat, k).iter().any(|f| {
                        f[0].as_str()
                            .is_some_and(|key| lab::editable_scalar(k, key))
                    })
                })
                .map(|k| (k.clone(), cat.label(k)))
                .collect::<Vec<_>>();
            if choices(ui, "type", &mut q.kind, &types, "", 136.) {
                q.rules.clear();
                q.portrait.clear();
                q.actor.clear();
                q.contains.clear();
            }
            if fields(cat, &q.kind).iter().any(|f| f[0] == "character")
                && choices(
                    ui,
                    "who",
                    &mut q.actor,
                    &cat.options("character", &Value::Null, &[], &[]),
                    "全部人物",
                    145.,
                )
            {
                q.portrait.clear();
            }
            if fields(cat, &q.kind).iter().any(|f| f[0] == "portrait") {
                let mut options = vec![(
                    "@inherited".to_owned(),
                    crate::i18n::key("authoring.batch.no_portrait"),
                )];
                options.extend(cat.options(
                    "portrait",
                    &json!({"type":q.kind,"character":q.actor}),
                    &[],
                    &[],
                ));
                choices(ui, "portrait", &mut q.portrait, &options, "全部表情", 133.);
            }
            if fields(cat, &q.kind).iter().any(|f| f[0] == "text") {
                ui.add(
                    egui::TextEdit::singleline(&mut q.contains)
                        .desired_width(147.)
                        .hint_text(crate::i18n::key("authoring.batch.contains_text")),
                );
            }
        });
        let keys = editable(cat, &q.kind);
        ensure!(
            !keys.is_empty(),
            crate::i18n::key("authoring.batch.unsupported")
        );
        let mut drop_rule = None;
        for (i, rule) in q.rules.iter_mut().enumerate() {
            ui.push_id(("rule", i), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(crate::i18n::key("authoring.batch.and"));
                    if choices(ui, "key", &mut rule.field, &keys, "", 160.) {
                        rule.value = start_value(cat, &q.kind, &rule.field);
                    }
                    egui::ComboBox::from_id_salt("op")
                        .selected_text(tr(match rule.op.as_str() {
                            "exists" => "已设置",
                            "absent" => "未设置",
                            "contains" => "包含",
                            other => other,
                        }))
                        .show_ui(ui, |ui| {
                            for (v, title) in [
                                ("==", "等于"),
                                ("!=", "不等于"),
                                (">", "大于"),
                                (">=", "不小于"),
                                ("<", "小于"),
                                ("<=", "不大于"),
                                ("contains", "包含"),
                                ("exists", "已设置"),
                                ("absent", "未设置"),
                            ] {
                                ui.selectable_value(&mut rule.op, v.into(), tr(title));
                            }
                        });
                    if ui
                        .small_button(crate::i18n::key("authoring.batch.drop"))
                        .clicked()
                    {
                        drop_rule = Some(i);
                    }
                });
                if !matches!(rule.op.as_str(), "exists" | "absent") {
                    let mut row = cat.new_node(&q.kind, String::new());
                    if !q.actor.is_empty() {
                        row["character"] = json!(q.actor);
                    }
                    row[&rule.field] = rule.value.clone();
                    if field_ui(ui, cat, &mut row, &rule.field, Some("对照值"), false) {
                        rule.value = row[&rule.field].clone();
                    }
                }
            });
        }
        if let Some(index) = drop_rule {
            q.rules.remove(index);
        }
        let mut changed = old != *q;
        if !keys.iter().any(|p| p.0 == self.field) || old.kind != q.kind {
            self.field = keys[0].0.clone();
            self.value = start_value(cat, &q.kind, &self.field);
            self.reset = false;
            changed = true;
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .small_button(crate::i18n::key("authoring.batch.add"))
                .clicked()
            {
                q.rules.push(lab::Predicate {
                    field: self.field.clone(),
                    op: "==".into(),
                    value: self.value.clone(),
                });
                changed = true;
            }
        });
        if changed {
            self.review = None;
        }
        Ok(keys)
    }
    fn write(&mut self, app: &App, ui: &mut egui::Ui, keys: &[(String, String)]) -> Result<()> {
        let cat = &app.catalog;
        let q = &self.query;
        let mut changed = false;
        ui.set_min_height(188.);
        chrome::title(ui, crate::i18n::key("authoring.batch.write"));
        chrome::note(ui, crate::i18n::key("authoring.batch.how"));
        ui.horizontal_wrapped(|ui| {
            if choices(ui, "write", &mut self.field, keys, "", 194.) {
                self.value = start_value(cat, &q.kind, &self.field);
                self.reset = false;
                changed = true;
            }
            if fields(cat, &q.kind)
                .iter()
                .any(|f| f[0] == self.field && f[3] == true)
            {
                changed |= ui
                    .checkbox(&mut self.reset, crate::i18n::key("authoring.batch.reset"))
                    .changed();
            }
        });
        if !self.reset {
            let mut row = cat.new_node(&q.kind, String::new());
            if !q.actor.is_empty() {
                row["character"] = json!(q.actor);
            }
            row[&self.field] = self.value.clone();
            if chrome::limit(ui, 520., |ui| {
                field_ui(ui, cat, &mut row, &self.field, Some("改为"), false)
            }) {
                self.value = row[&self.field].clone();
                changed = true;
            }
        }
        if changed {
            self.review = None;
        }
        if ui
            .add(chrome::primary(
                ui,
                crate::i18n::key("authoring.batch.preview"),
            ))
            .clicked()
        {
            let changes = lab::batch(
                &app.project,
                q,
                &self.field,
                if self.reset {
                    &Value::Null
                } else {
                    &self.value
                },
            )?;
            self.review = Some(Review::new(changes, app.document_revision));
        }
        Ok(())
    }
}

struct PortraitScan {
    revision: u64,
    chapter: String,
    subset: Option<(usize, usize)>,
    used: Vec<String>,
}

#[derive(Default)]
pub(super) struct Cast {
    input: lab::Casting,
    scope: usize,
    chapter: String,
    scan: Option<PortraitScan>,
    review: Option<Review>,
}
impl Cast {
    pub(super) fn show(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<()> {
        let opts = app.catalog.options("character", &Value::Null, &[], &[]);
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::i18n::key("authoring.batch.from_actor"));
            changed |= choices(ui, "old", &mut self.input.from, &opts, "请选择", 178.);
            ui.label(crate::i18n::key("authoring.batch.to_actor"));
            changed |= choices(ui, "new", &mut self.input.to, &opts, "请选择", 178.);
            changed |= ui
                .checkbox(
                    &mut self.input.include_affinity,
                    crate::i18n::key("authoring.batch.affinity"),
                )
                .changed();
        });
        if self.chapter.is_empty() {
            self.chapter.clone_from(&app.current);
        }
        ui.horizontal_wrapped(|ui| {
            for (i, name) in ["全部章节", "指定章节", "当前选段"].iter().enumerate() {
                changed |= ui.selectable_value(&mut self.scope, i, tr(name)).changed();
            }
            if self.scope == 1 {
                changed |= chapter_choice(ui, app, &mut self.chapter, false);
            }
        });
        ui.small(crate::i18n::key("authoring.batch.scope"));
        if changed {
            self.scan = None;
            self.review = None;
            self.input.portraits.clear();
        }
        let chapter = match self.scope {
            1 => self.chapter.clone(),
            2 => app.current.clone(),
            _ => String::new(),
        };
        let subset = if self.scope == 2 {
            Some(range(app)?)
        } else {
            None
        };
        if ui
            .add(chrome::primary(
                ui,
                crate::i18n::key("authoring.batch.scan"),
            ))
            .clicked()
        {
            ensure!(
                !self.input.from.is_empty()
                    && !self.input.to.is_empty()
                    && self.input.from != self.input.to,
                crate::i18n::key("authoring.batch.different")
            );
            let used = lab::used_portraits(&app.project, &chapter, subset, &self.input);
            self.input.portraits.clear();
            self.scan = Some(PortraitScan {
                revision: app.document_revision,
                chapter: chapter.clone(),
                subset,
                used: used.into_iter().collect(),
            });
            self.review = None;
        }
        let Some(scan) = &self.scan else {
            return Ok(());
        };
        if scan.revision != app.document_revision
            || chapter != scan.chapter
            || scan.subset != subset
        {
            ui.weak(crate::i18n::key("authoring.batch.rescan"));
            return Ok(());
        }
        let portraits = app.catalog.options(
            "portrait",
            &json!({"type":"show","character":self.input.to}),
            &[],
            &[],
        );
        for from in &scan.used {
            let target = self.input.portraits.entry(from.clone()).or_insert_with(|| {
                portraits
                    .iter()
                    .find(|row| &row.0 == from)
                    .map(|row| row.0.clone())
                    .unwrap_or_default()
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(crate::i18n::message(
                    "authoring.batch.map",
                    &[("from", (from).to_string())],
                ));
                if choices(ui, ("map", from), target, &portraits, "选择新表情", 190.) {
                    self.review = None;
                }
            });
        }
        if ui
            .add(chrome::primary(
                ui,
                crate::i18n::key("authoring.batch.preview_cast"),
            ))
            .clicked()
        {
            ensure!(
                self.input.portraits.values().all(|v| !v.is_empty()),
                crate::i18n::key("authoring.batch.need_map")
            );
            let plan = lab::recast(&app.project, &chapter, subset, &self.input)?;
            self.review = Some(Review::new(plan, app.document_revision));
        }
        if let Some(review) = &mut self.review {
            if review.show(app, ui)? {
                self.review = None;
                self.scan = None;
            }
        }
        Ok(())
    }
}
