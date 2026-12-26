use super::*;
use lom_core::parallel::ACTION_TYPES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Handle {
    Start,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    Set {
        index: usize,
        part: Part,
        key: &'static str,
    },
    Wait {
        before: usize,
    },
}

#[derive(Clone, Copy)]
pub(super) struct Edit {
    pub clip: usize,
    pub handle: Handle,
    target: Change,
    pub original: f64,
    pub value: f64,
    pub floor: f64,
}

fn resize_field(n: &Value) -> Option<(&'static str, f64, f64)> {
    let kind = field(n, "type");
    let (key, fallback, floor) = match kind {
        "wait" => ("seconds", 0., 0.),
        "move" => ("duration", 1., 0.),
        "rotate" => ("duration", 0., 0.001),
        "offset" | "camera" => ("duration", 0., 0.),
        "shock" => ("duration", 0.5, 0.),
        "show" | "hide" | "hide_all" => ("fadeDuration", 0., 0.),
        "custom_cg" | "overlay" | "background" => ("fade", 0., 0.),
        "portrait" => ("fade_in", 1.5, 0.),
        "sound" if n["op"] == "fadeout" => ("seconds", 1., 0.),
        "music" if n["op"] == "fadeout" => ("seconds", 2., 0.),
        "effect" if n["stop_after"].as_f64().is_some_and(|v| v >= 0.) => ("stop_after", 0., 0.001),
        _ if lom_core::validate::node_schema()["nodes"][kind]["optional"]
            .get("wait_after")
            .is_some() =>
        {
            ("wait_after", 0., 0.)
        }
        _ => return None,
    };
    Some((key, fallback, floor))
}

fn set(n: &mut Value, part: Part, key: &str, value: f64) -> Result<()> {
    let node = match part {
        Part::Main => n,
        Part::Child(i) => n
            .get_mut("actions")
            .and_then(|v| v.get_mut(i))
            .context(key_ref("media_lab.step_changed"))?,
        _ => anyhow::bail!("{}", key_ref("media_lab.edit_cues")),
    };
    ensure!(node.is_object(), "{}", key_ref("media_lab.step_changed"));
    node[key] = json!(value);
    Ok(())
}

impl Edit {
    pub fn new(s: &Value, m: &Model, clip: usize, handle: Handle) -> Option<Self> {
        let c = m.clips.get(clip)?;
        if !matches!(c.part, Part::Main | Part::Child(_)) {
            return None;
        }
        let n = c.node(s);
        let kind = field(n, "type");
        if !(ACTION_TYPES.contains(&kind) || matches!(kind, "hide_all" | "cg")) {
            return None;
        }
        let mut target = Change::Wait { before: c.index };
        let mut original = 0.;
        let mut floor = 0.;
        match handle {
            Handle::Start if matches!(c.part, Part::Child(_)) => {
                target = Change::Set {
                    index: c.index,
                    part: c.part,
                    key: "start_delay",
                };
                original = lom_core::parallel::start_delay(n);
            }
            Handle::Start => {
                if c.slot > 0
                    && !m.route.merges.contains(&c.index)
                    && s["start"] != s["nodes"][c.index]["id"]
                {
                    let prev = m.route.steps[c.slot - 1];
                    let previous = &s["nodes"][prev];
                    let previous_type = field(previous, "type");
                    // A branch-specific wait must not be silently repurposed
                    // for a merge. Insert a shared wait on the target instead.
                    let linear = lom_core::analysis::successors(s, prev).len() == 1;
                    let key = if previous_type == "wait" {
                        Some("seconds")
                    } else if lom_core::validate::node_schema()["nodes"][previous_type]["optional"]
                        .get("wait_after")
                        .is_some()
                    {
                        Some("wait_after")
                    } else {
                        None
                    };
                    if let Some(key) = key.filter(|_| linear) {
                        original = previous[key].as_f64().unwrap_or_default().max(0.);
                        target = Change::Set {
                            index: prev,
                            part: Part::Main,
                            key,
                        };
                    }
                }
            }
            Handle::End => {
                let (key, default, min) = resize_field(n)?;
                original = n[key].as_f64().unwrap_or(default);
                target = Change::Set {
                    index: c.index,
                    part: c.part,
                    key,
                };
                floor = min;
            }
        }
        Some(Self {
            clip,
            handle,
            original,
            value: original,
            floor,
            target,
        })
    }
    pub fn adjust(&mut self, delta: f64, snap: bool) {
        let precision = if snap { 20. } else { 1000. };
        self.value =
            (((self.original + delta) * precision).round() / precision).clamp(self.floor, 8640000.);
    }
    pub fn changed(self) -> bool {
        (self.value - self.original).abs() > 0.000001
    }
    pub fn key(self) -> &'static str {
        match self.target {
            Change::Wait { .. } => "wait.seconds",
            Change::Set { key, .. } => key,
        }
    }
    pub fn label(self, s: &Value) -> String {
        let (i, title) = match self.target {
            Change::Wait { before } => (before, key_ref("media_lab.add_wait")),
            Change::Set { index, key, .. } => (
                index,
                match key {
                    "start_delay" => key_ref("media_lab.delay"),
                    "wait_after" => key_ref("media_lab.hold"),
                    "seconds" if s["nodes"][index]["type"] == "wait" => {
                        key_ref("media_lab.wait_length")
                    }
                    "seconds" => key_ref("media_lab.fade_out"),
                    "fade" | "fadeDuration" | "fade_in" => key_ref("media_lab.fade"),
                    "stop_after" => key_ref("media_lab.auto_stop"),
                    _ => key_ref("media_lab.duration"),
                },
            ),
        };
        format!(
            "{} · {}  ({})",
            field(&s["nodes"][i], "id"),
            title,
            self.key()
        )
    }
    pub fn following_shift(self, s: &Value, lengths: &Lengths) -> f64 {
        match self.target {
            Change::Wait { .. } => self.value,
            Change::Set { index, part, key } => {
                let n = &s["nodes"][index];
                let mut next = n.clone();
                if set(&mut next, part, key, self.value).is_err() {
                    return 0.;
                }
                step_seconds(&next, lengths) - step_seconds(n, lengths)
            }
        }
    }
    pub fn apply(self, app: &mut App, model: &Model) -> Result<bool> {
        ensure!(
            model.route.current(app),
            "{}",
            key_ref("media_lab.step_changed")
        );
        if !self.changed() {
            return Ok(false);
        }
        ensure!(
            self.value.is_finite() && (self.floor..=8640000.).contains(&self.value),
            "{}",
            key_ref("media_lab.time_range")
        );
        let mut story = app.story().clone();
        match self.target {
            Change::Wait { before } => desk::insert_before(
                &mut story,
                before,
                vec![json!({"type":"wait","seconds":self.value})],
            )?,
            Change::Set { index, part, key } => {
                let n = story
                    .get_mut("nodes")
                    .and_then(|list| list.get_mut(index))
                    .context(key_ref("media_lab.step_changed"))?;
                set(n, part, key, self.value)?;
            }
        }
        apply_story(app, story)?;
        Ok(true)
    }
}
