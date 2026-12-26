use super::*;

/// Pending editor change, scoped to existing chapters. The UI retains only
/// changed stories, never a clone of the open project's save metadata.
pub(super) struct Proposal {
    pub(super) revision: u64,
    pub(super) changes: Vec<devtools::Change>,
    stories: BTreeMap<String, Value>,
    filter: versions::Filter,
}

impl Proposal {
    pub(super) fn build(revision: u64, old: &Project, next: Project) -> Result<Self> {
        let changes = devtools::story_changes(old, &next)?;
        let stories = next
            .stories
            .into_iter()
            .filter(|(id, s)| old.stories.get(id) != Some(s))
            .collect();
        Ok(Self {
            revision,
            changes,
            stories,
            filter: versions::Filter::default(),
        })
    }
    pub(super) fn accept(&mut self, app: &mut App) -> Result<()> {
        ensure!(
            !app.has_dev_draft(),
            "请先应用或放弃节点 JSON 或双栏编辑中的草稿"
        );
        ensure!(app.apply_pending_drafts(), "请先完成当前编辑");
        app.track();
        ensure!(
            app.document_revision == self.revision,
            "工程已修改，请重新提交并预览差异"
        );
        ensure!(!self.stories.is_empty(), "没有改动");
        app.flush();
        app.project.stories.append(&mut self.stories);
        app.track();
        app.flush();
        app.status = key("dev.applied");
        Ok(())
    }
    pub(super) fn show(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<bool> {
        if self.changes.is_empty() {
            ui.label(key("dev.same"));
            return Ok(false);
        }
        let valid = self.revision == app.document_revision;
        if !valid {
            ui.weak(key("dev.stale"));
        }
        ui.strong(format!("{} · {}", key("dev.changes"), self.changes.len()));
        self.filter.show(app, ui, &self.changes, None, true);
        if ui
            .add_enabled(valid, egui::Button::new(key("dev.apply")))
            .clicked()
        {
            self.accept(app)?;
            return Ok(true);
        }
        Ok(false)
    }
}

struct Draft {
    story: String,
    id: String,
    original: Value,
    text: String,
    dirty: bool,
    parsed: std::result::Result<Value, String>,
    hints: Vec<(String, String, Value)>,
}
fn value_for(spec: &Value, field: &str) -> Value {
    let ty = spec["required"]
        .get(field)
        .or_else(|| spec["optional"].get(field))
        .and_then(Value::as_str)
        .unwrap_or_default();
    match ty {
        "bool" => json!(false),
        "list" => json!([]),
        "expr" | "object" => json!({}),
        "num" | "save_button" | "say_font_size" | "say_text_speed" => json!(0),
        "talent_level" => json!(1),
        _ => lom_core::validate::node_schema()["enums"][ty]
            .get(0)
            .cloned()
            .unwrap_or(json!("")),
    }
}
impl Draft {
    fn load(app: &App) -> Option<Self> {
        let n = app.project.stories.get(&app.current)?["nodes"].get(app.selected)?;
        Self::from_original(app, &app.current, n)
    }
    fn from_original(app: &App, story: &str, n: &Value) -> Option<Self> {
        let id = n["id"].as_str()?.to_owned();
        let kind = n["type"].as_str()?;
        let defaults = app.catalog.new_node(kind, id.clone());
        let spec = &lom_core::validate::node_schema()["nodes"][kind];
        let mut hints = Vec::new();
        for row in app.catalog.schema["NODE_SCHEMAS"][kind]["fields"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let Some(k) = row[0]
                .as_str()
                .filter(|s| !s.is_empty() && !s.starts_with('_'))
            else {
                continue;
            };
            let value = defaults
                .get(k)
                .cloned()
                .unwrap_or_else(|| value_for(spec, k));
            let title = row[1].as_str().unwrap_or(k);
            hints.push((k.to_owned(), title.into(), value));
        }
        for k in ["required", "optional"]
            .iter()
            .filter_map(|name| spec[*name].as_object())
            .flat_map(|m| m.keys())
        {
            if k != "id" && k != "type" && !k.starts_with('_') && !hints.iter().any(|r| r.0 == *k) {
                hints.push((k.into(), String::new(), value_for(spec, k)));
            }
        }
        Some(Self {
            story: story.to_owned(),
            id,
            original: n.clone(),
            text: serde_json::to_string_pretty(n).ok()?,
            dirty: false,
            parsed: Ok(n.clone()),
            hints,
        })
    }
    fn refresh(&mut self) {
        self.parsed = serde_json::from_str::<Value>(&self.text).map_err(|e| {
            let context = self
                .text
                .lines()
                .nth(e.line().saturating_sub(1))
                .unwrap_or_default();
            format!(
                "{}   {}:{}   {e}\n{}",
                key("dev.syntax"),
                e.line(),
                e.column(),
                short(context, 180)
            )
        });
        self.dirty = self.parsed.as_ref().ok() != Some(&self.original);
    }
    fn reformat(&mut self, field: Option<usize>) -> Result<()> {
        let mut node = self.parsed.clone().map_err(anyhow::Error::msg)?;
        if let Some(i) = field {
            let (k, _, v) = &self.hints[i];
            ensure!(node.is_object() && node.get(k).is_none(), "该字段已填写");
            node[k] = v.clone();
        }
        self.text = serde_json::to_string_pretty(&node)?;
        self.refresh();
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Source {
    draft: Option<Draft>,
    job: Job<Proposal>,
    notice: String,
}
impl Source {
    pub(super) fn pending(&self) -> bool {
        self.draft.as_ref().is_some_and(|d| d.dirty)
    }
    pub(super) fn recovery(&self) -> Value {
        self.draft.as_ref().filter(|d| d.dirty).map_or(
            Value::Null,
            |d| json!({"story":d.story,"original":d.original,"text":d.text}),
        )
    }
    pub(super) fn recovered(app: &App, data: &Value) -> Option<Self> {
        let mut draft = Draft::from_original(app, data["story"].as_str()?, &data["original"])?;
        draft.text = data["text"].as_str()?.to_owned();
        draft.refresh();
        Some(Self {
            draft: Some(draft),
            ..Default::default()
        })
    }
    pub(super) fn show(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<()> {
        if let Err(e) = self.job.poll(ui) {
            self.notice = format!("{e:#}");
        }
        let selected = app
            .project
            .stories
            .get(&app.current)
            .and_then(|s| s["nodes"].get(app.selected));
        if self
            .draft
            .as_ref()
            .is_none_or(|d| !d.dirty && (app.current != d.story || selected != Some(&d.original)))
        {
            self.draft = Draft::load(app);
            self.notice.clear();
            self.job.value = None;
        }
        let Some(d) = self.draft.as_mut() else {
            ui.label(key("dev.blank"));
            return Ok(());
        };
        let same = app.current == d.story && selected.is_some_and(|s| s["id"] == d.id);
        let conflict = same && selected != Some(&d.original);
        let reload = ui
            .horizontal_wrapped(|ui| {
                jump(app, ui, &d.story, &d.id);
                if d.dirty {
                    ui.colored_label(ui.visuals().warn_fg_color, key("dev.dirty"));
                    return ui
                        .add_enabled(!self.job.busy(), egui::Button::new(key("dev.reload")))
                        .clicked();
                }
                ui.weak(key("dev.draft_hint"));
                false
            })
            .inner;
        if reload {
            self.draft = None;
            self.job.value = None;
            return Ok(());
        }
        if !same || conflict {
            ui.weak(key(if conflict { "dev.conflict" } else { "dev.keep" }));
        }
        let mut changed = false;
        let mut fill = None;
        let mut fmt = false;
        let mut check = false;
        ui.add_enabled_ui(!self.job.busy(), |ui| {
            ui.horizontal_wrapped(|ui| {
                let valid = d.parsed.as_ref().is_ok_and(Value::is_object);
                ui.add_enabled_ui(valid, |ui| {
                    ui.menu_button(key("dev.complete"), |ui| {
                        if let Ok(n) = &d.parsed {
                            for (i, (name, title, _)) in d
                                .hints
                                .iter()
                                .enumerate()
                                .filter(|(_, h)| n.get(&h.0).is_none())
                            {
                                if ui.button(format!("{name}   {title}")).clicked() {
                                    fill = Some(i);
                                    ui.close();
                                }
                            }
                        }
                    });
                });
                fmt = ui
                    .add_enabled(valid, egui::Button::new(key("dev.format")))
                    .clicked();
                check = ui
                    .add_enabled(
                        valid && same && !conflict,
                        chrome::primary(ui, key("dev.validate")),
                    )
                    .clicked();
                if ui.button(key("dev.copy")).clicked() {
                    ui.ctx().copy_text(d.text.clone());
                }
            });
            egui::ScrollArea::both()
                .id_salt(("json-source", &d.story, &d.id))
                .max_height(265.)
                .show(ui, |ui| {
                    changed = ui
                        .add(
                            egui::TextEdit::multiline(&mut d.text)
                                .code_editor()
                                .desired_rows(6)
                                .desired_width(ui.available_width().max(375.)),
                        )
                        .changed();
                });
        });
        if changed {
            d.refresh();
        }
        if fmt || fill.is_some() {
            d.reformat(fill)?;
            changed = true;
        }
        if changed {
            self.job.value = None;
            self.notice.clear();
        }
        if let Err(msg) = &d.parsed {
            ui.colored_label(ui.visuals().error_fg_color, msg);
        }
        if check && app.apply_pending_drafts() {
            let node = d.parsed.clone().map_err(anyhow::Error::msg)?;
            let (sid, id) = (d.story.clone(), d.id.clone());
            let snap = app.project_snapshot();
            let rev = app.document_revision;
            ensure!(
                app.project
                    .stories
                    .get(&sid)
                    .and_then(|s| s["nodes"].get(app.selected))
                    == Some(&d.original),
                "请重新载入步骤"
            );
            self.notice.clear();
            self.job.start(ui.ctx(), rev, move || {
                let p = snap();
                let next = devtools::replace_node(&p, &sid, &id, node)
                    .with_context(|| format!("{sid} / {id}"))?;
                Proposal::build(rev, &p, next)
            })?;
        }
        if !self.notice.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.notice);
        }
        if let Some(proposal) = &mut self.job.value {
            if proposal.show(app, ui)? {
                self.draft = None;
                self.job.value = None;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn incomplete_json_survives_recovery_without_entering_the_story() {
        let mut app = App::from_context(&egui::Context::default(), None, None);
        let mut d = Draft::load(&app).unwrap();
        let node = d.original.clone();
        d.text = "{\"unfinished\"".to_owned();
        d.refresh();
        app.developer.source.draft = Some(d);
        assert!(app.dirty());
        assert!(!app.snapshot_is_current(app.document_revision));
        assert!(!app.prepare_dev_snapshot());
        let recovery = app.dev_source_recovery();
        app.developer.source = Source::default();
        assert!(app.snapshot_is_current(app.document_revision));
        app.restore_dev_source(&recovery);
        assert!(app.has_dev_draft());
        assert_eq!(
            app.developer.source.draft.as_ref().unwrap().text,
            "{\"unfinished\""
        );
        assert_eq!(app.story()["nodes"][app.selected], node);
    }
    #[test]
    fn proposal_is_one_undo_unit_and_refuses_a_stale_copy() {
        let mut app = App::from_context(&egui::Context::default(), None, None);
        app.project = Project::new();
        app.current = "main".into();
        app.selected = 0;
        app.track();
        app.flush();
        let original = app.project.stories.clone();
        let mut d = Draft::load(&app).unwrap();
        d.text = "{\n\"text\":???}".into();
        d.refresh();
        assert!(d.dirty && d.parsed.as_ref().unwrap_err().contains("2:"));
        let mut n = d.original.clone();
        n["text"] = json!("改动");
        let next = devtools::replace_node(&app.project, &d.story, &d.id, n).unwrap();
        let mut proposal =
            Proposal::build(app.document_revision, &app.project, next.clone()).unwrap();
        let mut old = Proposal::build(app.document_revision, &app.project, next).unwrap();
        assert_eq!(proposal.changes.len(), 1);
        proposal.accept(&mut app).unwrap();
        assert_eq!(app.story()["nodes"][0]["text"], "改动");
        assert!(old.accept(&mut app).is_err());
        app.undo();
        assert_eq!(app.project.stories, original);
        assert!(old.accept(&mut app).is_err());
    }
}
