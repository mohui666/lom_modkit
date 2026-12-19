//! Retest paths against saved chapters and observed F5 visits. Visits from
//! different routes must not silently mark a new edge as tested.
use super::super::review::{self, Run};
use super::*;
use lom_core::analysis::successors;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;

#[derive(Clone, Debug)]
struct Task {
    chapter: String,
    at: String,
    path: String,
    why: &'static str,
    count: usize,
}
#[derive(Default)]
struct Plan {
    work: Vec<Task>,
    limited: bool,
    deleted: usize,
    history: bool,
}
#[derive(Default)]
struct Seen<'a> {
    digest: BTreeMap<&'a str, &'a str>,
    edges: BTreeSet<(&'a str, &'a str)>,
}
impl<'a> Seen<'a> {
    fn collect(runs: &'a [Arc<Run>]) -> BTreeMap<&'a str, Self> {
        let mut chapters = BTreeMap::new();
        for run in runs {
            for (i, step) in run.steps.iter().enumerate() {
                let seen = chapters
                    .entry(step.script.as_str())
                    .or_insert_with(Self::default);
                seen.digest.insert(&step.node, &step.digest);
                if let Some(last) = i
                    .checked_sub(1)
                    .and_then(|j| run.steps.get(j))
                    .filter(|last| last.script == step.script)
                {
                    seen.edges.insert((&last.node, &step.node));
                }
            }
        }
        chapters
    }
}
fn id(n: &Value) -> &str {
    field(n, "id")
}
impl Plan {
    fn build(now: &Snapshot, saved: &Snapshot, runs: &[Arc<Run>], focus: &str) -> Self {
        let mut plan = Self::default();
        let mut records = Seen::collect(runs);
        let any = !records.is_empty();
        plan.history = any;
        let mut order: Vec<_> = now.stories.keys().collect();
        order.sort_by_key(|&k| {
            (
                k != focus,
                saved.stories.get(k) == now.stories.get(k),
                !records.contains_key(k.as_str()),
            )
        });
        for ch in order {
            if plan.work.len() >= 1600 {
                plan.limited = true;
                break;
            }
            let current = &now.stories[ch];
            let previous = saved.stories.get(ch);
            let unchanged = previous.is_some_and(|old| Arc::ptr_eq(old, current) || old == current);
            let logged = records.remove(ch.as_str()).unwrap_or_default();
            if ch != focus && unchanged && logged.digest.is_empty() {
                continue;
            }
            let s = current.to_value();
            let baseline = previous.filter(|_| !unchanged).map(|old| old.to_value());
            plan.chapter(
                ch,
                &s,
                baseline.as_ref().or_else(|| unchanged.then_some(&s)),
                &logged,
            );
        }
        for (ch, old) in &saved.stories {
            if !now.stories.contains_key(ch) {
                plan.deleted += old.steps().count();
            }
        }
        plan.work.sort_by_key(|r| r.why == "not_ran");
        plan
    }
    fn chapter(&mut self, ch: &str, s: &Value, old: Option<&Value>, seen: &Seen) {
        let ns = nodes(s);
        let previous: BTreeMap<_, _> = old
            .into_iter()
            .flat_map(nodes)
            .enumerate()
            .map(|(i, n)| (id(n), i))
            .collect();
        let ids: BTreeSet<_> = ns.iter().map(id).collect();
        self.deleted += previous
            .keys()
            .copied()
            .chain(seen.digest.keys().copied())
            .filter(|k| !ids.contains(k))
            .collect::<BTreeSet<_>>()
            .len();
        let mut reasons = vec![None; ns.len()];
        for (i, n) in ns.iter().enumerate() {
            let k = id(n);
            let before = previous.get(k).and_then(|&j| old.map(|o| (o, j)));
            let recorded = seen.digest.get(k);
            let dirty = match before {
                Some((o, j)) => {
                    o["nodes"][j] != *n && review::digest(&o["nodes"][j]) != review::digest(n)
                }
                None => true,
            };
            let rewire = before.is_some_and(|(o, j)| {
                !std::ptr::eq(s, o)
                    && (successors(o, j) != successors(s, i)
                        || s["start"] == k && s["start"] != o["start"])
            });
            reasons[i] = if recorded.is_some_and(|d| *d != review::digest(n)) {
                Some("revised_since")
            } else if rewire {
                Some("rewired")
            } else if dirty && recorded.is_none() {
                Some("unsaved")
            } else if recorded.is_none() {
                Some("not_ran")
            } else {
                None
            };
        }
        let (paths, limited) = reading::tally(s, preview::dialogue::Pace::Standard);
        self.limited |= limited;
        let mut reached = BTreeSet::new();
        for route in paths {
            self.limited |= route.stop;
            let mut points = vec![];
            let mut fresh = None;
            let mut via = vec![];
            for (j, &i) in route.path.iter().enumerate() {
                reached.insert(i);
                let n = &ns[i];
                let k = id(n);
                if j == 0 {
                    via.push(k.to_owned());
                }
                if let Some(&to) = route.path.get(j + 1) {
                    let dest = id(&ns[to]);
                    if successors(s, i).len() > 1 {
                        let label = n["options"]
                            .as_array()
                            .and_then(|o| o.iter().find(|v| v["goto"] == dest))
                            .map(|o| field(o, "text"))
                            .unwrap_or("");
                        via.push(if label.is_empty() {
                            dest.into()
                        } else {
                            format!("{} ({dest})", short(label, 22))
                        });
                    }
                    if !seen.edges.contains(&(k, dest))
                        && reasons[i].is_none()
                        && reasons[to].is_none()
                    {
                        fresh.get_or_insert(i);
                    }
                } else if j > 0 {
                    via.push(k.to_owned());
                }
                match reasons[i] {
                    Some("not_ran") => {
                        fresh.get_or_insert(i);
                    }
                    Some(v) => points.push((i, v)),
                    None => {}
                }
            }
            if let Some((i, why)) = points
                .first()
                .copied()
                .or_else(|| fresh.map(|i| (i, "not_ran")))
            {
                self.work.push(Task {
                    chapter: ch.into(),
                    at: id(&ns[i]).into(),
                    path: via.join(" → "),
                    why,
                    count: points.len(),
                });
            }
        }
        for (i, why) in reasons.into_iter().enumerate() {
            if why.is_some_and(|v| v != "not_ran") && !reached.contains(&i) {
                self.limited = true;
                let k = id(&ns[i]);
                if self.work.len() >= 1800 {
                    break;
                }
                self.work.push(Task {
                    chapter: ch.into(),
                    at: k.into(),
                    why: "no_path",
                    path: k.into(),
                    count: 1,
                });
            }
        }
    }
}
#[derive(Default)]
pub(super) struct Retest {
    report: Option<Plan>,
    task: Option<Receiver<Plan>>,
    epoch: Option<u64>,
    include: bool,
}
impl Panel for Retest {
    fn pending(&self) -> bool {
        self.report.is_none() || self.task.is_some()
    }
    fn draw(&mut self, a: &mut App, ui: &mut egui::Ui) -> Result<Action> {
        let epoch = a.review.changed;
        if self.task.is_none() && self.epoch != Some(epoch) {
            if let Some(runs) = a.review.planning(&a.project, ui.ctx()) {
                let runs = runs.to_vec();
                let (now, old, chapter) = (a.last.clone(), a.saved.clone(), a.current.clone());
                let (tx, rx) = mpsc::channel();
                let ctx = ui.ctx().clone();
                std::thread::Builder::new()
                    .name("lom-retest".into())
                    .spawn(move || {
                        let _ = tx.send(Plan::build(&now, &old, &runs, &chapter));
                        ctx.request_repaint();
                    })?;
                self.task = Some(rx);
                self.epoch = Some(a.review.changed);
            }
        }
        if let Some(rx) = &self.task {
            match rx.try_recv() {
                Ok(plan) => {
                    if self.report.is_none() {
                        self.include = plan.work.iter().all(|r| r.why == "not_ran");
                    }
                    self.task = None;
                    self.report = Some(plan);
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.task = None;
                    self.report = Some(Plan {
                        limited: true,
                        ..Default::default()
                    });
                    anyhow::bail!("{}", t("audit_partial"))
                }
            }
        }
        if self.pending() {
            ui.spinner();
            ui.ctx().request_repaint_after(Duration::from_millis(60));
        }
        let Some(plan) = &self.report else {
            return Ok(Action::Stay);
        };
        ui.weak(t(if plan.history {
            "retest_help"
        } else {
            "retest_first"
        }));
        if plan.limited {
            ui.colored_label(ui.visuals().warn_fg_color, t("bounded"));
        }
        if plan.deleted > 0 {
            ui.label(format!("{} {}", t("removed_steps"), plan.deleted));
        }
        ui.checkbox(&mut self.include, t("unseen"));
        let rows = plan
            .work
            .iter()
            .filter(|r| self.include || r.why != "not_ran")
            .collect::<Vec<_>>();
        let mut result = Action::Stay;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{} {}", rows.len(), t("branches")));
            if !rows.is_empty() && ui.button(t("write")).clicked() {
                let lines = rows
                    .iter()
                    .map(|v| format!("{}\t{}\t{}\t{}", v.chapter, t(v.why), v.at, v.path))
                    .collect::<Vec<_>>()
                    .join("\n");
                if let Err(e) = save_text(&lines, "retest.txt") {
                    a.error = Some(crate::error_ui::capture(e));
                }
            }
        });
        egui::ScrollArea::vertical().id_salt("routes").show_rows(
            ui,
            32.,
            rows.len(),
            |ui, range| {
                for i in range {
                    let r = rows[i];
                    ui.horizontal(|ui| {
                        if ui
                            .button(format!("{} / {}", short(&r.chapter, 20), short(&r.at, 24)))
                            .clicked()
                        {
                            result = Action::Locate(r.chapter.clone(), r.at.clone());
                        }
                        ui.strong(t(r.why));
                        if r.count > 1 {
                            ui.weak(format!("× {}", r.count));
                        }
                        ui.add(egui::Label::new(&r.path).truncate())
                            .on_hover_text(&r.path);
                    });
                }
            },
        );
        Ok(result)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retest_tracks_changed_joins_branch_local_changes_unseen_links_and_excludes_editor_only() {
        let mut s = json!({"start":"a","nodes":[{"id":"a","type":"choice","options":[{"goto":"b","text":"左"},{"goto":"c","text":"右"}]},
            {"id":"b","type":"say","text":"乙","goto":"d"},{"id":"c","type":"say","text":"丙","goto":"d"},{"id":"d","type":"end"}]});
        let saved = s.clone();
        let hashes: Vec<_> = nodes(&s).iter().map(review::digest).collect();
        let seen = Seen {
            digest: nodes(&saved)
                .iter()
                .map(id)
                .zip(hashes.iter().map(String::as_str))
                .collect(),
            edges: BTreeSet::from([("a", "b"), ("b", "d"), ("c", "d")]),
        };
        s["nodes"][1]["_editor"] = json!({"note":"x"});
        let mut plan = Plan::default();
        plan.chapter("main", &s, Some(&saved), &seen);
        assert_eq!(plan.work.len(), 1);
        assert_eq!(plan.work[0].why, "not_ran");
        assert!(plan.work[0].path.contains('右'));
        s["nodes"][1]["text"] = "改乙".into();
        let mut plan = Plan::default();
        plan.chapter("main", &s, Some(&saved), &seen);
        assert_eq!(
            plan.work
                .iter()
                .filter(|r| r.why == "revised_since")
                .count(),
            1
        );
        s["nodes"][3]["next_script"] = "epilogue".into();
        let mut plan = Plan::default();
        plan.chapter("main", &s, Some(&saved), &seen);
        assert_eq!(
            plan.work
                .iter()
                .filter(|r| r.why == "revised_since")
                .count(),
            2
        );
    }
}
