//! Advisory checks along concrete story paths. A join is revisited for
//! each incoming cast, so a character from one choice never leaks to another.
use super::*;
use egui::{Pos2, Rect};
use lom_core::analysis::successors;
use preview::dialogue::Layout;
use std::collections::BTreeSet;

#[derive(Clone, Default)]
struct Branch {
    at: usize,
    via: Vec<String>,
    choices: Vec<(usize, usize)>,
    seen: Vec<u64>,
    visited: usize,
    state: Value,
    left: BTreeSet<String>,
}
impl Branch {
    fn visit(&mut self) -> bool {
        let word = &mut self.seen[self.at / 64];
        let bit = 1u64 << (self.at % 64);
        if *word & bit != 0 {
            return false;
        }
        *word |= bit;
        self.visited += 1;
        true
    }
}
#[derive(Debug, Ord, PartialOrd, Eq, PartialEq, Clone)]
struct Issue {
    node: usize,
    kind: &'static str,
    why: String,
    via: String,
    choices: Vec<(usize, usize)>,
    approx: bool,
}
impl Issue {
    fn acting(&self) -> bool {
        matches!(self.kind, "absent" | "returns" | "unused" | "lingers")
    }
}
#[derive(Default)]
struct Report {
    rows: BTreeSet<Issue>,
    limited: bool,
    estimated: bool,
}
impl Report {
    fn add(&mut self, b: &Branch, kind: &'static str, why: String, approx: bool) {
        if self.rows.len() >= 1500 {
            self.limited = true;
            return;
        }
        self.rows.insert(Issue {
            node: b.at,
            kind,
            why,
            via: b.via.join(" → "),
            choices: b.choices.clone(),
            approx,
        });
    }
}
fn continuity(b: &Branch, n: &Value, out: &mut Report) {
    let id = field(n, "character");
    let kind = field(n, "type");
    if kind == "parallel" {
        for step in lom_core::parallel::actions(n) {
            // A group can introduce a portrait before a later action.
            if !lom_core::parallel::actions(n).iter().any(|v| {
                v["type"] == "show"
                    && v["character"] == step["character"]
                    && lom_core::parallel::start_delay(v) <= lom_core::parallel::start_delay(step)
            }) {
                continuity(b, step, out);
            }
        }
    }
    if id.is_empty() || b.state["actors"].get(id).is_some() {
        return;
    }
    if kind == "say"
        && n["inherit_dialog"] != true
        && matches!(field(n, "mode"), "" | "think" | "character")
    {
        out.add(
            b,
            if b.left.contains(id) {
                "returns"
            } else {
                "absent"
            },
            id.into(),
            false,
        );
    }
    if matches!(
        kind,
        "move" | "face" | "portrait" | "rotate" | "offset" | "shock" | "hide"
    ) {
        out.add(b, "unused", id.into(), false);
    }
}
fn step(b: &mut Branch, s: &Value, n: &Value, out: &mut Report) {
    continuity(b, n, out);
    if matches!(
        field(n, "type"),
        "raw" | "native_action" | "combat" | "battle"
    ) {
        out.limited = true;
    }
    let old: Vec<_> = b.state["actors"]
        .as_object()
        .into_iter()
        .flat_map(|o| o.keys().cloned())
        .collect();
    extraction::apply_stage(&mut b.state, s, n);
    for id in old {
        if b.state["actors"].get(&id).is_none() {
            b.left.insert(id);
        }
    }
    let hiders = if n["type"] == "parallel" {
        lom_core::parallel::actions(n)
    } else {
        std::slice::from_ref(n)
    };
    for action in hiders {
        let id = field(action, "character");
        if action["type"] == "hide" && b.state["actors"].get(id).is_some() {
            out.add(b, "lingers", id.into(), false);
        }
    }
}
fn ratio(a: Rect, b: Rect) -> f32 {
    let r = a.intersect(b);
    if r.is_positive() {
        r.area() / a.area().max(1.)
    } else {
        0.
    }
}
fn framing(
    b: &Branch,
    n: &Value,
    res: [u32; 2],
    bounds: &[(String, Rect, bool)],
    out: &mut Report,
) {
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(res[0] as f32, res[1] as f32));
    let dialogue = (n["type"] == "say").then(|| Layout::new(n, res));
    if let Some(m) = &dialogue {
        if m.overflows() {
            out.add(
                b,
                "text_clip",
                format!("{} / {}", m.rows.len(), m.capacity),
                false,
            );
        }
    }
    for (i, (id, rect, estimate)) in bounds.iter().enumerate() {
        if !rect.is_positive() {
            continue;
        }
        let face = Rect::from_min_max(
            rect.min,
            rect.min + Vec2::new(rect.width(), rect.height() * 0.37),
        );
        // Medium and close-up anchors intentionally crop below the waist.
        // Horizontal edge and head clipping still matter at those positions.
        if ratio(face, screen) < 0.82 {
            out.add(b, "offscreen", id.clone(), *estimate);
        }
        if let Some(m) = dialogue.as_ref().filter(|m| !m.center) {
            if ratio(face, m.bounds) > 0.18 {
                out.add(b, "text_cover", id.clone(), *estimate);
            }
        }
        for (peer, r, guess) in &bounds[..i] {
            let covered = ratio(*rect, *r).max(ratio(*r, *rect));
            if covered >= 0.64 && rect.intersect(*r).intersects(screen) {
                out.add(
                    b,
                    "overlap",
                    format!("{peer} / {id} · {:.0}%", covered * 100.),
                    *estimate || *guess,
                );
            }
        }
    }
}
pub(in crate::workspace) struct Checks {
    preview: Preview,
    todo: Vec<Branch>,
    by_id: std::collections::HashMap<String, usize>,
    bounds: BTreeMap<String, (Value, Rect, bool)>,
    report: Report,
    work: usize,
    branches: usize,
    show: usize,
}
impl Checks {
    pub(in crate::workspace) fn suspend_images(&mut self) {
        self.preview.reset_images();
    }
    // The multi-size view uses the same branch limits, layouts and bounds
    // as the single-size check. Each pass gets a fresh set of pixel bounds.
    pub(in crate::workspace) fn at_size(a: &App, size: [u32; 2]) -> Self {
        let mut checks = Self::new(a);
        checks.preview.resolution = size;
        checks
    }
    pub(in crate::workspace) fn poll(&mut self, a: &App, ctx: &egui::Context) -> bool {
        self.advance(a, ctx);
        self.todo.is_empty()
    }
    // Retain decoded portraits and the chapter index across resolutions.
    // The caller checks the chapter and document revision between passes.
    pub(in crate::workspace) fn next_size(&mut self, a: &App, size: [u32; 2]) {
        self.preview.resolution = size;
        self.todo = Self::start(a.story(), &self.by_id);
        self.bounds.clear();
        self.report = Report::default();
        self.work = 0;
        self.branches = 1;
        self.show = 0;
    }
    pub(in crate::workspace) fn flags(&self) -> (usize, bool, bool) {
        (self.work, self.report.estimated, self.report.limited)
    }
    pub(in crate::workspace) fn framing_issues(
        &self,
    ) -> impl Iterator<Item = (usize, &'static str, &str, &str, &[(usize, usize)], bool)> {
        self.report.rows.iter().filter(|r| !r.acting()).map(|r| {
            (
                r.node,
                r.kind,
                r.why.as_str(),
                r.via.as_str(),
                r.choices.as_slice(),
                r.approx,
            )
        })
    }
    fn start(s: &Value, by_id: &std::collections::HashMap<String, usize>) -> Vec<Branch> {
        by_id
            .get(field(s, "start"))
            .map(|&at| Branch {
                at,
                state: preview::initial_state(s),
                seen: vec![0; nodes(s).len().div_ceil(64)],
                ..Default::default()
            })
            .into_iter()
            .collect()
    }
    pub(super) fn new(a: &App) -> Self {
        let s = a.story();
        let by_id: std::collections::HashMap<String, usize> = nodes(s)
            .iter()
            .enumerate()
            .map(|(i, n)| (field(n, "id").into(), i))
            .collect();
        let todo = Self::start(s, &by_id);
        let mut preview = screening::clean_view(a);
        preview.prepare_images(&a.last.assets, false);
        Self {
            preview,
            todo,
            by_id,
            bounds: BTreeMap::new(),
            report: Report::default(),
            work: 0,
            branches: 1,
            show: 0,
        }
    }
    fn advance(&mut self, a: &App, ctx: &egui::Context) {
        let now = Instant::now();
        let s = a.story();
        // An image load can complete between egui frames. Share estimates only
        // within this slice, and retry those poses on the next frame.
        self.bounds.retain(|_, (_, _, estimate)| !*estimate);
        while let Some(mut b) = self.todo.pop() {
            if self.work >= 48_000 || self.report.rows.len() >= 1500 {
                self.report.limited = true;
                self.todo.clear();
                break;
            }
            if !b.visit() {
                self.report.limited = true;
                continue;
            }
            self.work += 1;
            let n = &s["nodes"][b.at];
            step(&mut b, s, n, &mut self.report);
            if matches!(
                field(n, "type"),
                "say"
                    | "show"
                    | "move"
                    | "face"
                    | "offset"
                    | "rotate"
                    | "portrait"
                    | "parallel"
                    | "native_action"
            ) {
                let mut boxes = vec![];
                for (id, actor) in b.state["actors"].as_object().into_iter().flatten() {
                    if boxes.len() >= 40 {
                        self.report.limited = true;
                        break;
                    }
                    let (rect, approx) = if let Some((_, rect, approx)) =
                        self.bounds.get(id).filter(|(state, _, _)| state == actor)
                    {
                        (*rect, *approx)
                    } else {
                        let result = self.preview.actor_bounds(ctx, &a.project, id, actor);
                        if self.bounds.len() < 64 || self.bounds.contains_key(id) {
                            self.bounds
                                .insert(id.clone(), (actor.clone(), result.0, result.1));
                        }
                        result
                    };
                    self.report.estimated |= approx;
                    boxes.push((id.clone(), rect, approx));
                }
                framing(&b, n, self.preview.resolution, &boxes, &mut self.report);
            }
            let targets = successors(s, b.at);
            if targets.len() == 1 {
                if let Some(&to) = self.by_id.get(&targets[0]) {
                    b.at = to;
                    self.todo.push(b);
                } else {
                    self.report.limited = true;
                }
            } else if !targets.is_empty() {
                let mut first = true;
                for id in targets {
                    if !first
                        && (self.branches >= 96
                            || self.todo.len() > 48
                            || b.visited * (self.todo.len() + 1) > 250_000)
                    {
                        self.report.limited = true;
                        break;
                    }
                    if let Some(&to) = self.by_id.get(&id) {
                        let mut fork = b.clone();
                        fork.at = to;
                        if fork.choices.len() < 96 {
                            fork.choices.push((b.at, to));
                        } else {
                            self.report.limited = true;
                        }
                        if fork.via.len() == 8 {
                            fork.via.remove(0);
                        }
                        fork.via.push(id);
                        self.todo.push(fork);
                        if !first {
                            self.branches += 1;
                        }
                        first = false;
                    } else {
                        self.report.limited = true;
                    }
                }
            }
            if now.elapsed() >= Duration::from_millis(8) {
                break;
            }
        }
    }
}
impl Panel for Checks {
    fn suspend(&mut self) {
        self.suspend_images();
    }
    fn pending(&self) -> bool {
        !self.todo.is_empty()
    }
    fn draw(&mut self, a: &mut App, ui: &mut egui::Ui) -> Result<Action> {
        self.advance(a, ui.ctx());
        let res = self.preview.resolution;
        let cast = self.report.rows.iter().filter(|i| i.acting()).count();
        ui.horizontal_wrapped(|ui| {
            for (i, (label, n)) in [
                ("issues", self.report.rows.len()),
                ("framing", self.report.rows.len() - cast),
                ("continuity", cast),
            ]
            .into_iter()
            .enumerate()
            {
                tool_tab(ui, &mut self.show, i, format!("{}  {n}", t(label)));
            }
            ui.weak(format!(
                "{} × {}   ·   {} {}",
                res[0],
                res[1],
                self.branches,
                t("branches")
            ));
            if self.pending() {
                ui.spinner();
                ui.ctx().request_repaint();
            }
        });
        ui.weak(t("guidance"));
        if self.report.estimated {
            ui.weak(t("approx_note"));
        }
        if self.report.limited {
            ui.colored_label(ui.visuals().warn_fg_color, t("audit_partial"));
        }
        if self.report.rows.is_empty() && !self.pending() {
            ui.label(t("clean"));
        }
        let mut action = Action::Stay;
        let list = self
            .report
            .rows
            .iter()
            .filter(|i| self.show == 0 || i.acting() == (self.show == 2))
            .collect::<Vec<_>>();
        let who = |name: &str| crate::i18n::term("characters", name, name);
        egui::ScrollArea::vertical()
            .id_salt(("checks", self.show))
            .show_rows(ui, 32., list.len(), |ui, range| {
                for i in range {
                    let r = list[i];
                    let n = &a.story()["nodes"][r.node];
                    ui.horizontal(|ui| {
                        if ui
                            .button(format!(
                                "{:02}  {}",
                                r.node + 1,
                                short(&a.catalog.node_label(n), 20)
                            ))
                            .on_hover_text(field(n, "id"))
                            .clicked()
                        {
                            action = mark(&a.current, n);
                        }
                        ui.strong(t(r.kind));
                        ui.label(r.why.split(' ').map(who).collect::<Vec<_>>().join(" "));
                        if r.approx {
                            ui.weak(t("approx"));
                        }
                        ui.add(egui::Label::new(&r.via).truncate())
                            .on_hover_text(&r.via);
                    });
                }
            });
        Ok(action)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cycle_tracking_has_independent_forks_and_crosses_word_boundaries() {
        let mut b = Branch {
            seen: vec![0; 3],
            ..Default::default()
        };
        for i in [63, 64, 127, 0] {
            b.at = i;
            assert!(b.visit());
        }
        let mut sibling = b.clone();
        b.at = 130;
        assert!(b.visit());
        assert!(!b.visit());
        sibling.at = 130;
        assert!(sibling.visit());
        sibling.at = 64;
        assert!(!sibling.visit());
        assert_eq!(sibling.visited, 5);
    }
    #[test]
    fn a_hidden_speaker_is_not_an_offscreen_voice_and_siblings_keep_distinct_casts() {
        let mut b = Branch {
            state: preview::initial_state(&json!({})),
            ..Default::default()
        };
        let mut r = Report::default();
        let s = json!({});
        step(
            &mut b,
            &s,
            &json!({"type":"show","character":"player","position":"M"}),
            &mut r,
        );
        let mut other = b.clone();
        step(
            &mut b,
            &s,
            &json!({"type":"hide","character":"player"}),
            &mut r,
        );
        step(
            &mut b,
            &s,
            &json!({"type":"say","character":"player","mode":"offscreen"}),
            &mut r,
        );
        let n = json!({"type":"say","character":"player","text":"这句"});
        step(&mut other, &s, &n, &mut r);
        assert!(r.rows.is_empty());
        step(&mut b, &s, &n, &mut r);
        assert_eq!(r.rows.iter().next().unwrap().kind, "returns");
        let mut x = Branch {
            state: preview::initial_state(&s),
            ..Default::default()
        };
        step(&mut x, &s, &n, &mut r);
        assert!(r.rows.iter().any(|i| i.kind == "absent"));
    }
    #[test]
    fn collision_and_frame_estimates_distinguish_low_faces_from_typical_lower_body_overlap() {
        let b = Branch::default();
        let mut r = Report::default();
        let n = json!({"type":"say","text":"甲".repeat(600)});
        let slot = |x, y| Rect::from_min_size(Pos2::new(x, y), Vec2::new(300., 760.));
        framing(
            &b,
            &n,
            [1920, 1080],
            &[
                ("a".into(), slot(190., 320.), false),
                ("b".into(), slot(208., 320.), true),
                ("c".into(), slot(760., 825.), true),
                ("medium".into(), slot(1190., 560.), false),
                ("side".into(), slot(1870., 200.), false),
            ],
            &mut r,
        );
        assert!(!r
            .rows
            .iter()
            .any(|q| q.kind == "offscreen" && q.why == "medium"));
        assert!(r
            .rows
            .iter()
            .any(|q| q.kind == "offscreen" && q.why == "side"));
        let kinds = r.rows.iter().map(|q| q.kind).collect::<BTreeSet<_>>();
        assert_eq!(
            kinds,
            BTreeSet::from(["offscreen", "overlap", "text_clip", "text_cover"])
        );
        assert_eq!(
            r.rows.iter().find(|q| q.kind == "text_cover").unwrap().why,
            "c"
        );
    }
}
