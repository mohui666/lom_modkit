//! Tools which keep the identity and flow of existing authored steps.
use super::*;
use crate::i18n::key;
use anyhow::{ensure, Result};

#[derive(Default)]
pub(super) struct Tools {
    brush: Option<Value>,
    fields: BTreeSet<String>,
    painting: bool,
    draft: Option<Draft>,
    filter: usize,
}
struct Draft {
    revision: u64,
    chapter: String,
    lines: Vec<usize>,
    text: String,
}
const TASKS: [&str; 4] = [
    "writing.all",
    "writing.fix",
    "writing.voice",
    "writing.test",
];

fn style_fields(schema: &Value, n: &Value) -> Vec<authoring::BulkField> {
    authoring::bulk_fields(schema, std::slice::from_ref(n))
        .into_iter()
        .filter(|f| {
            matches!(
                f.key.as_str(),
                "position"
                    | "facing"
                    | "duration"
                    | "fadeDuration"
                    | "fade_out"
                    | "fade_in"
                    | "moveDuration"
                    | "seconds"
                    | "fade"
                    | "scale"
                    | "opacity"
                    | "x"
                    | "y"
                    | "angle"
                    | "dimmed"
                    | "layer"
            ) && n.get(&f.key).is_some_and(|v| !v.is_null())
        })
        .collect()
}
fn paint(
    schema: &Value,
    source: &Value,
    fields: &BTreeSet<String>,
    target: &mut Value,
) -> (usize, Vec<String>) {
    let allowed = authoring::bulk_fields(schema, &[source.clone(), target.clone()]);
    let mut skipped = vec![];
    let mut count = 0;
    for f in style_fields(schema, source)
        .into_iter()
        .filter(|f| fields.contains(&f.key))
    {
        if allowed.iter().any(|a| a.key == f.key) {
            if target[&f.key] != source[&f.key] {
                target[&f.key] = source[&f.key].clone();
                count += 1;
            }
        } else {
            skipped.push(tr(&f.label));
        }
    }
    (count, skipped)
}

fn mark(story: &mut Value, index: usize, kind: usize) {
    let line = &mut story["nodes"][index];
    let uid = line["_editor"]["review_id"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    line["_editor"]["review_id"] = uid.clone().into();
    let entry = json!({"uid":uid,"node":line["id"],"preview":short(line["text"].as_str().unwrap_or(""),16),"kind":kind});
    let items = &mut story["_editor"]["review"];
    if !items.is_array() {
        *items = json!([]);
    }
    if let Some(list) = items.as_array_mut() {
        if let Some(existing) = list.iter_mut().find(|x| x["uid"] == uid) {
            *existing = entry;
        } else {
            list.push(entry);
        }
    }
}

fn resolve(story: &Value, item: &Value) -> Option<usize> {
    let uid = item["uid"].as_str()?;
    let mut matches = story["nodes"]
        .as_array()?
        .iter()
        .enumerate()
        .filter(|(_, n)| n["_editor"]["review_id"] == uid);
    let first = matches.next()?.0;
    matches.next().is_none().then_some(first)
}
pub(super) fn line_text(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\n', "\\n")
}
pub(super) fn unescape(s: &str) -> String {
    let mut chars = s.chars();
    let mut result = String::new();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => result.push('\n'),
                Some('\\') => result.push('\\'),
                other => {
                    result.push('\\');
                    result.extend(other);
                }
            }
        } else {
            result.push(c);
        }
    }
    result
}

impl Draft {
    fn capture(app: &App) -> Self {
        let story = app.story();
        let lines: Vec<_> = story["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .filter(|(i, n)| {
                n["type"] == "say" && (app.multiselect.is_empty() || app.multiselect.contains(i))
            })
            .map(|(i, _)| i)
            .collect();
        let text = lines
            .iter()
            .map(|i| {
                let n = &story["nodes"][*i];
                format!(
                    "[{}] {}",
                    n["id"].as_str().unwrap_or(""),
                    line_text(n["text"].as_str().unwrap_or(""))
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        Self {
            revision: app.document_revision,
            chapter: app.current.clone(),
            lines,
            text,
        }
    }
    fn plan(&self, story: &Value) -> Result<(Value, Vec<String>)> {
        let err = || key("writing.rewrite_err");
        let nodes = story["nodes"].as_array().context("章节缺少步骤")?;
        let lookup: BTreeMap<_, _> = self
            .lines
            .iter()
            .filter_map(|i| Some((nodes.get(*i)?["id"].as_str()?, *i)))
            .collect();
        let mut ids: BTreeSet<_> = nodes
            .iter()
            .filter_map(|n| n["id"].as_str().map(str::to_owned))
            .collect();
        let mut lines = BTreeMap::<usize, Vec<Value>>::new();
        let mut anchor = None;
        let mut changes = vec![];
        for text in self.text.lines().filter(|t| !t.trim().is_empty()) {
            if let Some((id, s)) = text.strip_prefix('[').and_then(|s| s.split_once(']')) {
                let &i = lookup.get(id).with_context(err)?;
                let s = unescape(s.strip_prefix(' ').unwrap_or(s));
                ensure!(
                    anchor.is_none_or(|a| a < i) && !s.trim().is_empty(),
                    "{}",
                    err()
                );
                let mut n = nodes[i].clone();
                if n["text"] != s {
                    changes.push(format!(
                        "[{id}] {} → {}   {}",
                        n["text"].as_str().unwrap_or(""),
                        s,
                        n["voice"].as_str().unwrap_or("")
                    ));
                    n["text"] = s.into();
                }
                lines.insert(i, vec![n]);
                anchor = Some(i);
            } else {
                let i = anchor.with_context(err)?;
                let list = lines.get_mut(&i).with_context(err)?;
                let mut n = nodes[i].clone();
                n["id"] = dialogue_tools::new_id(&mut ids, "say").into();
                n["text"] = unescape(text).into();
                if let Some(o) = n.as_object_mut() {
                    o.retain(|k, _| {
                        matches!(
                            k.as_str(),
                            "id" | "type"
                                | "text"
                                | "mode"
                                | "speaker_name"
                                | "character"
                                | "portrait"
                                | "goto"
                                | "text_align"
                                | "text_speed"
                                | "font_size"
                                | "inherit_dialog"
                        )
                    });
                }
                let previous = list.last_mut().with_context(err)?;
                previous["goto"] = n["id"].clone();
                changes.push(format!(
                    "{} [{}] {text}",
                    key("writing.add"),
                    n["id"].as_str().unwrap_or("")
                ));
                list.push(n);
            }
        }
        let deleted: BTreeSet<_> = self
            .lines
            .iter()
            .copied()
            .filter(|i| !lines.contains_key(i))
            .collect();
        let mut redirects = BTreeMap::new();
        for &i in &deleted {
            let from = nodes[i]["id"].as_str().with_context(err)?;
            let mut at = i;
            let mut seen = BTreeSet::new();
            let to = loop {
                ensure!(seen.insert(at), "{}", err());
                let targets = lom_core::analysis::successors(story, at);
                ensure!(targets.len() == 1, "{} [{}]", err(), from);
                let id = targets[0].clone();
                if let Some(next) = lookup.get(id.as_str()).filter(|j| deleted.contains(j)) {
                    at = *next;
                } else {
                    break id;
                }
            };
            changes.push(format!(
                "{} [{from}] → {to}   {}",
                key("writing.drop"),
                nodes[i]["voice"].as_str().unwrap_or("")
            ));
            redirects.insert(from.to_owned(), to);
        }
        let mut proposal = story.clone();
        let mut out = vec![];
        for (i, n) in nodes.iter().enumerate() {
            if deleted.contains(&i) {
                continue;
            }
            let mut group = lines.remove(&i).unwrap_or_else(|| vec![n.clone()]);
            if let Some(last) = group.last_mut() {
                if lom_core::analysis::follows_next(last) && deleted.contains(&(i + 1)) {
                    if let Some(to) = nodes
                        .get(i + 1)
                        .and_then(|v| v["id"].as_str())
                        .and_then(|id| redirects.get(id))
                    {
                        if !lom_core::validate::node_schema()["no_goto_types"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .any(|t| t == &last["type"])
                        {
                            last["goto"] = to.clone().into();
                        } else if !nodes
                            .iter()
                            .enumerate()
                            .skip(i + 1)
                            .find(|(j, _)| !deleted.contains(j))
                            .is_some_and(|(_, n)| n["id"] == *to)
                        {
                            anyhow::bail!("{} [{}]", err(), last["id"]);
                        }
                    }
                }
            }
            for n in &mut group {
                retarget(n, &redirects);
            }
            out.extend(group);
        }
        let old_ids = nodes
            .iter()
            .map(|n| n["id"].as_str().unwrap_or("").to_owned())
            .collect::<Vec<_>>();
        let deleted_ids = redirects.keys().cloned().collect();
        if let Some(new) = story["start"].as_str().and_then(|id| redirects.get(id)) {
            proposal["start"] = new.clone().into();
        }
        proposal["nodes"] = out.into();
        if !redirects.is_empty() {
            steps::repair_deleted_metadata(&mut proposal, &old_ids, &deleted_ids);
        }
        Ok((proposal, changes))
    }
}

impl App {
    pub(super) fn writing_actions(&mut self, ui: &mut egui::Ui) {
        self.desk_menu(ui);
        self.review_actions(ui);
        self.split_action(ui);
        self.route_action(ui);
        self.stage_action(ui);
        self.recording_action(ui);
        let n = &self.story()["nodes"][self.selected];
        let fields = style_fields(&self.catalog.schema, n);
        if ui
            .add_enabled(
                !fields.is_empty(),
                egui::Button::new(key("writing.copy_style")),
            )
            .on_disabled_hover_text(key("writing.no_style"))
            .clicked()
        {
            self.revision_tools.brush = Some(n.clone());
            self.revision_tools.fields = fields.into_iter().map(|f| f.key).collect();
            self.status = key("writing.choose");
            ui.close();
        }
        if ui
            .add_enabled(
                self.revision_tools.brush.is_some(),
                egui::Button::new(key("writing.use_style")),
            )
            .clicked()
        {
            self.revision_tools.painting = true;
            ui.close();
        }
        if ui.button(key("writing.rewrite")).clicked() {
            self.track();
            self.revision_tools.draft = Some(Draft::capture(self));
            ui.close();
        }
        ui.menu_button(key("writing.review"), |ui| {
            for (idx, k) in TASKS.iter().enumerate().skip(1) {
                if ui.button(key(k)).clicked() {
                    self.track();
                    self.flush();
                    if let Some(story) = self.project.stories.get_mut(&self.current) {
                        if story["nodes"].get(self.selected).is_some() {
                            mark(story, self.selected, idx);
                        }
                    }
                    self.track();
                    self.flush();
                    ui.close();
                }
            }
        });
    }

    pub(super) fn task_list(&mut self, ui: &mut egui::Ui) {
        if !self.project.stories.values().any(|story| {
            story["_editor"]["review"]
                .as_array()
                .is_some_and(|items| !items.is_empty())
        }) {
            return;
        }
        let mut jump = None;
        let mut remove = None;
        ui.collapsing(key("writing.review"), |ui| {
            ui.horizontal_wrapped(|ui| {
                for (i, k) in TASKS.iter().enumerate() {
                    ui.selectable_value(&mut self.revision_tools.filter, i, key(k));
                }
            });
            egui::ScrollArea::vertical()
                .id_salt("author-tasks")
                .max_height(162.)
                .show(ui, |ui| {
                    for (c, story) in &self.project.stories {
                        for (idx, m) in story["_editor"]["review"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .enumerate()
                        {
                            let kind = m["kind"].as_u64().unwrap_or(0) as usize;
                            if self.revision_tools.filter != 0 && kind != self.revision_tools.filter
                            {
                                continue;
                            }
                            let at = resolve(story, m);
                            let tag = key(TASKS.get(kind).unwrap_or(&"writing.all"));
                            let title = if let Some(i) = at {
                                format!(
                                    "{tag} · {c} · {} {}",
                                    i + 1,
                                    short(story["nodes"][i]["text"].as_str().unwrap_or(""), 16)
                                )
                            } else {
                                format!(
                                    "{} · {c} · {}",
                                    key("writing.lost"),
                                    m["node"].as_str().unwrap_or("")
                                )
                            };
                            ui.horizontal(|ui| {
                                if ui
                                    .small_button("×")
                                    .on_hover_text(key("writing.remove"))
                                    .clicked()
                                {
                                    remove = Some((c.clone(), idx));
                                }
                                if ui
                                    .add_enabled(
                                        at.is_some(),
                                        egui::Button::new(&title).frame(false).truncate(),
                                    )
                                    .on_hover_text(title)
                                    .clicked()
                                {
                                    if let Some(i) = at {
                                        jump = Some((
                                            c.clone(),
                                            story["nodes"][i]["id"].as_str().map(str::to_owned),
                                        ));
                                    }
                                }
                            });
                        }
                    }
                });
        });
        if let Some((c, i)) = remove {
            self.track();
            self.flush();
            if let Some(items) = self
                .project
                .stories
                .get_mut(&c)
                .and_then(|s| s["_editor"]["review"].as_array_mut())
            {
                items.remove(i);
            }
            self.track();
            self.flush();
        }
        if let Some((c, id)) = jump {
            self.go_to_problem(ui.ctx(), crate::error_location::Destination::Story(c, id));
        }
    }

    pub(super) fn apply_story_edit(&mut self, story: Value) -> Result<()> {
        lom_core::validate::validate_story_with_catalog(&story, &self.catalog.data)?;
        self.track();
        self.flush();
        let old_id = self.story()["nodes"][self.selected]["id"].as_str();
        let steps = story["nodes"].as_array().context("nodes")?;
        self.selected = old_id
            .and_then(|id| steps.iter().position(|n| n["id"] == id))
            .unwrap_or_else(|| self.selected.min(steps.len().saturating_sub(1)));
        self.project.stories.insert(self.current.clone(), story);
        self.multiselect.clear();
        self.track();
        self.flush();
        Ok(())
    }

    pub(super) fn revision_dialogs(&mut self, ctx: &egui::Context) {
        let mut commit = None;
        if let Some(mut draft) = self.revision_tools.draft.take() {
            let modal = egui::Modal::new(egui::Id::new("revise-existing")).show(ctx, |ui| {
                ui.set_width(ctx.content_rect().width().min(840.) * 0.90);
                ui.heading(key("writing.rewrite"));
                ui.label(key("writing.rewrite_hint"));
                if draft.revision != self.document_revision || draft.chapter != self.current {
                    ui.label(key("writing.changed"));
                } else {
                    egui::ScrollArea::vertical()
                        .max_height(ctx.content_rect().height() * 0.35)
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut draft.text)
                                    .desired_rows(7)
                                    .desired_width(f32::INFINITY),
                            );
                        });
                    match draft.plan(self.story()) {
                        Ok((story, changes)) => {
                            egui::ScrollArea::vertical()
                                .id_salt("revision-plan")
                                .max_height(ctx.content_rect().height() * 0.25)
                                .show(ui, |ui| {
                                    for line in &changes {
                                        ui.label(line);
                                    }
                                });
                            if ui
                                .add_enabled(
                                    !changes.is_empty(),
                                    egui::Button::new(key("writing.apply")),
                                )
                                .clicked()
                            {
                                commit = Some(story);
                            }
                        }
                        Err(e) => crate::error_ui::show(ui, &crate::error_ui::capture(e)),
                    }
                }
                if ui.button(tr("取消")).clicked() {
                    ui.close();
                }
            });
            if !modal.should_close() {
                if let Some(story) = commit.take() {
                    if let Err(e) = self.apply_story_edit(story) {
                        self.error = Some(crate::error_ui::capture(e));
                        self.revision_tools.draft = Some(draft);
                    }
                } else {
                    self.revision_tools.draft = Some(draft);
                }
            }
        }
        if self.revision_tools.painting {
            let Some(source) = self.revision_tools.brush.clone() else {
                return;
            };
            let modal = egui::Modal::new(egui::Id::new("paint-style")).show(ctx, |ui| {
                ui.heading(key("writing.use_style"));
                ui.label(key("writing.choose"));
                ui.horizontal_wrapped(|ui| {
                    for f in style_fields(&self.catalog.schema, &source) {
                        let mut checked = self.revision_tools.fields.contains(&f.key);
                        if ui
                            .checkbox(
                                &mut checked,
                                format!("{} · {}", tr(&f.label), source[&f.key]),
                            )
                            .changed()
                        {
                            if checked {
                                self.revision_tools.fields.insert(f.key);
                            } else {
                                self.revision_tools.fields.remove(&f.key);
                            }
                        }
                    }
                });
                let mut story = self.story().clone();
                let mut count = 0;
                let mut skipped = vec![];
                for i in self.selected_indices() {
                    if let Some(node) = story["nodes"].get_mut(i) {
                        let (hits, missing) = paint(
                            &self.catalog.schema,
                            &source,
                            &self.revision_tools.fields,
                            node,
                        );
                        count += hits;
                        if !missing.is_empty() {
                            skipped.push(format!("{} · {}", i + 1, missing.join(" / ")));
                        }
                    }
                }
                if !skipped.is_empty() {
                    ui.label(key("writing.skipped"));
                    egui::ScrollArea::vertical()
                        .max_height(145.)
                        .show(ui, |ui| {
                            for text in skipped {
                                ui.small(text);
                            }
                        });
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(count > 0, egui::Button::new(key("writing.apply")))
                        .clicked()
                    {
                        commit = Some(story);
                    }
                    if ui.button(tr("取消")).clicked() {
                        ui.close();
                    }
                    if ui.button(key("writing.clear")).clicked() {
                        self.revision_tools.brush = None;
                        ui.close();
                    }
                });
            });
            if modal.should_close() {
                self.revision_tools.painting = false;
            } else if let Some(story) = commit {
                match self.apply_story_edit(story) {
                    Ok(()) => self.revision_tools.painting = false,
                    Err(e) => self.error = Some(crate::error_ui::capture(e)),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn style_brush_keeps_unchecked_offsets_actor_voice_and_links_and_undoes_once() {
        let mut app = App::from_context(&egui::Context::default(), None, None);
        let mut project = Project::new();
        let story = json!({"id":"main","story_schema":2,"start":"a","nodes":[
            {"id":"a","type":"offset","character":"sister1","duration":0.3,"scale":90,"x":-34,"y":6,"goto":"b"},
            {"id":"b","type":"offset","character":"player","duration":0.8,"scale":100,"x":32,"y":9,"goto":"c"},
            {"id":"c","type":"say","mode":"narrative","voice":"user:sample.voice","text":"快进来。","goto":"finish"},
            {"id":"finish","type":"end"}]});
        project.stories.insert("main".into(), story.clone());
        app.install(project);
        let mut next = story.clone();
        let fields = BTreeSet::from(["duration".into(), "scale".into()]);
        let sample =
            json!({"type":"offset","duration":2,"scale":112,"x":500,"y":123,"character":"other"});
        for i in 0..3 {
            let node = &mut next["nodes"][i];
            let (changes, skipped) = paint(&app.catalog.schema, &sample, &fields, node);
            if i == 2 {
                assert_eq!((changes, skipped.len()), (0, 2));
                assert_eq!(node, &story["nodes"][i]);
            } else {
                assert_eq!((changes, skipped.len()), (2, 0));
                let mut expected = story["nodes"][i].clone();
                expected["duration"] = json!(2);
                expected["scale"] = json!(112);
                assert_eq!(node, &expected);
            }
        }
        app.apply_story_edit(next.clone()).unwrap();
        assert_eq!(app.story(), &next);
        assert_eq!(app.undo.len(), 1);
        app.undo();
        assert_eq!(app.story(), &story);
    }

    #[test]
    fn identical_lines_keep_their_recordings_and_tasks_after_inserting_and_reopening() {
        let root = tempfile::tempdir().unwrap();
        let mut project = Project::new();
        let samples =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/showcase3/assets/user/audio");
        let mut clip = |id: &str| {
            let path = samples.join(format!("showcase.{id}/{id}.wav"));
            file_drop::File::load(&path)
                .unwrap()
                .attach(&mut project.assets)
                .unwrap()
        };
        let a = clip("lin_greeting");
        let b = clip("lantern_chime");
        assert_ne!(a, b);
        let mut story = json!({"id":"main","story_schema":2,"start":"first","nodes":[
            {"id":"first","type":"say","mode":"narrative","text":"雨","voice":a,"goto":"second"},
            {"id":"second","type":"say","mode":"narrative","text":"雨","voice":b,"goto":"done"},
            {"id":"done","type":"end"}]});
        mark(&mut story, 1, 2);
        project.stories.insert("main".into(), story);
        let mut app = App::from_context(&egui::Context::default(), None, None);
        app.install(project);
        let mut draft = Draft::capture(&app);
        draft.text = "[first] 雨\n新句\n[second] 夜雨".into();
        let (next, _) = draft.plan(app.story()).unwrap();
        app.apply_story_edit(next).unwrap();
        let folder = root.path().join("saved");
        app.project.clone().save_to(&folder).unwrap();
        let reopened = Project::open(&folder).unwrap();
        let story = &reopened.stories["main"];
        assert_eq!(resolve(story, &story["_editor"]["review"][0]), Some(2));
        let nodes = &story["nodes"];
        assert_eq!(nodes[0]["voice"], a);
        assert!(!recordings::stale(&nodes[0]));
        assert!(nodes[1].get("voice").is_none());
        assert_eq!(nodes[2]["voice"], b);
        assert!(recordings::stale(&nodes[2]));
        assert_eq!(nodes[2]["goto"], "done");
        app.undo();
        let current = app.story();
        assert_eq!(resolve(current, &current["_editor"]["review"][0]), Some(1));
        assert!(!recordings::stale(&current["nodes"][1]));
    }

    #[test]
    fn rewritten_identical_lines_follow_ids_and_keep_original_voice_and_destination() {
        let s = json!({"start":"a","nodes":[{"id":"a","type":"say","voice":"one","text":"雨","goto":"b"},{"id":"b","type":"say","voice":"two","text":"雨","goto":"c"},{"id":"c","type":"end"}]});
        let mut d = Draft {
            chapter: "main".into(),
            revision: 0,
            lines: vec![0, 1],
            text: "[a] 雨\n新句\n[b] 夜雨".into(),
        };
        let (out, _) = d.plan(&s).unwrap();
        assert_eq!(out["nodes"][0]["voice"], "one");
        assert_eq!(out["nodes"][0]["goto"], out["nodes"][1]["id"]);
        assert_eq!(out["nodes"][1]["goto"], "b");
        assert!(out["nodes"][1].get("voice").is_none());
        assert_eq!(out["nodes"][2]["voice"], "two");
        assert_eq!(out["nodes"][2]["text"], "夜雨");
        d.text = "[a] 雨".into();
        let (out, changes) = d.plan(&s).unwrap();
        assert!(changes[0].contains('c'));
        assert_eq!(out["nodes"][0]["goto"], "c");
    }
    #[test]
    fn mark_follows_moved_step_and_id_reuse_does_not_revive_it() {
        let mut s = json!({"nodes":[{"id":"a","text":"同名"},{"id":"b","text":"同名"}]});
        mark(&mut s, 1, 2);
        let item = s["_editor"]["review"][0].clone();
        s["nodes"].as_array_mut().unwrap().swap(0, 1);
        assert_eq!(resolve(&s, &item), Some(0));
        s["nodes"][0] = json!({"id":"b","text":"同名"});
        assert_eq!(resolve(&s, &item), None);
    }
}
