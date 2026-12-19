//! Work-wide dialogue list and bounded route enumeration. Branches are
//! structural alternatives, never claims that a particular save can reach them.
use super::*;
use preview::dialogue::{Durations, Pace};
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
    seconds: Durations,
    via: Vec<String>,
    end: String,
    pub(super) stop: bool,
}
pub(super) fn tally(s: &Value) -> (Vec<Tally>, bool) {
    let (mut rows, limited) = paths(s);
    let ns = nodes(s);
    let mut measured = vec![None; ns.len()];
    for row in &mut rows {
        for &i in &row.path {
            let (words, times) = *measured[i].get_or_insert_with(|| Durations::measure(&ns[i]));
            row.lines += usize::from(ns[i]["type"] == "say");
            row.words += words;
            row.seconds.add(times);
        }
    }
    (rows, limited)
}

/// Retests only need the structural alternatives. Keep visited flags local
/// to the active path so one fork cannot hide a loop or silence a sibling.
pub(super) fn paths(s: &Value) -> (Vec<Tally>, bool) {
    let ns = nodes(s);
    let ids: std::collections::HashMap<_, _> = ns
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
    let mut seen = vec![false; ns.len()];
    let mut open = vec![(first, Tally::default())];
    while let Some((mut at, mut row)) = open.pop() {
        if rows.len() >= 128 || remaining == 0 {
            limited = true;
            break;
        }
        for &i in &row.path {
            seen[i] = true;
        }
        loop {
            if remaining == 0 || std::mem::replace(&mut seen[at], true) {
                row.stop = true;
                limited |= remaining == 0;
                break;
            }
            remaining -= 1;
            row.path.push(at);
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
                        || row.path.len().saturating_mul(open.len() + 1) > 350_000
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
                            || row.path.len().saturating_mul(open.len() + 1) > 350_000
                        {
                            limited = true;
                            break;
                        }
                        let mut alt = row.clone();
                        alt.via.push(dest);
                        open.push((next, alt));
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
        row.end = field(&ns[at], "id").to_owned();
        for &i in &row.path {
            seen[i] = false;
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
        let (rows, limited) = tally(a.story());
        Self {
            pace,
            rows,
            limited,
        }
    }
}
impl Panel for Lengths {
    fn draw(&mut self, a: &mut App, ui: &mut egui::Ui) -> Result<Action> {
        ui.horizontal_wrapped(|ui| {
            self.pace.controls(ui);
        });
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
                        duration(row.seconds.at(self.pace)),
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
    fn cached_paces_match_playback_across_diamond_joins_waits_and_pauses() {
        let s = json!({"start":"a","nodes":[
            {"id":"a","type":"say","text":"<b>天色</b> 🌧️","text_speed":23},
            {"id":"b","type":"choice","options":[{"goto":"c"},{"goto":"d"}]},
            {"id":"c","type":"say","text":"夜色","auto_continue":true,"goto":"e"},
            {"id":"d","type":"say","text":"晨光","auto_wait_seconds":3.25,"goto":"e"},
            {"id":"e","type":"say","text":"请 留步","cues":[{"type":"pause","at":2,"word":"留","duration":0.33}]},
            {"id":"f","type":"say","text":"    "},
            {"id":"g","type":"end"}
        ]});
        let (rows, limited) = tally(&s);
        assert!(!limited);
        assert_eq!(rows.len(), 2);
        for row in rows {
            assert_eq!(row.end, "g");
            assert!(!row.stop);
            assert_eq!(row.lines, 4);
            assert_eq!(row.words, 8);
            for pace in [Pace::Editor, Pace::Slow, Pace::Standard, Pace::Fast] {
                let expected: f64 = row
                    .path
                    .iter()
                    .map(|&i| pace.duration(&nodes(&s)[i]).max(0.))
                    .sum();
                assert_eq!(row.seconds.at(pace), expected);
            }
        }
    }
    #[test]
    fn branch_timing_counts_visible_clusters_and_does_not_follow_loops_forever() {
        let s = json!({"start":"a","nodes":[{"type":"say","text":"<b>雨</b> 🌧️","id":"a"},
            {"type":"choice","id":"c","options":[{"goto":"a"},{"goto":"z"}]},
            {"id":"z","type":"say","text":"伞呢"},{"id":"done","type":"end"}]});
        let (rows, limit) = tally(&s);
        assert!(!limit);
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().any(|r| r.stop && r.lines == 1 && r.words == 2));
        assert!(rows
            .iter()
            .any(|r| !r.stop && r.words == 4 && r.lines == 2 && r.seconds.at(Pace::Standard) > 2.));
    }
}
