//! Per-tab, local-only playtest observations. State keys are explicitly watched
//! by the author during development. Player feedback remains a separate format.
use super::*;
use crate::i18n::key;
use crate::playtest::{replayable, Mode, Observer};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::mpsc::TryRecvError;
use std::sync::{mpsc, Arc};

#[derive(Default, Debug, Clone, Deserialize, Serialize)]
pub(super) struct Visit {
    pub script: String,
    pub node: String,
    pub(super) digest: String,
    marked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) option: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) occurrence: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) time_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) watch: BTreeMap<String, String>,
}
#[derive(Clone, Default, Deserialize, Serialize)]
pub(super) struct Run {
    version: String,
    pub(super) mode: String,
    pub(super) started: u64,
    pub(super) request: String,
    pub steps: Vec<Visit>,
    state: String,
    timing: Value,
    #[serde(default)]
    checks: Value,
    #[serde(default)]
    event: String,
    last: String,
    reason: String,
    late: bool,
    #[serde(skip)]
    rev: Option<u64>,
}
#[derive(Default)]
pub(super) struct History {
    jump: super::chapter_jump::Trace,
    observer: Option<Observer>,
    pub(super) live: Option<Value>,
    source: Option<Snapshot>,
    runs: Vec<Arc<Run>>,
    loading: Option<mpsc::Receiver<Vec<Arc<Run>>>>,
    folder: Option<PathBuf>,
    dirty: Option<Instant>,
    pending: Option<Visit>,
    open: bool,
    version: String,
    mode: String,
    only_new: bool,
    feedback: Option<Value>,
    selected: Option<String>,
    pub(super) overlay: bool,
    pub(super) changed: u64,
    cached: Option<(CoverageKey, CoverageReport)>,
    computing: Option<(CoverageKey, mpsc::Receiver<CoverageReport>)>,
    failed: Option<CoverageKey>,
}
pub(super) fn digest(node: &Value) -> String {
    let mut copy = node.clone();
    if let Some(fields) = copy.as_object_mut() {
        fields.remove("_editor");
    }
    copy.sort_all_objects();
    format!("{:x}", Sha256::digest(copy.to_string()))
}
fn lookup<'a>(project: &'a Project, script: &str, id: &str) -> Option<&'a Value> {
    project.stories.get(script)?["nodes"]
        .as_array()?
        .iter()
        .find(|n| n["id"] == id)
}
fn tag(s: &str) -> String {
    key(&format!("review.{s}"))
}
fn stamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn jump(script: &str, node: &str) -> crate::error_location::Destination {
    crate::error_location::Destination::Story(script.into(), Some(node.into()))
}
fn retry(project: &Project, run: &Run, index: usize) -> Option<Mode> {
    let step = run.steps.get(index)?;
    let n = lookup(project, &step.script, &step.node)?;
    if !replayable(n)
        || project.stories[&step.script]
            .get("vanilla_import")
            .is_some()
    {
        return None;
    }
    let mut path = vec![step.node.clone()];
    for prev in run.steps[..index].iter().rev() {
        if prev.script != step.script || path.len() == 6 || path.contains(&prev.node) {
            break;
        }
        let n = lookup(project, &prev.script, &prev.node)?;
        if !replayable(n) {
            break;
        }
        path.push(prev.node.clone());
    }
    path.reverse();
    // Keep the observed route into the merge. Its presentation is reconstructed,
    // but the game must never execute the preceding conditions or rewards again.
    let first = index + 1 - path.len();
    let mut prior: Vec<_> = run.steps[..first]
        .iter()
        .rev()
        .take_while(|s| s.script == step.script)
        .map(|s| s.node.clone())
        .collect();
    prior.reverse();
    Some(Mode::Replay { path, prior })
}
fn validate_feedback(p: &Path) -> anyhow::Result<Value> {
    let meta = std::fs::symlink_metadata(p)?;
    anyhow::ensure!(
        meta.is_file() && meta.len() <= 65536,
        "反馈文件大小或类型不正确"
    );
    let f = lom_core::load_json(p)?;
    anyhow::ensure!(
        f["format"] == "lom-feedback-1"
            && [
                "mod",
                "version",
                "game",
                "host",
                "description",
                "script",
                "node"
            ]
            .iter()
            .all(|name| f[*name].as_str().is_some_and(|s| s.len() <= 1600))
            && f["route"].as_array().is_some_and(|a| a.len() <= 32),
        "无法识别反馈包，需选择由游戏 Shift+F10 生成的 JSON"
    );
    Ok(f)
}
impl Run {
    pub(super) fn incomplete(&self) -> bool {
        matches!(
            self.state.as_str(),
            "failed" | "event_not_triggered" | "restart_required" | "disconnected"
        )
    }
    pub(super) fn summary(&self) -> String {
        let title = if self.incomplete() {
            tag("failed")
        } else if self.late && self.timing["enter_ms"].is_null() {
            tag("timeout")
        } else if !self.timing["enter_ms"].is_null() {
            format!("{}  {} ms", tag("entered"), self.timing["enter_ms"])
        } else {
            tag("waiting")
        };
        format!("{} · {}  {}", tag(&self.mode), title, self.last)
    }
    pub(super) fn push(&mut self, entry: &Value, source: &Snapshot) -> Option<Visit> {
        let kind = entry["kind"].as_str().unwrap_or("");
        if kind.is_empty() {
            self.state = entry["state"].as_str().unwrap_or("failed").to_owned();
            self.request = entry["request_id"].as_str().unwrap_or("").to_owned();
            self.timing = entry["timing"].clone();
            self.checks = entry["checks"].clone();
            self.event = entry["event_context"]["event_id"]
                .as_str()
                .or_else(|| entry["event_id"].as_str())
                .unwrap_or("")
                .to_owned();
            self.late = entry["timed_out"] == true;
            self.reason = entry["message"].as_str().unwrap_or("").to_owned();
            if let Some(script) = entry["current_script"].as_str() {
                self.last = format!("{script}/{}", entry["current_node"].as_str().unwrap_or("…"));
            }
            return None;
        }
        if kind == "choice" {
            let script = entry["script"].as_str()?;
            let node = entry["node"].as_str()?;
            let occurrence = entry["occurrence"].as_u64()?;
            let option = usize::try_from(entry["option"].as_u64()?).ok()?;
            let original = source.stories.get(script)?.observed_node(node)?;
            original["options"].as_array()?.get(option)?;
            if let Some(step) = self.steps.iter_mut().rev().find(|step| {
                step.script == script && step.node == node && step.occurrence == Some(occurrence)
            }) {
                // A duplicate callback or a subsequent unrelated visit cannot
                // overwrite a choice that was actually observed.
                step.option.get_or_insert(option);
            }
            return None;
        }
        if !matches!(kind, "enter" | "mark") {
            self.reason = tag(kind);
            return None;
        }
        let script = entry["script"].as_str()?;
        let node = entry["node"].as_str()?;
        let original = source.stories.get(script)?.observed_node(node)?;
        self.last = format!("{script}/{node}");
        if let Some(step) = self
            .steps
            .last_mut()
            .filter(|v| kind == "mark" && v.script == script && v.node == node && !v.marked)
        {
            step.marked = true;
            return Some(step.clone());
        }
        let step = Visit {
            script: script.into(),
            node: node.into(),
            digest: digest(original),
            marked: kind == "mark",
            occurrence: entry["occurrence"].as_u64(),
            time_ms: entry["time_ms"].as_u64(),
            watch: entry["watch"]
                .as_object()
                .into_iter()
                .flatten()
                .take(64)
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect(),
            option: None,
        };
        self.steps.push(step.clone());
        step.marked.then_some(step)
    }
}

impl History {
    pub(super) fn playtest_status(&self) -> Value {
        let Some(run) = self.runs.last() else {
            return json!({"active":false});
        };
        json!({"active":self.observer.is_some(),"mode":run.mode,"state":run.state,
            "step_count":run.steps.len(),"location":run.last,"timed_out":run.late})
    }
    pub(super) fn generation(&self) -> u64 {
        self.changed
    }
    pub(super) fn debug_request(&self) -> Option<&str> {
        self.observer.as_ref()?;
        self.runs
            .last()
            .map(|r| r.request.as_str())
            .filter(|s| !s.is_empty())
    }
    pub(super) fn latest_checks(&self, ui: &mut egui::Ui, event: Option<&str>) {
        ui.strong(key("schedule.received"));
        let checks = self
            .runs
            .iter()
            .rev()
            .find(|r| Some(r.event.as_str()) == event)
            .map(|r| &r.checks)
            .unwrap_or(&Value::Null);
        crate::scenario_advice::checks(ui, checks);
    }
    pub(super) fn has_mark(&self) -> bool {
        self.pending.is_some()
    }
    pub(super) fn planning(&mut self, p: &Project, ctx: &egui::Context) -> Option<&[Arc<Run>]> {
        self.load(p);
        self.poll_load(ctx);
        self.loading.is_none().then_some(&self.runs)
    }
    fn load(&mut self, p: &Project) {
        if self.folder.is_some() {
            return;
        }
        let id = format!(
            "{:x}",
            Sha256::digest(format!(
                "{}|{}",
                p.manifest["campaign_id"], p.manifest["id"]
            ))
        );
        let folder = user_root().join("rust/playtests").join(id);
        self.folder = Some(folder.clone());
        if !folder.is_dir() {
            return;
        }
        // Reading earlier playtests must not delay the first F5 or graph frame.
        let (sender, receiver) = mpsc::channel();
        match std::thread::Builder::new()
            .name("lom-read-playtests".into())
            .spawn(move || {
                // Closing this project cancels delivery.
                drop(sender.send(Self::read_runs(&folder)));
            }) {
            Ok(_) => self.loading = Some(receiver),
            Err(e) => eprintln!("读取试玩记录失败: {e}"),
        }
    }

    fn read_runs(folder: &Path) -> Vec<Arc<Run>> {
        let mut files: Vec<_> = std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|f| {
                let path = f.path();
                if path.extension().is_none_or(|x| x != "json") {
                    return None;
                }
                let meta = f.metadata().ok()?;
                (meta.is_file() && meta.len() < 12 * 1024 * 1024).then_some(path)
            })
            .collect();
        files.sort();
        files
            .iter()
            .rev()
            .take(100)
            .rev()
            .filter_map(|f| {
                let run: Run = serde_json::from_slice(&std::fs::read(f).ok()?).ok()?;
                (run.steps.len() <= 50000 && !run.request.is_empty()).then(|| Arc::new(run))
            })
            .collect()
    }

    fn poll_load(&mut self, ctx: &egui::Context) {
        let Some(receiver) = self.loading.take() else {
            return;
        };
        match receiver.try_recv() {
            Ok(mut earlier) => {
                // A live run may have been saved while the directory was read.
                // Preserve the live object (and its observer) as the newest run.
                let existing: BTreeSet<_> = self.runs.iter().map(|r| &r.request).collect();
                earlier.retain(|r| !existing.contains(&r.request));
                earlier.append(&mut self.runs);
                earlier.drain(..earlier.len().saturating_sub(100));
                self.runs = earlier;
                self.changed += 1;
            }
            Err(TryRecvError::Empty) => {
                self.loading = Some(receiver);
                ctx.request_repaint_after(Duration::from_millis(80));
            }
            Err(TryRecvError::Disconnected) => eprintln!("试玩记录读取线程意外退出"),
        }
    }

    fn save(&mut self) -> anyhow::Result<()> {
        self.dirty = None;
        let Some(run) = self.runs.last() else {
            return Ok(());
        };
        let Some(folder) = self.folder.as_ref() else {
            return Ok(());
        };
        if run.request.len() != 32 || !run.request.bytes().all(|x| x.is_ascii_hexdigit()) {
            return Ok(());
        }
        std::fs::create_dir_all(folder)?;
        lom_core::project::atomic_write(
            &folder.join(format!("{}_{}.json", run.started, run.request)),
            &serde_json::to_vec(run.as_ref())?,
        )
    }
    pub(super) fn begin(
        &mut self,
        project: &Project,
        source: &Snapshot,
        rev: u64,
        mode: Mode,
        observer: Observer,
    ) {
        self.load(project);
        if self.dirty.is_some() {
            let _ = self.save();
        }
        if self.runs.len() >= 100 {
            self.runs.remove(0);
        }
        self.runs.push(Arc::new(Run {
            mode: mode.label().into(),
            version: project.manifest["version"].as_str().unwrap_or("").into(),
            started: stamp(),
            rev: Some(rev),
            ..Default::default()
        }));
        self.live = None;
        self.jump=Default::default();
        self.observer = Some(observer);
        self.source = Some(source.clone());
        self.pending = None;
        self.selected = None;
        self.changed += 1;
    }
    fn filtered(&self) -> impl DoubleEndedIterator<Item = &Arc<Run>> {
        self.runs.iter().filter(|r| {
            (self.version.is_empty() || self.version == r.version)
                && (self.mode.is_empty() || self.mode == r.mode)
                && self.selected.as_ref().is_none_or(|id| *id == r.request)
        })
    }
    fn filter(&mut self, ui: &mut egui::Ui) {
        let versions: BTreeSet<_> = self.runs.iter().map(|r| r.version.clone()).collect();
        let modes: BTreeSet<_> = self.runs.iter().map(|r| r.mode.clone()).collect();
        ui.horizontal_wrapped(|ui| {
            let old = (
                self.version.clone(),
                self.mode.clone(),
                self.selected.clone(),
                self.overlay,
            );
            egui::ComboBox::from_id_salt("review-version")
                .selected_text(if self.version.is_empty() {
                    tag("versions")
                } else {
                    self.version.clone()
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.version, String::new(), tag("versions"));
                    for s in versions {
                        ui.selectable_value(&mut self.version, s.clone(), s);
                    }
                });
            egui::ComboBox::from_id_salt("review-mode")
                .selected_text(if self.mode.is_empty() {
                    tag("modes")
                } else {
                    tag(&self.mode)
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.mode, String::new(), tag("modes"));
                    for s in modes {
                        ui.selectable_value(&mut self.mode, s.clone(), tag(&s));
                    }
                });
            ui.checkbox(&mut self.overlay, tag("overlay"));
            if self.loading.is_some() || (self.overlay && self.computing.is_some()) {
                ui.spinner().on_hover_text(tag("updating"));
            }
            if self.selected.is_some() && ui.button(tag("all")).clicked() {
                self.selected = None;
            }
            if old
                != (
                    self.version.clone(),
                    self.mode.clone(),
                    self.selected.clone(),
                    self.overlay,
                )
            {
                self.changed += 1;
                if old.0 != self.version || old.1 != self.mode {
                    self.selected = None;
                }
            }
        });
    }
}
impl Drop for History {
    fn drop(&mut self) {
        if self.dirty.is_some() {
            let _ = self.save();
        }
    }
}
impl App {
    pub(super) fn poll_review(&mut self, ctx: &egui::Context) {
        let review = &mut self.review;
        review.poll_load(ctx);
        if let (Some(observer), Some(source), Some(run)) =
            (&review.observer, &review.source, review.runs.last_mut())
        {
            let mut ended = false;
            loop {
                match observer.events.try_recv() {
                    Ok(event) => {
                        if let Some(kind) = event["kind"].as_str() {
                            if kind != "choice" {
                                review.live =
                                    matches!(kind, "enter" | "mark").then(|| event.clone());
                            }
                        }
                        crate::editor_log::playback(&event);
                        review.jump.observe(&event,source);
                        if let Some(mark) = Arc::make_mut(run).push(&event, source) {
                            review.pending = Some(mark);
                        }
                        review.changed += 1;
                        review.dirty.get_or_insert_with(Instant::now);
                    }
                    Err(TryRecvError::Disconnected) => {
                        ended = true;
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }
            if ended {
                if run.state.is_empty() {
                    Arc::make_mut(run).state = "disconnected".into();
                }
                review.jump.finish(run.state=="failed" || run.late);
                review.observer = None;
                review.live = None;
                review.source = None;
            }
            ctx.request_repaint_after(Duration::from_millis(if run.timing["enter_ms"].is_null() {
                60
            } else {
                200
            }));
        }
        if review
            .dirty
            .is_some_and(|t| review.observer.is_none() || t.elapsed() > Duration::from_secs(1))
        {
            if let Err(e) = review.save() {
                self.status = crate::error_ui::capture(e);
            }
        }
    }
    pub(super) fn follow_mark(&mut self, ctx: &egui::Context) {
        let Some(step) = self.review.pending.take() else {
            return;
        };
        self.track();
        if lookup(&self.project, &step.script, &step.node).is_none() {
            self.error = Some(tag("gone"));
            return;
        }
        if self.review.runs.last().and_then(|r| r.rev) != Some(self.document_revision) {
            self.review.open = true;
            self.error = Some(tag("changed"));
            return;
        }
        self.go_to_problem(ctx, jump(&step.script, &step.node));
        self.status = format!("{} · {}/{}", tag("mark"), step.script, step.node);
    }
    pub(super) fn review_button(&mut self, ui: &mut egui::Ui) {
        if let Some(run) = self.review.runs.last() {
            ui.separator();
            if ui
                .small_button(short(&run.summary(), 54))
                .on_hover_text(&run.reason)
                .clicked()
            {
                self.review.open = true;
            }
        }
    }
    pub(super) fn review_actions(&mut self, ui: &mut egui::Ui) {
        if ui.button(tag("title")).clicked() {
            self.review.open = true;
            ui.close();
        }
        let n = &self.story()["nodes"][self.selected];
        if matches!(
            n["type"].as_str(),
            Some("combat" | "battle" | "battle_result")
        ) {
            let draw = n["draw"].is_string();
            ui.menu_button(tag("fight"), |ui| {
                for mode in [Mode::Normal, Mode::Win, Mode::Lose, Mode::Draw] {
                    if !draw && matches!(mode, Mode::Draw) {
                        continue;
                    }
                    if ui.button(tag(mode.label())).clicked() {
                        self.play_mode(false, mode);
                        ui.close();
                    }
                }
            });
        }
    }
}

// Key includes both the document revision and the history/filter generation.
type CoverageKey = (u64, u64);

#[derive(Default)]
struct CoverageReport {
    chapters: BTreeMap<String, crate::playtest::Coverage>,
    endings: Vec<(String, String, Option<bool>)>,
    done: usize,
}

impl CoverageReport {
    fn compute(snapshot: &Snapshot, runs: &[Arc<Run>]) -> Self {
        use std::cell::OnceCell;
        // Resolve official resume edges against complete stories only for chapters
        // actually visited. Each repeated node needs one digest and successor list.
        let visited: BTreeSet<_> = runs
            .iter()
            .flat_map(|run| &run.steps)
            .map(|step| step.script.as_str())
            .collect();
        let stories: BTreeMap<_, _> = visited
            .into_iter()
            .filter_map(|id| Some((id, snapshot.stories.get(id)?.to_value())))
            .collect();
        let mut maps = BTreeMap::new();
        let mut current = BTreeMap::new();
        for run in runs {
            let mut valid = true;
            let mut prev: Option<&Visit> = None;
            for step in &run.steps {
                if !current.contains_key(&step.script) {
                    let Some(story) = stories.get(step.script.as_str()) else {
                        valid = false;
                        prev = None;
                        continue;
                    };
                    let by_id: std::collections::HashMap<_, _> = story["nodes"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .enumerate()
                        .filter_map(|(i, n)| {
                            Some((n["id"].as_str()?, (i, n, OnceCell::new(), OnceCell::new())))
                        })
                        .collect();
                    current.insert(step.script.clone(), by_id);
                }
                let map = maps
                    .entry(step.script.clone())
                    .or_insert_with(crate::playtest::Coverage::default);
                let index = &current[&step.script];
                let Some((_, n, hash, _)) = index.get(step.node.as_str()) else {
                    valid = false;
                    prev = None;
                    continue;
                };
                valid = valid && hash.get_or_init(|| digest(n)) == &step.digest;
                if let Some(from) = prev.filter(|s| s.script == step.script) {
                    if let Some((i, _, _, links)) = index.get(from.node.as_str()) {
                        let edge = (from.node.clone(), step.node.clone());
                        if links
                            .get_or_init(|| {
                                lom_core::analysis::successors(&stories[step.script.as_str()], *i)
                            })
                            .contains(&step.node)
                        {
                            map.edges
                                .entry(edge)
                                .and_modify(|v| *v |= valid)
                                .or_insert(valid);
                        } else {
                            valid = false;
                        }
                    }
                }
                map.nodes
                    .entry(step.node.clone())
                    .and_modify(|v| *v |= valid)
                    .or_insert(valid);
                prev = Some(step);
            }
        }
        let mut endings = Vec::new();
        for (script, story) in &snapshot.stories {
            let cover = maps.get(script);
            for node in story.steps().filter(|n| {
                matches!(n["type"].as_str(), Some("end" | "death" | "goto_scene"))
                    && !n["next_script"].is_string()
                    && n["resume_original"] != true
            }) {
                let Some(id) = node["id"].as_str() else {
                    continue;
                };
                let state = cover.and_then(|c| c.nodes.get(id)).copied();
                endings.push((script.clone(), id.to_owned(), state));
            }
        }
        let done = endings.iter().filter(|e| e.2 == Some(true)).count();
        Self {
            chapters: maps,
            endings,
            done,
        }
    }
}

impl History {
    fn poll_coverage(&mut self, key: CoverageKey) {
        let Some((pending, receiver)) = self.computing.take() else {
            return;
        };
        match receiver.try_recv() {
            Ok(report) if pending == key => self.cached = Some((pending, report)),
            Ok(_) => {} // A later edit or a filter change superseded this request.
            Err(TryRecvError::Empty) => self.computing = Some((pending, receiver)),
            Err(TryRecvError::Disconnected) => self.failed = Some(pending),
        }
    }

    fn update_coverage(&mut self, ui: &mut egui::Ui, snapshot: &Snapshot, rev: u64) -> bool {
        let key = (rev, self.changed);
        self.poll_coverage(key);
        if self.cached.as_ref().is_some_and(|(stamp, _)| *stamp == key) {
            return true;
        }
        // Coalesce continuous editing into at most one active job per tab.
        if self.computing.is_none() && self.failed != Some(key) {
            let source = snapshot.clone();
            let runs: Vec<_> = self.filtered().cloned().collect();
            let ctx = ui.ctx().clone();
            let (sender, receiver) = mpsc::channel();
            match std::thread::Builder::new()
                .name("lom-playtest-coverage".into())
                .spawn(move || {
                    drop(sender.send(CoverageReport::compute(&source, &runs)));
                    ctx.request_repaint();
                }) {
                Ok(_) => self.computing = Some((key, receiver)),
                Err(e) => {
                    eprintln!("试玩覆盖统计失败: {e}");
                    self.failed = Some(key);
                }
            }
        }
        if self.failed == Some(key) {
            ui.small(tag("problem"));
        } else {
            ui.ctx().request_repaint_after(Duration::from_millis(80));
        }
        false
    }

    pub(super) fn graph(
        &mut self,
        ui: &mut egui::Ui,
        p: &Project,
        snapshot: &Snapshot,
        script: &str,
        rev: u64,
    ) -> Option<&crate::playtest::Coverage> {
        self.load(p);
        self.poll_load(ui.ctx());
        if self.runs.is_empty() {
            return None;
        }
        self.filter(ui);
        if !self.overlay || !self.update_coverage(ui, snapshot, rev) {
            return None;
        }
        self.cached.as_ref()?.1.chapters.get(script)
    }
}
impl App {
    fn import_feedback(&mut self, ctx: &egui::Context, path: &Path) -> anyhow::Result<()> {
        let f = validate_feedback(path)?;
        if let (Some(s), Some(n)) = (f["script"].as_str(), f["node"].as_str()) {
            if f["version"] == self.project.manifest["version"]
                && f["mod"] == self.project.manifest["id"]
                && lookup(&self.project, s, n).is_some()
            {
                self.go_to_problem(ctx, jump(s, n));
            }
        }
        self.review.feedback = Some(f);
        Ok(())
    }

    pub(super) fn review_dialog(&mut self, ctx: &egui::Context) {
        if !self.review.open {
            return;
        }
        self.review.load(&self.project);
        self.review.poll_load(ctx);
        let mut open = true;
        let mut select = None;
        let mut mode = None;
        let mut graph = false;
        let mut file = None;
        egui::Window::new(tag("title"))
            .id(egui::Id::new("review-runs"))
            .open(&mut open)
            .default_size([710.0, 510.0])
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.button(tag("feedback")).clicked() {
                        file = rfd::FileDialog::new()
                            .set_directory(user_root().join("feedback"))
                            .add_filter("JSON", &["json"])
                            .pick_file();
                    }
                    ui.small(tag("keys"));
                });
                if let Some(f) = &self.review.feedback {
                    let same = self.project.manifest["version"] == f["version"]
                        && self.project.manifest["id"] == f["mod"];
                    ui.group(|ui| {
                        ui.label(format!(
                            "{} {} → {} {}   ·   {} / Host {}",
                            f["mod"],
                            f["version"],
                            self.project.manifest["id"],
                            self.project.manifest["version"],
                            f["game"],
                            f["host"]
                        ));
                        ui.strong(f["description"].as_str().unwrap_or(""));
                        if !same {
                            ui.colored_label(ui.visuals().warn_fg_color, tag("changed"));
                        }
                        ui.horizontal_wrapped(|ui| {
                            let mut ids = BTreeSet::new();
                            for step in std::iter::once(f)
                                .chain(f["route"].as_array().into_iter().flatten().rev())
                            {
                                let (Some(s), Some(n)) =
                                    (step["script"].as_str(), step["node"].as_str())
                                else {
                                    continue;
                                };
                                let Some(candidate) = lookup(&self.project, s, n) else {
                                    continue;
                                };
                                if ids.insert((s, n))
                                    && ui
                                        .link(format!(
                                            "{s}/{n}  {}",
                                            short(candidate["text"].as_str().unwrap_or(""), 18)
                                        ))
                                        .clicked()
                                {
                                    select = Some((s.into(), n.into()));
                                }
                            }
                        });
                    });
                }
                self.review.filter(ui);
                let fresh = self
                    .review
                    .update_coverage(ui, &self.last, self.document_revision);
                ui.horizontal_wrapped(|ui| {
                    if ui.button(tag("graph")).clicked() {
                        graph = true;
                    }
                    ui.checkbox(&mut self.review.only_new, tag("untested"));
                    ui.small(tag("legend"));
                });
                egui::ScrollArea::vertical()
                    .id_salt("review-scroll")
                    .show(ui, |ui| {
                        if let Some((_, report)) = self.review.cached.as_ref().filter(|_| fresh) {
                            let endings = &report.endings;
                            let done = report.done;
                            ui.collapsing(
                                format!("{}  {done}/{}", tag("endings"), endings.len()),
                                |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        for (s, n, state) in endings {
                                            if self.review.only_new && *state == Some(true) {
                                                continue;
                                            }
                                            let mark = match state {
                                                Some(true) => "✓",
                                                Some(false) => "↻",
                                                None => "○",
                                            };
                                            if ui.link(format!("{mark} {s}/{n}")).clicked() {
                                                select = Some((s.clone(), n.clone()));
                                            }
                                        }
                                    });
                                },
                            );
                        } else if self.review.computing.is_some() {
                            ui.small(tag("updating"));
                        }
                        let mut choice = None;
                        for run in self.review.filtered().rev() {
                            ui.separator();
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .button(format!(
                                        "{}  {}  {}",
                                        run.version,
                                        super::checkpoints::age_label(
                                            u128::from(run.started) * 1_000_000
                                        ),
                                        short(&run.request, 8)
                                    ))
                                    .on_hover_text(&run.request)
                                    .clicked()
                                {
                                    choice = Some(run.request.clone());
                                }
                                ui.strong(run.summary());
                            });
                            ui.small(&run.reason);
                            if !run.event.is_empty() {
                                crate::scenario_advice::checks(ui, &run.checks);
                            }
                            ui.horizontal_wrapped(|ui| {
                                for (field, k) in [
                                    ("check_ms", "check"),
                                    ("pack_ms", "pack"),
                                    ("install_ms", "install"),
                                    ("send_ms", "send"),
                                    ("enter_ms", "enter"),
                                ] {
                                    if let Some(ms) = run.timing[field].as_u64() {
                                        ui.small(format!("{}  {ms} ms", tag(k)));
                                    }
                                }
                                if run.late {
                                    ui.colored_label(ui.visuals().warn_fg_color, tag("timeout"));
                                }
                            });
                            for (i, mark) in run.steps.iter().enumerate().filter(|(_, s)| s.marked)
                            {
                                ui.horizontal_wrapped(|ui| {
                                    let node = lookup(&self.project, &mark.script, &mark.node);
                                    let fresh = node.is_some_and(|n| digest(n) == mark.digest);
                                    if ui
                                        .add_enabled(
                                            node.is_some(),
                                            egui::Button::new(format!(
                                                "★ {}/{}",
                                                mark.script, mark.node
                                            )),
                                        )
                                        .clicked()
                                    {
                                        select = Some((mark.script.clone(), mark.node.clone()));
                                    }
                                    if !fresh {
                                        ui.label(tag(if node.is_none() {
                                            "gone"
                                        } else {
                                            "changed"
                                        }));
                                    }
                                    let can_retry = node.is_some_and(replayable)
                                        && self.project.stories[&mark.script]
                                            .get("vanilla_import")
                                            .is_none();
                                    if ui
                                        .add_enabled(can_retry, egui::Button::new(tag("retry")))
                                        .on_hover_text(tag("safe"))
                                        .clicked()
                                    {
                                        mode = retry(&self.project, run, i);
                                        if mode.is_some() {
                                            select = Some((mark.script.clone(), mark.node.clone()));
                                        } else {
                                            self.error = Some(tag("gone"));
                                        }
                                    }
                                });
                            }
                            ui.push_id(&run.request, |ui| {
                                ui.collapsing(
                                    format!("{} · {}", tag("route"), run.steps.len()),
                                    |ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            for step in run.steps.iter().rev().take(200) {
                                                if ui
                                                    .link(format!("{}/{}", step.script, step.node))
                                                    .clicked()
                                                {
                                                    select = Some((
                                                        step.script.clone(),
                                                        step.node.clone(),
                                                    ));
                                                }
                                            }
                                        });
                                    },
                                );
                            });
                        }
                        if let Some(choice) = choice {
                            self.review.selected = Some(choice);
                            self.review.changed += 1;
                            graph = true;
                        }
                    });
            });
        self.review.open = open;
        if let Some(path) = file {
            if let Err(error) = self.import_feedback(ctx, &path) {
                self.error = Some(crate::error_ui::capture(error));
            }
        }
        if let Some((s, n)) = select {
            if lookup(&self.project, &s, &n).is_none() {
                self.error = Some(tag("gone"));
                return;
            }
            self.go_to_problem(ctx, jump(&s, &n));
            if self.current == s && self.story()["nodes"][self.selected]["id"] == n {
                self.review.open = false;
                if let Some(mode) = mode {
                    self.play_mode(false, mode);
                }
            }
        }
        if graph {
            self.review.open = false;
            self.review.overlay = true;
            self.view = View::Graph;
            self.open_center(Center::Node);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delayed_choice_attaches_to_its_visit_and_legacy_records_remain_unknown() {
        let mut p = Project::new();
        p.stories.get_mut("main").unwrap()["nodes"] = json!([{
            "id":"menu","type":"choice","options":[{"text":"甲","goto":"end"},{"text":"乙","goto":"end"}]
        }]);
        let snap = snapshot(&p);
        let mut r = Run::default();
        for i in [1, 2] {
            r.push(
                &json!({"kind":"enter","script":"main","node":"menu","occurrence":i,
                "time_ms":12,"watch":{"stat:123":"9"}}),
                &snap,
            );
        }
        for (n, i) in [(2, 9), (1, 1), (1, 0), (3, 0), (2, 0)] {
            r.push(
                &json!({"kind":"choice","script":"main","node":"menu","occurrence":n,"option":i}),
                &snap,
            );
        }
        assert_eq!(r.steps.len(), 2);
        assert_eq!(r.steps[0].option, Some(1));
        assert_eq!(r.steps[1].option, Some(0));
        assert_eq!(r.steps[0].watch["stat:123"], "9");
        assert_eq!(r.steps[0].time_ms, Some(12));
        let roundtrip: Run = serde_json::from_value(serde_json::to_value(&r).unwrap()).unwrap();
        assert_eq!(roundtrip.steps[1].option, Some(0));
        let old: Visit = serde_json::from_value(
            json!({"script":"main","node":"menu","digest":"old","marked":false}),
        )
        .unwrap();
        assert_eq!(old.option, None);
        assert!(old.watch.is_empty());
    }
    #[test]
    fn feedback_locates_the_second_identical_line_only_for_the_same_mod_and_version() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("feedback.json");
        let report = json!({
            "description": "这句需要等一会儿。 […] […]", "format": "lom-feedback-1",
            "game": "release_1.0.6001.4", "host": "1.7.0", "mod": "duel_draw_probe",
            "node": "second", "route": [
                {"node":"actor","script":"main"}, {"node":"first","script":"main"},
                {"node":"second","script":"main"}
            ], "script":"main","version":"1.0.0"
        });
        std::fs::write(&path, report.to_string()).unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::new(&cc, None, None);
        let mut p = Project::new();
        p.manifest["id"] = report["mod"].clone();
        p.manifest["version"] = report["version"].clone();
        p.stories.get_mut("main").unwrap()["nodes"] = json!([
            {"id":"actor","type":"show","character":"sister1"},
            {"id":"first","type":"say","text":"同一句"},
            {"id":"second","type":"say","text":"同一句"}
        ]);
        app.install(p);
        app.import_feedback(&ctx, &path).unwrap();
        assert_eq!(app.selected, 2);

        for (id, version) in [("duel_draw_probe", "1.0.1"), ("another_mod", "1.0.0")] {
            app.project.manifest["id"] = json!(id);
            app.project.manifest["version"] = json!(version);
            app.selected = 1;
            app.review.feedback = None;
            app.import_feedback(&ctx, &path).unwrap();
            assert_eq!(app.selected, 1);
            assert_eq!(app.review.feedback.as_ref(), Some(&report));
        }
        std::fs::write(&path, vec![b' '; 65537]).unwrap();
        assert!(app.import_feedback(&ctx, &path).is_err());
        assert_eq!(app.selected, 1);
        assert_eq!(app.review.feedback.as_ref(), Some(&report));
    }

    #[test]
    fn retry_cannot_cross_a_reward_or_replay_a_value_change() {
        let mut p = Project::new();
        p.stories.get_mut("main").unwrap()["nodes"] = json!([{"id":"grant","type":"reward"},{"id":"label","type":"say","text":"同一句"},{"id":"also","type":"say","text":"同一句"}]);
        let run = Run {
            steps: ["grant", "label", "also"]
                .into_iter()
                .map(|id| Visit {
                    script: "main".into(),
                    node: id.into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        assert!(matches!(
            retry(&p, &run, 2),
            Some(Mode::Replay { path, prior }) if path == ["label", "also"] && prior == ["grant"]
        ));
        assert!(retry(&p, &run, 0).is_none());
        p.stories.get_mut("main").unwrap()["nodes"][2]["id"] = json!("other");
        assert!(retry(&p, &run, 2).is_none());
    }
    #[test]
    fn retry_uses_the_recorded_stage_at_a_merge_and_preserves_the_authored_chapter() {
        let mut project = Project::new();
        let story = json!({"id":"main","story_schema":2,"start":"ask","nodes":[
            {"type":"choice","id":"ask","dialog":"Options","options":[
                {"text":"进庙","goto":"day"},{"text":"回唐门","goto":"night"}]},
            {"id":"day","type":"scene","view":"temple_day","goto":"gift"},
            {"id":"night","type":"scene","view":"tang_mall_night"},
            {"id":"gift","type":"affinity","character":"sister1","delta":2,"show_message":false},
            {"id":"lead","type":"say","mode":"narrative","text":"雨渐渐小了。"},
            {"id":"second","type":"say","mode":"narrative","text":"多谢。明日见。"},
            {"id":"finish","type":"end"}
        ]});
        project.stories.insert("main".into(), story.clone());
        for (branch, view) in [("day", "temple_day"), ("night", "tang_mall_night")] {
            let run = Run {
                steps: ["ask", branch, "gift", "lead", "second"]
                    .into_iter()
                    .map(|id| Visit {
                        script: "main".into(),
                        node: id.into(),
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            };
            let plan = retry(&project, &run, 4).unwrap();
            let preview = crate::tools_panel::prepare_preview_with_mode(
                project.clone(),
                "main",
                "second",
                &plan,
            )
            .unwrap();
            let chapter = &preview.stories["main"];
            let steps = chapter["nodes"].as_array().unwrap();
            assert_eq!(steps.len(), story["nodes"].as_array().unwrap().len() + 1);
            let first = steps.last().unwrap();
            assert_eq!(chapter["start"], first["id"]);
            assert_eq!(first["type"], "scene");
            assert_eq!(first["view"], view);
            assert_eq!(first["goto"], "lead");
            assert_eq!(steps[4]["goto"], "second");
            let temp = lom_core::workdir::create().unwrap();
            preview.export(&temp.path().join("retry.lommod")).unwrap();
            assert_eq!(project.stories["main"], story);
            let mut changed = project.clone();
            changed.stories.get_mut("main").unwrap()["nodes"][5] =
                json!({"id":"second","type":"reward"});
            assert!(crate::tools_panel::prepare_preview_with_mode(
                changed.clone(),
                "main",
                "second",
                &plan,
            )
            .is_err());
            changed.stories.get_mut("main").unwrap()["nodes"][5] = story["nodes"][5].clone();
            changed.stories.get_mut("main").unwrap()["nodes"][3]["id"] = json!("replaced");
            assert!(crate::tools_panel::prepare_preview_with_mode(
                changed.clone(),
                "main",
                "second",
                &plan,
            )
            .is_err());
        }
    }

    #[test]
    fn late_history_load_keeps_live_observer_target_newest_and_unique() {
        let (tx, rx) = mpsc::channel();
        let run = |id: &str| {
            Arc::new(Run {
                request: id.into(),
                ..Default::default()
            })
        };
        let live = run("live");
        let mut history = History::default();
        history.loading = Some(rx);
        history.runs.push(live.clone());
        let ctx = egui::Context::default();
        history.poll_load(&ctx);
        assert!(history.loading.is_some());
        let mut earlier: Vec<_> = (0..100).map(|i| run(&i.to_string())).collect();
        earlier.push(run("live"));
        tx.send(earlier).unwrap();
        history.poll_load(&ctx);
        assert!(history.loading.is_none());
        assert_eq!(history.runs.len(), 100);
        assert_eq!(history.runs[0].request, "1");
        assert_eq!(
            history.runs.iter().filter(|r| r.request == "live").count(),
            1
        );
        assert!(Arc::ptr_eq(history.runs.last().unwrap(), &live));
        assert_eq!(history.changed, 1);
    }

    #[test]
    fn stale_reports_cannot_replace_newer_edits_or_filters() {
        let mut history = History::default();
        for stamp in [(1, 0), (2, 0), (2, 1)] {
            let (tx, rx) = mpsc::channel();
            history.computing = Some((stamp, rx));
            history.poll_coverage((2, 1));
            assert!(history.computing.is_some());
            tx.send(CoverageReport::default()).unwrap();
            history.poll_coverage((2, 1));
            assert!(history.computing.is_none());
            assert_eq!(history.cached.is_some(), stamp == (2, 1));
        }
    }

    #[test]
    #[ignore = "manual timing of repeated playtests on the same branch"]
    fn profile_overlapping_playtest_routes() {
        let mut project = Project::new();
        let mut history = History::default();
        let mut steps = Vec::new();
        let mut nodes = Vec::new();
        for i in 0..5000 {
            let id = format!("line{i}");
            let node = json!({"id":id, "type":"say", "text":format!("雨夜 第 {i} 句。")});
            steps.push(Visit {
                script: "main".into(),
                node: id,
                digest: digest(&node),
                marked: false,
                ..Default::default()
            });
            nodes.push(node);
        }
        project.stories.get_mut("main").unwrap()["nodes"] = Value::Array(nodes);
        for _ in 0..10 {
            history.runs.push(Arc::new(Run {
                mode: "normal".into(),
                version: "1.0".into(),
                steps: steps.clone(),
                ..Default::default()
            }));
        }
        for rev in 1..=3 {
            if rev > 1 {
                project.stories.get_mut("main").unwrap()["nodes"][2500]["text"] =
                    json!(format!("第 {rev} 次改词"));
            }
            let source = snapshot(&project);
            let start = Instant::now();
            let report = CoverageReport::compute(&source, &history.runs);
            let elapsed = start.elapsed().as_secs_f64() * 1000.;
            let result = &report.chapters["main"];
            assert_eq!(result.nodes.len(), 5000);
            assert_eq!(result.edges.len(), 4999);
            assert!(result.nodes["line2499"]);
            assert_eq!(result.nodes["line4999"], rev == 1);
            println!("COVERAGE runs=10 nodes=5000 rev={rev} ms={elapsed:.3}");
        }
    }

    #[test]
    fn one_of_thirty_six_endings_requires_retest_after_one_route_changes() {
        let mut p = Project::new();
        let mut h = History::default();
        let mut nodes = vec![];
        for i in 0..36 {
            let s = json!({"id":format!("line{i}"),"type":"say","text":"同一句"});
            let e = json!({"id":format!("end{i}"),"type":"end"});
            for _ in 0..2 {
                h.runs.push(Arc::new(Run {
                    mode: "normal".into(),
                    version: "1.0".into(),
                    steps: [&s, &e]
                        .into_iter()
                        .map(|n| Visit {
                            script: "main".into(),
                            node: n["id"].as_str().unwrap().into(),
                            digest: digest(n),
                            marked: false,
                            ..Default::default()
                        })
                        .collect(),
                    ..Default::default()
                }));
            }
            nodes.extend([s, e]);
        }
        p.stories.get_mut("main").unwrap()["nodes"] = Value::Array(nodes);
        let report = CoverageReport::compute(&snapshot(&p), &h.runs);
        assert_eq!(report.chapters["main"].edges.len(), 36);
        assert_eq!(report.done, 36);
        p.stories.get_mut("main").unwrap()["nodes"][2]["text"] = json!("变化");
        let report = CoverageReport::compute(&snapshot(&p), &h.runs);
        assert_eq!(report.done, 35);
        let map = &report.chapters["main"].nodes;
        assert!(!map["end1"]);
        assert_eq!(
            map.iter()
                .filter(|(id, ok)| id.starts_with("end") && **ok)
                .count(),
            35
        );
    }
}
