//! Refresh diagnostics from an immutable snapshot without blocking input.
use super::*;
use lom_core::{
    project::Stories,
    release::{self, PreflightIssue},
};
use std::sync::{mpsc::TryRecvError, Arc};

pub(super) const DEBOUNCE: Duration = Duration::from_millis(400);

pub(super) struct Task {
    revision: u64,
    chapter: String,
    full: bool,
    result: crate::workers::Task<Output>,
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
    catalog: Option<std::borrow::Cow<'static, Value>>,
    chapters: BTreeMap<String, CachedChapter>,
    marks: BTreeMap<String, BTreeMap<String, String>>,
    checked: usize,
    full: bool,
}
struct CachedChapter {
    source: Arc<history::StorySnapshot>,
    flags: Vec<String>,
    issues: Vec<PreflightIssue>,
    ids: Option<std::collections::HashSet<String>>,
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
                .then(|| lom_core::validate::catalog_view(&self.assets).ok())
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
                if let Some(hit) = self
                    .chapters
                    .get(id)
                    .filter(|entry| Arc::ptr_eq(&entry.source, source))
                {
                    return hit.issues.clone();
                }
                self.checked += 1;
                let issues = release::chapter_preflight(id, story, catalog);
                self.chapters.insert(
                    id.into(),
                    CachedChapter {
                        source: Arc::clone(source),
                        issues: issues.clone(),
                        flags: story_flags(story),
                        ids: None,
                    },
                );
                issues
            },
        );
        (self.flags(), results)
    }
    pub(super) fn analyze(&mut self, snapshot: &Snapshot) -> (Value, Vec<PreflightIssue>) {
        self.prepare(snapshot, false);
        let catalog = self
            .catalog
            .as_deref()
            .unwrap_or_else(|| lom_core::validate::editor_data());
        let mut diagnostics = Vec::new();
        for (id, source) in &snapshot.stories {
            if let Some(entry) = self.chapters.get_mut(id) {
                if Arc::ptr_eq(&entry.source, source)
                    || entry.source.preserves_diagnostics(
                        source,
                        catalog,
                        !entry.issues.iter().any(|i| i.severity == "error"),
                        &mut entry.ids,
                    )
                {
                    entry.source = Arc::clone(source);
                    diagnostics.extend_from_slice(&entry.issues);
                    continue;
                }
            }
            self.checked += 1;
            let story = source.to_value();
            let mut issues = Vec::new();
            check_chapter(&mut issues, id, &story, catalog);
            diagnostics.extend_from_slice(&issues);
            self.chapters.insert(
                id.clone(),
                CachedChapter {
                    source: Arc::clone(source),
                    flags: story_flags(&story),
                    ids: None,
                    issues,
                },
            );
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
        lom_core::native_flow::refresh_chapter_labels(&mut self.project.stories, &self.current);
    }

    pub(super) fn prepare_live_snapshot(&mut self) {
        // Dialogs may have written to the project since the last UI pass.
        // Only tracked edits can safely share a graph revision.
        self.track();
        if self
            .project
            .stories
            .get(&self.current)
            .is_none_or(|s| s["vanilla_import"]["schema"] != 2)
            || self
                .live_branch_labels
                .as_ref()
                .is_some_and(|(chapter, revision)| {
                    chapter == &self.current && *revision == self.graph_layout_revision
                })
        {
            return;
        }
        self.refresh_branch_labels();
        self.track();
        self.live_branch_labels = Some((self.current.clone(), self.graph_layout_revision));
    }

    pub(super) fn compile(&mut self) {
        let started = std::time::Instant::now();
        crate::editor_log::operation!("check.request");
        self.refresh_branch_labels();
        self.catalog.project_flags = project_flags(&self.project.stories);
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
                    self.catalog.project_flags = output.flags;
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
        let full = self.preflight_tracked;
        match crate::workers::Lane::Analysis.submit_with(ctx, || {
            self.prepare_live_snapshot();
            let snapshot = self.last.clone();
            let metadata = full.then(|| background_save::ProjectMetadata::capture(&self.project));
            let chapter = self.current.clone();
            let mut cache = std::mem::take(&mut self.live_cache);
            move || {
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
                Output {
                    flags,
                    diagnostics,
                    cache,
                    lua,
                }
            }
        }) {
            Ok(Some(result)) => {
                self.live_compile = Some(Task {
                    revision: self.document_revision,
                    chapter: self.current.clone(),
                    full,
                    result,
                });
            }
            Ok(None) => {} // the pool scheduled a retry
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
        assert_eq!(initial, again);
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
    fn incremental_diagnostics_match_fresh_analysis_across_errors_and_edits() {
        let mut project = Project::new();
        let nodes = (0..97)
            .map(|i| {
                json!({
                    "type":"say", "id":format!("n{i}"), "mode":"narrative", "text":"old"
                })
            })
            .chain([json!({"type":"end","id":"last"})])
            .collect::<Vec<_>>();
        project.stories.insert(
            "main".into(),
            json!({"id":"main","start":"n0","nodes":nodes}),
        );
        let mut doc = snapshot(&project);
        let mut cache = Cache::default();
        assert!(cache.analyze(&doc).1.is_empty());
        let mut story = doc.stories["main"].to_value();
        for (i, key, value, full) in [
            (32, "text", json!("new"), false),
            (96, "auto_wait_seconds", json!(1.5), false),
            (16, "text", json!(" "), true),
            (78, "text", json!("elsewhere"), false),
            (16, "text", json!("fixed"), true),
            (96, "goto", json!("missing"), true),
            (32, "text", json!("next"), false),
            (96, "goto", json!("last"), true),
            (3, "mode", json!("character"), true),
            (3, "character", json!("player"), true),
            (3, "text", json!("hello"), false),
            (72, "text", json!(42), true),
            (72, "text", json!("restored"), true),
        ] {
            story["nodes"][i][key] = value;
            let next = history::StorySnapshot::capture(&story, Some(&doc.stories["main"]));
            doc.stories.insert("main".into(), Arc::new(next));
            assert_eq!(
                cache.analyze(&doc),
                Cache::default().analyze(&doc),
                "{i} {key}"
            );
            assert_eq!(cache.checked, usize::from(full), "{i} {key}");
        }
    }

    fn structured_chapter() -> Value {
        let lua = "setsaydialog(saydialogs.narrative)\nsetcharacter(narrative)\n\
            local options={}\noptions[1]=\"O_LEFT\"\nlocal selected=choose(options)\n\
            if selected==1 then\nsay(\"left\")\nend\nsay(\"joined\")\n";
        lom_core::native_flow::import(
            lua,
            "main",
            "test",
            "DEMO",
            &BTreeMap::from([("O_LEFT".into(), "向左".into())]),
        )
        .unwrap()
    }

    #[test]
    fn structured_dialogue_reuse_requires_valid_rows_and_unchanged_origins() {
        let mut p = Project::new();
        let mut story = structured_chapter();
        let index = story["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .position(|n| n["type"] == "say")
            .unwrap();
        p.stories.insert("main".into(), story.clone());
        let mut doc = snapshot(&p);
        let mut cache = Cache::default();
        assert!(cache.analyze(&doc).1.is_empty());
        let mut check = |s: &Value, rechecked: bool| {
            let capture = history::StorySnapshot::capture(s, Some(&doc.stories["main"]));
            doc.stories.insert("main".into(), Arc::new(capture));
            let actual = cache.analyze(&doc);
            assert_eq!(actual, Cache::default().analyze(&doc));
            assert_eq!(cache.checked, usize::from(rechecked));
            actual.1
        };
        story["nodes"][index]["text"] = json!("新对白");
        assert!(check(&story, false).is_empty());
        story["nodes"][index]["text"] = json!("   ");
        assert!(check(&story, true)
            .iter()
            .any(|d| d.code == "compiler_error"));
        story["nodes"][index]["text"] = json!("修正");
        assert!(check(&story, true).is_empty());
        let original = story["vanilla_import"]["origins"][0].clone();
        story["vanilla_import"]["origins"][0]["node"] = Value::Null;
        assert!(check(&story, true)
            .iter()
            .any(|d| d.code == "compiler_error"));
        story["vanilla_import"]["origins"][0] = original;
        assert!(check(&story, true).is_empty());
        story["nodes"][index]["goto"] = json!("missing");
        assert!(check(&story, true)
            .iter()
            .any(|d| d.code == "compiler_error"));
        story["localization"] = json!({});
        check(&story, true);
        story["nodes"][index]["text"] = json!("已翻译");
        check(&story, true);
    }

    #[test]
    fn neutral_inserts_preserve_only_valid_linear_paths_and_unique_ids() {
        let mut story = structured_chapter();
        let row = story["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .rposition(|n| n["type"] == "say")
            .unwrap();
        let continuation = story["nodes"][row + 1]["id"].clone();
        let origin = lom_core::vanilla_import::origin_index(&story["nodes"][row]).unwrap();
        story["nodes"][row]["goto"] = continuation.clone();
        story["vanilla_import"]["origins"][origin]["node"]["goto"] = continuation;
        let mut p = Project::new();
        p.stories.insert("main".into(), story.clone());
        let doc = snapshot(&p);
        let narrative = json!({"id":"new","type":"say","text":"旁白","mode":"narrative"});
        let pause = json!({"id":"pause","type":"wait","seconds":0.5});
        let check = |base: &Snapshot, changed: &Value, reused: bool| {
            let mut cache = Cache::default();
            cache.analyze(base);
            let mut next = base.clone();
            let capture = history::StorySnapshot::capture(changed, Some(&base.stories["main"]));
            next.stories.insert("main".into(), Arc::new(capture));
            let actual = cache.analyze(&next);
            assert_eq!(actual, Cache::default().analyze(&next));
            assert_eq!(cache.checked, usize::from(!reused));
            actual.1
        };
        let mut edited = story.clone();
        let at =
            steps::insert_nodes_after(&mut edited, row, vec![narrative.clone(), pause]).unwrap();
        assert!(check(&doc, &edited, true).is_empty());
        for (key, value) in [
            ("id", story["nodes"][0]["id"].clone()),
            ("id", json!("pause")),
            ("id", json!("bad id")),
            ("text", json!(" ")),
            ("goto", json!("missing")),
            ("_editor", json!({"vanilla_origin":0})),
            ("highlight_characters", json!(["player"])),
        ] {
            let mut changed = edited.clone();
            changed["nodes"][at][key] = value;
            check(&doc, &changed, false);
        }
        let mut changed = edited.clone();
        changed["nodes"][at + 2]["type"] = json!("nonexistent");
        assert!(check(&doc, &changed, false)
            .iter()
            .any(|i| i.code == "compiler_error"));
        edited["vanilla_import"]["origins"][0]["node"] = Value::Null;
        assert!(check(&doc, &edited, false)
            .iter()
            .any(|i| i.code == "compiler_error"));

        // A new ID can fix a dangling target. Recheck old invalid chapters.
        let mut broken = json!({"id":"main","start":"start","nodes":[
            {"id":"start","type":"wait","seconds":1,"goto":"new"},
            {"id":"gap","type":"wait","seconds":1},
            {"id":"end","type":"end"}]});
        p.stories.insert("main".into(), broken.clone());
        let invalid = snapshot(&p);
        assert!(Cache::default()
            .analyze(&invalid)
            .1
            .iter()
            .any(|i| i.code == "compiler_error"));
        steps::insert_nodes_after(&mut broken, 1, vec![narrative]).unwrap();
        assert!(check(&invalid, &broken, false).is_empty());
    }

    #[test]
    fn native_labels_survive_only_edits_without_new_bindings_or_branches() {
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = App::new(&cc, None, None);
        let mut p = Project::new();
        p.stories.insert("main".into(), structured_chapter());
        app.install(p);
        app.prepare_live_snapshot();
        let rows = app.story()["nodes"].as_array().unwrap();
        let branch = rows
            .iter()
            .position(|n| n["type"] == "native_branch")
            .unwrap();
        let dialogue = rows.iter().position(|n| n["type"] == "say").unwrap();
        let mut line = rows[dialogue].clone();
        line["text"] = json!("改一句");
        app.selected = dialogue;
        app.replace_authored_step(line, None);
        app.prepare_live_snapshot();
        assert_eq!(
            app.story()["nodes"][branch]["_editor"]["native_condition"]["labels"],
            json!(["向左"])
        );

        // Simulate a raw edit by a dialog between track() and a live check.
        app.project.stories.get_mut("main").unwrap()["nodes"][branch]["condition"] =
            json!({"kind":"literal","value":true});
        app.prepare_live_snapshot();
        assert!(app.story()["nodes"][branch]["_editor"]
            .get("native_condition")
            .is_none());
        assert_eq!(app.last.stories["main"].to_value(), *app.story());
    }

    #[test]
    #[ignore = "same-input chapter edits, checks and history"]
    fn measure_engine_edit_checks() {
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = App::new(&cc, None, None);
        let mut p = Project::new();
        let mut nodes = (0..10_000)
            .map(|i| {
                json!({
                    "type":"say","mode":"narrative","text":"屋檐下的雨声","id":format!("n{i}")
                })
            })
            .collect::<Vec<_>>();
        nodes.push(json!({"id":"finish","type":"end"}));
        p.stories.insert(
            "main".into(),
            json!({"id":"main","start":"n0","nodes":nodes}),
        );
        app.install(p);
        app.current = "main".into();
        let mut cache = Cache::default();
        let initial = cache.analyze(&app.last);
        assert!(initial.1.is_empty(), "{:?}", initial.1);
        let mut timings = [vec![], vec![], vec![]];
        for i in 0..40 {
            app.selected = i * 7919 % 10_000;
            let mut line = app.story()["nodes"][app.selected].clone();
            line["text"] = json!(format!("细雨 {i}"));
            let now = Instant::now();
            app.replace_authored_step(line, None);
            app.flush();
            timings[0].push(now.elapsed().as_secs_f64() * 1e6);
            let now = Instant::now();
            let issues = cache.analyze(&app.last).1;
            timings[1].push(now.elapsed().as_secs_f64() * 1e6);
            assert!(issues.is_empty());
            assert_eq!(cache.checked, 0, "unexpected chapter rebuild");
            assert_eq!(
                app.story()["nodes"][app.selected]["text"],
                format!("细雨 {i}")
            );
        }
        assert_eq!(app.undo.len(), 40);
        for _ in 0..40 {
            let now = Instant::now();
            app.undo();
            timings[2].push(now.elapsed().as_secs_f64() * 1e6);
        }
        assert!(!app.dirty());
        for (name, mut times) in ["edit_flush", "check", "undo"].into_iter().zip(timings) {
            times.sort_by(f64::total_cmp);
            println!(
                "ENGINE {name} median_us={:.1} p95_us={:.1}",
                times[20], times[38]
            );
        }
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
