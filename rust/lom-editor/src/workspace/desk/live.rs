//! Temporary display edits over the existing request-scoped F5 channel.
use super::*;
use lom_core::project::atomic_write;

fn target(root: &Path, event: &Value, chapter: &str, id: &str) -> Result<PathBuf> {
    let request = field(event, "request_id");
    ensure!(
        !root.as_os_str().is_empty()
            && request.len() == 32
            && request
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
            && event["seq"].as_u64().is_some_and(|n| n > 0 && n <= 50_000)
            && event["script"] == chapter
            && event["node"] == id
            && matches!(field(event, "kind"), "enter" | "mark"),
        "{}",
        t("stale")
    );
    Ok(lom_core::game_tools::plugin_dir(root)
        .join("playtest-status")
        .join(format!("{request}.live.json")))
}
const KEEPALIVE: Duration = Duration::from_secs(5);
const REPLY_INTERVAL: Duration = Duration::from_millis(12);

/// Group rapid edits without making a long drag wait until mouse-up. A
/// persistent stream has a deadline set by the first unreported value.
#[derive(Clone, Copy)]
struct Pending {
    first: Instant,
    last: Instant,
}
impl Pending {
    fn mark(change: &mut Option<Self>, now: Instant) {
        change
            .get_or_insert(Self {
                first: now,
                last: now,
            })
            .last = now;
    }
    fn due(self, sent: Instant) -> Instant {
        (self.first + Duration::from_millis(32))
            .min(self.last + Duration::from_millis(18))
            .max(sent + Duration::from_millis(32))
    }
}
struct Channel {
    visit: Value,
    path: PathBuf,
    nonce: String,
    sent: Instant,
    next_read: Instant,
    result: String,
}
impl Channel {
    fn send(&mut self, mut fields: Value) -> Result<()> {
        let nonce = uuid::Uuid::new_v4().simple().to_string();
        for k in ["request_id", "seq", "script", "node"] {
            fields[k] = self.visit[k].clone();
        }
        fields["nonce"] = json!(nonce);
        fields["time_ms"] = json!(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis());
        let bytes = serde_json::to_vec(&fields)?;
        ensure!(
            bytes.len() <= 32768
                && fields["text"].as_str().unwrap_or("").encode_utf16().count() <= 8192,
            "{}",
            t("invalid")
        );
        atomic_write(&self.path, &bytes)?;
        self.nonce = nonce;
        self.sent = Instant::now();
        self.next_read = self.sent + REPLY_INTERVAL;
        self.result.clear();
        Ok(())
    }
    fn read(&mut self) {
        if !self.result.is_empty() || Instant::now() < self.next_read {
            return;
        }
        if self.sent.elapsed() > Duration::from_secs(4) {
            self.result = "lost".into();
            return;
        }
        self.next_read = Instant::now() + REPLY_INTERVAL;
        let file = self.path.with_file_name(format!(
            "{}.live-result.json",
            field(&self.visit, "request_id")
        ));
        if !file
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() < 4096)
        {
            return;
        }
        if let Ok(reply) = lom_core::load_json(&file) {
            if reply["nonce"] == self.nonce && reply["request_id"] == self.visit["request_id"] {
                self.result = if reply["seq"] != self.visit["seq"] {
                    "stale"
                } else {
                    match field(&reply, "result") {
                        "applied" if reply["paused"] == true => "received",
                        s @ ("menu" | "stale" | "waiting" | "actor" | "face" | "invalid") => s,
                        _ => "invalid",
                    }
                }
                .into();
            }
        }
    }
}
impl Drop for Channel {
    fn drop(&mut self) {
        if !self.nonce.is_empty() {
            let _ = self.send(json!({"action":"restore"}));
        }
    }
}
pub(super) struct Live {
    n: Value,
    sound: Value,
    x: f32,
    y: f32,
    wait: f64,
    channel: Option<Channel>,
    changed: Option<Pending>,
    released: bool,
}
impl Live {
    pub(super) fn new(a: &App) -> Result<Self> {
        let node = &a.story()["nodes"][a.selected];
        ensure!(node["type"] == "say", "{}", t("need_say"));
        Ok(Self::from_node(node))
    }
    fn from_node(n: &Value) -> Self {
        Self {
            n: n.clone(),
            x: 0.,
            y: 0.,
            sound: json!({"type":"sound","name":""}),
            wait: n["auto_wait_seconds"].as_f64().unwrap_or(0.),
            channel: None,
            changed: None,
            released: false,
        }
    }
    fn build(&self, s: &Value, at: usize) -> Result<Value> {
        let mut out = s.clone();
        let before = &s["nodes"][at];
        ensure!(before["id"] == self.n["id"], "{}", t("stale"));
        let mut n = manuscript::rewrite(before, field(&self.n, "text"))?;
        if self.n["portrait"] != before["portrait"] {
            n["portrait"] = self.n["portrait"].clone()
        }
        if self.wait != before["auto_wait_seconds"].as_f64().unwrap_or(0.) {
            n["auto_wait_seconds"] = json!(self.wait)
        }
        out["nodes"][at] = n;
        let mut block = vec![];
        if self.x != 0. || self.y != 0. {
            block.push(json!({"type":"offset","character":before["character"],
                "x":self.x,"y":self.y,"duration":0,"absolute":false}));
        }
        if !field(&self.sound, "name").is_empty() {
            block.push(self.sound.clone());
        }
        insert_before(&mut out, at, block)?;
        Ok(out)
    }
}
impl Panel for Live {
    fn draw(&mut self, a: &mut App, ui: &mut egui::Ui) -> Result<Action> {
        let before = &a.story()["nodes"][a.selected];
        let event = a.review.live.as_ref();
        ui.label(t("live_help"));
        let Some(visit) = event.filter(|v| v["node"] == self.n["id"] && v["script"] == a.current)
        else {
            self.channel = None;
            if let Some(v) = event {
                if ui
                    .button(format!(
                        "{}  {} / {}",
                        t("locate"),
                        field(v, "script"),
                        field(v, "node")
                    ))
                    .clicked()
                {
                    return Ok(Action::Locate(
                        field(v, "script").into(),
                        field(v, "node").into(),
                    ));
                }
            } else {
                ui.weak(t("need_live"));
            }
            return Ok(Action::Stay);
        };
        if self.channel.as_ref().is_some_and(|c| c.visit != *visit) {
            self.channel = None;
            self.released = false;
        }
        let mut dirty = false;
        ui.strong(format!(
            "{}  ·  {}",
            label(&a.project, &self.n),
            field(&self.n, "id")
        ));
        let mut text = field(&self.n, "text").to_owned();
        if ui
            .add(
                egui::TextEdit::multiline(&mut text)
                    .desired_width(f32::INFINITY)
                    .desired_rows(3),
            )
            .changed()
        {
            self.n["text"] = text.into();
            dirty = true;
        }
        if !field(&self.n, "character").is_empty() {
            let opts = a.catalog.options("portrait", &self.n, &[], &[]);
            dirty |= crate::forms::pick(ui, &mut self.n, "portrait", &key("cue.face"), opts);
            ui.horizontal_wrapped(|ui| {
                ui.label(t("delta"));
                for (name, v, bound) in [("X", &mut self.x, 3840.), ("Y", &mut self.y, 2160.)] {
                    dirty |= ui
                        .add(
                            egui::DragValue::new(v)
                                .range(-bound..=bound)
                                .prefix(format!("{name} ")),
                        )
                        .changed();
                }
                if ui.button(t("zero")).clicked() {
                    self.x = 0.;
                    self.y = 0.;
                    self.n["portrait"] = before["portrait"].clone();
                    dirty = true;
                }
            });
        }
        let mut sound = false;
        let mut hold = false;
        let opts = a.catalog.options("sound_name", &self.sound, &[], &[]);
        dirty |= crate::forms::pick(ui, &mut self.sound, "name", &key("cue.audio"), opts);
        ui.horizontal_wrapped(|ui| {
            sound = ui
                .add_enabled(
                    !field(&self.sound, "name").is_empty(),
                    egui::Button::new(t("try_sound")),
                )
                .clicked();
            if ui.button(t("no_sound")).clicked() {
                self.sound["name"] = json!("");
                dirty = true;
            }
            ui.label(t("wait"));
            dirty |= ui
                .add(
                    egui::DragValue::new(&mut self.wait)
                        .speed(0.05)
                        .range(0.0..=60.0)
                        .suffix(" s"),
                )
                .changed();
            hold = ui
                .add_enabled(self.wait > 0., egui::Button::new(t("try_wait")))
                .clicked();
        });
        if dirty {
            Pending::mark(&mut self.changed, Instant::now());
        }
        ui.separator();
        let push = ui
            .add(primary(
                ui,
                if self.channel.is_some() {
                    "retry_live"
                } else {
                    "connect"
                },
            ))
            .clicked();
        if push && self.channel.is_none() {
            let path = target(
                &a.tools_panel.game_directory(),
                visit,
                &a.current,
                field(&self.n, "id"),
            )?;
            self.channel = Some(Channel {
                visit: visit.clone(),
                path,
                nonce: String::new(),
                sent: Instant::now(),
                next_read: Instant::now(),
                result: String::new(),
            });
        }
        let Some(c) = self.channel.as_mut() else {
            return Ok(Action::Stay);
        };
        c.read();
        let update = self
            .changed
            .is_some_and(|p| Instant::now() >= p.due(c.sent));
        if push
            || sound
            || hold
            || update
            || (!self.released && c.result == "received" && c.sent.elapsed() >= KEEPALIVE)
        {
            let face = if self.n["portrait"] != before["portrait"] {
                field(&self.n, "portrait")
            } else {
                ""
            };
            let caption = preview::dialogue::visible(field(&self.n, "text"));
            c.send(
                json!({"action":"update","text":caption,"actor":field(&self.n,"character"),
                "portrait":face,"dx":self.x,"dy":self.y,"hold":if hold {self.wait}else{0.},
                "sound":if sound {field(&self.sound,"name")}else{""}}),
            )?;
            self.changed = None;
            self.released = hold;
        }
        // An acknowledged, unedited line only needs its keepalive. Input
        // and new route events already wake the window independently.
        if let Some(change) = self.changed {
            ui.ctx().request_repaint_after(
                change.due(c.sent).saturating_duration_since(Instant::now()),
            );
        }
        if c.result.is_empty() {
            ui.ctx()
                .request_repaint_after(c.next_read.saturating_duration_since(Instant::now()));
        } else if !self.released && c.result == "received" {
            ui.ctx()
                .request_repaint_after(KEEPALIVE.saturating_sub(c.sent.elapsed()));
        }
        ui.separator();
        let ready = c.result == "received" && self.changed.is_none();
        ui.horizontal_wrapped(|ui| {
            if ready {
                ui.strong(t(if self.released {
                    "releasing"
                } else {
                    "received"
                }));
            } else if c.result.is_empty() || self.changed.is_some() {
                ui.spinner();
                ui.label(t("sending"));
            } else {
                ui.colored_label(ui.visuals().warn_fg_color, t(&c.result));
            }
        });
        ui.weak(t("live_save"));
        if ui.add_enabled(ready, primary(ui, "commit_live")).clicked() {
            return Ok(Action::Apply(self.build(a.story(), a.selected)?));
        }
        if ui.button(t("restore")).clicked() {
            return Ok(Action::Close);
        }
        Ok(Action::Stay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_continuous_drag_is_bounded_and_a_single_edit_settles_early() {
        let first = Instant::now();
        let ms = Duration::from_millis;
        let old = first - ms(100);
        let mut pending = None;
        Pending::mark(&mut pending, first);
        assert_eq!(pending.unwrap().due(old), first + ms(18));
        for offset in [4, 11, 18, 24, 31, 37] {
            Pending::mark(&mut pending, first + ms(offset));
            assert!(pending.unwrap().due(old) <= first + ms(32));
        }
        let mut next = None;
        Pending::mark(&mut next, first + ms(33));
        assert_eq!(next.unwrap().due(first + ms(32)), first + ms(64));
    }
    #[test]
    fn visit_is_scoped_and_stale_or_untrusted_paths_are_rejected() {
        let mut event = json!({"kind":"enter","script":"s","node":"a","seq":1,"request_id":"abcde01234567890abcde01234567890"});
        let check = |e: &Value| target(Path::new("game"), e, "s", "a").is_ok();
        assert!(check(&event));
        event["node"] = json!("b");
        assert!(!check(&event));
        event["node"] = json!("a");
        event["request_id"] = json!("../abc");
        assert!(!check(&event));
    }
    #[test]
    fn live_edit_preserves_choice_edges_dialogue_and_existing_cues() {
        let s = json!({"start":"head","nodes":[{"id":"head","type":"choice","options":[{"goto":"a"},{"goto":"z"}]},
            {"id":"a","type":"say","character":"player","portrait":"normal","text":"一","voice":"user:a","goto":"z"},
            {"id":"z","type":"end"}]});
        let mut edit = Live::from_node(&s["nodes"][1]);
        edit.x = 70.;
        edit.n["portrait"] = json!("angry");
        edit.sound["name"] = json!("IdeaPop_001");
        let out = edit.build(&s, 1).unwrap();
        let n = &out["nodes"];
        assert_eq!(n[0]["options"][0]["goto"], n[1]["id"]);
        assert_eq!(n[0]["options"][1]["goto"], "z");
        assert_eq!(n[1]["type"], "offset");
        assert_eq!(n[2]["type"], "sound");
        assert_eq!(n[2]["goto"], "a");
        assert_eq!(n[3]["voice"], "user:a");
        assert_eq!(n[3]["portrait"], "angry");
    }
}
