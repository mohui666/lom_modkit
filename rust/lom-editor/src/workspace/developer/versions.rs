//! Compare two sources or resolve a merge using the exact versions previewed.
use super::*;
use devtools::{Change, Comparison};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Versions {
    merge: bool,
    left: String,
    right: String,
    base: String,
    external: bool,
    tab: usize,
    selected: usize,
    filter: Filter,
    job: Job<Output>,
    choices: BTreeMap<String, String>,
    copy: Job<PathBuf>,
    pending: Option<Arc<Sides>>,
}

struct Sides {
    base: Project,
    ours: Project,
    theirs: Project,
}
struct Output {
    view: Comparison,
    sides: Option<Arc<Sides>>,
    applied: BTreeMap<String, String>,
    categories: Vec<usize>,
}
impl Output {
    fn compare(before: &Project, after: &Project) -> Result<Self> {
        let view = devtools::compare(before, after)?;
        let categories = categories(&view.changes, before, after);
        Ok(Self {
            view,
            sides: None,
            categories,
            applied: BTreeMap::new(),
        })
    }
    fn merge(sides: Arc<Sides>, applied: BTreeMap<String, String>) -> Result<Self> {
        let view = devtools::merge(&sides.base, &sides.ours, &sides.theirs, &applied)?;
        let categories = categories(
            &view.changes,
            &sides.ours,
            view.candidate.as_ref().unwrap_or(&sides.theirs),
        );
        Ok(Self {
            view,
            sides: Some(sides),
            categories,
            applied,
        })
    }
}

fn pick(ui: &mut egui::Ui, label: &str, value: &mut String) -> bool {
    ui.horizontal_wrapped(|ui| {
        ui.label(key(label));
        let mut changed = ui
            .add(
                egui::TextEdit::singleline(value)
                    .hint_text(key("dev.project_hint"))
                    .margin(egui::Margin::symmetric(8, 6))
                    .desired_width((ui.available_width() - 202.).clamp(125., 510.)),
            )
            .changed();
        let path = if ui.button(key("dev.directory")).clicked() {
            rfd::FileDialog::new().pick_folder()
        } else if ui.button(key("dev.pick")).clicked() {
            rfd::FileDialog::new()
                .add_filter("LoM", &["json", "lommod"])
                .pick_file()
        } else {
            None
        };
        if let Some(p) = path {
            *value = p.to_string_lossy().into_owned();
            changed = true;
        }
        changed
    })
    .inner
}
fn open_side(path: &str) -> Result<Project> {
    let p = path.trim().trim_matches('"');
    ensure!(!p.is_empty(), "请指定工程目录、工程 JSON 文件或 .lommod 包");
    Project::open_read_only_for_editing(Path::new(p)).with_context(|| format!("读取 {p}"))
}
const CATEGORIES: [&str; 7] = [
    "dev.all",
    "dev.dialogue",
    "dev.conditions",
    "dev.chapter",
    "dev.scenario",
    "dev.resources",
    "dev.manifest",
];
fn categories(changes: &[Change], a: &Project, b: &Project) -> Vec<usize> {
    let mut kinds = BTreeMap::new();
    for p in [a, b] {
        for (id, s) in &p.stories {
            for n in s["nodes"].as_array().into_iter().flatten() {
                if let Some(k) = n["id"].as_str() {
                    kinds.insert((id.as_str(), k), n["type"].as_str().unwrap_or(""));
                }
            }
        }
    }
    changes
        .iter()
        .map(|c| {
            if c.path.starts_with("/manifest") {
                return 6;
            }
            if c.path.starts_with("/assets") {
                return 5;
            }
            if c.path.starts_with("/scenario") {
                return 4;
            }
            match kinds
                .get(&(c.story.as_str(), c.node.as_str()))
                .copied()
                .unwrap_or("")
            {
                "say" | "bubble" | "narration" | "narrate" => 1,
                "choice" | "branch" | "condition" | "check" | "dice" | "native_branch"
                | "activity" => 2,
                kind if kind.ends_with("_check") => 2,
                _ if c.path.contains("/conditions") || c.path.contains("/options") => 2,
                _ => 3,
            }
        })
        .collect()
}
fn field(ui: &mut egui::Ui, label: &str, v: Option<&Value>) {
    ui.strong(key(label));
    if let Some(v) = v {
        pretty(ui, v);
    } else {
        ui.weak(key("dev.deleted"));
    }
}
#[derive(Default)]
pub(super) struct Filter {
    query: String,
    kind: usize,
    selected: Option<usize>,
    visible: Option<Vec<usize>>,
}
impl Filter {
    pub(super) fn show(
        &mut self,
        app: &mut App,
        ui: &mut egui::Ui,
        rows: &[Change],
        kinds: Option<&[usize]>,
        can_jump: bool,
    ) {
        let invalidate = ui
            .horizontal_wrapped(|ui| {
                let mut changed = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.query)
                            .hint_text(key("dev.filter"))
                            .desired_width(245.),
                    )
                    .changed();
                if kinds.is_some() {
                    for (i, label) in CATEGORIES.iter().enumerate() {
                        changed |= ui.selectable_value(&mut self.kind, i, key(label)).changed();
                    }
                }
                changed
            })
            .inner;
        if invalidate {
            self.visible = None;
            self.selected = None;
        }
        let visible = self.visible.get_or_insert_with(|| {
            rows.iter()
                .enumerate()
                .filter(|(i, c)| {
                    (self.kind == 0 || kinds.and_then(|k| k.get(*i)) == Some(&self.kind))
                        && c.path.contains(self.query.trim())
                })
                .map(|(i, _)| i)
                .collect()
        });
        if self.selected.is_none() {
            self.selected = visible.first().copied();
        }
        egui::ScrollArea::vertical()
            .id_salt("changes")
            .max_height(188.)
            .show_rows(ui, 26., visible.len(), |ui, range| {
                for &idx in &visible[range] {
                    let Some(c) = rows.get(idx) else { continue };
                    ui.horizontal(|ui| {
                        if can_jump && !c.story.is_empty() {
                            jump(app, ui, &c.story, &c.node);
                        }
                        let sign = match c.kind {
                            "add" => "+",
                            "delete" => "−",
                            _ => "~",
                        };
                        if ui
                            .add(
                                egui::Button::selectable(
                                    self.selected == Some(idx),
                                    format!("{sign}  {}", c.path),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&c.path)
                            .clicked()
                        {
                            self.selected = Some(idx);
                        }
                    });
                }
            });
        if let Some(c) = self.selected.and_then(|i| rows.get(i)) {
            ui.monospace(&c.path);
            ui.columns(2, |col| {
                field(&mut col[0], "dev.before", c.before.as_ref());
                field(&mut col[1], "dev.after", c.after.as_ref());
            });
        }
    }
}

impl Versions {
    pub(super) fn show(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<()> {
        self.job.poll(ui)?;
        if let Some(sides) = &self.pending {
            if self.job.value.is_none() && !self.job.busy() {
                if ui.button(key("dev.preview_merge")).clicked() {
                    let v = sides.clone();
                    self.choices.clear();
                    self.job.start(ui.ctx(), self.job.revision, move || {
                        Output::merge(v, BTreeMap::new())
                    })?;
                }
            } else if self.job.value.is_some() {
                self.pending = None;
            }
        }
        let blocked = self.job.busy() || self.copy.busy();
        let (changed, run) = ui
            .add_enabled_ui(!blocked, |ui| {
                let mut changed = chrome::tabs(
                    ui,
                    &mut self.merge,
                    &[(false, key("dev.difference")), (true, key("dev.merge"))],
                );
                chrome::limit(ui, 800., |ui| {
                    chrome::pane(ui, |ui| {
                        changed |= ui
                            .checkbox(&mut self.external, key("dev.separate"))
                            .changed();
                        if self.merge {
                            ui.weak(key("dev.merge_note"));
                            changed |= pick(ui, "dev.base", &mut self.base);
                        }
                        changed |= pick(
                            ui,
                            if self.merge {
                                "dev.other"
                            } else {
                                "dev.previous"
                            },
                            &mut self.left,
                        );
                        if self.external {
                            changed |= pick(
                                ui,
                                if self.merge { "dev.ours" } else { "dev.next" },
                                &mut self.right,
                            );
                        } else {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(key(if self.merge { "dev.ours" } else { "dev.next" }));
                                ui.strong(app.project.manifest["name"].as_str().unwrap_or(""));
                                ui.weak(app.project.manifest["version"].as_str().unwrap_or(""));
                                ui.weak(key("dev.active"));
                            });
                        }
                        let complete = !self.left.trim().is_empty()
                            && (!self.external || !self.right.trim().is_empty())
                            && (!self.merge || !self.base.trim().is_empty());
                        (
                            changed,
                            ui.add_enabled(
                                complete,
                                chrome::primary(
                                    ui,
                                    key(if self.merge {
                                        "dev.preview_merge"
                                    } else {
                                        "dev.compare"
                                    }),
                                ),
                            )
                            .clicked(),
                        )
                    })
                })
            })
            .inner;
        if changed || run {
            self.job.value = None;
            self.filter = Filter::default();
            self.tab = 0;
            self.selected = 0;
            self.choices.clear();
            self.pending = None;
            self.copy.value = None;
        }
        if run && (self.external || app.prepare_dev_snapshot()) {
            let (left, right, base, merge) = (
                self.left.clone(),
                self.right.clone(),
                self.base.clone(),
                self.merge,
            );
            let snapshot = (!self.external).then(|| app.project_snapshot());
            self.job.start(ui.ctx(), app.document_revision, move || {
                let theirs = open_side(&left)?;
                let ours = match snapshot {
                    Some(f) => f(),
                    None => open_side(&right)?,
                };
                if merge {
                    Output::merge(
                        Arc::new(Sides {
                            base: open_side(&base)?,
                            ours,
                            theirs,
                        }),
                        BTreeMap::new(),
                    )
                } else {
                    Output::compare(&theirs, &ours)
                }
            })?;
        }
        let Some(data) = &self.job.value else {
            return Ok(());
        };
        let valid = self.external || app.snapshot_is_current(self.job.revision);
        if !valid {
            ui.weak(key("dev.stale"));
        }
        let view = &data.view;
        ui.horizontal_wrapped(|ui| {
            for (i, (label, n)) in [
                ("dev.changes", view.changes.len()),
                ("dev.risks", view.risks.len()),
                ("dev.conflicts", view.conflicts.len()),
            ]
            .into_iter()
            .enumerate()
            {
                if i == 2 && !self.merge {
                    continue;
                }
                ui.selectable_value(&mut self.tab, i, format!("{} · {n}", key(label)));
            }
            report(ui, view)
        })
        .inner?;
        match self.tab {
            1 => {
                ui.weak(key("dev.risk_note"));
                for r in &view.risks {
                    ui.label(format!("{} · {}", r.path, r.message));
                }
            }
            2 => {
                egui::ScrollArea::vertical()
                    .id_salt("conflict-list")
                    .max_height(152.)
                    .show_rows(ui, 26., view.conflicts.len(), |ui, range| {
                        for i in range {
                            let row = &view.conflicts[i];
                            ui.horizontal(|ui| {
                                let badge = self
                                    .choices
                                    .get(&row.path)
                                    .map(|s| {
                                        key(if s == "ours" {
                                            "dev.ours"
                                        } else if s == "theirs" {
                                            "dev.other"
                                        } else {
                                            "dev.base"
                                        })
                                    })
                                    .unwrap_or_else(|| "?".to_owned());
                                if ui
                                    .add(
                                        egui::Button::selectable(
                                            i == self.selected,
                                            format!("{badge}   {}", row.path),
                                        )
                                        .truncate(),
                                    )
                                    .clicked()
                                {
                                    self.selected = i;
                                }
                            });
                        }
                    });
                if let Some(c) = view.conflicts.get(self.selected) {
                    ui.monospace(&c.path);
                    ui.columns(3, |cols| {
                        for (i, (name, label, v)) in [
                            ("base", "dev.base", &c.base),
                            ("ours", "dev.ours", &c.ours),
                            ("theirs", "dev.other", &c.theirs),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            if cols[i]
                                .selectable_label(
                                    self.choices.get(&c.path).is_some_and(|s| s == name),
                                    key(label),
                                )
                                .clicked()
                            {
                                self.choices.insert(c.path.clone(), name.to_owned());
                            }
                            if let Some(v) = v {
                                pretty(&mut cols[i], v);
                            } else {
                                cols[i].weak(key("dev.deleted"));
                            }
                        }
                    });
                }
            }
            _ => self.filter.show(
                app,
                ui,
                &view.changes,
                Some(&data.categories),
                valid && !self.external,
            ),
        }
        if let Some(sides) = &data.sides {
            if let Some(p) = view
                .candidate
                .as_ref()
                .filter(|_| self.choices == data.applied && valid)
            {
                save_copy(ui, &mut self.copy, p, self.job.revision)?;
            } else {
                self.copy.poll(ui)?;
                if !view.conflicts.is_empty() {
                    ui.strong(key("dev.new_conflict"));
                    if ui
                        .add_enabled(
                            valid
                                && !self.copy.busy()
                                && self.choices.len() == view.conflicts.len(),
                            egui::Button::new(key("dev.resolve")),
                        )
                        .clicked()
                    {
                        let sides = sides.clone();
                        self.pending = Some(sides.clone());
                        let choices = self.choices.clone();
                        self.tab = 0;
                        self.filter = Filter::default();
                        self.copy.value = None;
                        self.job.start(ui.ctx(), self.job.revision, move || {
                            Output::merge(sides, choices)
                        })?;
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn threshold_changes_are_in_the_conditions_filter() {
        for kind in [
            "stat_check",
            "flag_check",
            "affinity_check",
            "quest_check",
            "persistent_check",
            "native_branch",
        ] {
            let mut a = Project::new();
            a.stories.get_mut("main").unwrap()["nodes"][0] = serde_json::json!({"id":"say1","type":kind,"value":49,"success":"end","failure":"end"});
            let mut b = a.clone();
            b.stories.get_mut("main").unwrap()["nodes"][0]["value"] = serde_json::json!(50);
            let changes = devtools::story_changes(&a, &b).unwrap();
            assert_eq!(categories(&changes, &a, &b), vec![2], "{kind}");
        }
    }
}
