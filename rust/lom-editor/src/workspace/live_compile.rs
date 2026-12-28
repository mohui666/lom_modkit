//! Refresh diagnostics from an immutable snapshot without blocking input.
use super::*;
use lom_core::{
    project::Stories,
    release::{self, PreflightIssue},
};
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub(super) const DEBOUNCE: Duration = Duration::from_millis(400);

pub(super) struct Task {
    revision: u64,
    chapter: String,
    full: bool,
    result: Receiver<Output>,
}

struct Output {
    flags: Value,
    diagnostics: Vec<PreflightIssue>,
    lua: Option<String>,
    cache: Cache,
}

#[derive(Default)]
pub(super) struct Cache {
    locale: &'static str,
    assets: lom_core::project::Assets,
    catalog: Option<Value>,
    chapters: BTreeMap<String, CachedChapter>,
    marks: BTreeMap<String, BTreeMap<String, String>>,
    checked: usize,
    full: bool,
}
struct CachedChapter {
    source: std::sync::Weak<history::StorySnapshot>,
    flags: Vec<String>,
    issues: Vec<PreflightIssue>,
}
impl Cache {
    pub(super) fn index(&mut self, diagnostics: &[PreflightIssue]) {
        self.marks.clear();
        for d in diagnostics.iter().filter(|d| !d.node_id.is_empty()) {
            self.marks
                .entry(d.story_id.clone())
                .or_default()
                .entry(d.node_id.clone())
                .or_insert_with(|| d.message.clone());
        }
    }
    fn prepare(&mut self, snapshot: &Snapshot, full: bool) {
        if self.full != full
            || self.locale != crate::i18n::locale()
            || !self.assets.same_index(&snapshot.assets)
        {
            self.full = full;
            self.chapters.clear();
            self.locale = crate::i18n::locale();
            self.assets = (*snapshot.assets).clone();
            self.catalog = (!full && !self.assets.is_empty())
                .then(|| lom_core::validate::catalog_with_assets(&self.assets).ok())
                .flatten();
        }
        self.checked = 0;
        self.chapters
            .retain(|k, _| snapshot.stories.contains_key(k));
    }
    fn full_problems(&mut self, snapshot: &Snapshot, p: &Project) -> (Value, Vec<PreflightIssue>) {
        self.prepare(snapshot, true);
        let results = release::preflight_with_chapters(
            p,
            release::Profile::Editing,
            env!("CARGO_PKG_VERSION"),
            |id, story, catalog| {
                let Some(source) = snapshot.stories.get(id) else {
                    return release::chapter_preflight(id, story, catalog);
                };
                let identity = std::sync::Arc::downgrade(source);
                if let Some(hit) = self
                    .chapters
                    .get(id)
                    .filter(|entry| entry.source.ptr_eq(&identity))
                {
                    return hit.issues.clone();
                }
                self.checked += 1;
                let issues = release::chapter_preflight(id, story, catalog);
                self.chapters.insert(
                    id.into(),
                    CachedChapter {
                        source: identity,
                        issues: issues.clone(),
                        flags: story_flags(story),
                    },
                );
                issues
            },
        );
        (self.flags(), results)
    }
    fn analyze(&mut self, snapshot: &Snapshot) -> (Value, Vec<PreflightIssue>) {
        self.prepare(snapshot, false);
        let catalog = self
            .catalog
            .as_ref()
            .unwrap_or_else(|| lom_core::validate::editor_data());
        let mut diagnostics = Vec::new();
        for (id, source) in &snapshot.stories {
            let identity = std::sync::Arc::downgrade(source);
            if self
                .chapters
                .get(id)
                .is_none_or(|c| !c.source.ptr_eq(&identity))
            {
                self.checked += 1;
                let story = source.to_value();
                let mut issues = Vec::new();
                check_chapter(&mut issues, id, &story, catalog);
                let flags = story_flags(&story);
                self.chapters.insert(
                    id.clone(),
                    CachedChapter {
                        source: identity,
                        flags,
                        issues,
                    },
                );
            }
            if let Some(hit) = self.chapters.get(id) {
                diagnostics.extend_from_slice(&hit.issues);
            }
        }
        (self.flags(), diagnostics)
    }
    fn flags(&self) -> Value {
        let flags = self
            .chapters
            .values()
            .flat_map(|ch| ch.flags.iter())
            .collect::<BTreeSet<_>>();
        json!(flags)
    }
}

fn story_flags(story: &Value) -> Vec<String> {
    story["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|n| n["type"] == "flag")
        .filter_map(|n| n["flag"].as_str().map(str::to_owned))
        .collect()
}

fn project_flags(stories: &Stories) -> Value {
    json!(stories
        .values()
        .flat_map(|story| story["nodes"].as_array().into_iter().flatten())
        .filter(|node| node["type"] == "flag")
        .filter_map(|node| node["flag"].as_str())
        .collect::<BTreeSet<_>>())
}

fn compiler_issues(stories: &Stories, catalog: &Value) -> Vec<PreflightIssue> {
    let mut diagnostics = Vec::new();
    for (id, story) in stories {
        check_chapter(&mut diagnostics, id, story, catalog);
    }
    diagnostics
}
fn check_chapter(diagnostics: &mut Vec<PreflightIssue>, id: &str, story: &Value, catalog: &Value) {
    diagnostics.extend(release::compiler_issues_with_catalog(id, story, catalog));
    for (node, character) in release::find_stage_issues(story) {
        diagnostics.push(PreflightIssue {
            severity: "warning".into(),
            code: "stage_missing".into(),
            story_id: id.to_owned(),
            node_id: node,
            message: crate::i18n::message(
                "usability.problems.stage_missing",
                &[("character", character)],
            ),
            fixable: false,
        });
    }
    for n in story["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|n| matches!(n["type"].as_str(), Some("choice" | "branch")))
    {
        for finding in lom_core::devtools::node_probes(id, n)
            .findings
            .into_iter()
            .filter(|f| f.code != "undetermined")
        {
            diagnostics.push(PreflightIssue {
                severity: "warning".into(),
                code: finding.code.into(),
                story_id: id.into(),
                node_id: finding.node,
                message: finding.message,
                fixable: false,
            });
        }
    }
}

fn display_lua(result: anyhow::Result<String>) -> String {
    result.unwrap_or_else(|error| crate::error_ui::text(&crate::error_ui::capture(error)))
}

impl App {
    pub(super) fn developer_issue_mark(&self, ui: &mut egui::Ui, n: &Value) {
        if !self.needs_compile {
            if let Some(message) = self
                .live_cache
                .marks
                .get(&self.current)
                .and_then(|nodes| nodes.get(n["id"].as_str().unwrap_or("")))
            {
                ui.colored_label(ui.visuals().warn_fg_color, "!")
                    .on_hover_text(message);
            }
        }
    }
    fn refresh_branch_labels(&mut self) {
        if self.story()["vanilla_import"]["schema"] == 2 {
            if let Some(story) = self.project.stories.get_mut(&self.current) {
                lom_core::native_flow::refresh_branch_labels(story);
            }
        }
    }

    pub(super) fn compile(&mut self) {
        let started = std::time::Instant::now();
        crate::editor_log::operation!("check.request");
        self.refresh_branch_labels();
        self.catalog.data["project_flags"] = project_flags(&self.project.stories);
        if self.preflight_tracked {
            self.refresh_full_problems();
        } else {
            self.diagnostics = compiler_issues(&self.project.stories, &self.catalog.data);
        }
        self.lua = display_lua(compile_with_assets(&self.project, self.story()));
        self.live_cache.index(&self.diagnostics);
        self.needs_compile = false;
        crate::editor_log::operation!(
            "check.finish",
            issues = self.diagnostics.len(),
            ms = started.elapsed().as_millis()
        );
    }

    pub(super) fn update_live_compile(&mut self, ctx: &egui::Context) {
        let show_lua = self.story_panels_visible() && matches!(self.view, View::Lua | View::Checks);
        if let Some(task) = self.live_compile.take() {
            let current = self.needs_compile
                && task.revision == self.document_revision
                && task.chapter == self.current
                && task.full == self.preflight_tracked;
            match task.result.try_recv() {
                Ok(output) if current && (!show_lua || output.lua.is_some()) => {
                    self.catalog.data["project_flags"] = output.flags;
                    self.live_cache = output.cache;
                    self.diagnostics = output.diagnostics;
                    if task.full {
                        self.error_issues = self
                            .diagnostics
                            .iter()
                            .filter(|issue| issue.severity == "error")
                            .cloned()
                            .collect();
                    }
                    if let Some(lua) = output.lua {
                        self.lua = lua;
                    }
                    self.needs_compile = false;
                    ctx.request_repaint();
                }
                Err(TryRecvError::Empty) => {
                    self.live_compile = Some(task);
                    return;
                }
                Err(TryRecvError::Disconnected) if current => {
                    self.error = Some("后台剧情检查意外退出".into());
                    self.needs_compile = false;
                    ctx.request_repaint();
                }
                // A keystroke during analysis makes the results stale, but
                // unchanged chapter identities can still be reused.
                Ok(output) => {
                    self.live_cache = output.cache;
                }
                _ => {}
            }
        }
        if !self.needs_compile || (self.frame != 1 && self.last_edit.elapsed() < DEBOUNCE) {
            return;
        }
        self.refresh_branch_labels();
        self.track();
        let snapshot = self.last.clone();
        let full = self.preflight_tracked;
        let metadata = full.then(|| background_save::ProjectMetadata::capture(&self.project));
        let chapter = self.current.clone();
        let mut cache = std::mem::take(&mut self.live_cache);
        let repaint = ctx.clone();
        let (sender, result) = mpsc::channel();
        match std::thread::Builder::new()
            .name("lom-live-compile".into())
            .spawn(move || {
                let (flags, diagnostics) = if let Some(metadata) = metadata {
                    let project = background_save::project_from_snapshot(&snapshot, metadata);
                    cache.full_problems(&snapshot, &project)
                } else {
                    cache.analyze(&snapshot)
                };
                cache.index(&diagnostics);
                let lua = show_lua.then(|| {
                    let story = snapshot
                        .stories
                        .get(&chapter)
                        .map_or(Value::Null, |story| story.to_value());
                    display_lua(project_io::compile_lua(
                        &story,
                        &snapshot.manifest,
                        &snapshot.assets,
                    ))
                });
                if sender
                    .send(Output {
                        flags,
                        diagnostics,
                        cache,
                        lua,
                    })
                    .is_ok()
                {
                    repaint.request_repaint();
                }
            }) {
            Ok(_) => {
                self.live_compile = Some(Task {
                    revision: self.document_revision,
                    chapter: self.current.clone(),
                    full,
                    result,
                });
            }
            Err(error) => {
                self.error = Some(crate::error_ui::capture(error));
                self.needs_compile = false;
                ctx.request_repaint();
            }
        }
    }
}

#[cfg(test)]
mod cache_tests {
    use super::*;
    use std::sync::Arc;
    fn many(count: usize) -> Snapshot {
        let mut p = Project::new();
        for i in 0..count {
            let mut s = p.stories["main"].clone();
            s["id"] = json!(format!("ch{i}"));
            p.stories.insert(format!("ch{i}"), s);
        }
        snapshot(&p)
    }

    #[test]
    fn full_problems_reuses_local_checks_but_refreshes_project_dependencies() {
        let mut doc = many(6);
        let mut cache = Cache::default();
        let mut p = Project::new();
        p.manifest = doc.manifest.clone();
        p.stories = doc.materialize_stories();
        let direct = |p: &Project| {
            release::run_preflight(p, release::Profile::Editing, env!("CARGO_PKG_VERSION"))
        };
        assert_eq!(cache.full_problems(&doc, &p).1, direct(&p));
        assert_eq!(cache.checked, 7);
        p.manifest["entry"] = json!("missing");
        doc.manifest = p.manifest.clone();
        let diagnostics = cache.full_problems(&doc, &p).1;
        assert_eq!(cache.checked, 0);
        assert_eq!(diagnostics, direct(&p));
        assert!(diagnostics.iter().any(|x| x.code == "invalid_entry"));
        let s = p.stories.get_mut("ch1").unwrap();
        s["start"] = json!("unknown");
        doc.stories.insert(
            "ch1".into(),
            Arc::new(history::StorySnapshot::capture(s, None)),
        );
        assert_eq!(cache.full_problems(&doc, &p).1, direct(&p));
        assert_eq!(cache.checked, 1);
        cache.analyze(&doc);
        assert_eq!(cache.checked, 7);
    }
    #[test]
    fn reuses_only_unchanged_chapters_and_refreshes_flag_index() {
        let mut doc = many(4);
        let mut cache = Cache::default();
        let (_, initial) = cache.analyze(&doc);
        assert_eq!(cache.checked, 5);
        let (_, again) = cache.analyze(&doc);
        assert_eq!(cache.checked, 0);
        assert_eq!(initial.len(), again.len());
        let mut story = doc.stories["ch1"].to_value();
        story["nodes"][0] = json!({"type":"flag","id":"say1","flag":"once","value":true});
        doc.stories.insert(
            "ch1".into(),
            Arc::new(history::StorySnapshot::capture(&story, None)),
        );
        let (flags, _) = cache.analyze(&doc);
        assert_eq!(cache.checked, 1);
        assert_eq!(flags, json!(["once"]));
        doc.stories.remove("ch1");
        let (flags, _) = cache.analyze(&doc);
        assert_eq!(cache.checked, 0);
        assert_eq!(flags, json!([]));
        let mut updated = (*doc.assets).clone();
        updated.insert("assets/test.txt".into(), Vec::<u8>::new());
        doc.assets = Arc::new(updated);
        cache.analyze(&doc);
        assert_eq!(cache.checked, 4);
    }

    #[test]
    #[ignore = "same-input CPU timing"]
    fn measure_chapter_diagnostics() {
        let mut doc = many(499);
        let mut cached = Cache::default();
        cached.analyze(&doc);
        let mut times = [Vec::new(), Vec::new()];
        for i in 0..32 {
            let mut s = doc.stories["ch1"].to_value();
            s["nodes"][0]["text"] = json!(format!("对白 {i}"));
            doc.stories.insert(
                "ch1".into(),
                Arc::new(history::StorySnapshot::capture(&s, None)),
            );
            for k in [i % 2, 1 - i % 2] {
                let mut uncached = Cache::default();
                let c = if k == 0 { &mut uncached } else { &mut cached };
                let now = Instant::now();
                std::hint::black_box(c.analyze(&doc));
                let ms = now.elapsed().as_secs_f64() * 1000.;
                assert_eq!(c.checked, if k == 0 { 500 } else { 1 });
                if i >= 2 {
                    times[k].push(ms);
                }
            }
        }
        for (k, row) in times.iter_mut().enumerate() {
            row.sort_by(f64::total_cmp);
            eprintln!(
                "chapter diagnostics cached={} median={:.4}ms p95={:.4}ms",
                k == 1,
                row[15],
                row[28]
            );
        }
    }
}
