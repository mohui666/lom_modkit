use super::*;
use lom_core::analysis::successors;
use lom_core::parallel::{actions, start_delay};
use preview::dialogue::Pace;

#[derive(Default)]
pub(super) struct Route {
    pub chapter: String,
    pub selected: usize,
    pub revision: u64,
    pub choices: BTreeMap<String, String>,
    pub steps: Vec<usize>,
    pub merges: BTreeSet<usize>,
    pub exits: Vec<String>,
    pub cycle: bool,
    pub disconnected: bool,
    pub locale: String,
}

impl Route {
    pub fn read(app: &mut App) -> Result<Self> {
        let s = app
            .project
            .stories
            .get(&app.current)
            .context(key_ref("media_lab.no_chapter"))?;
        let id = field(&s["nodes"][app.selected], "id");
        ensure!(!id.is_empty(), "{}", key_ref("media_lab.select_step"));
        let cache = app.preview.sync_routes(s, app.document_revision);
        let steps: Vec<_> = cache.node_path(id).into_iter().flatten().collect();
        ensure!(
            steps.last() == Some(&app.selected),
            "{}",
            key_ref("media_lab.step_id")
        );
        let disconnected = steps
            .first()
            .is_some_and(|i| s["nodes"][*i]["id"] != s["start"]);
        let mut seen: BTreeSet<usize> = steps.iter().copied().collect();
        let mut r = Self {
            chapter: app.current.clone(),
            revision: app.document_revision,
            selected: app.selected,
            choices: cache.choices().clone(),
            steps,
            disconnected,
            locale: crate::i18n::locale().into(),
            ..Default::default()
        };
        // Continue only through uniquely determined exits. Show buttons
        // rather than putting mutually exclusive branches on one timeline.
        let mut at = app.selected;
        loop {
            let exits = successors(s, at);
            let next = if exits.len() == 1 {
                Some(exits[0].as_str())
            } else if exits.len() > 1 {
                cache.playback_exit(field(&s["nodes"][at], "id"))
            } else {
                None
            };
            let Some(i) = next.and_then(|n| cache.node_index(n)) else {
                r.exits = exits;
                break;
            };
            if !seen.insert(i) {
                r.cycle = true;
                break;
            }
            r.steps.push(i);
            at = i;
        }
        r.merges = r
            .steps
            .iter()
            .copied()
            .filter(|&i| cache.is_merge(i))
            .collect();
        Ok(r)
    }
    pub fn current(&self, app: &mut App) -> bool {
        self.chapter == app.current
            && self.selected == app.selected
            && self.revision == app.document_revision
            && self.locale == crate::i18n::locale()
            && app.project.stories.get(&self.chapter).is_some_and(|s| {
                app.preview.sync_routes(s, self.revision).choices() == &self.choices
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Main,
    Child(usize),
    Cue,
    Voice,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lane {
    Pace,
    Dialogue,
    Actor,
    Audio,
    Picture,
    Effect,
}
pub(super) const LANES: [Lane; 6] = [
    Lane::Pace,
    Lane::Dialogue,
    Lane::Actor,
    Lane::Audio,
    Lane::Picture,
    Lane::Effect,
];
impl Lane {
    pub fn label(self) -> &'static str {
        key_ref(match self {
            Self::Pace => "media_lab.timing",
            Self::Dialogue => "media_lab.dialogue",
            Self::Actor => "media_lab.actor",
            Self::Audio => "media_lab.sound",
            Self::Picture => "media_lab.picture",
            Self::Effect => "media_lab.effects",
        })
    }
    pub fn color(self) -> Color32 {
        match self {
            Self::Pace => Color32::from_rgb(87, 100, 139),
            Self::Dialogue => Color32::from_rgb(56, 112, 146),
            Self::Actor => Color32::from_rgb(160, 88, 63),
            Self::Audio => Color32::from_rgb(26, 116, 107),
            Self::Picture => Color32::from_rgb(100, 84, 155),
            Self::Effect => Color32::from_rgb(142, 63, 116),
        }
    }
}

pub(super) struct Clip {
    pub slot: usize,  // order on the selected route
    pub index: usize, // actual index in chapter
    pub part: Part,
    pub lane: Lane,
    pub start: f64,
    pub end: f64,
    pub label: String,
    pub unknown: bool,
    pub persists: bool,
    pub hold: f64,
}
impl Clip {
    pub fn node<'a>(&self, s: &'a Value) -> &'a Value {
        let step = &s["nodes"][self.index];
        match self.part {
            Part::Child(i) => &step["actions"][i],
            _ => step,
        }
    }
}

pub(super) type Lengths = BTreeMap<String, f64>;
pub(super) struct Model {
    pub route: Route,
    pub clips: Vec<Clip>,
    pub starts: Vec<f64>,
    pub duration: f64,
    pub extent: f64,
    // Upper bound by block supports culling long chapters without losing
    // persistent backgrounds and music whose start lies before the viewport.
    pub bounds: Vec<f64>,
    pub used: [bool; 6],
}
pub(super) const BLOCK: usize = 128;

#[derive(Default)]
struct Build {
    clips: Vec<Clip>,
    live: BTreeMap<String, Vec<usize>>,
    effects: Effects,
}

/// Index each instance separately. An old effect's name must never stop
/// another effect which later reused its tag. Stackable effects sharing that
/// tag still need to be stoppable by their own name.
#[derive(Default)]
struct Effects {
    managed: bool,
    by_name: BTreeMap<String, BTreeSet<usize>>,
    by_tag: BTreeMap<String, BTreeSet<usize>>,
    unique: BTreeMap<String, usize>,
    active: BTreeMap<usize, (String, String)>,
}

impl Effects {
    fn close(&mut self, clips: &mut [Clip], i: usize, at: f64) {
        let Some((name, tag)) = self.active.remove(&i) else {
            return;
        };
        if let Some(indices) = self.by_name.get_mut(&name) {
            indices.remove(&i);
        }
        if let Some(indices) = self.by_tag.get_mut(&tag) {
            indices.remove(&i);
        }
        if self.unique.get(&tag) == Some(&i) {
            self.unique.remove(&tag);
        }
        clips[i].end = clips[i].end.min(at.max(clips[i].start));
        clips[i].persists = false;
    }

    fn add(&mut self, n: &Value, clips: &mut [Clip], start: f64) {
        let name = field(n, "name");
        let tag = field(n, "tag");
        let key = if tag.is_empty() { name } else { tag };
        let unique = n["c"].as_f64().is_none_or(|c| c == 1.);
        if !preview::effects::plays(n) {
            if self.managed {
                let targets = if tag.is_empty() {
                    self.by_name.get(name)
                } else {
                    self.by_tag.get(tag)
                };
                if let Some(indices) = targets.cloned() {
                    for i in indices {
                        self.close(clips, i, start);
                    }
                }
            } else if unique {
                if let Some(i) = self.unique.get(key).copied() {
                    self.close(clips, i, start);
                }
            }
            return;
        }
        let i = clips.len() - 1;
        if unique {
            if let Some(previous) = self.unique.insert(key.into(), i) {
                self.close(clips, previous, start);
            }
        }
        self.active.insert(i, (name.into(), key.into()));
        self.by_name.entry(name.into()).or_default().insert(i);
        self.by_tag.entry(key.into()).or_default().insert(i);
        if let Some(time) = n["stop_after"].as_f64().filter(|v| *v >= 0.) {
            clips[i].end = start + time.min(8640000.);
        } else {
            clips[i].end = f64::INFINITY;
            clips[i].persists = true;
        }
    }
}

fn sec(v: &Value, key: &str) -> f64 {
    v[key].as_f64().unwrap_or_default().clamp(0., 8640000.)
}

pub(super) fn step_seconds(n: &Value, lengths: &Lengths) -> f64 {
    let after = sec(n, "wait_after");
    let actual = preview::action_duration(n).max(0.);
    match field(n, "type") {
        "say" => Pace::Standard
            .duration(n)
            .max(lengths.get(field(n, "voice")).copied().unwrap_or_default()),
        "parallel" => actions(n)
            .iter()
            .map(preview::parallel_action_duration)
            .fold(0., f64::max),
        "show" | "hide" | "rotate" if n["wait_for_completion"] != true => after,
        "block" | "native_action" => preview::playback_duration(n),
        _ => actual,
    }
    .clamp(0., 8640000.)
}

fn lane(kind: &str) -> Lane {
    match kind {
        "say" => Lane::Dialogue,
        "show" | "hide" | "hide_all" | "move" | "face" | "portrait" | "rotate" | "offset"
        | "shock" | "mood" | "focus" | "dim" | "character_title" => Lane::Actor,
        "sound" | "music" => Lane::Audio,
        "scene" | "background" | "custom_cg" | "overlay" | "cg" | "dayenv" => Lane::Picture,
        "camera" | "effect" | "mask" | "transition" => Lane::Effect,
        _ => Lane::Pace,
    }
}
impl Build {
    fn close(&mut self, key: &str, at: f64) {
        if let Some(indices) = self.live.remove(key) {
            for index in indices {
                let c = &mut self.clips[index];
                c.end = c.end.min(at.max(c.start));
                c.persists = false;
            }
        }
    }
    fn sustained(&mut self, key: String, now: f64, show: bool, stack: bool, fade: f64) {
        if !stack {
            self.close(&key, now + fade);
        }
        if show {
            self.live.entry(key).or_default().push(self.clips.len() - 1);
            if let Some(last) = self.clips.last_mut() {
                last.end = f64::INFINITY;
                last.persists = true;
            }
        }
    }
    fn add(
        &mut self,
        n: &Value,
        start: f64,
        (slot, index): (usize, usize),
        part: Part,
        app: &App,
        lengths: &Lengths,
    ) {
        let k = field(n, "type");
        let name = field(n, "name");
        let actor = field(n, "character");
        let active = field(n, "action") != "hide" && field(n, "action") != "clear";
        let after = sec(n, "wait_after");
        let span = (preview::action_duration(n) - after).clamp(0., 8640000.);
        let mut end = start + span + after;
        let mut label = app.catalog.node_label(n);
        let mut unknown = false;
        let mut kind = lane(k);
        let pass = field(n, "op");
        let env = n["kind"] == "env" || (pass == "fadeout" && n.get("kind").is_none());
        let detail = if part == Part::Voice {
            label = key_ref("media_lab.voice").into();
            kind = Lane::Audio;
            field(n, "voice")
        } else if k == "say" {
            end = start + step_seconds(n, lengths);
            field(n, "text")
        } else if k == "pause" {
            end = start + sec(n, "duration");
            key_ref("media_lab.rest")
        } else {
            ["character", "name", "image", "view", "key", "slot"]
                .iter()
                .map(|key| field(n, key))
                .find(|v| !v.is_empty())
                .unwrap_or_default()
        };
        if part == Part::Voice || (k == "sound" && !env && pass != "fadeout") {
            let length = lengths.get(detail);
            unknown = length.is_none();
            end = start + length.copied().unwrap_or_default();
        }
        if !detail.is_empty() {
            label.push_str(" · ");
            label.push_str(&short(detail, 36));
        }
        if let Part::Child(i) = part {
            label = format!("{} · {label}", i + 1);
        }
        self.clips.push(Clip {
            slot,
            index,
            part,
            lane: kind,
            start,
            end,
            label,
            unknown,
            persists: false,
            hold: after,
        });
        if part == Part::Voice {
            return;
        }
        match k {
            "show" | "hide" => self.sustained(
                format!("actor/{actor}"),
                start,
                k == "show",
                false,
                if k == "hide" { span } else { 0. },
            ),
            "hide_all" => {
                let keys = self
                    .live
                    .keys()
                    .filter(|s| s.starts_with("actor/"))
                    .cloned()
                    .collect::<Vec<_>>();
                for k in keys {
                    self.close(&k, start + span);
                }
            }
            "scene" | "background" => self.sustained(
                "back".into(),
                start,
                active && n["view"] != "out",
                false,
                span,
            ),
            "overlay" => self.sustained(
                format!("overlay/{}", n["slot"].as_str().unwrap_or("main")),
                start,
                active,
                false,
                span,
            ),
            "custom_cg" | "cg" => self.sustained(
                format!("{k}/{}", field(n, "kind")),
                start,
                active,
                false,
                span,
            ),
            "camera" => self.sustained(
                format!("camera/{name}"),
                start,
                n["active"] == true,
                false,
                span,
            ),
            "mask" => self.sustained(k.into(), start, n["show"] == true, false, 0.),
            "music" => {
                if pass == "stop" || name.starts_with("user:") {
                    self.close("env", start);
                }
                self.sustained(
                    k.into(),
                    start,
                    !matches!(pass, "stop" | "fadeout"),
                    false,
                    span.max(sec(n, "crossfade")),
                );
            }
            "sound" if env => self.sustained(
                "env".into(),
                start,
                !matches!(pass, "stop" | "fadeout"),
                false,
                span,
            ),
            "sound" if pass == "fadeout" => self.close("oneshot", start + span),
            "sound" => {
                self.live
                    .entry("oneshot".into())
                    .or_default()
                    .push(self.clips.len() - 1);
            }
            "effect" => self.effects.add(n, &mut self.clips, start),
            _ => {}
        }
    }
}

impl Model {
    pub fn build(app: &App, route: Route, lengths: &Lengths) -> Self {
        let mut out = Build::default();
        let mut starts = Vec::with_capacity(route.steps.len());
        let mut seconds = 0.;
        let s = app.story();
        out.effects.managed = preview::effects::managed(s);
        for (slot, &index) in route.steps.iter().enumerate() {
            let n = &s["nodes"][index];
            // A branch can put the source step in a different playback slot.
            let source = (slot, index);
            starts.push(seconds);
            if n["type"] == "parallel" {
                let mut order: Vec<_> = actions(n).iter().enumerate().collect();
                order.sort_by(|(_, a), (_, b)| start_delay(a).total_cmp(&start_delay(b)));
                for (i, action) in order {
                    out.add(
                        action,
                        seconds + start_delay(action).min(8640000.),
                        source,
                        Part::Child(i),
                        app,
                        lengths,
                    );
                }
            } else {
                out.add(n, seconds, source, Part::Main, app, lengths);
                if n["type"] == "say" {
                    if !field(n, "voice").is_empty() {
                        out.add(n, seconds, source, Part::Voice, app, lengths);
                    }
                    if n.get("cues").is_some() {
                        for (at, cue) in preview::dialogue::timeline(n) {
                            out.add(cue, seconds + at, source, Part::Cue, app, lengths);
                        }
                    }
                }
            }
            seconds += step_seconds(n, lengths);
        }
        let mut clips = out.clips;
        let extent = clips
            .iter()
            .map(|c| c.end)
            .filter(|end| end.is_finite())
            .fold(seconds, f64::max);
        let mut used = [false; 6];
        for c in &mut clips {
            used[c.lane as usize] = true;
            if c.persists {
                c.end = extent.max(c.start);
            }
        }
        clips.sort_by(|a, b| a.start.total_cmp(&b.start));
        let bounds = clips
            .chunks(BLOCK)
            .map(|group| group.iter().map(|c| c.end).fold(0., f64::max))
            .collect();
        Self {
            route,
            clips,
            starts,
            duration: seconds,
            extent,
            bounds,
            used,
        }
    }

    pub fn selected_time(&self) -> f64 {
        self.route
            .steps
            .iter()
            .position(|i| *i == self.route.selected)
            .and_then(|i| self.starts.get(i))
            .copied()
            .unwrap_or_default()
    }
    pub fn visible(&self, low: f64, high: f64) -> impl Iterator<Item = (usize, &Clip)> {
        let to = self.clips.partition_point(|c| c.start <= high);
        self.clips[..to]
            .chunks(BLOCK)
            .enumerate()
            .filter(move |(i, _)| self.bounds[*i] >= low)
            .flat_map(move |(i, chunk)| {
                chunk
                    .iter()
                    .enumerate()
                    .filter(move |(_, c)| c.end >= low)
                    .map(move |(j, c)| (i * BLOCK + j, c))
            })
    }
}
