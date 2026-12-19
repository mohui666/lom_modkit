//! Read-only local reference index, shared across tabs in this editor session.
use super::*;
use crate::i18n::{simplified_label, term};
use lom_core::{
    story_bookmarks::{self as bookmarks, Bookmark},
    story_reference::{self, Excerpt},
};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;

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
    script: Arc<str>,
    e: Excerpt,
}
struct Field {
    label: String,
    folded: String,
}
impl Field {
    fn new(label: String) -> Self {
        Self {
            folded: norm(&label),
            label,
        }
    }
}
struct Site {
    place: Field,
    time: Field,
}
/// Keep the searchable data contiguous. Drawing the selected excerpt is the
/// only reason to touch the (large) actors, commands and original lines.
struct SearchRow {
    who: usize,
    actors: usize,
    site: usize,
    scene: usize,
    score: usize,
}
#[derive(Default)]
struct Index {
    rows: Vec<Hit>,
    search: Vec<SearchRow>,
    text: Vec<(u128, Box<str>)>,
    people: Vec<Field>,
    casts: Vec<String>,
    sites: Vec<Site>,
    scenes: usize,
    speakers: BTreeMap<String, Vec<(usize, u128)>>,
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
        let index = Self::build(data, &schedule);
        ensure!(!index.rows.is_empty(), "{}", t("empty_index"));
        Ok(index)
    }
    fn build(
        data: BTreeMap<String, Vec<Excerpt>>,
        schedule: &BTreeMap<String, (String, String)>,
    ) -> Self {
        let count = data.values().map(Vec::len).sum();
        let mut index = Self {
            rows: Vec::with_capacity(count),
            search: Vec::with_capacity(count),
            text: Vec::with_capacity(count),
            chapters: data.len(),
            ..Default::default()
        };
        let mut people = BTreeMap::new();
        let mut casts = BTreeMap::new();
        for (script, rows) in data {
            let (site, when) = schedule
                .get(&script.to_lowercase())
                .cloned()
                .unwrap_or_default();
            let script: Arc<str> = script.into();
            let prefix = norm(&script);
            let mut sites = BTreeMap::new();
            let mut branches = BTreeMap::new();
            for e in rows {
                let who = *people.entry(e.speaker.clone()).or_insert_with(|| {
                    index
                        .people
                        .push(Field::new(named("characters", &e.speaker)));
                    index.people.len() - 1
                });
                let actors = if let Some(&id) = casts.get(&e.actors) {
                    id
                } else {
                    let cast = e
                        .actors
                        .iter()
                        .map(|a| named("characters", a))
                        .collect::<Vec<_>>()
                        .join(" ");
                    let id = index.casts.len();
                    index.casts.push(norm(&cast));
                    casts.insert(e.actors.clone(), id);
                    id
                };
                let location = *sites.entry(e.view.clone()).or_insert_with(|| {
                    let place = format!("{}{}", named("views", &e.view), site);
                    let mut time = when.trim().to_owned();
                    let view = e.view.to_lowercase();
                    for (name, k) in [
                        ("night", "night"),
                        ("evening", "evening"),
                        ("morning", "morning"),
                        ("_day", "day"),
                    ] {
                        if view.contains(name) {
                            time.push(' ');
                            time.push_str(&t(k));
                        }
                    }
                    index.sites.push(Site {
                        place: Field::new(place),
                        time: Field::new(time),
                    });
                    index.sites.len() - 1
                });
                let scene = *branches.entry((location, e.branch)).or_insert_with(|| {
                    index.scenes += 1;
                    index.scenes - 1
                });
                let context = &index.sites[location];
                let score = usize::from(!context.place.label.trim().is_empty())
                    + usize::from(!context.time.label.trim().is_empty())
                    + usize::from(!e.actions.is_empty());
                if !e.speaker.is_empty() {
                    index
                        .speakers
                        .entry(e.speaker.clone())
                        .or_default()
                        .push((index.rows.len(), pair_mask(&e.text)));
                }
                let hay = format!("{prefix} {} {}", norm(&e.key), norm(&e.text));
                index.text.push((char_mask(&hay), hay.into_boxed_str()));
                index.search.push(SearchRow {
                    who,
                    actors,
                    site: location,
                    scene,
                    score,
                });
                index.rows.push(Hit {
                    script: script.clone(),
                    e,
                });
            }
        }
        index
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
// Match the normalized chapter, key and text exactly. The character mask
// is only a negative filter and also covers one-character Chinese searches.
// Keep it out of the hot loop for actor-only and scene-only filters.
fn char_mask(s: &str) -> u128 {
    s.chars().fold(0, |bits, c| {
        let hash = (c as u32).wrapping_mul(0x9e37_79b9);
        bits | (1u128 << (hash >> 26)) | (1u128 << (64 + ((hash >> 16) & 63)))
    })
}

// Two bits per adjacent pair cheaply rule out impossible matches before
// reading the original line. Collisions are always checked with contains.
fn pair_mask(text: &str) -> u128 {
    let mut chars = text.chars();
    let Some(mut prev) = chars.next() else {
        return 0;
    };
    let mut bits = 0;
    for next in chars {
        let pair = ((prev as u64) << 21) | next as u64;
        let hash = pair.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        bits |= 1u128 << (hash >> 58);
        bits |= 1u128 << (64 + ((hash >> 40) & 63));
        prev = next;
    }
    bits
}
fn related(index: &Index, actor: &str, body: &str) -> Vec<usize> {
    let phrases: Vec<_> = fragments(body)
        .into_iter()
        .map(|p| (pair_mask(&p), p))
        .collect();
    let mut ranked = vec![];
    for &(i, mask) in index.speakers.get(actor).into_iter().flatten() {
        let row = &index.rows[i];
        if row.e.text == body {
            continue;
        }
        let rank = phrases
            .iter()
            .filter(|(bits, p)| mask & *bits == *bits && row.e.text.contains(p.as_str()))
            .count();
        ranked.push((std::cmp::Reverse(rank), i));
    }
    if ranked.len() > 5 {
        ranked.select_nth_unstable(5);
        ranked.truncate(5);
    }
    ranked.sort_unstable();
    ranked.into_iter().map(|v| v.1).collect()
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
        let mask = words.iter().fold(0, |bits, word| bits | char_mask(word));
        const LIMIT: usize = 200;
        if self.mode == 0
            && words.is_empty()
            && actor.is_empty()
            && place.is_empty()
            && time.is_empty()
        {
            return (index.rows.len(), (0..index.rows.len().min(LIMIT)).collect());
        }
        // Fold each distinct label once at index time. A voice query matches a
        // whole speaker substring. Other modes allow several on-stage actors.
        let people: Vec<_> = index
            .people
            .iter()
            .map(|p| p.folded.contains(&actor))
            .collect();
        let casts: Vec<_> = if self.mode != 1 && !actor.is_empty() {
            let actors: Vec<_> = actor.split_whitespace().collect();
            index
                .casts
                .iter()
                .map(|s| actors.iter().all(|w| s.contains(w)))
                .collect()
        } else {
            vec![]
        };
        let sites: Vec<_> = if place.is_empty() && time.is_empty() {
            vec![]
        } else {
            index
                .sites
                .iter()
                .map(|s| {
                    s.place.folded.contains(&place)
                        && (time.is_empty()
                            || s.time.folded.contains(&time)
                            || s.place.folded.contains(&time))
                })
                .collect()
        };
        let mut results = Vec::with_capacity(LIMIT);
        let mut count = 0;
        let mut ranked: [Vec<usize>; 5] = Default::default();
        for (i, r) in index.search.iter().enumerate() {
            if !sites.is_empty() && !sites[r.site]
                || self.mode == 1 && (!people[r.who] || index.rows[i].e.speaker.is_empty())
                || !casts.is_empty() && !casts[r.actors]
                || mask != 0
                    && (index.text[i].0 & mask != mask
                        || !words.iter().all(|w| index.text[i].1.contains(w)))
            {
                continue;
            }
            if self.mode == 2 {
                let score = r.score + usize::from(!actor.is_empty() && people[r.who]);
                ranked[score].push(i);
            } else {
                count += 1;
                if count <= LIMIT {
                    results.push(i);
                }
            }
        }
        if self.mode == 2 {
            // Walking score buckets from high to low retains the first hit in
            // script order on ties, including for scenes after the visible cap.
            let mut seen = vec![false; index.scenes];
            for i in ranked.into_iter().rev().flatten() {
                let scene = index.search[i].scene;
                if !seen[scene] {
                    seen[scene] = true;
                    count += 1;
                    if count <= LIMIT {
                        results.push(i);
                    }
                }
            }
        }
        (count, results)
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

fn show_line(ui: &mut egui::Ui, row: &Hit, who: &str, phrase: &str) {
    let line = &row.e.text;
    let hits = matches_in(line, phrase);
    if hits.is_empty() {
        ui.strong(format!("{}  {line}", who));
        return;
    }
    let font = egui::TextStyle::Body.resolve(ui.style());
    let plain = egui::TextFormat::simple(font, ui.visuals().strong_text_color());
    let mut marked = plain.clone();
    marked.background = ui.visuals().selection.bg_fill;
    marked.color = ui.visuals().selection.stroke.color;
    marked.underline = egui::Stroke::new(1.0_f32, marked.color);
    let mut job = egui::text::LayoutJob::default();
    job.append(&format!("{}  ", who), 0., plain.clone());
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
                .show_rows(
                    &mut cols[0],
                    height,
                    self.results.1.len().max(1) + usize::from(self.results.0 > 200),
                    |ui, visible| {
                        for pos in visible {
                            let Some(&i) = self.results.1.get(pos) else {
                                ui.weak(t(if self.results.1.is_empty() {
                                    "none"
                                } else {
                                    "first_200"
                                }));
                                continue;
                            };
                            let r = &index.rows[i];
                            ui.push_id(i, |ui| {
                                let size = Vec2::new(ui.available_width(), height);
                                let text = format!(
                                    "{}  ·  {}  {}",
                                    r.script,
                                    index.people[index.search[i].who].label,
                                    short(&r.e.text, 28)
                                );
                                if list_row(ui, size, self.active == pos, text)
                                    .on_hover_text(&r.e.text)
                                    .clicked()
                                {
                                    self.active = pos;
                                }
                            });
                        }
                    },
                );
            if let Some(&i) = self.results.1.get(self.active) {
                let r = &index.rows[i];
                let ui = &mut cols[1];
                ui.strong(format!("{}  ·  {}  ·  L{}", r.script, r.e.key, r.e.line));
                let entry = &index.search[i];
                let site = &index.sites[entry.site];
                ui.label(format!("{}   {}", site.place.label, site.time.label));
                ui.weak(index.neighbor(i, -1));
                show_line(ui, r, &index.people[entry.who].label, &self.query.phrase);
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
                        script: r.script.to_string(),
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
        .map(|text| Excerpt {
            text: text.into(),
            speaker: "小甲".into(),
            actors: vec!["小甲".into(), "小乙".into()],
            view: "广场".into(),
            actions: vec!["PlaySound Sword_001".into(), "Rotate a".into()],
            opposed: true,
            ..Default::default()
        })
        .collect();
        Index::build(
            BTreeMap::from([("S1".into(), rows)]),
            &BTreeMap::from([("s1".into(), (String::new(), "白天".into()))]),
        )
    }
    #[test]
    fn scene_ranking_keeps_best_hit_per_branch_and_counts_beyond_the_page() {
        let mut rows = Vec::new();
        for branch in 0..211 {
            for i in 0..3 {
                rows.push(Excerpt {
                    text: format!("台词{branch}，第{i}句。"),
                    speaker: ["", "乙", "甲"][i].into(),
                    actors: vec!["甲".into(), "乙".into()],
                    view: "山门 夜".into(),
                    actions: if i == 1 || (i == 2 && branch % 2 == 0) {
                        vec!["Move".into()]
                    } else {
                        vec![]
                    },
                    branch,
                    ..Default::default()
                });
            }
        }
        let index = Index::build(
            BTreeMap::from([("a".into(), rows.clone()), ("b".into(), rows)]),
            &BTreeMap::new(),
        );
        let mut q = Query {
            actor: "甲".into(),
            mode: 2,
            where_: "山门".into(),
            time: "夜".into(),
            ..Default::default()
        };
        let (total, visible) = q.run(&index);
        assert_eq!(total, 422);
        assert_eq!(visible.len(), 200);
        assert_eq!(&visible[..3], &[2, 8, 14]);
        assert_eq!(&visible[105..108], &[632, 635, 641]);
        q.actor = "甲 乙".into();
        assert_eq!(q.run(&index), (422, (0..200).map(|n| n * 3 + 1).collect()));
        q.mode = 1;
        assert_eq!(q.run(&index).0, 0);
        q.actor.clear();
        assert_eq!(q.run(&index).0, 844);
        for body in ["第1句", "台词3，第1句。", "乙", "劍出鞘 甲乙 第2句"] {
            let parts = fragments(body);
            let mut reference: Vec<_> = index
                .rows
                .iter()
                .enumerate()
                .filter(|(_, r)| r.e.speaker == "乙" && r.e.text != body)
                .map(|(i, r)| {
                    (
                        std::cmp::Reverse(
                            parts
                                .iter()
                                .filter(|p| r.e.text.contains(p.as_str()))
                                .count(),
                        ),
                        i,
                    )
                })
                .collect();
            reference.sort_unstable();
            assert_eq!(
                related(&index, "乙", body),
                reference
                    .into_iter()
                    .take(5)
                    .map(|p| p.1)
                    .collect::<Vec<_>>()
            );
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

#[cfg(test)]
#[test]
#[ignore = "read-only release profile, set LOM_GAME_DIR to an installed game"]
fn profile_reference_queries() {
    let root = PathBuf::from(std::env::var_os("LOM_GAME_DIR").unwrap());
    let start = Instant::now();
    let index = Index::load(&root).unwrap();
    println!(
        "BENCH index build_ms={:.3} chapters={} lines={}",
        start.elapsed().as_secs_f64() * 1e3,
        index.chapters,
        index.rows.len()
    );
    for (label, mode, phrase, actor, place, time) in [
        ("all", 0, "", "", "", ""),
        ("sword", 0, "剑出鞘", "", "", ""),
        ("pull", 0, "拔剑", "", "", ""),
        ("broad", 0, "我", "", "", ""),
        ("mixed", 0, "劍 鞘", "", "", ""),
        ("speaker", 1, "", "赵活", "", ""),
        ("voice", 1, "等一下", "player", "", ""),
        ("place", 0, "", "", "唐门", ""),
        ("time", 0, "", "", "", "夜"),
        ("actors", 0, "", "赵活 唐布衣", "", ""),
        ("scene", 2, "", "", "", ""),
        ("insert", 2, "", "player", "", ""),
        ("specific", 2, "", "赵活", "唐门", "夜"),
    ] {
        let query = Query {
            mode,
            phrase: phrase.into(),
            actor: actor.into(),
            where_: place.into(),
            time: time.into(),
        };
        let expected = query.run(&index);
        let mut times = Vec::new();
        for _ in 0..21 {
            let start = Instant::now();
            let result = std::hint::black_box(query.run(&index));
            times.push(start.elapsed().as_secs_f64() * 1e3);
            assert_eq!(result, expected);
        }
        times.sort_by(f64::total_cmp);
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        expected.hash(&mut h);
        println!(
            "BENCH query_{label} p50_ms={:.4} p95_ms={:.4} count={} checksum={:x}",
            times[10],
            times[19],
            expected.0,
            h.finish()
        );
    }
    let mut times = Vec::new();
    for i in 0..21 {
        let body = format!("等一下，我突然想起来，好像还有一件事情要做。{i}");
        let start = Instant::now();
        std::hint::black_box(related(&index, "player", &body));
        times.push(start.elapsed().as_secs_f64() * 1e3);
    }
    times.sort_by(f64::total_cmp);
    println!(
        "BENCH query_related p50_ms={:.4} p95_ms={:.4}",
        times[10], times[19]
    );
}
