//! Work-wide dialogue list and bounded route enumeration. Branches are
//! structural alternatives, never claims that a particular save can reach them.
use super::*;
use preview::dialogue::{visible, Pace};
pub(super) struct Cast {
    all: Vec<(String, usize, String)>,
    names: BTreeMap<String, String>,
    actor: String,
    filter: String,
}
fn actor_id(n: &Value) -> String {
    match field(n, "mode") {
        "offscreen" => format!("~{}", field(n, "speaker_name")),
        "narrative" | "center" | "center2" => "#".to_string(),
        _ if field(n, "character").is_empty() => "#".to_string(),
        _ => field(n, "character").to_owned(),
    }
}
impl Cast {
    pub(super) fn new(a: &App) -> Self {
        let mut names = BTreeMap::new();
        let mut all = vec![];
        for (ch, story) in &a.project.stories {
            for (i, n) in nodes(story)
                .iter()
                .enumerate()
                .filter(|(_, n)| n["type"] == "say")
            {
                let id = actor_id(n);
                names
                    .entry(id.clone())
                    .or_insert_with(|| label(&a.project, n));
                all.push((ch.clone(), i, id));
            }
        }
        let n = &a.story()["nodes"][a.selected];
        let actor = if n["type"] == "say" {
            actor_id(n)
        } else {
            String::new()
        };
        Self {
            all,
            names,
            actor,
            filter: String::new(),
        }
    }
}
impl Panel for Cast {
    fn draw(&mut self, a: &mut App, ui: &mut egui::Ui) -> Result<Action> {
        let mut export = false;
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("cast-actor")
                .selected_text(
                    self.names
                        .get(&self.actor)
                        .cloned()
                        .unwrap_or_else(|| t("all")),
                )
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.actor, String::new(), t("all"));
                    for (id, name) in &self.names {
                        ui.selectable_value(
                            &mut self.actor,
                            id.clone(),
                            format!("{name}  ·  {id}"),
                        );
                    }
                });
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text(t("find")));
            export = ui.button(t("write")).clicked();
        });
        let lines: Vec<_> = self
            .all
            .iter()
            .filter(|(ch, i, id)| {
                (self.actor.is_empty() || &self.actor == id)
                    && (self.filter.is_empty()
                        || ch.contains(&self.filter)
                        || field(&a.project.stories[ch]["nodes"][*i], "text")
                            .contains(&self.filter))
            })
            .collect();
        ui.weak(format!("{} {}", lines.len(), t("lines")));
        if export {
            let mut out = String::new();
            for &(ch, i, id) in &lines {
                let n = &a.project.stories[ch]["nodes"][*i];
                out.push_str(&format!(
                    "{} [{}] {}　{}\n",
                    ch,
                    field(n, "id"),
                    self.names[id],
                    field(n, "text")
                ));
            }
            save_text(&out, "cast.txt")?;
        }
        let mut result = Action::Stay;
        egui::ScrollArea::vertical()
            .id_salt(("cast", &self.actor, &self.filter))
            .max_height(ui.ctx().content_rect().height() * 0.54)
            .show_rows(
                ui,
                ui.spacing().interact_size.y.max(25.),
                lines.len(),
                |ui, range| {
                    for i in range {
                        let (ch, index, id) = lines[i];
                        let n = &a.project.stories[ch]["nodes"][*index];
                        ui.horizontal(|ui| {
                            if ui
                                .button(format!("{} · {}", short(ch, 12), index + 1))
                                .on_hover_text(field(n, "id"))
                                .clicked()
                            {
                                result = mark(ch, n)
                            }
                            ui.strong(short(&self.names[id], 14));
                            ui.add(
                                egui::Label::new(field(n, "text").replace('\n', " ")).truncate(),
                            )
                            .on_hover_text(field(n, "text"));
                        });
                    }
                },
            );
        Ok(result)
    }
}

#[derive(Clone, Default)]
pub(super) struct Tally {
    pub(super) path: Vec<usize>,
    words: usize,
    lines: usize,
    seconds: f64,
    via: Vec<String>,
    end: String,
    pub(super) stop: bool,
}
pub(super) fn tally(s: &Value, pace: Pace) -> (Vec<Tally>, bool) {
    let ns = nodes(s);
    let ids: BTreeMap<_, _> = ns
        .iter()
        .enumerate()
        .map(|(i, n)| (field(n, "id"), i))
        .collect();
    let Some(&first) = ids.get(field(s, "start")) else {
        return (vec![], true);
    };
    let mut rows = vec![];
    let mut limited = false;
    let mut remaining = 120_000;
    let mut open = vec![(first, BTreeSet::<usize>::new(), Tally::default())];
    while let Some((mut at, mut seen, mut row)) = open.pop() {
        if rows.len() >= 128 || remaining == 0 {
            limited = true;
            break;
        }
        loop {
            let n = &ns[at];
            row.end = field(n, "id").to_owned();
            if remaining == 0 || !seen.insert(at) {
                row.stop = true;
                limited |= remaining == 0;
                break;
            }
            remaining -= 1;
            row.path.push(at);
            if n["type"] == "say" {
                row.lines += 1;
                row.words += visible(field(n, "text"))
                    .graphemes(true)
                    .filter(|g| !g.trim().is_empty())
                    .count();
            }
            row.seconds += pace.duration(n).max(0.);
            let targets = lom_core::analysis::successors(s, at);
            match targets.as_slice() {
                [] => break,
                [id] => {
                    let Some(&next) = ids.get(id.as_str()) else {
                        row.stop = true;
                        break;
                    };
                    at = next;
                }
                _ => {
                    if open.len() + rows.len() >= 128
                        || seen.len().saturating_mul(open.len() + 1) > 350_000
                    {
                        limited = true;
                        row.stop = true;
                        break;
                    }
                    let mut follow = None;
                    for dest in targets {
                        let Some(&next) = ids.get(dest.as_str()) else {
                            limited = true;
                            continue;
                        };
                        if follow.is_none() {
                            follow = Some((next, dest));
                            continue;
                        }
                        if open.len() + rows.len() >= 128
                            || seen.len().saturating_mul(open.len() + 1) > 350_000
                        {
                            limited = true;
                            break;
                        }
                        let mut alt = row.clone();
                        alt.via.push(dest);
                        open.push((next, seen.clone(), alt));
                    }
                    if let Some((next, dest)) = follow {
                        row.via.push(dest);
                        at = next;
                    } else {
                        row.stop = true;
                        break;
                    }
                }
            }
        }
        rows.push(row);
    }
    (rows, limited)
}
pub(super) struct Lengths {
    pace: Pace,
    rows: Vec<Tally>,
    limited: bool,
}
impl Lengths {
    pub(super) fn new(a: &App) -> Self {
        let pace = Pace::Standard;
        let (rows, limited) = tally(a.story(), pace);
        Self {
            pace,
            rows,
            limited,
        }
    }
}
impl Panel for Lengths {
    fn draw(&mut self, a: &mut App, ui: &mut egui::Ui) -> Result<Action> {
        let old = self.pace;
        ui.horizontal_wrapped(|ui| {
            self.pace.controls(ui);
        });
        if self.pace != old {
            (self.rows, self.limited) = tally(a.story(), self.pace);
        }
        ui.weak(t("estimate"));
        if self.limited {
            ui.colored_label(ui.visuals().warn_fg_color, t("bounded"));
        }
        let mut result = Action::Stay;
        scroll(ui, 0.52, |ui| {
            for (j, row) in self.rows.iter().enumerate() {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!(
                        "#{}　{}　{} {}　{} {}",
                        j + 1,
                        duration(row.seconds),
                        row.words,
                        t("chars"),
                        row.lines,
                        t("lines")
                    ));
                    if ui.button(&row.end).clicked() {
                        result = Action::Locate(a.current.clone(), row.end.clone())
                    }
                    if row.stop {
                        ui.colored_label(ui.visuals().warn_fg_color, t("partial"));
                    }
                });
                if !row.via.is_empty() {
                    ui.label(row.via.join(" → "));
                }
                ui.separator();
            }
        });
        Ok(result)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn branch_timing_counts_visible_clusters_and_does_not_follow_loops_forever() {
        let s = json!({"start":"a","nodes":[{"type":"say","text":"<b>雨</b> 🌧️","id":"a"},
            {"type":"choice","id":"c","options":[{"goto":"a"},{"goto":"z"}]},
            {"id":"z","type":"say","text":"伞呢"},{"id":"done","type":"end"}]});
        let (rows, limit) = tally(&s, Pace::Standard);
        assert!(!limit);
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().any(|r| r.stop && r.lines == 1 && r.words == 2));
        assert!(rows
            .iter()
            .any(|r| !r.stop && r.words == 4 && r.lines == 2 && r.seconds > 2.));
    }
}
