//! Align pasted dialogue with the existing say nodes. IDs are authoritative,
//! unnumbered text is only proposed within monotone, unambiguous gaps.
//! No missing input line is a request to delete a branch, a cue or a voice.
use super::*;
#[derive(Clone)]
struct Line {
    index: usize,
    id: String,
    name: String,
    who: String,
    text: String,
}
#[derive(Clone, Debug)]
struct Change {
    id: Option<String>,
    speaker: String,
    text: String,
    target: Option<usize>,
    accepted: bool,
    certain: bool,
}
fn parse(text: &str, names: &BTreeSet<String>) -> Result<Vec<Change>> {
    ensure!(text.len() <= 8 * 1024 * 1024, "{}", t("limit"));
    let mut rows = vec![];
    for line in text
        .trim_start_matches('\u{feff}')
        .lines()
        .filter(|l| !l.trim().is_empty())
    {
        let (id, body) = match line
            .trim_start()
            .strip_prefix('[')
            .and_then(|s| s.split_once(']'))
        {
            Some((id, rest)) if !id.is_empty() && rest.starts_with(char::is_whitespace) => {
                (Some(id.to_owned()), rest.strip_prefix(' ').unwrap_or(rest))
            }
            _ => (None, line),
        };
        let (speaker, body) = match body.split_once(['：', ':']) {
            Some((name, words)) if id.is_none() && names.contains(name.trim()) => {
                (name.trim().to_owned(), words.trim_start())
            }
            _ => (String::new(), body),
        };
        let text = if id.is_some() {
            revision::unescape(body)
        } else {
            body.to_owned()
        };
        ensure!(!text.trim().is_empty(), "{}", t("blank"));
        rows.push(Change {
            id,
            speaker,
            text,
            target: None,
            accepted: false,
            certain: false,
        });
    }
    ensure!(!rows.is_empty(), "{}", t("blank"));
    ensure!(rows.len() <= 50_000, "{}", t("limit"));
    Ok(rows)
}
fn matches(line: &Line, r: &Change) -> bool {
    r.speaker.is_empty() || r.speaker == line.name || r.speaker == line.who
}
/// Unique lines are anchors. Reordered or ambiguous text never steals a
/// numbered line. Equal-length gaps can be reviewed by position; when the
/// lengths differ no subsequent dialogue is shifted to make up the difference.
fn align(lines: &[Line], text: &str) -> Result<Vec<Change>> {
    let mut ids = BTreeMap::new();
    let mut names = BTreeSet::new();
    let mut exact = BTreeMap::<&str, Option<usize>>::new();
    for (i, n) in lines.iter().enumerate() {
        ids.insert(n.id.as_str(), i);
        names.insert(n.name.clone());
        names.insert(n.who.clone());
        exact
            .entry(&n.text)
            .and_modify(|p| *p = None)
            .or_insert(Some(i));
    }
    names.remove("");
    let mut rows = parse(text, &names)?;
    let mut occurrences = BTreeMap::<String, usize>::new();
    for r in &rows {
        if r.id.is_none() {
            *occurrences.entry(r.text.clone()).or_default() += 1;
        }
    }
    let mut taken = BTreeSet::new();
    for r in &mut rows {
        if let Some(id) = &r.id {
            let i = *ids
                .get(id.as_str())
                .with_context(|| format!("{} [{id}]", t("bad_id")))?;
            ensure!(taken.insert(i), "{} [{id}]", t("bad_id"));
            r.target = Some(i);
            r.certain = true;
            r.accepted = lines[i].text != r.text;
        }
    }
    for r in rows.iter_mut().filter(|r| r.target.is_none()) {
        if let Some(&Some(i)) = exact.get(r.text.as_str()) {
            if occurrences[&r.text] == 1 && matches(&lines[i], r) && taken.insert(i) {
                r.target = Some(i);
                r.certain = true;
            }
        }
    }
    let anchors = rows
        .iter()
        .enumerate()
        .filter_map(|(j, r)| Some((j, r.target?)))
        .chain(std::iter::once((rows.len(), lines.len())))
        .collect::<Vec<_>>();
    if anchors.windows(2).all(|w| w[0].1 < w[1].1) {
        let (mut b, mut a) = (0, 0);
        for (end, limit) in anchors {
            if end - b == limit - a {
                for (j, r) in rows[b..end].iter_mut().enumerate() {
                    let i = a + j;
                    if matches(&lines[i], r) {
                        r.target = Some(i);
                        r.certain = lines[i].text == r.text;
                    }
                }
            }
            b = end + 1;
            a = limit + 1;
        }
    }
    Ok(rows)
}
/// Only relocate a trigger when the same word has exactly one occurrence,
/// or when its position can be proven unchanged. Never discard a cue.
pub(super) fn rewrite(n: &Value, text: &str) -> Result<Value> {
    ensure!(!text.trim().is_empty(), "{}", t("blank"));
    let mut out = n.clone();
    out["text"] = text.into();
    if n["text"] == text {
        return Ok(out);
    }
    for (i, cue) in n["cues"].as_array().into_iter().flatten().enumerate() {
        let word = field(cue, "word");
        let before = lom_core::cues::prefix(n, cue);
        if before.is_some() && before == lom_core::cues::prefix(&out, cue) {
            continue;
        }
        let mut candidates = text.match_indices(word);
        let first = candidates.next();
        ensure!(
            before.is_some()
                && first.is_some()
                && candidates.next().is_none()
                && field(n, "text").match_indices(word).count() == 1,
            "[{}] {}「{}」",
            field(n, "id"),
            t("cue_lost"),
            word
        );
        out["cues"][i]["at"] = json!(text[..first.unwrap().0].chars().count());
        ensure!(
            lom_core::cues::prefix(&out, &out["cues"][i]).is_some(),
            "{}「{}」",
            t("cue_lost"),
            word
        );
    }
    recordings::reconcile(n, &mut out);
    Ok(out)
}
fn commit(story: &Value, lines: &[Line], rows: &[Change]) -> Result<Value> {
    let mut out = story.clone();
    let mut seen = BTreeSet::new();
    for r in rows.iter().filter(|r| r.accepted) {
        let line = r.target.and_then(|i| lines.get(i)).context(t("choose"))?;
        let n = &story["nodes"][line.index];
        ensure!(
            n["id"] == line.id
                && n["text"] == line.text
                && n["type"] == "say"
                && seen.insert(line.index),
            "{} [{}]",
            t("bad_id"),
            line.id
        );
        out["nodes"][line.index] = rewrite(n, &r.text)?;
    }
    ensure!(!seen.is_empty(), "{}", t("choose"));
    Ok(out)
}
/// egui lays out a multiline editor as a single galley even when most lines
/// are off screen. Split large drafts only at newlines. Save and comparison
/// always use the complete text, including blank lines and CRLFs.
struct Draft {
    pages: Vec<String>,
    page: usize,
    can_split: bool,
    generation: Instant,
}
impl Draft {
    fn large(text: &str) -> bool {
        text.len() > 64 * 1024 || text.split('\n').nth(400).is_some()
    }
    fn new(text: String) -> Self {
        let mut pages = Vec::new();
        if Self::large(&text) {
            let mut start = 0;
            let mut lines = 0;
            for (i, _) in text.match_indices('\n') {
                lines += 1;
                if lines >= 180 || i - start >= 32 * 1024 {
                    pages.push(text[start..i].to_owned());
                    start = i + 1;
                    lines = 0;
                }
            }
            pages.push(text[start..].to_owned());
        } else {
            pages.push(text);
        }
        Self {
            pages,
            page: 0,
            can_split: false,
            generation: Instant::now(),
        }
    }
    fn complete(&self) -> std::borrow::Cow<'_, str> {
        match self.pages.as_slice() {
            [draft] => std::borrow::Cow::Borrowed(draft),
            pages => std::borrow::Cow::Owned(pages.join("\n")),
        }
    }
    fn toggle(&mut self) {
        if self.pages.len() > 1 {
            self.pages = vec![self.pages.join("\n")];
            self.page = 0;
            self.can_split = Self::large(&self.pages[0]);
            self.generation = Instant::now();
        } else {
            *self = Self::new(std::mem::take(&mut self.pages[0]));
        }
    }
    fn edit(&mut self, ui: &mut egui::Ui) {
        if self.pages.len() > 1 {
            ui.horizontal_wrapped(|ui| {
                ui.label(t("page_edit"));
                if ui
                    .add_enabled(self.page > 0, egui::Button::new("‹"))
                    .clicked()
                {
                    self.page -= 1;
                }
                ui.label(format!("{} / {}", self.page + 1, self.pages.len()));
                if ui
                    .add_enabled(self.page + 1 < self.pages.len(), egui::Button::new("›"))
                    .clicked()
                {
                    self.page += 1;
                }
                if ui.button(t("full_edit")).clicked() {
                    self.toggle();
                }
            });
        } else if self.can_split && ui.button(t("page_edit")).clicked() {
            self.toggle();
        }
        ui.push_id((self.generation, self.page), |ui| {
            scroll(ui, 0.46, |ui| {
                if ui
                    .add(
                        egui::TextEdit::multiline(&mut self.pages[self.page])
                            .desired_rows(12)
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                    && self.pages.len() == 1
                {
                    self.can_split = Self::large(&self.pages[0]) && self.pages[0].contains('\n');
                }
            });
        });
    }
}
pub(super) struct Revision {
    lines: Vec<Line>,
    draft: Draft,
    rows: Vec<Change>,
    diff_only: bool,
    slice: usize,
    manual: Option<usize>,
    search: String,
}
impl Revision {
    pub(super) fn new(a: &App) -> Result<Self> {
        let mut names = BTreeMap::new();
        let lines: Vec<_> = nodes(a.story())
            .iter()
            .enumerate()
            .filter(|(i, n)| {
                n["type"] == "say" && (a.multiselect.is_empty() || a.multiselect.contains(i))
            })
            .map(|(index, n)| Line {
                index,
                id: field(n, "id").into(),
                name: names
                    .entry(recordings::speaker(n))
                    .or_insert_with(|| label(&a.project, n))
                    .clone(),
                who: field(n, "character").into(),
                text: field(n, "text").into(),
            })
            .collect();
        ensure!(!lines.is_empty(), "{}", t("need_say"));
        let text = lines
            .iter()
            .map(|l| format!("[{}] {}", l.id, revision::line_text(&l.text)))
            .collect::<Vec<_>>()
            .join("\n");
        Ok(Self {
            lines,
            draft: Draft::new(text),
            rows: vec![],
            diff_only: false,
            slice: 0,
            manual: None,
            search: String::new(),
        })
    }
}
impl Panel for Revision {
    fn draw(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<Action> {
        let mut parse_now = false;
        let mut load = false;
        let mut save = false;
        ui.horizontal_wrapped(|ui| {
            load = ui.button(t("read")).clicked();
            save = ui.button(t("write")).clicked();
            ui.weak(format!("{} {}", self.lines.len(), t("revision_help")));
        });
        if save {
            save_text(&self.draft.complete(), "dialogue.txt")?;
        }
        if load {
            if let Some(path) = crate::file_dialog::at(None)
                .add_filter("UTF-8", &["txt", "md", "tsv"])
                .pick_file()
            {
                ensure!(path.metadata()?.len() <= 8 * 1024 * 1024, "{}", t("limit"));
                self.draft = Draft::new(std::fs::read_to_string(path)?);
                self.rows.clear();
                parse_now = true;
            }
        }
        if self.rows.is_empty() {
            self.draft.edit(ui);
            parse_now |= ui.add(primary(ui, "pair")).clicked();
        }
        if parse_now {
            self.rows = align(&self.lines, &self.draft.complete())?;
            self.slice = 0;
            self.manual = None;
        }
        if self.rows.is_empty() {
            return Ok(Action::Stay);
        }
        let mut back = false;
        let mut selected = 0;
        let mut used = vec![false; self.lines.len()];
        let mut ambiguous = 0;
        let mut idx = Vec::new();
        for (i, r) in self.rows.iter().enumerate() {
            if r.accepted {
                selected += 1;
            }
            if let Some(dest) = r.target {
                used[dest] = true;
                if self.diff_only && r.text == self.lines[dest].text {
                    continue;
                }
            }
            if !r.certain {
                ambiguous += 1;
            }
            idx.push(i);
        }
        ui.horizontal_wrapped(|ui| {
            back = ui.button(t("edit_source")).clicked();
            if ui.checkbox(&mut self.diff_only, t("changed")).changed() {
                self.slice = 0;
            }
            if ui.button(t("accept_all")).clicked() {
                for r in &mut self.rows {
                    r.accepted = r.target.is_some_and(|i| r.text != self.lines[i].text);
                }
            }
            if ui.button(t("reject_all")).clicked() {
                for r in &mut self.rows {
                    r.accepted = false
                }
            }
            ui.label(format!(
                "{} {selected}  ·  {} {ambiguous}  ·  {} {}",
                t("take"),
                t("verify"),
                t("kept"),
                used.iter().filter(|&&taken| !taken).count()
            ));
        });
        if back {
            self.rows.clear();
            return Ok(Action::Stay);
        }
        ui.weak(t("keep_note"));
        if let Some(j) = self.manual {
            ui.horizontal(|ui| {
                ui.label(t("match"));
                ui.text_edit_singleline(&mut self.search);
                if ui.button(t("close")).clicked() {
                    self.manual = None;
                }
            });
            scroll(ui, 0.17, |ui| {
                for (i, line) in self
                    .lines
                    .iter()
                    .enumerate()
                    .filter(|(i, v)| {
                        (!used[*i] || self.rows[j].target == Some(*i))
                            && (v.text.contains(&self.search)
                                || v.name.contains(&self.search)
                                || v.id.contains(&self.search))
                    })
                    .take(100)
                    .collect::<Vec<_>>()
                {
                    if ui
                        .button(format!(
                            "[{}] {}　{}",
                            line.id,
                            line.name,
                            short(&line.text, 45)
                        ))
                        .clicked()
                    {
                        self.rows[j].target = Some(i);
                        self.rows[j].certain = true;
                        self.rows[j].accepted = self.rows[j].text != line.text;
                        self.manual = None;
                    }
                }
            });
        }
        ui.columns(2, |cols| {
            cols[0].strong(t("original"));
            cols[1].strong(t("revised"));
        });
        scroll(ui, 0.42, |ui| {
            for &j in idx.iter().skip(self.slice).take(60) {
                let row = &mut self.rows[j];
                let src = row.target.map(|i| &self.lines[i]);
                ui.push_id(j, |ui| {
                    ui.columns(2, |cols| {
                        cols[0].horizontal_wrapped(|ui| {
                            if ui
                                .button(src.map_or_else(
                                    || t("match"),
                                    |l| format!("[{}] {}", l.id, l.name),
                                ))
                                .clicked()
                            {
                                self.manual = Some(j);
                                self.search.clear();
                            }
                            if !row.certain {
                                ui.colored_label(ui.visuals().warn_fg_color, t("verify"));
                            }
                            if let Some(l) = src {
                                let n = &app.story()["nodes"][l.index];
                                if recordings::voiced(n) {
                                    ui.weak(key("writing.voice"));
                                }
                            }
                        });
                        cols[0].label(src.map_or("—", |l| l.text.as_str()));
                        let changed = src.is_some_and(|l| l.text != row.text);
                        if !changed {
                            row.accepted = false;
                        }
                        cols[1].horizontal(|ui| {
                            ui.add_enabled(
                                changed,
                                egui::Checkbox::new(&mut row.accepted, t("take")),
                            );
                            if !row.speaker.is_empty() {
                                ui.weak(&row.speaker);
                            }
                        });
                        cols[1].add(
                            egui::TextEdit::multiline(&mut row.text)
                                .desired_rows(1)
                                .desired_width(f32::INFINITY),
                        );
                    });
                    ui.separator();
                });
            }
        });
        let mut apply = false;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.slice > 0, egui::Button::new("‹"))
                .clicked()
            {
                self.slice = self.slice.saturating_sub(60);
            }
            ui.label(format!(
                "{} / {}",
                (self.slice + 1).min(idx.len()),
                idx.len()
            ));
            if ui
                .add_enabled(self.slice + 60 < idx.len(), egui::Button::new("›"))
                .clicked()
            {
                self.slice += 60;
            }
            apply = ui.add_enabled(selected > 0, primary(ui, "apply")).clicked();
        });
        if apply {
            return Ok(Action::Apply(commit(app.story(), &self.lines, &self.rows)?));
        }
        Ok(Action::Stay)
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Take {
    text: String,
    #[serde(default)]
    voice: String,
}
pub(super) struct Variants {
    takes: Vec<Take>,
    index: usize,
    clips: Vec<(String, String)>,
    play: Option<Instant>,
}
impl Variants {
    pub(super) fn new(a: &App) -> Result<Self> {
        let n = &a.story()["nodes"][a.selected];
        ensure!(n["type"] == "say", "{}", t("need_say"));
        let mut takes = vec![Take {
            text: field(n, "text").into(),
            voice: field(n, "voice").into(),
        }];
        if let Some(items) = n["_editor"].get("dialogue_takes") {
            takes.extend(serde_json::from_value::<Vec<Take>>(items.clone())?);
        }
        let clips = a.catalog.options("voice", n, &[], &[]);
        Ok(Self {
            takes,
            index: 0,
            clips,
            play: None,
        })
    }
    fn proposal(&self, story: &Value, selected: usize, chosen: usize) -> Result<Value> {
        let mut story = story.clone();
        let n = &mut story["nodes"][selected];
        let take = &self.takes[chosen];
        let mut new = rewrite(n, &take.text)?;
        if field(n, "voice") != take.voice {
            if take.voice.is_empty() {
                new.as_object_mut().unwrap().remove("voice");
            } else {
                new["voice"] = json!(take.voice);
            }
        }
        recordings::reconcile(n, &mut new);
        let others: Vec<_> = self
            .takes
            .iter()
            .enumerate()
            .filter(|(i, v)| *i != chosen && !v.text.trim().is_empty())
            .map(|(_, v)| v)
            .collect();
        new["_editor"]["dialogue_takes"] = json!(others);
        *n = new;
        Ok(story)
    }
}
impl Panel for Variants {
    fn draw(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<Action> {
        let n = &app.project.stories[&app.current]["nodes"][app.selected];
        ui.weak(t("variants_help"));
        ui.horizontal_wrapped(|ui| {
            for i in 0..self.takes.len() {
                let name = if i == 0 {
                    t("original")
                } else {
                    format!("{} {}", t("variant"), i)
                };
                if tool_tab(ui, &mut self.index, i, name).changed() {
                    self.play = None;
                    app.audio.stop();
                }
            }
            if ui.button(t("duplicate")).clicked() {
                self.takes.push(self.takes[self.index].clone());
                self.index = self.takes.len() - 1;
                self.play = None;
                app.audio.stop();
            }
            if self.index > 0 && ui.button(t("remove")).clicked() {
                self.takes.remove(self.index);
                self.index -= 1;
                self.play = None;
                app.audio.stop();
            }
        });
        ui.separator();
        let v = &mut self.takes[self.index];
        ui.strong(label(&app.project, n));
        if ui
            .add_enabled(
                self.index != 0,
                egui::TextEdit::multiline(&mut v.text)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            )
            .changed()
        {
            self.play = None;
            app.audio.stop();
        }
        // An alternate take may use entirely different words. It is still
        // safe to audition the voice and plain subtitle, but applying the
        // take must never silently lose a pause, expression or sound cue.
        let revised = rewrite(n, &v.text);
        let mut play = false;
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(self.index > 0, |ui| {
                let none = t("silent");
                let selected = self
                    .clips
                    .iter()
                    .find(|(id, _)| id == &v.voice)
                    .map(|(_, name)| name.as_str())
                    .unwrap_or(if v.voice.is_empty() { &none } else { &v.voice });
                egui::ComboBox::from_id_salt("variant-voice")
                    .selected_text(selected)
                    .show_ui(ui, |ui| {
                        let mut changed = ui
                            .selectable_value(&mut v.voice, String::new(), none)
                            .changed();
                        for (clip, name) in &self.clips {
                            changed |= ui
                                .selectable_value(&mut v.voice, clip.clone(), name)
                                .on_hover_text(clip)
                                .changed();
                        }
                        if changed {
                            self.play = None;
                            app.audio.stop();
                        }
                    });
            });
            play = ui
                .add_enabled(!v.text.trim().is_empty(), egui::Button::new(t("audition")))
                .clicked();
            if ui
                .add_enabled(self.play.is_some(), egui::Button::new(t("stop")))
                .clicked()
            {
                self.play = None;
                app.audio.stop();
            }
        });
        if play {
            app.audio.stop();
            if !v.voice.is_empty() {
                app.audio.play_content(&app.project, &v.voice)?;
            }
            self.play = Some(Instant::now());
        }
        if let Err(e) = &revised {
            let message = if v.text.trim().is_empty() {
                e.to_string()
            } else {
                format!("{e}。{}", t("audition_without_cues"))
            };
            ui.colored_label(ui.visuals().warn_fg_color, message);
        }
        if let Some(start) = self.play {
            let secs = start.elapsed().as_secs_f64();
            let speed = n["text_speed"].as_f64().filter(|s| *s > 0.).unwrap_or(60.);
            let s = preview::dialogue::visible(&v.text);
            let elapsed = revised
                .as_ref()
                .map_or(secs, |line| preview::dialogue::typing_time(line, secs));
            let count = (elapsed * speed) as usize;
            ui.label(RichText::new(s.graphemes(true).take(count).collect::<String>()).size(21.));
            if count < s.graphemes(true).count() {
                ui.ctx().request_repaint_after(Duration::from_millis(32));
            }
        }
        ui.separator();
        let mut choice = None;
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("keep_variants")).clicked() {
                choice = Some(0);
            }
            let adopt = self.index > 0 && revised.is_ok();
            if ui
                .add_enabled(
                    adopt,
                    if adopt {
                        primary(ui, "adopt")
                    } else {
                        egui::Button::new(t("adopt"))
                    },
                )
                .clicked()
            {
                choice = Some(self.index);
            }
        });
        if let Some(i) = choice {
            return Ok(Action::Apply(self.proposal(
                app.story(),
                app.selected,
                i,
            )?));
        }
        Ok(Action::Stay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paged_draft_preserves_line_boundaries_edits_and_full_document() {
        let source = format!(
            "\u{feff}{}\n\n{}\r\n",
            "雨🌧️\r\n\r\n".repeat(500),
            "风".repeat(33000)
        );
        let mut d = Draft::new(source.clone());
        assert!(d.pages.len() > 3);
        assert_eq!(d.complete(), source);
        d.page = 1;
        d.pages[1].insert_str(0, "台词\n");
        let boundary = d.pages[0].len() + 1;
        let edited = format!("{}台词\n{}", &source[..boundary], &source[boundary..]);
        d.toggle();
        assert_eq!(d.page, 0);
        assert_eq!(d.pages, [edited.clone()]);
        d.pages[0].push_str("结束");
        d.toggle();
        assert!(d.pages.len() > 1);
        assert_eq!(d.complete(), edited + "结束");
        let single = Draft::new("雨".repeat(64 * 1024));
        assert_eq!(single.pages.len(), 1);
        let numbered = (0..10000)
            .map(|i| format!("[s{i}] 例{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let (_, lines) = sample(&vec!["甲"; 10000]);
        let mut d = Draft::new(numbered);
        *d.pages.last_mut().unwrap() += "！";
        let matched = align(&lines, &d.complete()).unwrap();
        assert_eq!(matched.len(), 10000);
        assert_eq!(matched[9999].text, "例9999！");
        assert!(matched
            .iter()
            .enumerate()
            .all(|(i, r)| r.target == Some(i) && r.accepted));
    }
    fn sample(texts: &[&str]) -> (Value, Vec<Line>) {
        let lines = texts
            .iter()
            .enumerate()
            .map(|(index, text)| Line {
                index,
                id: format!("s{index}"),
                name: "甲".into(),
                who: "a".into(),
                text: (*text).into(),
            })
            .collect::<Vec<_>>();
        let s = json!({"nodes":lines.iter().map(|l|json!({"id":l.id,"text":l.text,"type":"say","voice":format!("user:take{}",l.index),"portrait":"normal","goto":"after"})).collect::<Vec<_>>()});
        (s, lines)
    }
    #[test]
    fn numbered_and_plain_alignment_preserve_metadata_and_do_not_infer_deletion() {
        let (s, l) = sample(&["开头", "嗯。", "嗯。", "结尾"]);
        let mut rows = align(&l, "\u{feff}甲：开头\r\n嗯。\n甲：回去吧。\n结尾").unwrap();
        assert_eq!(rows[2].target, Some(2));
        assert!(!rows[2].accepted);
        rows[2].accepted = true;
        let o = commit(&s, &l, &rows).unwrap();
        assert_eq!(o["nodes"][2]["voice"], "user:take2");
        assert_eq!(o["nodes"][2]["portrait"], "normal");
        assert_eq!(o["nodes"][2]["goto"], "after");
        assert!(recordings::stale(&o["nodes"][2]));
        assert_eq!(o["nodes"][1], s["nodes"][1]);
        let rows = align(&l, "[s2] 想好了。").unwrap();
        assert_eq!(nodes(&commit(&s, &l, &rows).unwrap()).len(), 4);
        assert!(align(&l, "[s2] 甲\n[s2] 乙").is_err());
        assert!(align(&l, "[missing] 丙").is_err());
        let rows = align(&l, "开头\n新句\n结尾").unwrap();
        assert!(rows[1].target.is_none());
    }
    #[test]
    fn triggers_move_only_when_unambiguous_and_variants_round_trip() {
        let (mut s, _) = sample(&["他走了"]);
        s["nodes"][0]["cues"] = json!([{"type":"pause","word":"走","at":1,"duration":0.2}]);
        let n = &s["nodes"][0];
        assert_eq!(rewrite(n, "🌧他走了").unwrap()["cues"][0]["at"], 2);
        assert!(rewrite(n, "他已离开").is_err());
        assert!(rewrite(n, "走走停停").is_err());
        let v = Variants {
            takes: vec![
                Take {
                    text: "他走了".into(),
                    voice: "user:take0".into(),
                },
                Take {
                    text: "他真的走了".into(),
                    voice: "user:take1".into(),
                },
            ],
            index: 1,
            clips: vec![],
            play: None,
        };
        let out = v.proposal(&s, 0, 1).unwrap();
        assert_eq!(
            out["nodes"][0]["_editor"]["dialogue_takes"][0]["voice"],
            "user:take0"
        );
        assert_eq!(out["nodes"][0]["voice"], "user:take1");
    }
}
