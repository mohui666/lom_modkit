//! Restore only a chapter or a contiguous group of its stable step IDs.
//! Validate against today's project and assets before creating a history entry.
use super::*;
use crate::i18n::key;
use anyhow::{ensure, Result};

struct Plan {
    next: Value,
    changes: Vec<String>,
    links: BTreeSet<String>,
    errors: Vec<String>,
}
pub(super) struct Dialog {
    chapters: lom_core::project::Stories,
    rev: u64,
    chapter: String,
    whole: bool,
    first: usize,
    last: usize,
    plan: Option<Plan>,
}
fn id(n: &Value) -> &str {
    n["id"].as_str().unwrap_or_default()
}
fn diff_line(v: Option<&Value>) -> String {
    let Some(v) = v else {
        return "—".into();
    };
    let mut out = v.clone();
    if let Some(o) = out.as_object_mut() {
        o.remove("_editor");
    }
    out.to_string()
}
fn replacement(
    now: &[Value],
    old: &[Value],
    first: usize,
    last: usize,
) -> Result<std::ops::Range<usize>> {
    let group = old.get(first..=last).context("无效的检查点范围")?;
    let positions: BTreeMap<_, _> = now.iter().enumerate().map(|(i, n)| (id(n), i)).collect();
    ensure!(positions.len() == now.len(), "{}", key("restore.no_anchor"));
    let overlap: Vec<_> = group
        .iter()
        .filter_map(|n| positions.get(id(n)).copied())
        .collect();
    if let (Some(&a), Some(&b)) = (overlap.first(), overlap.last()) {
        ensure!(
            overlap.windows(2).all(|p| p[0] + 1 == p[1]),
            "{}",
            key("restore.no_anchor")
        );
        return Ok(a..b + 1);
    }
    // A fully deleted run can only be put back between its original neighbors.
    let before = if first == 0 {
        Some(0)
    } else {
        positions.get(id(&old[first - 1])).map(|i| i + 1)
    };
    let after = if last + 1 == old.len() {
        Some(now.len())
    } else {
        positions.get(id(&old[last + 1])).copied()
    };
    ensure!(before == after, "{}", key("restore.no_anchor"));
    let anchor = before.context(key("restore.no_anchor"))?;
    Ok(anchor..anchor)
}
fn project_plan(
    p: &Project,
    chapter: &str,
    history: &Value,
    range: Option<(usize, usize)>,
) -> Result<Plan> {
    let current = p.stories.get(chapter);
    let old = history["nodes"].as_array().context("检查点章节缺少步骤")?;
    let mut next = history.clone();
    let mut scope = BTreeSet::new();
    if let Some((first, last)) = range {
        let now = current.context(key("restore.absent"))?;
        next = now.clone();
        let ns = next["nodes"].as_array_mut().context("章节缺少步骤")?;
        let replace = replacement(ns, old, first, last)?;
        let new = &old[first..=last];
        scope.extend(new.iter().map(id));
        ns.splice(replace, new.iter().cloned());
    } else {
        scope.extend(old.iter().map(id));
        if let Some(ns) = current.and_then(|s| s["nodes"].as_array()) {
            scope.extend(ns.iter().map(id));
        }
    }
    let mut links = BTreeSet::new();
    let mut errors = vec![];
    let mut changes = vec![];
    let before: BTreeMap<_, _> = current
        .and_then(|s| s["nodes"].as_array())
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(i, n)| (id(n), (i, n)))
        .collect();
    let ns = next["nodes"].as_array().context("章节缺少步骤")?;
    let after: BTreeMap<_, _> = ns
        .iter()
        .enumerate()
        .map(|(i, n)| (id(n), (i, n)))
        .collect();
    for k in &scope {
        let a = before.get(k);
        let b = after.get(k);
        if a != b {
            let desc = |v: Option<&(usize, &Value)>| {
                format!(
                    "{}  {}",
                    v.map_or(String::new(), |(i, _)| (i + 1).to_string()),
                    diff_line(v.map(|(_, n)| *n))
                )
            };
            changes.push(format!("{k}   {} → {}", desc(a), desc(b)));
        }
    }
    if range.is_none() {
        let fields = |s: &Value| {
            let mut v = s.clone();
            if let Some(o) = v.as_object_mut() {
                o.remove("nodes");
            }
            v
        };
        let a = current.map(fields);
        let b = fields(&next);
        if a.as_ref() != Some(&b) {
            changes.insert(
                0,
                format!("{} → {}", diff_line(a.as_ref()), diff_line(Some(&b))),
            );
        }
    }
    for (i, n) in ns.iter().enumerate() {
        for port in flow_edit::ports(&next, i) {
            let line = format!("{} ({}) → {}", id(n), port.label, port.target);
            if !after.contains_key(port.target.as_str()) {
                errors.push(line);
            } else if scope.contains(id(n)) != scope.contains(port.target.as_str()) {
                links.insert(line);
            }
        }
        if let Some(dest) = n["next_script"].as_str().filter(|s| !s.is_empty()) {
            let line = format!("{chapter} / {} → {dest}", id(n));
            if dest != chapter && !p.stories.contains_key(dest) {
                errors.push(line);
            } else if scope.contains(id(n)) {
                links.insert(line);
            }
        }
    }
    for (other, story) in &p.stories {
        if other == chapter {
            continue;
        }
        for n in story["nodes"].as_array().into_iter().flatten() {
            if story_reference_count(n, chapter) > 0 {
                links.insert(format!("{other} / {} → {chapter}", id(n)));
            }
        }
    }
    if p.manifest["entry"] == chapter {
        links.insert(format!("entry → {chapter}"));
    }
    for e in p
        .scenario
        .as_ref()
        .and_then(|sc| sc["events"].as_array())
        .into_iter()
        .flatten()
    {
        if story_reference_count(e, chapter) > 0 {
            links.insert(format!("{} → {chapter}", id(e)));
        }
    }
    let check = lom_core::validate::catalog_with_assets(&p.assets)
        .and_then(|catalog| lom_core::validate::validate_story_with_catalog(&next, &catalog))
        .and_then(|_| compile_with_assets(p, &next));
    if let Err(e) = check {
        errors.push(format!("{e:#}"));
    }
    Ok(Plan {
        next,
        changes,
        links,
        errors,
    })
}

impl App {
    pub(super) fn start_partial_restore(&mut self, path: &Path) {
        if !self.apply_pending_drafts() {
            return;
        }
        self.track_save_snapshot();
        self.flush();
        // No detached copy of historical assets is necessary for a story-only restore.
        match Project::open(path) {
            Ok(p) => {
                let chapter = if p.stories.contains_key(&self.current) {
                    self.current.clone()
                } else {
                    p.stories.keys().next().cloned().unwrap_or_default()
                };
                self.checkpoint_range = Some(Dialog {
                    chapters: p.stories,
                    rev: self.document_revision,
                    chapter,
                    whole: false,
                    first: 1,
                    last: 1,
                    plan: None,
                });
            }
            Err(e) => self.error = Some(crate::error_ui::capture(e)),
        }
    }
    fn apply_partial(&mut self, chapter: &str, plan: Plan, rev: u64) -> Result<()> {
        ensure!(rev == self.document_revision, "{}", key("review.changed"));
        ensure!(
            !plan.changes.is_empty() && plan.errors.is_empty(),
            "{}",
            key("restore.bad")
        );
        self.track();
        self.flush();
        self.stop_preview();
        self.project.stories.insert(chapter.into(), plan.next);
        self.catalog.sync_story_titles(&self.project.stories);
        self.selected = self.selected.min(
            self.story()["nodes"]
                .as_array()
                .map_or(0, Vec::len)
                .saturating_sub(1),
        );
        self.multiselect.clear();
        self.track();
        self.flush();
        self.status = key("restore.done");
        Ok(())
    }
    pub(super) fn checkpoint_range_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.checkpoint_range.take() else {
            return;
        };
        if d.rev != self.document_revision {
            self.status = key("review.changed");
            return;
        }
        let mut open = true;
        let mut commit = false;
        egui::Window::new(key("restore.part"))
            .id(egui::Id::new("checkpoint_section"))
            .open(&mut open)
            .default_size([735., 510.])
            .show(ctx, |ui| {
                ui.label(key("restore.keep"));
                let old = (d.chapter.clone(), d.whole, d.first, d.last);
                egui::ComboBox::from_id_salt("checkpoint_chapter")
                    .selected_text(&d.chapter)
                    .show_ui(ui, |ui| {
                        for (id, v) in &d.chapters {
                            if ui
                                .selectable_value(
                                    &mut d.chapter,
                                    id.clone(),
                                    format!("{id} · {}", v["title"].as_str().unwrap_or_default()),
                                )
                                .changed()
                            {
                                d.first = 1;
                                d.last = 1;
                            }
                        }
                    });
                let Some(v) = d.chapters.get(&d.chapter) else {
                    return;
                };
                let count = v["nodes"].as_array().map_or(0, Vec::len);
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut d.whole, false, key("restore.part_steps"));
                    ui.selectable_value(&mut d.whole, true, key("restore.whole"));
                });
                if !d.whole && count > 0 {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(key("restore.range"));
                        ui.add(egui::DragValue::new(&mut d.first).range(1..=count));
                        ui.label("–");
                        d.last = d.last.max(d.first);
                        ui.add(egui::DragValue::new(&mut d.last).range(d.first..=count));
                    });
                    for i in BTreeSet::from([d.first, d.last]) {
                        let n = &v["nodes"][i - 1];
                        ui.small(format!(
                            "{} · {} · {}  {}",
                            i,
                            id(n),
                            self.catalog.node_label(n),
                            short(n["text"].as_str().unwrap_or(""), 38)
                        ));
                    }
                }
                if old != (d.chapter.clone(), d.whole, d.first, d.last) {
                    d.plan = None;
                }
                if ui.button(key("restore.preview")).clicked() {
                    match project_plan(
                        &self.project,
                        &d.chapter,
                        v,
                        (!d.whole).then_some((d.first - 1, d.last - 1)),
                    ) {
                        Ok(plan) => d.plan = Some(plan),
                        Err(e) => self.error = Some(crate::error_ui::capture(e)),
                    }
                }
                let Some(plan) = &d.plan else {
                    return;
                };
                if plan.changes.is_empty() {
                    ui.label(key("restore.identical"));
                    return;
                }
                let ready = plan.errors.is_empty();
                if !ready {
                    ui.colored_label(ui.visuals().error_fg_color, key("restore.bad"));
                }
                egui::ScrollArea::vertical()
                    .max_height(ctx.content_rect().height() * 0.45)
                    .show(ui, |ui| {
                        for err in &plan.errors {
                            ui.colored_label(ui.visuals().error_fg_color, err);
                        }
                        ui.strong(key("restore.external"));
                        for link in &plan.links {
                            ui.label(link);
                        }
                        ui.strong(key("restore.changes"));
                        for line in &plan.changes {
                            ui.label(line);
                            ui.separator();
                        }
                    });
                if ui
                    .add_enabled(
                        ready && !self.saving(),
                        egui::Button::new(key("restore.confirm")),
                    )
                    .clicked()
                {
                    commit = true;
                }
            });
        if commit {
            if let Some(plan) = d.plan.take() {
                if let Err(e) = self.apply_partial(&d.chapter, plan, d.rev) {
                    self.error = Some(crate::error_ui::capture(e));
                } else {
                    open = false;
                }
            }
        }
        if open {
            self.checkpoint_range = Some(d);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn chapter() -> Value {
        json!({"story_schema":2,"id":"main","title":"旧章","start":"a","nodes":[
            {"id":"a","type":"choice","options":[{"text":"上","goto":"b"},{"text":"下","goto":"c"}]},
            {"id":"b","type":"say","mode":"narrative","text":"旧一","goto":"d"},
            {"id":"c","type":"say","mode":"narrative","text":"旧二","goto":"d"},
            {"id":"d","type":"say","mode":"narrative","text":"旧三","goto":"e"},{"id":"e","type":"end"}]})
    }
    #[test]
    fn three_steps_restore_isolated_and_undo_preserves_both_arms_and_later_asset() {
        let dir = tempfile::tempdir().unwrap();
        let mut project = Project::new();
        project.stories.insert("main".into(), chapter());
        project.stories.insert("later".into(),json!({"story_schema":2,"id":"later","title":"后来章","start":"s","nodes":[{"id":"s","type":"end","next_script":"main"}]}));
        let path = dir.path().join("history");
        project.save_to(&path).unwrap();
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut a = App::new(&cc, None, None);
        a.project = project;
        a.current = "main".into();
        a.recovery_dir = dir.path().join("recovery");
        a.auto_save_project = false;
        let m = a.project.stories.get_mut("main").unwrap();
        for i in 1..=3 {
            m["nodes"][i]["text"] = json!("新");
        }
        m["nodes"][1]["goto"] = json!("e");
        m["nodes"][0]["options"][1]["text"] = json!("保留");
        a.project.stories.get_mut("later").unwrap()["title"] = json!("后来");
        a.project
            .assets
            .insert("assets/later.bin".into(), vec![1, 3, 7]);
        a.asset_dirty = true;
        a.track();
        a.flush();
        let before = a.story().clone();
        a.start_partial_restore(&path);
        let d = a
            .checkpoint_range
            .take()
            .unwrap_or_else(|| panic!("{:?}", a.error));
        let plan = project_plan(&a.project, "main", &d.chapters["main"], Some((1, 3))).unwrap();
        assert_eq!(plan.changes.len(), 3);
        assert!(plan.errors.is_empty(), "{:?}", plan.errors);
        assert!(plan.links.iter().any(|s| s.contains("later")));
        assert!(plan.links.iter().any(|s| s.contains("→ e")));
        a.apply_partial("main", plan, d.rev).unwrap();
        assert_eq!(a.story()["nodes"][1]["goto"], "d");
        assert_eq!(a.story()["nodes"][0], before["nodes"][0]);
        assert_eq!(a.project.stories["later"]["title"], "后来");
        assert!(a.project.assets.contains_key("assets/later.bin"));
        a.undo();
        assert_eq!(a.story(), &before);
        assert_eq!(a.project.stories["later"]["title"], "后来");
        assert!(a.project.assets.contains_key("assets/later.bin"));
    }
    #[test]
    fn invalid_exit_and_ambiguous_span_block_restore() {
        let mut p = Project::new();
        p.stories.insert("main".into(), chapter());
        let mut old = chapter();
        old["nodes"][2]["goto"] = json!("unavailable");
        let plan = project_plan(&p, "main", &old, Some((1, 3))).unwrap();
        assert!(plan.errors.iter().any(|s| s.contains("unavailable")));
        p.stories.get_mut("main").unwrap()["nodes"]
            .as_array_mut()
            .unwrap()
            .insert(2, json!({"id":"new","type":"wait","seconds":1}));
        assert!(project_plan(&p, "main", &chapter(), Some((1, 3))).is_err());
        assert_eq!(p.stories["main"]["nodes"][2]["id"], "new");
    }
}
