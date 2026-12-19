//! Read-only local reference index, shared across tabs in this editor session.
use super::*;
use crate::i18n::{simplified_label, term};
use lom_core::{
    story_bookmarks::{self as bookmarks, Bookmark},
    story_reference::{self, Excerpt},
};
use std::sync::mpsc::{self, Receiver, TryRecvError};

fn norm(s: &str) -> String {
    simplified_label(s).to_lowercase()
}
fn named(category: &str, id: &str) -> String {
    let name = term(category, id, id);
    if name == id {
        name
    } else {
        format!("{name} {id}")
    }
}
struct Hit {
    script: String,
    e: Excerpt,
    who: String,
    actors: String,
    place: String,
    time: String,
    hay: String,
}
struct Index {
    rows: Vec<Hit>,
    speakers: BTreeMap<String, Vec<usize>>,
    chapters: usize,
}
impl Index {
    fn load(root: &Path) -> Result<Self> {
        let data = story_reference::installed(root)?;
        let timeline = bookmarks::read_timeline(&bookmarks::default_root())
            .ok()
            .flatten()
            .filter(|t| t.game_dir == root);
        let mut schedule = BTreeMap::<String, (String, String)>::new();
        for mission in timeline.iter().flat_map(|t| t.missions.iter()) {
            let item = schedule.entry(mission.script.to_lowercase()).or_default();
            for (dst, value) in [
                (&mut item.0, &mission.place),
                (&mut item.1, &mission.when_label),
            ] {
                if !value.is_empty() && !dst.contains(value) {
                    dst.push(' ');
                    dst.push_str(value);
                }
            }
        }
        let mut index = Self {
            rows: vec![],
            speakers: BTreeMap::new(),
            chapters: data.len(),
        };
        for (script, rows) in data {
            let (site, when) = schedule
                .get(&script.to_lowercase())
                .cloned()
                .unwrap_or_default();
            for e in rows {
                let who = named("characters", &e.speaker);
                let actors = norm(
                    &e.actors
                        .iter()
                        .map(|a| named("characters", a))
                        .collect::<Vec<_>>()
                        .join(" "),
                );
                let place = format!("{}{}", named("views", &e.view), site);
                let mut time = when.trim().to_owned();
                for (name, k) in [
                    ("night", "night"),
                    ("evening", "evening"),
                    ("morning", "morning"),
                    ("_day", "day"),
                ] {
                    if e.view.to_lowercase().contains(name) {
                        time.push(' ');
                        time.push_str(&t(k));
                    }
                }
                let text = norm(&e.text);
                let hay = format!("{} {} {text}", norm(&script), norm(&e.key));
                if !e.speaker.is_empty() {
                    index
                        .speakers
                        .entry(e.speaker.clone())
                        .or_default()
                        .push(index.rows.len());
                }
                index.rows.push(Hit {
                    script: script.clone(),
                    e,
                    who,
                    actors,
                    place,
                    time,
                    hay,
                });
            }
        }
        ensure!(!index.rows.is_empty(), "{}", t("empty_index"));
        Ok(index)
    }
    fn neighbor(&self, index: usize, dir: isize) -> &str {
        let row = &self.rows[index];
        index
            .checked_add_signed(dir)
            .and_then(|i| self.rows.get(i))
            .filter(|r| r.script == row.script && r.e.branch == row.e.branch)
            .map_or("", |r| r.e.text.as_str())
    }
}
#[derive(Default)]
pub(in crate::workspace) struct References {
    root: PathBuf,
    configured: Option<PathBuf>,
    alternatives: Vec<PathBuf>,
    loading: Option<Receiver<Result<Index>>>,
    ready: Option<Index>,
    error: Option<String>,
    generation: u64,
    sidebar: Option<(String, String, Vec<usize>)>,
}
impl References {
    pub(in crate::workspace) fn pending(&self) -> bool {
        self.loading.is_some()
    }

    fn start(&mut self, root: PathBuf) {
        self.generation += 1;
        self.ready = None;
        self.error = None;
        self.sidebar = None;
        self.loading = None;
        self.root = root.clone();
        if root.as_os_str().is_empty() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.loading = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(Index::load(&root));
        });
    }
    fn draw(&mut self, ui: &mut egui::Ui, configured: PathBuf, inline: bool) -> Option<&Index> {
        if self.configured.as_ref() != Some(&configured) {
            self.configured = Some(configured.clone());
            self.alternatives = if cfg!(target_os = "macos") || !configured.is_dir() {
                lom_core::game_discovery::reference_games().unwrap_or_default()
            } else {
                vec![]
            };
            if configured.is_dir() && !self.alternatives.contains(&configured) {
                self.alternatives.insert(0, configured.clone());
            }
            let root = if configured.is_dir() {
                configured
            } else if self.alternatives.len() == 1 {
                self.alternatives[0].clone()
            } else {
                PathBuf::new()
            };
            self.start(root);
        }
        if !inline || self.root.as_os_str().is_empty() || self.error.is_some() {
            ui.horizontal_wrapped(|ui| {
                let mut next = None;
                if self.alternatives.len() > 1 {
                    egui::ComboBox::from_id_salt("ref-game")
                        .selected_text(t("installation"))
                        .show_ui(ui, |ui| {
                            for path in &self.alternatives {
                                if ui
                                    .selectable_label(path == &self.root, path.to_string_lossy())
                                    .clicked()
                                {
                                    next = Some(path.clone());
                                }
                            }
                        });
                }
                if ui.button(key("common.tools.choose_game_data")).clicked() {
                    if let Some(path) = crate::file_dialog::at(None).pick_folder() {
                        next = Some(if path.file_name().is_some_and(|v| v == "Mortal_Data") {
                            path.parent().unwrap_or(&path).to_owned()
                        } else {
                            path
                        });
                    }
                }
                if !self.root.as_os_str().is_empty()
                    && self.loading.is_none()
                    && ui.button(t("refresh")).clicked()
                {
                    next = Some(self.root.clone());
                }
                if let Some(root) = next {
                    self.start(root)
                }
                ui.small(self.root.to_string_lossy());
            });
        }
        if let Some(rx) = self.loading.as_ref() {
            match rx.try_recv() {
                Ok(Ok(index)) => {
                    self.ready = Some(index);
                    self.loading = None;
                }
                Err(TryRecvError::Empty) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(t("indexing"));
                    });
                    ui.ctx().request_repaint_after(Duration::from_millis(120));
                }
                failure => {
                    self.loading = None;
                    self.error = Some(match failure {
                        Ok(Err(e)) => crate::error_ui::capture(e),
                        _ => t("empty_index"),
                    });
                }
            }
        }
        if let Some(e) = &self.error {
            ui.colored_label(ui.visuals().warn_fg_color, e);
        }
        self.ready.as_ref()
    }
}
fn fragments(s: &str) -> BTreeSet<String> {
    norm(s)
        .split(|c: char| !c.is_alphanumeric())
        .flat_map(|w| {
            w.chars()
                .collect::<Vec<_>>()
                .windows(2)
                .map(|v| v.iter().collect())
                .collect::<Vec<String>>()
        })
        .take(40)
        .collect()
}
fn related(index: &Index, actor: &str, body: &str) -> Vec<usize> {
    let phrases = fragments(body);
    let mut ranked = vec![];
    for &i in index.speakers.get(actor).into_iter().flatten() {
        let row = &index.rows[i];
        if row.e.text == body {
            continue;
        }
        let rank = phrases
            .iter()
            .filter(|p| row.e.text.contains(p.as_str()))
            .count();
        ranked.push((std::cmp::Reverse(rank), i));
    }
    ranked.sort_unstable();
    ranked.into_iter().take(5).map(|v| v.1).collect()
}
impl App {
    pub(in crate::workspace) fn reference_menu(&mut self, ui: &mut egui::Ui) {
        for name in ["source", "voice_ref", "places"] {
            if ui.button(t(name)).clicked() {
                ui.close();
                self.open_desk(name);
            }
        }
        ui.separator();
    }
    pub(in crate::workspace) fn dialogue_reference(&mut self, ui: &mut egui::Ui, n: &Value) {
        let actor = field(n, "character");
        if actor.is_empty() || actor.starts_with("user:") {
            return;
        }
        let body = field(n, "text");
        let configured = self.tools_panel.game_directory();
        ui.collapsing(
            format!("{} · {}", t("voice_ref"), term("characters", actor, actor)),
            |ui| {
                if self.references.draw(ui, configured, true).is_some() {
                    if let Some(index) = self.references.ready.as_ref() {
                        let saved = &mut self.references.sidebar;
                        if !saved
                            .as_ref()
                            .is_some_and(|(id, line, _)| id == actor && line == body)
                        {
                            *saved = Some((actor.into(), body.into(), related(index, actor, body)));
                        }
                        if let Some((_, _, ids)) = saved {
                            for i in ids.iter() {
                                let row = &index.rows[*i];
                                ui.label(&row.e.text)
                                    .on_hover_text(format!("{} · {}", row.script, row.e.key));
                            }
                            if ids.is_empty() {
                                ui.weak(t("none"));
                            }
                        }
                        if ui.button(t("source")).clicked() {
                            self.open_desk("voice_ref");
                        }
                    }
                }
            },
        );
    }
}

#[derive(Default, Clone, PartialEq)]
struct Query {
    phrase: String,
    actor: String,
    where_: String,
    time: String,
    mode: usize,
}
impl Query {
    fn run(&self, index: &Index) -> (usize, Vec<usize>) {
        let [phrase, actor, place, time] =
            [&self.phrase, &self.actor, &self.where_, &self.time].map(|x| norm(x.trim()));
        let words: Vec<_> = phrase.split_whitespace().collect();
        let mut ranked = Vec::new();
        for (i, r) in index.rows.iter().enumerate() {
            if self.mode == 1 && r.e.speaker.is_empty() {
                continue;
            }
            if !actor.is_empty()
                && !(if self.mode == 1 {
                    norm(&r.who).contains(&actor)
                } else {
                    actor.split_whitespace().all(|s| r.actors.contains(s))
                })
            {
                continue;
            }
            if !place.is_empty() && !norm(&r.place).contains(&place) {
                continue;
            }
            if !time.is_empty() && !norm(&r.time).contains(&time) && !norm(&r.place).contains(&time)
            {
                continue;
            }
            if !words.iter().all(|p| r.hay.contains(p)) {
                continue;
            }
            let score = if self.mode == 2 {
                usize::from(!r.place.trim().is_empty())
                    + usize::from(!r.time.trim().is_empty())
                    + usize::from(!r.e.actions.is_empty())
                    + usize::from(!actor.is_empty() && norm(&r.who).contains(&actor))
            } else {
                0
            };
            ranked.push((std::cmp::Reverse(score), i));
        }
        if self.mode == 2 {
            ranked.sort_unstable();
            let mut scenes = BTreeSet::new();
            ranked.retain(|&(_, i)| {
                let r = &index.rows[i];
                scenes.insert((&r.script, &r.e.view, r.e.branch))
            });
        }
        (
            ranked.len(),
            ranked.into_iter().take(200).map(|v| v.1).collect(),
        )
    }
}
/// Return original UTF-8 ranges even when case folding changes a character's byte length.
fn matches_in(line: &str, phrase: &str) -> Vec<std::ops::Range<usize>> {
    if phrase.trim().is_empty() {
        return vec![];
    }
    let folded = norm(line);
    let mut offsets = Vec::with_capacity(folded.len());
    for (i, ch) in line.char_indices() {
        let end = i + ch.len_utf8();
        let bytes = ch.to_lowercase().map(char::len_utf8).sum();
        offsets.extend(std::iter::repeat_n((i, end), bytes));
    }
    if offsets.len() != folded.len() {
        return vec![];
    }
    let mut hits = Vec::new();
    for word in norm(phrase).split_whitespace() {
        for (at, _) in folded.match_indices(word) {
            hits.push(offsets[at].0..offsets[at + word.len() - 1].1);
        }
    }
    hits.sort_unstable_by_key(|hit| hit.start);
    hits
}

fn show_line(ui: &mut egui::Ui, row: &Hit, phrase: &str) {
    let line = &row.e.text;
    let hits = matches_in(line, phrase);
    if hits.is_empty() {
        ui.strong(format!("{}  {line}", row.who));
        return;
    }
    let font = egui::TextStyle::Body.resolve(ui.style());
    let plain = egui::TextFormat::simple(font, ui.visuals().strong_text_color());
    let mut marked = plain.clone();
    marked.background = ui.visuals().selection.bg_fill;
    marked.color = ui.visuals().selection.stroke.color;
    marked.underline = egui::Stroke::new(1.0_f32, marked.color);
    let mut job = egui::text::LayoutJob::default();
    job.append(&format!("{}  ", row.who), 0., plain.clone());
    let mut pos = 0;
    for hit in hits {
        if hit.start > pos {
            job.append(&line[pos..hit.start], 0., plain.clone());
        }
        if hit.end > pos {
            job.append(&line[pos.max(hit.start)..hit.end], 0., marked.clone());
            pos = hit.end;
        }
    }
    job.append(&line[pos..], 0., plain);
    ui.label(job);
}

pub(super) struct Browse {
    query: Query,
    cache: Option<(u64, Query)>,
    results: (usize, Vec<usize>),
    active: usize,
}
impl Browse {
    pub(super) fn new(a: &App, kind: &str) -> Self {
        let mode = match kind {
            "voice_ref" => 1,
            "places" => 2,
            _ => 0,
        };
        let actor = field(&a.story()["nodes"][a.selected], "character");
        let actor = if mode > 0 && !actor.starts_with("user:") {
            actor.into()
        } else {
            String::new()
        };
        Self {
            query: Query {
                mode,
                actor,
                ..Default::default()
            },
            cache: None,
            results: Default::default(),
            active: 0,
        }
    }
}
impl Panel for Browse {
    fn draw(&mut self, a: &mut App, ui: &mut egui::Ui) -> Result<Action> {
        ui.horizontal_wrapped(|ui| {
            for (i, s) in ["source", "voice_ref", "places"].iter().enumerate() {
                tool_tab(ui, &mut self.query.mode, i, t(s));
            }
        });
        let root = a.tools_panel.game_directory();
        if a.references.draw(ui, root, false).is_none() {
            return Ok(Action::Stay);
        }
        let index = a.references.ready.as_ref().unwrap();
        ui.horizontal_wrapped(|ui| {
            ui.label(t("find"));
            ui.add(egui::TextEdit::singleline(&mut self.query.phrase).desired_width(300.));
            if ui.button(t("clear")).clicked() {
                self.query = Query {
                    mode: self.query.mode,
                    ..Default::default()
                };
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (k, v) in [
                ("people", &mut self.query.actor),
                ("place", &mut self.query.where_),
                ("when", &mut self.query.time),
            ] {
                ui.label(t(k));
                ui.add(egui::TextEdit::singleline(v).desired_width(158.));
            }
        });
        let new = (a.references.generation, self.query.clone());
        if self.cache.as_ref() != Some(&new) {
            self.cache = Some(new);
            self.active = 0;
            self.results = self.query.run(index);
        }
        ui.weak(format!(
            "{} / {}  ·  {} {}  ·  {}",
            self.results.0,
            index.rows.len(),
            index.chapters,
            t("chapters"),
            t(["nearby", "voice_note", "place_note"][self.query.mode])
        ));
        let mut action = Action::Stay;
        ui.columns(2, |cols| {
            let height = cols[0].spacing().interact_size.y.max(30.);
            let pitch = height + cols[0].spacing().item_spacing.y;
            let available = cols[0].ctx().content_rect().height() * 0.42;
            let rows = (available / pitch).floor().max(1.);
            egui::ScrollArea::vertical()
                .id_salt("references")
                .max_height(rows * pitch - cols[0].spacing().item_spacing.y)
                .auto_shrink([false, true])
                .show(&mut cols[0], |ui| {
                    if self.results.1.is_empty() {
                        ui.label(t("none"));
                    }
                    for (pos, &i) in self.results.1.iter().enumerate() {
                        let r = &index.rows[i];
                        ui.push_id(i, |ui| {
                            let size = Vec2::new(ui.available_width(), height);
                            let text =
                                format!("{}  ·  {}  {}", r.script, r.who, short(&r.e.text, 28));
                            if list_row(ui, size, self.active == pos, text)
                                .on_hover_text(&r.e.text)
                                .clicked()
                            {
                                self.active = pos;
                            }
                        });
                    }
                    if self.results.0 > 200 {
                        ui.weak(t("first_200"));
                    }
                });
            if let Some(&i) = self.results.1.get(self.active) {
                let r = &index.rows[i];
                let ui = &mut cols[1];
                ui.strong(format!("{}  ·  {}  ·  L{}", r.script, r.e.key, r.e.line));
                ui.label(format!("{}   {}", r.place, r.time));
                ui.weak(index.neighbor(i, -1));
                show_line(ui, r, &self.query.phrase);
                ui.weak(index.neighbor(i, 1));
                ui.separator();
                if r.e.opposed {
                    ui.label(t("facing"));
                }
                if !r.e.actors.is_empty() {
                    ui.label(
                        r.e.actors
                            .iter()
                            .map(|id| term("characters", id, id))
                            .collect::<Vec<_>>()
                            .join(" · "),
                    );
                }
                scroll(ui, 0.12, |ui| {
                    for cmd in &r.e.actions {
                        ui.monospace(cmd);
                    }
                });
                if ui.button(t("open_original")).clicked() {
                    action = Action::Bookmark(Bookmark {
                        schema: 1,
                        game_dir: a.references.root.clone(),
                        script: r.script.clone(),
                        text_key: r.e.key.clone(),
                        text: r.e.text.clone(),
                        year: 0,
                        month: 0,
                        stage: 0,
                        captured_utc: String::new(),
                    });
                }
            }
        });
        Ok(action)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Index {
        let rows = [
            "长剑出鞘。",
            "拔剑！",
            "二人相向。",
            "倒地。",
            "他倒下了。",
            "剑在鞘中。",
        ]
        .into_iter()
        .map(|text| Hit {
            script: "S1".into(),
            e: Excerpt {
                text: text.into(),
                actions: vec!["PlaySound Sword_001".into(), "Rotate a".into()],
                opposed: true,
                ..Default::default()
            },
            who: "小甲".into(),
            actors: "小甲 小乙".into(),
            place: "广场".into(),
            time: "白天".into(),
            hay: format!("s1 {}", norm(text)),
        })
        .collect();
        Index {
            rows,
            speakers: BTreeMap::new(),
            chapters: 1,
        }
    }
    #[test]
    fn searches_literal_text_without_expanding_actions_or_synonyms() {
        let idx = sample();
        let run = |s: &str| {
            Query {
                phrase: s.into(),
                ..Default::default()
            }
            .run(&idx)
            .1
        };
        assert_eq!(run(" 剑出鞘 "), [0]);
        assert_eq!(run("S1 劍出鞘"), [0]);
        assert_eq!(run("拔剑"), [1]);
        assert_eq!(run("倒地"), [3]);
        assert!(run("对峙").is_empty());
        assert!(run("突然拔剑").is_empty());
        assert!(run("Sword_001").is_empty());
        assert_eq!(run("剑 鞘"), [0, 5]);
    }
    #[test]
    fn direct_search_respects_filters_and_marks_original_spelling() {
        let idx = sample();
        let mut q = Query {
            phrase: "剑出鞘".into(),
            actor: "小甲 小乙".into(),
            where_: "广场".into(),
            time: "白天".into(),
            ..Default::default()
        };
        assert_eq!(q.run(&idx), (1, vec![0]));
        q.time = "夜晚".into();
        assert_eq!(q.run(&idx).0, 0);
        let s = "先聽雲劍出鞘，後收劍。";
        let words: Vec<_> = matches_in(s, "剑出鞘 收剑")
            .into_iter()
            .map(|i| &s[i])
            .collect();
        assert_eq!(words, ["劍出鞘", "收劍"]);
    }
}
