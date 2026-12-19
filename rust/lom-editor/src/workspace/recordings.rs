//! Match clips using stable IDs first. Nothing is written until the user
//! confirms the checked rows; old takes remain project assets on revision.
use super::*;
use crate::i18n::key;
use anyhow::{ensure, Result};

pub(super) fn voiced(n: &Value) -> bool {
    n["type"] == "say" && n["voice"].as_str().is_some_and(|id| !id.is_empty())
}
pub(super) fn speaker(n: &Value) -> &str {
    if n["mode"] == "offscreen" {
        n["speaker_name"].as_str().unwrap_or_default()
    } else if n["mode"] == "narrative" {
        ""
    } else {
        n["character"].as_str().unwrap_or_default()
    }
}
fn stamp(n: &Value) -> Value {
    let mut take =
        json!({"text":n["text"],"speaker":speaker(n),"voice":n["voice"],"mode":n["mode"]});
    if let Some(group) = n.get("address") {
        take["address"] = group.clone();
    }
    take
}
pub(super) fn stale(n: &Value) -> bool {
    let old = &n["_editor"]["recording"];
    voiced(n)
        && old["voice"] == n["voice"]
        && (old["text"] != n["text"]
            || old["address"] != n["address"]
            || old["speaker"] != speaker(n)
            || old["mode"] != n["mode"])
}
pub(super) fn acknowledge(n: &mut Value) {
    n["_editor"]["recording"] = stamp(n);
    if let Some(o) = n["_editor"].as_object_mut() {
        o.remove("retake");
    }
}
pub(super) fn reconcile(old: &Value, new: &mut Value) {
    if old["type"] != "say" || new["type"] != "say" || old["id"] != new["id"] {
        return;
    }
    if !voiced(new) {
        if let Some(o) = new.get_mut("_editor").and_then(Value::as_object_mut) {
            o.remove("recording");
            o.remove("retake");
        }
    } else if new["voice"] != old["voice"] {
        if new["_editor"]["recording"]["voice"] != new["voice"] {
            acknowledge(new);
        }
    } else if new["_editor"]["recording"]["voice"] != new["voice"]
        && (old["text"] != new["text"]
            || old["address"] != new["address"]
            || speaker(old) != speaker(new)
            || old["mode"] != new["mode"])
    {
        new["_editor"]["recording"] = stamp(old);
    }
}
fn queued(n: &Value) -> bool {
    stale(n) && n["_editor"]["retake"] == true
}

#[derive(Default, Debug, PartialEq, Eq, Clone, Copy)]
enum Edit {
    #[default]
    None,
    Bind,
    Keep,
    Queue,
    Unqueue,
}
pub(super) struct Dialog {
    chapter: String,
    rev: u64,
    files: Vec<PathBuf>,
    rows: Vec<Row>,
    person: String,
    mode: usize,
    review_only: bool,
}
struct Row {
    index: usize,
    hits: Vec<usize>,
    pick: Option<usize>,
    chosen: Edit,
}
fn base(p: &Path) -> String {
    p.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .trim()
        .to_lowercase()
}
pub(super) fn who(p: &Project, n: &Value) -> String {
    let id = speaker(n);
    if id.is_empty() {
        return tr("旁白");
    }
    preview::character_display_name(p, id)
}
fn matches(p: &Project, chapter: &str, files: &[PathBuf], mode: usize) -> Vec<Row> {
    let mut by_name = BTreeMap::<String, Vec<usize>>::new();
    for (i, path) in files.iter().enumerate() {
        by_name.entry(base(path)).or_default().push(i);
    }
    let mut rows = Vec::new();
    let mut count = vec![0usize; files.len()];
    let mut people = BTreeMap::<String, String>::new();
    for (index, n) in p.stories[chapter]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        if n["type"] != "say" {
            continue;
        }
        let id = n["id"].as_str().unwrap_or_default().to_lowercase();
        let raw = speaker(n).to_lowercase();
        let person = people
            .entry(raw.clone())
            .or_insert_with(|| who(p, n).to_lowercase())
            .clone();
        let keys = match mode {
            0 => vec![
                id.clone(),
                (index + 1).to_string(),
                format!("{:03}", index + 1),
                format!("{:04}", index + 1),
                format!("{}_{id}", chapter.to_lowercase()),
            ],
            1 => vec![
                raw.clone(),
                person.clone(),
                format!("{raw}_{id}"),
                format!("{person}_{id}"),
                format!("{raw}_{:03}", index + 1),
                format!("{person}_{:03}", index + 1),
            ],
            _ => {
                let mut names = vec![
                    n["text"].as_str().unwrap_or("").trim().to_lowercase(),
                    n["_editor"]["recording_file"]
                        .as_str()
                        .unwrap_or_default()
                        .to_lowercase(),
                ];
                if let Some(voice) = n["voice"].as_str().and_then(|s| s.strip_prefix("user:")) {
                    names.push(voice.to_lowercase());
                    if let Some(meta) = p
                        .assets
                        .get(&format!("assets/user/audio/{voice}/content.json"))
                        .and_then(|m| m.json().ok())
                    {
                        if let Some(file) = meta["files"]["main"].as_str() {
                            names.push(base(Path::new(file)));
                        }
                    }
                }
                names
            }
        };
        let hits = keys
            .iter()
            .filter(|k| !k.is_empty())
            .filter_map(|k| by_name.get(k))
            .flatten()
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        for i in &hits {
            count[*i] += 1;
        }
        rows.push(Row {
            index,
            hits,
            pick: None,
            chosen: Edit::None,
        });
    }
    for row in &mut rows {
        if row.hits.len() == 1 && count[row.hits[0]] == 1 {
            row.pick = Some(row.hits[0]);
            if !voiced(&p.stories[chapter]["nodes"][row.index]) {
                row.chosen = Edit::Bind;
            }
        }
    }
    rows
}
fn apply(p: &Project, d: &Dialog) -> Result<(Value, lom_core::project::Assets)> {
    let mut assets = p.assets.clone();
    let mut refs = BTreeMap::new();
    let mut story = p.stories[&d.chapter].clone();
    for row in &d.rows {
        if row.chosen == Edit::None {
            continue;
        }
        let n = &mut story["nodes"][row.index];
        ensure!(n["type"] == "say", "{}", key("review.changed"));
        match row.chosen {
            Edit::Bind => {
                let i = row.pick.context(key("record.missing"))?;
                let path = d.files.get(i).context(key("record.missing"))?;
                if let std::collections::btree_map::Entry::Vacant(e) = refs.entry(i) {
                    let file =
                        file_drop::File::load(path).with_context(|| path.display().to_string())?;
                    ensure!(file.audio, "{}", key("drop.unsupported"));
                    e.insert(file.attach(&mut assets)?);
                }
                n["voice"] = json!(refs[&i]);
                acknowledge(n);
                n["_editor"]["recording_file"] = json!(base(path));
            }
            Edit::Keep => acknowledge(n),
            Edit::Queue | Edit::Unqueue => {
                n["_editor"]["retake"] = json!(row.chosen == Edit::Queue)
            }
            Edit::None => {}
        }
    }
    Ok((story, assets))
}
fn script(p: &Project, person: &str) -> String {
    let mut text = format!("# {}\n", key("record.list"));
    let mut groups = BTreeMap::<String, Vec<String>>::new();
    for (chapter, s) in &p.stories {
        for n in s["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|n| queued(n))
        {
            if !person.is_empty() && speaker(n) != person {
                continue;
            }
            let prev = &n["_editor"]["recording"];
            let single = |v: &Value| v.as_str().unwrap_or("").replace(['\n', '\r'], " ");
            groups.entry(who(p, n)).or_default().push(format!(
                "* {chapter} / {}  {} → {}\n",
                single(&n["id"]),
                single(&prev["text"]),
                single(&n["text"])
            ));
        }
    }
    for (name, items) in groups {
        text.push_str(&format!("\n## {name}\n\n"));
        text.push_str(&items.concat());
    }
    text
}
impl App {
    pub(super) fn begin_recordings(&mut self, files: Vec<PathBuf>) {
        if !self.apply_pending_drafts() {
            return;
        }
        self.track();
        self.flush();
        let review_only = files.is_empty()
            && self.story()["nodes"]
                .as_array()
                .is_some_and(|ns| ns.iter().any(stale));
        self.recordings = Some(Dialog {
            chapter: self.current.clone(),
            rev: self.document_revision,
            rows: matches(&self.project, &self.current, &files, 0),
            files,
            person: String::new(),
            mode: 0,
            review_only,
        });
    }
    pub(super) fn recording_action(&mut self, ui: &mut egui::Ui) {
        if ui.button(key("record.open")).clicked() {
            ui.close();
            self.begin_recordings(vec![]);
        }
    }
    fn commit_recordings(&mut self, d: &Dialog) -> Result<()> {
        ensure!(
            d.chapter == self.current && d.rev == self.document_revision,
            "{}",
            key("review.changed")
        );
        let (story, assets) = apply(&self.project, d)?;
        self.media_edit(&d.chapter, d.rev, story, assets)
    }
    pub(super) fn recordings_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.recordings.take() else {
            return;
        };
        if d.rev != self.document_revision || d.chapter != self.current {
            self.status = key("review.changed");
            self.audio.stop();
            return;
        }
        let mut open = true;
        let mut commit = false;
        let mut export = false;
        let mut seek = None;
        let mut play_file = None;
        let mut play_voice = None;
        egui::Window::new(key("record.open"))
            .id(egui::Id::new("take-sheet"))
            .open(&mut open)
            .default_size([815., 550.])
            .show(ctx, |ui| {
                let nodes = &self.project.stories[&self.current]["nodes"];
                ui.strong(&d.chapter);
                ui.small(key("record.hint"));
                let old_mode = d.mode;
                let mut rescan = false;
                ui.horizontal_wrapped(|ui| {
                    if ui.button(key("record.select")).clicked() {
                        if let Some(files) = rfd::FileDialog::new()
                            .add_filter("WAV / OGG", &["wav", "ogg"])
                            .pick_files()
                        {
                            for p in files {
                                if !d.files.contains(&p) {
                                    d.files.push(p);
                                }
                            }
                            rescan = true;
                            d.review_only = false;
                        }
                    }
                    ui.label(d.files.len().to_string());
                    for (i, k) in ["record.by_id", "record.by_speaker", "record.by_name"]
                        .iter()
                        .enumerate()
                    {
                        ui.selectable_value(&mut d.mode, i, key(k));
                    }
                });
                if rescan || old_mode != d.mode {
                    d.rows = matches(&self.project, &d.chapter, &d.files, d.mode);
                }
                let people = d
                    .rows
                    .iter()
                    .filter_map(|r| {
                        let n = &nodes[r.index];
                        let c = speaker(n);
                        (!c.is_empty()).then(|| c.to_owned())
                    })
                    .collect::<BTreeSet<_>>();
                let count = d.rows.iter().filter(|r| stale(&nodes[r.index])).count();
                ui.horizontal_wrapped(|ui| {
                    egui::ComboBox::from_id_salt("record_who")
                        .selected_text(if d.person.is_empty() {
                            key("record.everyone")
                        } else {
                            preview::character_display_name(&self.project, &d.person)
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut d.person,
                                String::new(),
                                key("record.everyone"),
                            );
                            for c in &people {
                                ui.selectable_value(
                                    &mut d.person,
                                    c.clone(),
                                    preview::character_display_name(&self.project, c),
                                );
                            }
                        });
                    ui.checkbox(
                        &mut d.review_only,
                        format!("{} ({count})", key("record.pending")),
                    );
                    if ui.button(tr("停止试听")).clicked() {
                        self.audio.stop();
                    }
                });
                let indices = d
                    .rows
                    .iter()
                    .enumerate()
                    .filter_map(|(i, r)| {
                        let n = &nodes[r.index];
                        ((!d.review_only || stale(n))
                            && (d.person.is_empty() || speaker(n) == d.person))
                            .then_some(i)
                    })
                    .collect::<Vec<_>>();
                let height = ui.text_style_height(&egui::TextStyle::Body) * 5.0 + 36.;
                let filename = |i: usize| {
                    d.files
                        .get(i)
                        .and_then(|p| p.file_name())
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| key("record.none"))
                };
                egui::ScrollArea::vertical()
                    .max_height(ctx.content_rect().height() * 0.48)
                    .show_rows(ui, height, indices.len(), |ui, range| {
                        for i in range {
                            let r = &mut d.rows[indices[i]];
                            let n = &nodes[r.index];
                            ui.push_id(r.index, |ui| {
                                ui.set_min_height(height - 2.);
                                let old = voiced(n);
                                let state = if r.hits.is_empty() {
                                    "record.missing"
                                } else if r.hits.len() > 1 || r.pick.is_none() {
                                    "record.duplicate"
                                } else {
                                    "record.unique"
                                };
                                ui.horizontal(|ui| {
                                    if ui
                                        .link(format!(
                                            "{} · {} · {}",
                                            r.index + 1,
                                            n["id"].as_str().unwrap_or_default(),
                                            who(&self.project, n)
                                        ))
                                        .clicked()
                                    {
                                        seek = Some(r.index);
                                    }
                                    if old {
                                        ui.label(key("record.bound"));
                                        if ui
                                            .small_button(tr("试听音频"))
                                            .on_hover_text(n["voice"].as_str().unwrap_or_default())
                                            .clicked()
                                        {
                                            play_voice = n["voice"].as_str().map(str::to_owned);
                                        }
                                    }
                                    if stale(n) {
                                        ui.colored_label(
                                            ui.visuals().warn_fg_color,
                                            key(if queued(n) {
                                                "record.queued"
                                            } else {
                                                "record.pending"
                                            }),
                                        );
                                    }
                                    ui.small(key(state));
                                });
                                ui.add(
                                    egui::Label::new(n["text"].as_str().unwrap_or_default())
                                        .truncate(),
                                )
                                .on_hover_text(n["text"].as_str().unwrap_or(""));
                                if stale(n) {
                                    let prev = &n["_editor"]["recording"];
                                    let line = format!(
                                        "{} · {}",
                                        prev["speaker"].as_str().unwrap_or_default(),
                                        prev["text"].as_str().unwrap_or_default()
                                    );
                                    ui.add(
                                        egui::Label::new(egui::RichText::new(&line).weak())
                                            .truncate(),
                                    )
                                    .on_hover_text(line);
                                    ui.horizontal(|ui| {
                                        for (op, k) in [
                                            (Edit::Keep, "record.keep"),
                                            if queued(n) {
                                                (Edit::Unqueue, "record.remove")
                                            } else {
                                                (Edit::Queue, "record.queue")
                                            },
                                        ] {
                                            if ui.selectable_label(r.chosen == op, key(k)).clicked()
                                            {
                                                r.chosen =
                                                    if r.chosen == op { Edit::None } else { op };
                                            }
                                        }
                                    });
                                }
                                ui.horizontal(|ui| {
                                    let before = r.pick;
                                    egui::ComboBox::from_id_salt("candidate")
                                        .width(215.)
                                        .selected_text(filename(r.pick.unwrap_or(usize::MAX)))
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(
                                                &mut r.pick,
                                                None,
                                                key("record.none"),
                                            );
                                            for j in r.hits.iter().copied().chain(
                                                (0..d.files.len()).filter(|j| !r.hits.contains(j)),
                                            ) {
                                                let prefix =
                                                    if r.hits.contains(&j) { "✓ " } else { "" };
                                                ui.selectable_value(
                                                    &mut r.pick,
                                                    Some(j),
                                                    format!("{prefix}{}", d.files[j].display()),
                                                );
                                            }
                                        });
                                    if before != r.pick {
                                        r.chosen = Edit::None;
                                    }
                                    if let Some(i) = r.pick {
                                        if ui.small_button(tr("试听音频")).clicked() {
                                            play_file = Some(i);
                                        }
                                        let mut bind = r.chosen == Edit::Bind;
                                        if ui
                                            .checkbox(
                                                &mut bind,
                                                key(if old {
                                                    "record.overwrite"
                                                } else {
                                                    "record.bind"
                                                }),
                                            )
                                            .changed()
                                        {
                                            r.chosen = if bind { Edit::Bind } else { Edit::None };
                                        }
                                    }
                                });
                                ui.separator();
                            });
                        }
                    });
                let pending = d.rows.iter().filter(|r| r.chosen != Edit::None).count();
                let shown = indices
                    .iter()
                    .filter(|&&i| d.rows[i].chosen != Edit::None)
                    .count();
                ui.horizontal_wrapped(|ui| {
                    if ui.button(key("record.uncheck")).clicked() {
                        for r in &mut d.rows {
                            r.chosen = Edit::None;
                        }
                    }
                    if ui
                        .add_enabled(
                            pending > 0 && shown == pending,
                            egui::Button::new(format!(
                                "{} ({shown}/{pending})",
                                key("record.apply")
                            )),
                        )
                        .clicked()
                    {
                        commit = true;
                    }
                    if shown != pending {
                        ui.small(key("record.hidden"));
                    }
                    if ui
                        .add_enabled(pending == 0, egui::Button::new(key("record.export")))
                        .clicked()
                    {
                        export = true;
                    }
                });
            });
        if let Some(i) = seek {
            self.select_step(i, false, false);
        }
        if play_file.is_some() || play_voice.is_some() {
            self.stop_preview();
            self.audio.stop();
            let result = if let Some(path) = play_file.and_then(|i| d.files.get(i)) {
                self.audio.play(path)
            } else if let Some(v) = play_voice {
                self.audio.play_content(&self.project, &v)
            } else {
                Ok(())
            };
            if let Err(e) = result {
                self.error = Some(crate::error_ui::capture(e));
            }
        }
        if export {
            if let Some(path) = rfd::FileDialog::new()
                .set_file_name("retakes.md")
                .add_filter("Markdown", &["md"])
                .save_file()
            {
                match lom_core::project::atomic_write(
                    &path,
                    script(&self.project, &d.person).as_bytes(),
                ) {
                    Ok(()) => self.status = path.display().to_string(),
                    Err(e) => self.error = Some(crate::error_ui::capture(e)),
                }
            }
        }
        if commit {
            match self.commit_recordings(&d) {
                Ok(()) => open = false,
                Err(e) => self.error = Some(crate::error_ui::capture(e)),
            }
        }
        if open {
            self.recordings = Some(d);
        } else {
            self.audio.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wav(sample: i16, samples: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + samples * 2).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&8000u32.to_le_bytes());
        bytes.extend_from_slice(&16000u32.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&(samples * 2).to_le_bytes());
        for _ in 0..samples {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        bytes
    }

    fn fixture() -> App {
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = App::new(&cc, None, None);
        app.recovery_candidates.clear();
        app.auto_save_project = false;
        app.current = "main".into();
        app.project = Project::new();
        app.project.stories.get_mut("main").unwrap()["nodes"] = json!([
            {"id":"say1","type":"say","mode":"narrative","text":"同一句"},
            {"id":"say2","type":"say","mode":"narrative","text":"同一句"},
            {"id":"say3","type":"say","mode":"narrative","text":"三"},
            {"id":"say4","type":"say","mode":"narrative","text":"原音"},
            {"id":"fin","type":"end"}
        ]);
        app.track();
        app.flush();
        app
    }
    #[test]
    fn one_confirmation_only_attaches_unambiguous_unbound_takes_and_undo_is_atomic() {
        let dir = tempfile::tempdir().unwrap();
        let file = |folder: &str, name: &str, sample: i16| {
            let dest = dir.path().join(folder);
            std::fs::create_dir_all(&dest).unwrap();
            let path = dest.join(format!("{name}.wav"));
            std::fs::write(&path, wav(sample, 800)).unwrap();
            path
        };
        let mut app = fixture();
        app.recovery_dir = dir.path().join("recovery");
        let prior = file("old", "say4", 12);
        let old = file_drop::File::load(&prior)
            .unwrap()
            .attach(&mut app.project.assets)
            .unwrap();
        app.project.stories.get_mut("main").unwrap()["nodes"][3]["voice"] = json!(old);
        app.track();
        app.flush();
        let initial = app.story().clone();
        let clip = file("a", "say1", 32);
        app.begin_recordings(vec![
            clip.clone(),
            file("a", "say2", 31),
            file("b", "say2", 15),
            file("a", "say4", 16),
        ]);
        let d = app.recordings.take().unwrap();
        assert_eq!(d.rows[0].chosen, Edit::Bind);
        assert_eq!(d.rows[1].hits.len(), 2);
        assert_eq!(d.rows[2].hits.len(), 0);
        assert_eq!(d.rows[3].pick, Some(3));
        assert!(d.rows.iter().skip(1).all(|r| r.chosen == Edit::None));
        app.commit_recordings(&d).unwrap();
        assert_eq!(app.story()["nodes"][3]["voice"], old);
        let n = &app.story()["nodes"][0];
        assert!(voiced(n) && !stale(n));
        let voice = n["voice"].as_str().unwrap().to_owned();
        std::fs::rename(&clip, dir.path().join("moved.wav")).unwrap();
        let mut audition = crate::audio::Player::preparer();
        audition.play_content(&app.project, &voice).unwrap();
        assert_eq!(
            std::fs::read(audition.prepared_file().unwrap()).unwrap(),
            wav(32, 800)
        );
        let dest = dir.path().join("edit");
        app.project.clone().save_to(&dest).unwrap();
        let saved = Project::open(&dest).unwrap();
        assert_eq!(saved.stories["main"]["nodes"][0]["voice"], voice);
        assert!(saved.assets.len() >= 4);
        app.undo();
        assert_eq!(app.story(), &initial);
        assert_eq!(app.project.assets.len(), 2);
        app.redo();
        assert!(voiced(&app.story()["nodes"][0]));
    }
    #[test]
    fn changed_address_can_invalidate_the_same_spoken_template() {
        let mut before = json!({"id":"rain","type":"say","text":"【当前称呼】","voice":"user:voice","address":{"fallback":"师兄"}});
        acknowledge(&mut before);
        let mut after = before.clone();
        after["address"]["fallback"] = json!("师弟");
        reconcile(&before, &mut after);
        assert!(stale(&after));
        acknowledge(&mut after);
        assert!(!stale(&after));
    }

    #[test]
    fn text_and_speaker_mark_stale_and_keep_or_undo_clears_retake() {
        let mut app = fixture();
        let mut line = app.story()["nodes"][0].clone();
        line["voice"] = json!("user:old.take");
        app.replace_authored_step(line, None);
        app.flush();
        let original = app.story()["nodes"][0].clone();
        let mut actor = original.clone();
        actor["mode"] = json!("character");
        actor["character"] = json!("girl5");
        app.replace_authored_step(actor, None);
        app.flush();
        assert!(stale(&app.story()["nodes"][0]));
        app.undo();
        assert!(!stale(&app.story()["nodes"][0]));
        let mut line = original.clone();
        line["text"] = json!("改稿");
        app.replace_authored_step(line, None);
        app.flush();
        let mut queued_line = app.story()["nodes"][0].clone();
        queued_line["_editor"]["retake"] = true.into();
        app.replace_authored_step(queued_line, None);
        app.flush();
        let text = script(&app.project, "");
        assert!(text.contains("同一句 → 改稿") && text.contains("say1") && !text.contains("say2"));
        let mut keep = app.story()["nodes"][0].clone();
        acknowledge(&mut keep);
        app.replace_authored_step(keep, None);
        app.flush();
        assert!(!script(&app.project, "").contains("say1"));
        app.undo();
        assert!(queued(&app.story()["nodes"][0]));
        app.undo();
        app.undo();
        assert_eq!(app.story()["nodes"][0], original);
        let mut legacy = original.clone();
        legacy.as_object_mut().unwrap().remove("_editor");
        let mut next = legacy.clone();
        next["text"] = json!("新文");
        reconcile(&legacy, &mut next);
        assert!(stale(&next));
        next["voice"] = json!("user:new.take");
        reconcile(&legacy, &mut next);
        assert!(!stale(&next));
    }
}
