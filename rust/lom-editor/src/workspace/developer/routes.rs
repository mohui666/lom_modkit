//! Derive route assertions only from unambiguous observations. Old route files
//! identify edges but never prove which of several equivalent options was used.
use super::*;
use crate::workspace::review::{digest, Run, Visit};
use std::sync::Arc;

pub(super) struct Divergence {
    pub at: usize,
    pub left: String,
    pub right: String,
    pub watch: Vec<String>,
}
fn visit_label(v: Option<&Visit>) -> String {
    let Some(v) = v else {
        return key("dev.finished");
    };
    let option = v
        .option
        .map(|i| format!(" · {} {}", key("dev.choice"), i.saturating_add(1)))
        .unwrap_or_default();
    let occurrence = v
        .occurrence
        .filter(|n| *n > 1)
        .map(|n| format!(" ×{n}"))
        .unwrap_or_default();
    format!("{}/{}{}{}", v.script, v.node, occurrence, option)
}
fn compare_runs(a: &Run, b: &Run) -> Option<Divergence> {
    for i in 0..a.steps.len().max(b.steps.len()) {
        let (old, new) = (a.steps.get(i), b.steps.get(i));
        let mut watch = vec![];
        if let (Some(x), Some(y)) = (old, new) {
            if x.script == y.script && x.node == y.node && x.digest != y.digest {
                watch.push(key("dev.content_changed"));
            }
            for (name, before) in &x.watch {
                if let Some(after) = y.watch.get(name).filter(|v| *v != before) {
                    watch.push(format!("{name}   {before} → {after}"));
                }
            }
            if x.script == y.script && x.node == y.node && x.option == y.option && watch.is_empty()
            {
                continue;
            }
        }
        return Some(Divergence {
            at: i,
            left: visit_label(old),
            right: visit_label(new),
            watch,
        });
    }
    None
}
#[derive(Default, Clone)]
struct Hits {
    live: usize,
    simulated: usize,
    stale: usize,
}
struct Choice {
    story: String,
    node: String,
    label: String,
    index: usize,
    hits: Hits,
}
struct StoredCase {
    story: String,
    name: String,
    index: usize,
}
#[derive(Default)]
struct Report {
    cases: Vec<StoredCase>,
    manual: Vec<StoredCase>,
    rows: Vec<Choice>,
    missing: Vec<usize>,
    unobserved: usize,
}
fn coverage(p: &Project, runs: &[Arc<Run>]) -> Report {
    let mut report = Report::default();
    let mut menus = BTreeMap::new();
    for (s, story) in &p.stories {
        for (field, rows) in [
            ("tests", &mut report.cases),
            ("manual_routes", &mut report.manual),
        ] {
            for (index, entry) in story["_editor"][field]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
            {
                rows.push(StoredCase {
                    story: s.clone(),
                    index,
                    name: entry["name"].as_str().unwrap_or_default().to_owned(),
                });
            }
        }
        for n in story["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|n| n["type"] == "choice")
        {
            let Some(id) = n["id"].as_str() else { continue };
            let Some(choices) = n["options"].as_array() else {
                continue;
            };
            menus.insert(
                (s.as_str(), id),
                (digest(n), report.rows.len(), choices.len()),
            );
            for (i, opt) in choices.iter().enumerate() {
                report.rows.push(Choice {
                    story: s.clone(),
                    node: id.into(),
                    index: i,
                    label: opt["text"].as_str().unwrap_or_default().into(),
                    hits: Hits::default(),
                });
            }
        }
    }
    for run in runs {
        for step in &run.steps {
            let Some((hash, at, len)) = menus.get(&(step.script.as_str(), step.node.as_str()))
            else {
                continue;
            };
            let Some(i) = step.option.filter(|i| i < len) else {
                report.unobserved += 1;
                continue;
            };
            let hits = &mut report.rows[at + i].hits;
            if step.digest != *hash {
                hits.stale += 1;
            } else if matches!(
                run.mode.as_str(),
                "normal" | "guided" | "event" | "predecessor"
            ) {
                hits.live += 1;
            } else {
                hits.simulated += 1;
            }
        }
    }
    report.missing = report
        .rows
        .iter()
        .enumerate()
        .filter_map(|(index, v)| (v.hits.live == 0).then_some(index))
        .collect();
    report
}

#[derive(Debug)]
struct Recording {
    case: Value,
    manual: Option<String>,
    prefix: Option<Value>,
}
fn record_case(p: &Project, r: &Run, name: &str) -> anyhow::Result<Recording> {
    use anyhow::ensure;
    ensure!(
        !name.trim().is_empty() && name.chars().count() <= 100,
        "填写 1 至 100 字的用例名称"
    );
    ensure!(!r.incomplete(), "试玩记录不完整，请重新试玩后再生成测试");
    let first = r.steps.first().context("此记录没有实际经过的步骤")?;
    let mut manual = Vec::new();
    if !matches!(r.mode.as_str(), "normal" | "guided") {
        manual.push(format!("试玩模式 {}", r.mode));
    }
    if p.stories
        .get(&first.script)
        .is_none_or(|s| s["start"] != first.node)
    {
        manual.push("从章节中途开始，需重建前置状态".into());
    }
    let mut index = BTreeMap::new();
    let mut node_digests = BTreeMap::new();
    let mut choices = Vec::new();
    let mut route = Vec::new();
    let mut initial =
        json!({"flags":{},"custom_flags":{},"variables":{},"game_flags":{},"observed":{}});
    for (k, v) in &first.watch {
        if let Some((kind, name)) = k.split_once(':') {
            if kind == "quest" {
                initial["observed"][k] = json!(v);
                continue;
            }
            let Ok(value) = v.parse::<i32>() else {
                continue;
            };
            match kind {
                "stat" => initial["variables"][name] = json!(value),
                "game_flag" => initial["game_flags"][name] = json!(value),
                "affinity" | "talent" | "persistent" | "item" => {
                    initial["observed"][k] = json!(value)
                }
                "custom_flag" => initial["custom_flags"][name] = json!(value),
                "flag" => initial["flags"][name] = json!(value != 0),
                _ => {}
            }
        }
    }
    for step in &r.steps {
        route.push(json!([step.script, step.node]));
        let items = index.entry(&step.script).or_insert_with(|| {
            p.stories
                .get(&step.script)
                .and_then(|s| s["nodes"].as_array())
                .into_iter()
                .flatten()
                .filter_map(|n| Some((n["id"].as_str()?, n)))
                .collect::<BTreeMap<_, _>>()
        });
        let n = items
            .get(step.node.as_str())
            .with_context(|| format!("原记录中的 {}/{} 已删除", step.script, step.node))?;
        ensure!(
            *node_digests
                .entry((step.script.as_str(), step.node.as_str()))
                .or_insert_with(|| digest(n))
                == step.digest,
            "原记录中的 {}/{} 已改变，请按新版本重新试玩",
            step.script,
            step.node
        );
        if n["type"] == "choice" {
            if let Some(i) = step.option {
                let row = n["options"].get(i).context("原选项已不存在")?;
                choices.push(
                    json!({"story":step.script,"node":step.node,"option":i,"text":row["text"]}),
                );
            } else {
                manual.push(format!("{} 没有选项记录", step.node));
            }
        }
    }
    let case = json!({"name":name.trim(),"story":first.script,"initial":initial,"actions":{"choices":choices},
        "assert":{"route":route,"reaches_ending":true}});
    let mut prefix = None;
    if manual.is_empty() {
        let ran = lom_core::analysis::run_story_tests(&p.stories, &json!([case]))?;
        if ran[0]["status"] != "pass" {
            // Do not discard a runnable prefix just because the next actual
            // action requires the game. Check arrival only, excluding the
            // terminal action and any choices made after it.
            if let Some(path) = ran[0]["visited"]
                .as_array()
                .filter(|a| a.len() > 1 && route.starts_with(a))
            {
                let used = r.steps[..path.len() - 1]
                    .iter()
                    .filter(|v| v.option.is_some())
                    .count();
                let part = json!({"name":format!("{} · 前段",name.trim()),"story":first.script,"initial":initial,
                    "actions":{"choices":choices.iter().take(used).collect::<Vec<_>>()},"assert":{"route_prefix":path}});
                let sample = lom_core::analysis::run_story_tests(&p.stories, &json!([part]))?;
                if sample[0]["status"] == "pass" {
                    prefix = Some(part);
                }
            }
            manual.push(
                ran[0]["message"]
                    .as_str()
                    .unwrap_or("离线未能复现")
                    .to_owned(),
            );
        }
    }
    Ok(Recording {
        case,
        manual: (!manual.is_empty()).then(|| manual.join(" · ")),
        prefix,
    })
}

#[derive(Default)]
pub(super) struct Routes {
    a: Option<String>,
    b: Option<String>,
    name: String,
    only_missing: bool,
    diff: Option<Option<Divergence>>,
    generated: Option<(u64, std::sync::Weak<Run>, Recording)>,
    computing: Job<(u64, Report)>,
    selected_test: Option<usize>,
    hits: Option<(u64, u64, Report)>,
    results: Job<Value>,
}
fn picker(
    ui: &mut egui::Ui,
    id: &str,
    runs: &[Arc<Run>],
    value: &mut Option<String>,
    fallback: usize,
) -> usize {
    let mut idx = runs
        .iter()
        .position(|r| Some(&r.request) == value.as_ref())
        .unwrap_or(fallback);
    let label = |i: usize| {
        format!(
            "#{} · {} · {} · {} {}",
            i + 1,
            runs[i].mode,
            runs[i].summary(),
            runs[i].steps.len(),
            key("dev.steps")
        )
    };
    egui::ComboBox::from_id_salt(id)
        .width(ui.max_rect().width().clamp(120., 290.))
        .selected_text(label(idx))
        .show_ui(ui, |ui| {
            for i in (0..runs.len()).rev() {
                ui.selectable_value(&mut idx, i, label(i));
            }
        });
    *value = Some(runs[idx].request.clone());
    idx
}

impl Routes {
    pub(super) fn pending(&self) -> bool {
        self.computing.busy() || self.results.busy()
    }
    fn save(&mut self, app: &mut App, rev: u64, built: &Recording) -> anyhow::Result<()> {
        anyhow::ensure!(app.prepare_dev_snapshot(), "请先完成当前编辑");
        app.track();
        anyhow::ensure!(rev == app.document_revision, "内容已变化，请重新生成用例");
        let name = &built.case["name"];
        for s in app.project.stories.values() {
            for k in ["tests", "manual_routes"] {
                anyhow::ensure!(
                    !s["_editor"][k]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|v| v["name"] == *name
                            || built
                                .prefix
                                .as_ref()
                                .is_some_and(|p| p["name"] == v["name"])),
                    "用例名称重复"
                );
            }
        }
        let sid = built.case["story"].as_str().context("缺少章节")?;
        let field = if built.manual.is_some() {
            "manual_routes"
        } else {
            "tests"
        };
        app.flush();
        let s = app.project.stories.get_mut(sid).context("章节已删除")?;
        anyhow::ensure!(
            s.get("_editor").is_none_or(Value::is_object),
            "章节编辑数据格式有误"
        );
        anyhow::ensure!(
            s["_editor"].get(field).is_none_or(Value::is_array)
                && (built.prefix.is_none()
                    || s["_editor"].get("tests").is_none_or(Value::is_array)),
            "用例列表格式有误"
        );
        if let Some(prefix) = &built.prefix {
            if s["_editor"].get("tests").is_none() {
                s["_editor"]["tests"] = json!([]);
            }
            s["_editor"]["tests"]
                .as_array_mut()
                .context("用例列表格式有误")?
                .push(prefix.clone());
        }
        if s["_editor"].get(field).is_none() {
            s["_editor"][field] = json!([]);
        }
        let mut case = built.case.clone();
        if let Some(why) = &built.manual {
            case["reason"] = json!(why);
        }
        s["_editor"][field]
            .as_array_mut()
            .context("用例列表格式有误")?
            .push(case);
        app.track();
        app.flush();
        app.status = key("dev.saved_case");
        Ok(())
    }
    pub(super) fn show(&mut self, app: &mut App, ui: &mut egui::Ui) -> anyhow::Result<()> {
        let Some(loaded) = app.review.planning(&app.project, ui.ctx()) else {
            ui.spinner();
            return Ok(());
        };
        let runs = loaded.to_vec();
        let generation = app.review.generation();
        let rev = app.document_revision;
        self.computing.try_finish()?;
        if let Some((g, data)) = self.computing.value.take() {
            if self.computing.revision == rev {
                self.hits = Some((rev, g, data));
            }
        }
        if self
            .hits
            .as_ref()
            .is_none_or(|(v, g, _)| *v != rev || *g != generation)
        {
            self.diff = None;
            if self.hits.as_ref().is_some_and(|(v, _, _)| *v != rev) {
                self.hits = None;
                self.selected_test = None;
            }
            if !self.computing.busy() {
                let snapshot = app.project_snapshot();
                let work = runs.clone();
                self.computing
                    .start(ui.ctx(), app.document_revision, move || {
                        Ok((generation, coverage(&snapshot(), &work)))
                    })?;
            }
        }
        if !runs.is_empty() {
            chrome::pane(ui, |ui| self.history(app, ui, &runs, rev))?;
        }
        if self
            .hits
            .as_ref()
            .is_none_or(|(r, _, _)| *r != app.document_revision)
        {
            ui.spinner();
            return Ok(());
        }
        let width = ui.available_width();
        let gap = 14.;
        if width >= 640. {
            let left = (width * 0.44).min(510.);
            ui.spacing_mut().item_spacing.x = gap;
            ui.horizontal_top(|ui| -> Result<()> {
                chrome::column(ui, left, |ui| {
                    chrome::pane(ui, |ui| self.offline(app, ui, runs.is_empty()))
                })?;
                chrome::column(ui, width - left - gap, |ui| {
                    chrome::pane(ui, |ui| self.coverage_panel(app, ui))
                });
                Ok(())
            })
            .inner?;
        } else {
            chrome::pane(ui, |ui| self.offline(app, ui, runs.is_empty()))?;
            chrome::pane(ui, |ui| self.coverage_panel(app, ui));
        }
        Ok(())
    }
    fn history(
        &mut self,
        app: &mut App,
        ui: &mut egui::Ui,
        runs: &[Arc<Run>],
        rev: u64,
    ) -> Result<()> {
        let prev = (self.a.clone(), self.b.clone());
        let (left, right) = ui
            .horizontal_wrapped(|ui| {
                let l = picker(
                    ui,
                    "old-run",
                    runs,
                    &mut self.a,
                    runs.len().saturating_sub(2),
                );
                ui.label("→");
                let r = picker(ui, "new-run", runs, &mut self.b, runs.len() - 1);
                (l, r)
            })
            .inner;
        if prev != (self.a.clone(), self.b.clone()) {
            self.diff = None;
            self.generated = None;
        }
        let (a, b) = (&runs[left], &runs[right]);
        let active = app.review.debug_request().is_some_and(|id| id == b.request);
        let compare = ui
            .horizontal_wrapped(|ui| {
                let clicked = ui
                    .add_enabled(left != right, egui::Button::new(key("dev.diverge")))
                    .clicked();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.name)
                            .hint_text(key("dev.case_name"))
                            .desired_width(190.),
                    )
                    .changed()
                {
                    self.generated = None;
                }
                let build = ui
                    .add_enabled(
                        !active
                            && !b.incomplete()
                            && !b.steps.is_empty()
                            && !self.name.trim().is_empty(),
                        egui::Button::new(key("dev.build_case")),
                    )
                    .clicked();
                if active {
                    ui.weak(key("dev.case_wait"));
                }
                (clicked, build)
            })
            .inner;
        if compare.0 {
            self.diff = Some(compare_runs(a, b));
        }
        if let Some(diff) = &self.diff {
            if let Some(d) = diff {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("#{}   {}  →  {}", d.at + 1, d.left, d.right));
                    if let Some(step) = b.steps.get(d.at).or_else(|| a.steps.get(d.at)) {
                        jump(app, ui, &step.script, &step.node);
                    }
                });
                for v in &d.watch {
                    ui.monospace(v);
                }
            } else {
                ui.weak(key("dev.same_run"));
            }
        }
        if compare.1 {
            self.generated = None;
            self.generated = Some((
                rev,
                Arc::downgrade(b),
                record_case(&app.project, b, &self.name)?,
            ));
        }
        if let Some((v, source, built)) = self
            .generated
            .take()
            .filter(|(_, source, _)| source.ptr_eq(&Arc::downgrade(b)))
        {
            let save = ui
                .group(|ui| {
                    ui.label(built.manual.as_deref().map_or_else(
                        || key("dev.offline_ok"),
                        |s| format!("{} · {s}", key("dev.manual")),
                    ));
                    ui.collapsing(key("dev.review_case"), |ui| pretty(ui, &built.case));
                    if let Some(prefix) = &built.prefix {
                        ui.collapsing(key("dev.prefix"), |ui| pretty(ui, prefix));
                    }
                    ui.add_enabled(rev == v, egui::Button::new(key("dev.save_case")))
                        .clicked()
                })
                .inner;
            if save {
                self.save(app, v, &built)?;
                self.name.clear();
            } else {
                self.generated = Some((v, source, built));
            }
        }
        ui.collapsing(key("dev.walk"), |ui| {
            egui::ScrollArea::vertical()
                .max_height(200.)
                .min_scrolled_height(180.)
                .show_rows(ui, 24., b.steps.len(), |ui, range| {
                    for i in range {
                        let step = &b.steps[i];
                        ui.horizontal(|ui| {
                            ui.monospace(format!("{}   {}", i + 1, visit_label(Some(step))));
                            if let Some(ms) = b
                                .steps
                                .get(i + 1)
                                .and_then(|n| n.time_ms)
                                .and_then(|n| n.checked_sub(step.time_ms?))
                            {
                                ui.weak(format!("{ms} ms"));
                            }
                            jump(app, ui, &step.script, &step.node);
                        });
                    }
                });
        });
        Ok(())
    }

    fn offline(&mut self, app: &mut App, ui: &mut egui::Ui, no_runs: bool) -> Result<()> {
        let Some((rev, _, info)) = &self.hits else {
            return Ok(());
        };
        if *rev != app.document_revision {
            return Ok(());
        }
        let count = info.cases.len();
        let run = ui
            .horizontal_wrapped(|ui| {
                chrome::title(ui, key("dev.case_title"));
                ui.weak(count.to_string());
                ui.add_enabled(
                    count > 0 && !self.results.busy(),
                    chrome::primary(ui, key("dev.case_start")),
                )
                .on_hover_text(key("dev.run_cases"))
                .clicked()
            })
            .inner;
        if run && app.prepare_dev_snapshot() {
            let snapshot = app.project_snapshot();
            self.results
                .start(ui.ctx(), app.document_revision, move || {
                    let project = snapshot();
                    let cases = project
                        .stories
                        .values()
                        .flat_map(|s| {
                            s["_editor"]["tests"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .cloned()
                        })
                        .collect();
                    lom_core::analysis::run_story_tests(&project.stories, &Value::Array(cases))
                })?;
        }
        self.results.poll(ui)?;

        let results = self
            .results
            .value
            .as_ref()
            .filter(|_| self.results.revision == *rev);
        if results.is_none() && self.results.value.is_some() {
            ui.weak(key("dev.stale"));
        }
        if info.cases.is_empty() {
            chrome::note(ui, key("dev.no_cases"));
        } else {
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 3.;
                egui::ScrollArea::vertical()
                    .id_salt("offline-case-list")
                    .min_scrolled_height(176.)
                    .max_height(176.)
                    .auto_shrink([false, true])
                    .show_rows(ui, 31., info.cases.len(), |ui, rows| {
                        for i in rows {
                            let case = &info.cases[i];
                            let status = results.and_then(|r| r[i]["status"].as_str());
                            let tag = key(match status {
                                None => "dev.case_untested",
                                Some("pass") => "dev.case_pass",
                                Some("fail") => "dev.case_fail",
                                Some(_) => "dev.case_manual",
                            });
                            let selected = self.selected_test == Some(i);
                            if chrome::nav_row(
                                ui,
                                &case.name,
                                &tag,
                                match status {
                                    Some("pass") => "check",
                                    Some("fail") => "warn",
                                    _ => "play",
                                },
                                selected,
                                31.,
                            )
                            .on_hover_text(format!("{} / {}", case.story, case.name))
                            .clicked()
                            {
                                self.selected_test = (!selected).then_some(i);
                            }
                        }
                    });
            });
            if let Some(i) = self.selected_test.filter(|&i| i < count) {
                let entry = &info.cases[i];
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    jump(app, ui, &entry.story, "");
                    ui.strong(&entry.name);
                });
                if let Some(row) = results.map(|r| &r[i]) {
                    ui.label(row["message"].as_str().unwrap_or_default());
                }
                if let Some(story) = app.project.stories.get(&entry.story) {
                    ui.collapsing(key("dev.case_list"), |ui| {
                        pretty(ui, &story["_editor"]["tests"][entry.index]);
                        if let Some(r) = results {
                            pretty(ui, &r[i]);
                        }
                    });
                }
            }
            if no_runs {
                chrome::note(ui, key("dev.no_runs"));
            }
        }
        if let Some(results) = results {
            ui.horizontal_wrapped(|ui| {
                let pass = results
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|v| v["status"] == "pass")
                    .count();
                ui.strong(format!("{} {pass}/{count}", key("dev.case_pass")));
                named_report(ui, results, "dev.case_results")
            })
            .inner?;
        }
        for entry in &info.manual {
            if let Some(story) = app.project.stories.get(&entry.story) {
                ui.push_id((&entry.story, entry.index), |ui| {
                    ui.collapsing(format!("{} · {}", key("dev.manual"), entry.name), |ui| {
                        pretty(ui, &story["_editor"]["manual_routes"][entry.index])
                    });
                });
            }
        }
        Ok(())
    }

    fn coverage_panel(&mut self, app: &mut App, ui: &mut egui::Ui) {
        if let Some((revision, _, info)) = &self.hits {
            if *revision != app.document_revision {
                ui.weak(key("dev.stale"));
                return;
            }
            let total = info.rows.len();
            let n = total - info.missing.len();
            ui.horizontal_wrapped(|ui| {
                chrome::title(ui, key("dev.coverage"));
                ui.weak(format!("{n}/{total}"));
                if self.computing.busy() {
                    ui.spinner();
                }
                ui.checkbox(&mut self.only_missing, key("dev.uncovered"));
                if info.unobserved > 0 {
                    ui.weak(format!("{} {}", key("dev.no_options"), info.unobserved));
                }
            });
            let visible = if self.only_missing {
                info.missing.len()
            } else {
                total
            };
            if total > 0 {
                ui.add(
                    egui::ProgressBar::new(n as f32 / total as f32)
                        .desired_width(ui.available_width())
                        .desired_height(5.),
                );
            }
            if visible == 0 {
                chrome::note(
                    ui,
                    key(if total == 0 {
                        "dev.case_empty"
                    } else {
                        "dev.case_clear"
                    }),
                );
                return;
            }
            ui.spacing_mut().item_spacing.y = 5.;
            egui::ScrollArea::vertical()
                .id_salt(("choice-coverage", self.only_missing))
                .min_scrolled_height(220.)
                .max_height(260.)
                .show_rows(ui, 28., visible, |ui, range| {
                    for index in range {
                        let row = &info.rows[if self.only_missing {
                            info.missing[index]
                        } else {
                            index
                        }];
                        ui.horizontal(|ui| {
                            jump(app, ui, &row.story, &row.node);
                            if row.hits.live > 0 {
                                ui.strong(format!("{} ×{}", key("dev.live"), row.hits.live));
                            } else {
                                ui.weak(key("dev.uncovered_short"));
                            }
                            if row.hits.simulated > 0 {
                                ui.weak(format!(
                                    "{} ×{}",
                                    key("dev.other_runs"),
                                    row.hits.simulated
                                ));
                            }
                            if row.hits.stale > 0 {
                                ui.weak(format!("{} ×{}", key("dev.outdated"), row.hits.stale));
                            }
                            ui.add(
                                egui::Label::new(format!("{}. {}", row.index + 1, row.label))
                                    .truncate(),
                            )
                            .on_hover_text(&row.label);
                        });
                    }
                });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Set LOM_LIVE_RUN to the isolated F5 loop fixture's run directory"]
    fn real_route_observer_to_saved_assertion() {
        use crate::playtest::{observe, Observer};
        use std::time::{Duration, Instant};
        let dir = PathBuf::from(std::env::var_os("LOM_LIVE_RUN").expect("LOM_LIVE_RUN"));
        let id = dir.file_name().unwrap().to_str().unwrap();
        let p = Project::open(&dir.join("project")).unwrap();
        let source = snapshot(&p);
        let (observer, tx) = Observer::new();
        let initial =
            json!({"ok":true,"state":"sent","request_id":id,"script_id":"main","node_id":"intro"});
        observe(dir.join("worker"), &initial, Instant::now(), tx);
        let mut run = Run::default();
        run.mode = "normal".into();
        let mut ended = false;
        while let Ok(item) = observer.events.recv_timeout(Duration::from_secs(3)) {
            run.push(&item, &source);
            if matches!(item["kind"].as_str(), Some("stopped" | "exit")) {
                ended = true;
                break;
            }
        }
        assert!(ended, "the native terminal marker was not received");
        assert_eq!(run.steps.len(), 15);
        assert_eq!(run.steps.iter().filter(|v| v.node == "inc").count(), 5);
        assert_eq!(run.steps[0].watch["custom_flag:visits"], "3");
        assert_eq!(run.steps.last().unwrap().watch["custom_flag:visits"], "9");
        let data = serde_json::to_vec(&run).unwrap();
        let mut replay: Run = serde_json::from_slice(&data).unwrap();
        assert!(compare_runs(&run, &replay).is_none());
        replay.steps[8]
            .watch
            .insert("custom_flag:visits".into(), "101".into());
        assert_eq!(compare_runs(&run, &replay).unwrap().at, 8);
        let built = record_case(&p, &run, "实机循环").unwrap();
        assert!(built.manual.is_none(), "{:?}", built.manual);
        assert_eq!(built.case["actions"]["choices"][0]["option"], 1);
        let report = coverage(&p, &[Arc::new(run)]);
        assert_eq!(report.missing, vec![0]);
        assert_eq!(report.rows[1].hits.live, 1);
        let mut copy = p.clone();
        copy.stories.get_mut("main").unwrap()["_editor"]["tests"] = json!([built.case]);
        let tmp = tempfile::tempdir().unwrap();
        let dst = tmp.path().join("verified");
        devtools::save_new(&mut copy, &dst).unwrap();
        let case = &copy.stories["main"]["_editor"]["tests"];
        let result = lom_core::analysis::run_story_tests(&copy.stories, case).unwrap();
        assert_eq!(result[0]["status"], "pass", "{result}");
        println!(
            "F5 route {} · {} · choices {:?}",
            id, result, case[0]["actions"]["choices"]
        );
    }
    fn sample() -> Project {
        Project::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/custom-flags"))
            .unwrap()
    }
    fn route(p: &Project) -> Run {
        let s = &p.stories["main"];
        let mut r = Run::default();
        r.mode = "normal".into();
        let path = [
            "arrive", "dark", "intro", "light", "pick", "door", "check", "locked", "again", "pick",
            "take", "found", "door", "check", "opened", "count", "remember", "finish",
        ];
        for (i, id) in path.iter().enumerate() {
            let n = s["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|n| n["id"] == *id)
                .unwrap();
            let mut v = Visit::default();
            v.script = "main".into();
            v.node = (*id).into();
            v.digest = digest(n);
            v.option = match i {
                4 => Some(1),
                8 | 9 => Some(0),
                _ => None,
            };
            r.steps.push(v);
        }
        r
    }
    #[test]
    fn captures_known_state_and_keeps_runtime_rewards_on_manual_checklist() {
        let mut p = Project::new();
        p.stories.get_mut("main").unwrap()["nodes"] = json!([
            {"id":"say1","type":"affinity_check","character":"sister1","op":">=","value":50,"success":"gift","failure":"end"},
            {"id":"gift","type":"reward","entries":[{"kind":"stat","key":"money","amount":30}]},
            {"id":"end","type":"end"}
        ]);
        let mut r = Run::default();
        r.mode = "normal".into();
        for (i, id) in ["say1", "gift", "end"].into_iter().enumerate() {
            let mut step = Visit::default();
            step.script = "main".into();
            step.node = id.into();
            step.digest = digest(&p.stories["main"]["nodes"][i]);
            step.watch
                .insert("affinity:sister1".into(), "50".to_owned());
            r.steps.push(step);
        }
        let built = record_case(&p, &r, "赠礼").unwrap();
        assert!(built.manual.as_ref().unwrap().contains("reward"));
        let part = built.prefix.unwrap();
        assert_eq!(
            part["assert"]["route_prefix"],
            json!([["main", "say1"], ["main", "gift"]])
        );
        let mut changed = part;
        changed["initial"]["observed"]["affinity:sister1"] = json!(49);
        let failed = lom_core::analysis::run_story_tests(&p.stories, &json!([changed])).unwrap();
        assert_eq!(failed[0]["status"], "fail");
    }
    #[test]
    fn capture_cycle_replays_both_visits_and_detects_first_bad_turn() {
        let p = sample();
        let r = route(&p);
        let built = record_case(&p, &r, "折返").unwrap();
        assert!(built.manual.is_none(), "{:?}", built.manual);
        assert_eq!(
            built.case["actions"]["choices"].as_array().unwrap().len(),
            3
        );
        let mut wrong = r.clone();
        wrong.steps[4].option = Some(0);
        assert_eq!(compare_runs(&r, &wrong).unwrap().at, 4);
        let mut edited = p;
        edited.stories.get_mut("main").unwrap()["nodes"][12]["value"] = json!(3);
        let failed =
            lom_core::analysis::run_story_tests(&edited.stories, &json!([built.case])).unwrap();
        assert_eq!(failed[0]["status"], "fail");
        assert!(failed[0]["message"].as_str().unwrap().contains("首次分歧"));
    }
    #[test]
    fn same_destination_distinguishes_two_options_and_old_observations() {
        let mut p = sample();
        p.stories.get_mut("main").unwrap()["nodes"][4]["options"][0]["goto"] = json!("door");
        let mut r = route(&p);
        r.steps.truncate(5);
        let mut old = r.clone();
        old.steps[4].option = None;
        let info = coverage(&p, &[Arc::new(r), Arc::new(old)]);
        assert_eq!(info.rows[0].hits.live, 0);
        assert_eq!(info.rows[1].hits.live, 1);
        assert_eq!(info.unobserved, 1);
    }
}
