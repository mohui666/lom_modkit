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
    signals: [u8; 3],
}
fn signals(e: &Excerpt, text: &str, cmd: &str) -> [u8; 3] {
    let clue = |words: &[&str]| words.iter().any(|w| text.contains(w));
    let fall = clue(&[
        "倒地",
        "倒下",
        "摔倒",
        "仆倒",
        "跌倒",
        "摔在地",
        "昏倒",
        "倒在地",
        "倒了下去",
    ]);
    let clash = clue(&["对峙", "对视", "对望", "相持", "怒视", "相向", "剑拔弩张"]);
    let sword = clue(&[
        "拔剑",
        "拔出长剑",
        "抽剑",
        "拔刀",
        "出鞘",
        "拔出剑",
        "掣剑",
        "抽出剑",
    ]);
    let rotation = cmd.contains("rotate ") && !cmd.contains("resetrotation");
    let motion = cmd.contains("moveoffset") && cmd.contains(",-");
    let fight = cmd.contains("sword_") || cmd.contains("swordfight") || cmd.contains("swordblock");
    [
        6 * fall as u8 + 2 * rotation as u8 + motion as u8,
        6 * clash as u8 + 2 * e.opposed as u8 + (e.opposed && cmd.contains("show ")) as u8,
        6 * sword as u8 + 2 * fight as u8,
    ]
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
                let actions = norm(&e.actions.join(" "));
                let signals = signals(&e, &text, &actions);
                let hay = format!(
                    "{} {} {text} {actions} {actors} {} {}",
                    script.to_lowercase(),
                    e.key.to_lowercase(),
                    norm(&place),
                    norm(&time)
                );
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
                    signals,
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
        let intent = match phrase.as_str() {
            "倒地" | "人物倒地" | "倒下" | "転倒" | "쓰러짐" => Some(0),
            "对峙" | "两人对峙" | "対峙" | "대치" => Some(1),
            "拔剑" | "突然拔剑" | "抜刀" | "발도" => Some(2),
            _ => None,
        };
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
            let score = if let Some(j) = intent.filter(|_| self.mode == 0) {
                let signal = r.signals[j];
                if signal == 0 {
                    continue;
                }
                signal as usize
            } else {
                if !phrase.split_whitespace().all(|p| r.hay.contains(p)) {
                    continue;
                }
                if self.mode == 2 {
                    usize::from(!r.place.trim().is_empty())
                        + usize::from(!r.time.trim().is_empty())
                        + usize::from(!r.e.actions.is_empty())
                        + usize::from(!actor.is_empty() && norm(&r.who).contains(&actor))
                } else {
                    usize::from(!phrase.is_empty() && r.e.text.contains(&phrase))
                }
            };
            ranked.push((std::cmp::Reverse(score), i));
        }
        ranked.sort_unstable();
        if self.mode == 2 {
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
            ui.add(egui::TextEdit::singleline(&mut self.query.phrase).desired_width(190.));
            if self.query.mode == 0 {
                for tag in ["fall", "opposed", "sword"] {
                    if ui.button(t(tag)).clicked() {
                        self.query.phrase = t(tag);
                    }
                }
            }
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
                ui.strong(format!("{}  {}", r.who, r.e.text));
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
    #[test]
    fn rank_literal_and_inferred_separately() {
        let e = Excerpt {
            opposed: true,
            ..Default::default()
        };
        assert!(signals(&e, "拔剑", "")[2] > signals(&e, "", "playsound sword_001")[2]);
        assert_eq!(signals(&Excerpt::default(), "", ""), [0, 0, 0]);
        assert_eq!(signals(&e, "", "")[1], 2);
    }
}
