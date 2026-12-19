//! Record performance at word boundaries. The same cue clock drives the
//! timing ruler, stage preview, and animation emitted to the game.
use super::*;
use preview::dialogue::{self, typing_time, visible};
use rodio::Source;

pub(super) fn audio_asset<'a>(p: &'a Project, id: &str) -> Result<std::borrow::Cow<'a, [u8]>> {
    let id = id.strip_prefix("user:").context(t("audio_absent"))?;
    let prefix = format!("assets/user/audio/{id}/");
    let meta = p
        .assets
        .get(&format!("{prefix}content.json"))
        .context(t("audio_absent"))?
        .json()?;
    let file = field(&meta["files"], "main");
    p.assets
        .get(&format!("{prefix}{file}"))
        .context(t("audio_absent"))?
        .read()
}
fn voice_duration(p: &Project, n: &Value) -> Result<f64> {
    let data = audio_asset(p, field(n, "voice"))?;
    let mut decoder = rodio::Decoder::try_from(std::io::Cursor::new(data.into_owned()))?;
    if let Some(time) = decoder.total_duration() {
        return Ok(time.as_secs_f64());
    }
    let samples = decoder.sample_rate() as usize * decoder.channels() as usize;
    ensure!(samples > 0, "{}", t("audio_absent"));
    let count = decoder.by_ref().take(samples * 180 + 1).count();
    ensure!(count <= samples * 180, "{}", t("audio_absent"));
    Ok(count as f64 / samples as f64)
}
fn speed(n: &Value) -> f64 {
    n["text_speed"].as_f64().filter(|v| *v > 0.).unwrap_or(60.)
}
fn delay(n: &Value) -> f64 {
    dialogue::timeline(n)
        .iter()
        .filter(|(_, c)| c["type"] == "pause")
        .filter_map(|(_, c)| c["duration"].as_f64())
        .sum()
}
fn length(n: &Value) -> f64 {
    visible(field(n, "text")).graphemes(true).count() as f64 / speed(n) + delay(n)
}
#[derive(Debug, Clone, Copy)]
struct Anchor {
    visible: usize,
    scalar: usize,
    byte: usize,
    len: usize,
}
impl Anchor {
    // The text can't be modified on the rhythm page. Materialize only the
    // selected word when recording or moving a point.
    fn value(&self, n: &Value) -> Value {
        let word = &field(n, "text")[self.byte..self.byte + self.len];
        json!({"at":self.scalar, "word":word})
    }
}
fn anchors(n: &Value) -> Vec<Anchor> {
    let mut count = 0;
    let mut out = vec![];
    let mut tags = dialogue::TAG.find_iter(field(n, "text")).peekable();
    for (byte, word, scalar) in lom_core::cues::grapheme_positions(n) {
        while tags.peek().is_some_and(|m| m.end() <= byte) {
            tags.next();
        }
        if tags.peek().is_some_and(|m| m.start() <= byte) {
            continue;
        }
        if let Some(scalar) = scalar {
            out.push(Anchor {
                visible: count,
                scalar,
                byte,
                len: word.len(),
            });
        }
        count += 1;
    }
    out
}
fn aim(n: &Value, anchors: &[Anchor], time: f64) -> Option<usize> {
    if anchors.is_empty() {
        return None;
    }
    let next = (typing_time(n, time) * speed(n)).round() as usize;
    let i = anchors.partition_point(|a| a.visible < next);
    if i > 0 && (i == anchors.len() || next - anchors[i - 1].visible <= anchors[i].visible - next) {
        Some(i - 1)
    } else {
        Some(i)
    }
}
fn align(n: &mut Value, seconds: f64) -> Result<()> {
    let active = seconds - delay(n);
    let chars = visible(field(n, "text")).graphemes(true).count() as f64;
    ensure!(active > 0.01 && chars > 0., "{}", t("short_voice"));
    let v = (chars / active).round();
    ensure!((1.0..=200.0).contains(&v), "{}", t("short_voice"));
    n["text_speed"] = json!(v as u64);
    Ok(())
}
pub(super) struct Rhythm {
    line: Value,
    anchors: Vec<Anchor>,
    face: Value,
    sound: Value,
    voice: Option<f64>,
    warn: String,
    elapsed: f64,
    record: bool,
    play: bool,
    last: Instant,
    held: Option<Instant>,
    audio: crate::preview_audio::Timeline,
    editing: bool,
    pace: i64,
}
impl Rhythm {
    pub(super) fn new(a: &App, editing: bool) -> Result<Self> {
        let n = &a.story()["nodes"][a.selected];
        ensure!(n["type"] == "say", "{}", t("need_say"));
        let (voice, mut warn) = if recordings::voiced(n) {
            match voice_duration(&a.project, n) {
                Ok(s) => (Some(s), String::new()),
                Err(e) => (None, e.to_string()),
            }
        } else {
            (None, t("unvoiced"))
        };
        if recordings::stale(n) {
            warn = key("record.pending");
        }
        let face = json!({"type":"portrait","character":n["character"].as_str().unwrap_or("player"),"portrait":n["portrait"].as_str().unwrap_or("normal")});
        let pace = speed(n) as i64;
        Ok(Self {
            line: n.clone(),
            anchors: anchors(n),
            face,
            sound: json!({"type":"sound","name":"IdeaPop_001"}),
            voice,
            warn,
            elapsed: 0.,
            record: false,
            play: false,
            last: Instant::now(),
            held: None,
            audio: Default::default(),
            editing,
            pace,
        })
    }
    fn tap(&mut self, kind: &str, seconds: f64) -> Result<()> {
        let idx = aim(&self.line, &self.anchors, self.elapsed).context(t("invalid"))?;
        let anchor = self.anchors[idx].value(&self.line);
        ensure!(
            cues::add(&mut self.line, &anchor, kind),
            "{}",
            t("cue_limit")
        );
        let row = self.line["cues"]
            .as_array_mut()
            .unwrap()
            .last_mut()
            .unwrap();
        match kind {
            "pause" => row["duration"] = json!((seconds * 100.).round().clamp(1., 6000.) / 100.),
            "portrait" => {
                row["character"] = self.face["character"].clone();
                row["portrait"] = self.face["portrait"].clone();
            }
            "sound" => row["name"] = self.sound["name"].clone(),
            _ => {}
        }
        Ok(())
    }
    fn start(&mut self, c: &str, record: bool) {
        self.elapsed = 0.;
        self.held = None;
        self.record = record;
        self.play = true;
        self.audio.stop();
        self.audio.enter(c, &self.line);
        self.last = Instant::now();
    }
    fn stop(&mut self) {
        self.play = false;
        self.record = false;
        self.held = None;
        self.audio.stop();
    }
    fn ruler(&mut self, ui: &mut egui::Ui, end: f64) {
        let (rect, response) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), 75.),
            egui::Sense::click_and_drag(),
        );
        let response = if !self.record {
            response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
        } else {
            response
        };
        let p = ui.painter_at(rect);
        let w = (rect.width() - 90.).max(10.);
        let x = |v: f64| rect.left() + 83. + w * (v / end).clamp(0., 1.) as f32;
        for (i, (label, seconds, color)) in [
            (
                t("captions"),
                length(&self.line),
                Color32::from_rgb(62, 139, 161),
            ),
            (
                t("voice"),
                self.voice.unwrap_or(0.),
                Color32::from_rgb(168, 122, 52),
            ),
            (t("points"), 0., Color32::GRAY),
        ]
        .into_iter()
        .enumerate()
        {
            let y = rect.top() + 12. + 25. * i as f32;
            p.text(
                egui::pos2(rect.left(), y),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(13.),
                ui.visuals().text_color(),
            );
            p.line_segment(
                [egui::pos2(x(0.), y), egui::pos2(x(end), y)],
                egui::Stroke::new(1.0_f32, Color32::GRAY),
            );
            if seconds > 0. {
                p.rect_filled(
                    egui::Rect::from_min_max(
                        egui::pos2(x(0.), y - 6.),
                        egui::pos2(x(seconds), y + 6.),
                    ),
                    3.,
                    color,
                );
            }
        }
        for (s, cue) in dialogue::timeline(&self.line) {
            let pos = egui::pos2(x(s), rect.top() + 62.);
            p.circle_filled(
                pos,
                5.,
                match field(cue, "type") {
                    "portrait" => Color32::from_rgb(198, 114, 121),
                    "sound" => Color32::from_rgb(52, 164, 126),
                    _ => Color32::from_rgb(167, 131, 60),
                },
            );
        }
        p.vline(
            x(self.elapsed),
            rect.y_range(),
            egui::Stroke::new(2.0_f32, ui.visuals().text_color()),
        );
        p.circle_filled(
            egui::pos2(x(self.elapsed), rect.top() + 4.),
            4.,
            ui.visuals().text_color(),
        );
        if let Some(pos) = response.interact_pointer_pos().filter(|_| !self.record) {
            self.stop();
            self.elapsed = (((pos.x - x(0.)) / w).clamp(0., 1.) as f64) * end;
        }
    }
}

impl Panel for Rhythm {
    fn draw(&mut self, a: &mut App, ui: &mut egui::Ui) -> Result<Action> {
        ui.horizontal_wrapped(|ui| {
            tool_tab(ui, &mut self.editing, true, t("rhythm"));
            tool_tab(ui, &mut self.editing, false, t("sync"));
            ui.separator();
            ui.strong(label(&a.project, &self.line));
            ui.weak(field(&self.line, "id"));
        });
        if self.editing || self.record {
            ui.weak(t("beat_note"));
            ui.add_enabled_ui(!self.play, |ui| {
                let pick =
                    |ui: &mut egui::Ui, row: &mut Value, k: &str, label: &str, opts: &str| {
                        let options = a.catalog.options(opts, row, &[], &[]);
                        crate::forms::pick(ui, row, k, &key(label), options);
                    };
                if ui.available_width() >= 650. {
                    ui.columns(3, |cols| {
                        pick(
                            &mut cols[0],
                            &mut self.face,
                            "character",
                            "cue.character",
                            "character",
                        );
                        pick(
                            &mut cols[1],
                            &mut self.face,
                            "portrait",
                            "cue.face",
                            "portrait",
                        );
                        pick(
                            &mut cols[2],
                            &mut self.sound,
                            "name",
                            "cue.audio",
                            "sound_name",
                        );
                    });
                } else {
                    cues::details(ui, &a.catalog, &mut self.face);
                    cues::details(ui, &a.catalog, &mut self.sound);
                }
            });
        }
        let mut align_now = false;
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!self.play, |ui| {
                ui.label(t("char_speed"));
                if ui
                    .add(egui::DragValue::new(&mut self.pace).range(1..=200))
                    .changed()
                {
                    self.line["text_speed"] = json!(self.pace);
                }
                ui.separator();
                if self.editing && ui.add(primary(ui, "record")).clicked() {
                    self.line["text_speed"] = json!(self.pace);
                    self.start(&a.current, true);
                }
                if ui.button(t("replay")).clicked() {
                    self.start(&a.current, false);
                }
                if self.voice.is_some() {
                    align_now = ui.button(t("fit")).clicked();
                }
            });
            if self.play && ui.add(primary(ui, "stop")).clicked() {
                self.stop();
            }
            if !self.warn.is_empty() {
                ui.colored_label(ui.visuals().warn_fg_color, &self.warn);
            }
        });
        if align_now {
            align(&mut self.line, self.voice.unwrap())?;
            self.pace = speed(&self.line) as i64;
        }
        let total = length(&self.line);
        let end = self.voice.unwrap_or(0.).max(total).max(0.25);
        if self.play {
            let now = Instant::now();
            let buffering = self.audio.buffering();
            self.audio.update_at(
                &a.project,
                &a.tools_panel.game_directory(),
                true,
                self.elapsed + self.held.map_or(0., |start| start.elapsed().as_secs_f64()),
            );
            // Opening the Windows output stream can block for a full second.
            // Measure playback from the moment the first sample is ready.
            if !buffering && !self.audio.buffering() && self.held.is_none() {
                self.elapsed += now.duration_since(self.last).as_secs_f64();
            }
            let now = if buffering { Instant::now() } else { now };
            self.last = now;
            if self.record {
                use egui::Key;
                if ui.input(|i| i.key_pressed(Key::Space))
                    && self.held.is_none()
                    && !self.audio.buffering()
                {
                    self.held = Some(now);
                }
                if !ui.input(|i| i.key_down(Key::Space)) {
                    if let Some(first) = self.held.take() {
                        let dur = first.elapsed().as_secs_f64().clamp(0.01, 60.);
                        self.tap("pause", dur)?;
                        self.elapsed += dur;
                    }
                }
                for (key, kind) in [(Key::P, "portrait"), (Key::S, "sound"), (Key::K, "shock")] {
                    if ui.input(|i| i.key_pressed(key)) {
                        self.tap(kind, 0.)?;
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    ui.strong(t(if self.held.is_some() {
                        "holding"
                    } else {
                        "tapping"
                    }));
                    let mut add = None;
                    for (k, kind) in [("P", "portrait"), ("S", "sound"), ("K", "shock")] {
                        if ui.button(format!("{k} · {}", t(kind))).clicked() {
                            add = Some(kind);
                        }
                    }
                    if let Some(kind) = add {
                        if let Err(e) = self.tap(kind, 0.) {
                            self.warn = e.to_string();
                            self.stop();
                        }
                    }
                });
            }
            if self.held.is_none()
                && self.elapsed >= self.voice.unwrap_or_default().max(length(&self.line)) + 0.15
            {
                self.stop();
                self.elapsed = end;
            }
            ui.ctx().request_repaint_after(Duration::from_millis(15));
        }
        if let Some(e) = self.audio.warnings().last() {
            ui.weak(e);
        }
        ui.separator();
        let text = visible(field(&self.line, "text"));
        let shown = (typing_time(&self.line, self.elapsed) * speed(&self.line)).floor() as usize;
        let byte = text
            .grapheme_indices(true)
            .nth(shown)
            .map_or(text.len(), |v| v.0);
        let mut job = egui::text::LayoutJob::default();
        for (s, color) in [
            (&text[..byte], ui.visuals().strong_text_color()),
            (&text[byte..], ui.visuals().weak_text_color()),
        ] {
            job.append(
                s,
                0.,
                egui::TextFormat::simple(egui::FontId::proportional(21.), color),
            )
        }
        ui.label(job);
        self.ruler(ui, end);
        ui.horizontal_wrapped(|ui| {
            ui.monospace(format!("{:.2} / {end:.2} s", self.elapsed));
            ui.label(format!("{} {total:.2} s", t("captions")));
            if let Some(v) = self.voice {
                ui.label(format!("{} {v:.2} s", t("voice")));
                let change = v - total;
                let color = if change.abs() > 0.25 {
                    ui.visuals().warn_fg_color
                } else {
                    ui.visuals().text_color()
                };
                ui.colored_label(color, format!("{} {change:+.2} s", t("difference")));
            }
        });
        let mut change = None;
        let mut erase = None;
        scroll(ui, 0.23, |ui| {
            for (at, (seconds, c)) in dialogue::timeline(&self.line).iter().enumerate() {
                let Some(idx) = self.line["cues"]
                    .as_array()
                    .and_then(|rows| rows.iter().position(|v| std::ptr::eq(v, *c)))
                else {
                    continue;
                };
                let current = self
                    .anchors
                    .binary_search_by_key(&c["at"].as_u64().unwrap_or_default(), |a| {
                        a.scalar as u64
                    })
                    .unwrap_or_default();
                ui.push_id(at, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let color = if self.voice.is_some_and(|v| v < *seconds) {
                            ui.visuals().warn_fg_color
                        } else {
                            ui.visuals().text_color()
                        };
                        ui.colored_label(
                            color,
                            format!(
                                "{seconds:.2} s   {} 「{}」",
                                t(field(c, "type")),
                                field(c, "word")
                            ),
                        );
                        ui.add_enabled_ui(!self.play, |ui| {
                            if ui
                                .add_enabled(current > 0, egui::Button::new("←"))
                                .clicked()
                            {
                                change = Some((idx, self.anchors[current - 1].value(&self.line)));
                            }
                            if ui
                                .add_enabled(
                                    current + 1 < self.anchors.len(),
                                    egui::Button::new("→"),
                                )
                                .clicked()
                            {
                                change = Some((idx, self.anchors[current + 1].value(&self.line)));
                            }
                            if ui.button(t("at_cursor")).clicked() {
                                if let Some(j) = aim(&self.line, &self.anchors, self.elapsed) {
                                    change = Some((idx, self.anchors[j].value(&self.line)));
                                }
                            }
                            if ui.button("×").on_hover_text(t("remove")).clicked() {
                                erase = Some(idx);
                            }
                        });
                        let value = match field(c, "type") {
                            "pause" | "shock" => {
                                format!("{:.2} s", c["duration"].as_f64().unwrap_or(0.))
                            }
                            "sound" => field(c, "name").to_owned(),
                            _ => field(c, "portrait").into(),
                        };
                        ui.weak(value);
                    });
                });
            }
        });
        if let Some((idx, at)) = change {
            for k in ["word", "at"] {
                self.line["cues"][idx][k] = at[k].clone();
            }
        }
        if let Some(idx) = erase {
            let rows = self.line["cues"].as_array_mut().unwrap();
            rows.remove(idx);
            if rows.is_empty() {
                self.line.as_object_mut().unwrap().remove("cues");
            }
        }
        ui.separator();
        let mut apply = false;
        let mut reset = false;
        let changed = self.line != a.story()["nodes"][a.selected];
        ui.horizontal_wrapped(|ui| {
            reset = ui
                .add_enabled(
                    changed || self.elapsed > 0. || self.play,
                    egui::Button::new(t("reset")),
                )
                .clicked();
            apply = ui
                .add_enabled(
                    !self.play && changed,
                    if changed {
                        primary(ui, "commit")
                    } else {
                        egui::Button::new(t("commit"))
                    },
                )
                .clicked();
        });
        if reset {
            self.stop();
            *self = Self::new(a, self.editing)?;
        }
        if apply {
            let mut s = a.story().clone();
            s["nodes"][a.selected] = self.line.clone();
            return Ok(Action::Apply(s));
        }
        Ok(Action::Stay)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "local voiced project and package under LOM_LIVE_QA"]
    fn caption_alignment_decodes_the_assigned_take_and_keeps_performance_points() {
        let root = PathBuf::from(std::env::var_os("LOM_LIVE_QA").unwrap());
        for name in ["voiced", "voiced.lommod"] {
            let project = Project::open(&root.join(name)).unwrap();
            let n = nodes(&project.stories["main"])
                .iter()
                .find(|n| n["id"] == "test")
                .unwrap();
            let mut current = n.clone();
            let seconds = voice_duration(&project, n).unwrap();
            assert!(seconds > delay(n) && seconds.is_finite());
            align(&mut current, seconds).unwrap();
            let next = length(&current);
            assert!((next - seconds).abs() < (length(n) - seconds).abs());
            assert_eq!(current["cues"], n["cues"]);
            assert_eq!(current["voice"], n["voice"]);
            assert_eq!(current["_editor"], n["_editor"]);
            eprintln!(
                "{name}: voice {seconds:.3}s, captions {:.3}s to {next:.3}s",
                length(n)
            );
        }
    }

    #[test]
    fn batched_anchors_match_individual_selection_even_around_markup() {
        for text in [
            "",
            " 山   雨，风。",
            "雨<b>落</b> e\u{301}来 👩‍👩‍👧‍👦",
            "x < y，天{speed=2}冷{w=1}。\n又下雨了。",
            "【当前称呼】，请留步！【当前称呼】",
            "{外{内}后}a <??>额<3",
            "掉{半个标签",
            "👉🏽 1️⃣ 🙂\r\n🇨🇳",
            "E\u{20dd}x<color=#c61>甲</color>乙",
        ] {
            for address in [json!({}), Value::Null] {
                let line = json!({"text":text,"address":address,"type":"say","text_speed":10});
                let valid: Vec<_> = text
                    .grapheme_indices(true)
                    .filter(|(byte, _)| {
                        !dialogue::TAG
                            .find_iter(text)
                            .any(|t| t.range().contains(byte))
                    })
                    .enumerate()
                    .filter_map(|(i, (b, w))| cues::anchor(&line, b..b + w.len()).map(|a| (i, a)))
                    .collect();
                let compact = anchors(&line);
                assert_eq!(
                    compact
                        .iter()
                        .map(|a| (a.visible, a.value(&line)))
                        .collect::<Vec<_>>(),
                    valid,
                    "{text}"
                );
                for index in 0..=text.chars().count() + 1 {
                    let expected = valid
                        .iter()
                        .enumerate()
                        .min_by_key(|(_, row)| row.0.abs_diff(index))
                        .map(|(i, _)| i);
                    assert_eq!(aim(&line, &compact, index as f64 / 10.), expected);
                }
            }
        }
    }

    #[test]
    fn rhythm_skips_markup_preserves_grapheme_boundaries_and_repeated_chinese() {
        let mut line = json!({"type":"say","text":"<b>来</b>e\u{301}来","text_speed":2});
        let a = anchors(&line);
        assert_eq!(a.len(), 3);
        assert_eq!(a[1].value(&line)["word"], "e\u{301}");
        assert_eq!(aim(&line, &a, 1.), Some(2));
        let first = a[0].value(&line);
        assert!(cues::add(&mut line, &first, "pause"));
        assert_eq!(aim(&line, &a, 1.), Some(1));
        align(&mut line, 1.3).unwrap();
        assert_eq!(line["text_speed"], 3);
        assert!((length(&line) - 1.3).abs() < 0.01);
        assert!(align(&mut line, 0.25).is_err());
    }
}
