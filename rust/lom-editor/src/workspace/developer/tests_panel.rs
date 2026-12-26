use super::*;

#[derive(Default)]
pub(super) struct Testing {
    pub page: usize,
    routes: routes::Routes,
    plan: Job<devtools::Plan>,
    plan_attempted: bool,
    scope: Option<String>,
    findings: Vec<usize>,
    cases: Vec<usize>,
    chapter: bool,
    show_cases: bool,
    selected: Option<usize>,
    use_run: bool,
    repro: Job<devtools::Reproduction>,
    copy: Job<PathBuf>,
}

impl Testing {
    pub(super) fn pending(&self) -> bool {
        match self.page {
            0 => self.routes.pending(),
            1 => self.plan.busy(),
            _ => self.repro.busy(),
        }
    }
    pub(super) fn show(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<()> {
        chrome::tabs(
            ui,
            &mut self.page,
            &[
                (0, key("dev.routes")),
                (1, key("dev.plan")),
                (2, key("dev.repro")),
            ],
        );
        match self.page {
            0 => chrome::limit(ui, 1220., |ui| self.routes.show(app, ui)),
            1 => chrome::limit(ui, 1060., |ui| chrome::pane(ui, |ui| self.check(app, ui))),
            _ => chrome::limit(ui, 900., |ui| {
                chrome::pane(ui, |ui| self.reproduce(app, ui))
            }),
        }
    }
    fn check(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<()> {
        let run = ui
            .horizontal_wrapped(|ui| {
                let run = ui
                    .add_enabled(!self.plan.busy(), chrome::primary(ui, key("dev.check")))
                    .clicked();
                ui.checkbox(&mut self.chapter, key("dev.chapter_only"));
                run
            })
            .inner;
        let initial = !self.plan_attempted && !app.snapshot_has_drafts();
        if (run && app.prepare_dev_snapshot()) || initial {
            self.plan_attempted = true;
            let snapshot = app.project_snapshot();
            self.selected = None;
            self.scope = None;
            self.plan.start(ui.ctx(), app.document_revision, move || {
                Ok(devtools::plan(&snapshot()))
            })?;
        }
        self.plan.poll(ui)?;
        let Some(plan) = &self.plan.value else {
            chrome::note(ui, key("dev.plan_hint"));
            return Ok(());
        };
        if !app.snapshot_is_current(self.plan.revision) {
            ui.weak(key("dev.stale"));
        }
        let scope = if self.chapter {
            app.current.as_str()
        } else {
            ""
        };
        if self.scope.as_deref() != Some(scope) {
            self.selected = None;
            self.scope = Some(scope.to_owned());
            let accepts = |s: &str| scope.is_empty() || s == scope;
            self.findings = plan
                .findings
                .iter()
                .enumerate()
                .filter_map(|(i, v)| accepts(&v.story).then_some(i))
                .collect();
            self.cases = plan
                .cases
                .iter()
                .enumerate()
                .filter_map(|(i, v)| accepts(&v.story).then_some(i))
                .collect();
        }
        let findings = &self.findings;
        let cases = &self.cases;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(
                &mut self.show_cases,
                false,
                format!("{} · {}", key("dev.findings"), findings.len()),
            );
            ui.selectable_value(
                &mut self.show_cases,
                true,
                format!("{} · {}", key("dev.boundaries"), cases.len()),
            );
            report(ui, plan)
        })
        .inner?;
        if self.show_cases {
            if cases.is_empty() {
                chrome::note(ui, key("dev.probe_empty"));
                return Ok(());
            }
            egui::ScrollArea::vertical()
                .max_height(370.)
                .min_scrolled_height(210.)
                .id_salt("boundaries")
                .show_rows(ui, 26., cases.len(), |ui, range| {
                    for &i in &cases[range] {
                        let c = &plan.cases[i];
                        ui.horizontal(|ui| {
                            jump(app, ui, &c.story, &c.node);
                            ui.monospace(format!("{} = {}", c.input, c.value));
                            ui.strong(key(match c.outcome {
                                Some(true) => "dev.yes",
                                Some(false) => "dev.no",
                                None => "dev.unknown",
                            }));
                            ui.add(egui::Label::new(&c.detail).truncate())
                                .on_hover_text(&c.detail);
                        });
                    }
                });
        } else {
            if findings.is_empty() {
                chrome::note(ui, key("dev.plan_empty"));
                return Ok(());
            }
            egui::ScrollArea::vertical()
                .max_height(235.)
                .min_scrolled_height(180.)
                .id_salt("findings")
                .show_rows(ui, 26., findings.len(), |ui, range| {
                    for &i in &findings[range] {
                        let f = &plan.findings[i];
                        ui.horizontal(|ui| {
                            jump(app, ui, &f.story, &f.node);
                            if ui
                                .selectable_label(self.selected == Some(i), key("dev.witness"))
                                .clicked()
                            {
                                self.selected = Some(i);
                            }
                            ui.add(egui::Label::new(&f.message).truncate())
                                .on_hover_text(&f.message);
                        });
                    }
                });
            if let Some(f) = self.selected.and_then(|index| plan.findings.get(index)) {
                ui.label(&f.message);
                pretty(ui, &f.witness);
            }
        }
        Ok(())
    }
    fn reproduce(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<()> {
        let node = app.playtest_node(false);
        ui.label(key("dev.repro_note"));
        let run = ui
            .horizontal_wrapped(|ui| {
                ui.strong(format!("{} / {node}", app.current));
                ui.checkbox(&mut self.use_run, key("dev.use_run"));
                ui.add_enabled(
                    !node.is_empty() && !self.repro.busy() && !self.copy.busy(),
                    chrome::primary(ui, key("dev.extract")),
                )
                .clicked()
            })
            .inner;
        if run && app.prepare_dev_snapshot() {
            let sid = app.current.clone();
            let mut observed = vec![];
            if self.use_run {
                let start = app.story()["start"].as_str().unwrap_or_default().to_owned();
                let runs = app
                    .review
                    .planning(&app.project, ui.ctx())
                    .context("试玩记录正在载入，请稍后重试")?;
                for run in runs.iter().rev() {
                    let Some(goal) = run
                        .steps
                        .iter()
                        .rposition(|s| s.script == sid && s.node == node)
                    else {
                        continue;
                    };
                    let Some(first) = run.steps[..=goal]
                        .iter()
                        .rposition(|s| s.script == sid && s.node == start)
                    else {
                        continue;
                    };
                    let visits = &run.steps[first..=goal];
                    if visits.iter().all(|s| s.script == sid) {
                        observed = visits.iter().map(|s| s.node.clone()).collect();
                        break;
                    }
                }
                ensure!(
                    !observed.is_empty(),
                    "没有从本章入口经过这里的试玩记录。可取消勾选以按最短连线提取。"
                );
            }
            let snapshot = app.project_snapshot();
            self.copy = Job::default();
            self.repro.start(ui.ctx(), app.document_revision, move || {
                devtools::reproduce(&snapshot(), &sid, &node, &observed)
            })?;
        }
        self.repro.poll(ui)?;
        let Some(r) = self.repro.value.as_ref() else {
            return Ok(());
        };
        for note in &r.notes {
            ui.weak(note);
        }
        ui.label(format!(
            "{} / {} · {} {} · {} {} · {} {}",
            r.story,
            r.node,
            r.route.len(),
            key("dev.steps"),
            r.assets,
            key("dev.assets"),
            r.exits.len(),
            key("dev.exits")
        ));
        ui.label(short(&r.route.join(" → "), 650));
        if app.snapshot_is_current(self.repro.revision) {
            save_copy(ui, &mut self.copy, &r.project, app.document_revision)?;
        } else {
            ui.weak(key("dev.stale"));
            self.copy.poll(ui)?;
        }
        Ok(())
    }
}
