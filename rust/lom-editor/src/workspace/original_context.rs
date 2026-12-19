//! Keep the author's place in a chapter as a patch becomes an editable flow.
//! Skips and handbacks use ordinary authored steps and are visible in the graph.
use super::*;
use crate::{
    i18n::key,
    vanilla_panel::{SegmentInsertion, SourceView},
};
use anyhow::{ensure, Result};
use lom_core::vanilla_import::{self as original, origin_index};

fn ns(s: &Value) -> Result<&[Value]> {
    s["nodes"]
        .as_array()
        .map(Vec::as_slice)
        .context(key("context.missing"))
}
fn id(n: &Value) -> &str {
    n["id"].as_str().unwrap_or("")
}
fn find(s: &Value, name: &str) -> Option<usize> {
    s["nodes"].as_array()?.iter().position(|n| id(n) == name)
}
fn meta(n: &Value) -> &Value {
    &n["_editor"]["segment"]
}
pub(super) fn entry(s: &Value, at: usize) -> Option<usize> {
    let all = s["nodes"].as_array()?;
    let selected = id(all.get(at)?);
    all[..=at].iter().rposition(|n| {
        meta(n).is_object()
            && (id(n) == selected
                || meta(n)["members"]
                    .as_array()
                    .is_some_and(|m| m.iter().any(|x| x == selected)))
    })
}
pub(super) fn previous_five(story: &Value, index: usize) -> Option<usize> {
    let goal = id(story["nodes"].as_array()?.get(index)?);
    let map = story["nodes"]
        .as_array()?
        .iter()
        .enumerate()
        .map(|(i, v)| (id(v), i))
        .collect::<BTreeMap<_, _>>();
    let route = preview::route(story, goal)?;
    route
        .iter()
        .rev()
        .skip(1)
        .filter_map(|k| map.get(k.as_str()).copied())
        .filter(|&i| story["nodes"][i]["type"] == "say")
        .take(5)
        .last()
        .or(Some(index))
}
pub(super) fn rename_step(story: &mut Value, old: &str, new: &str) {
    if story["_editor"]["source_view"]["anchor"] == old {
        story["_editor"]["source_view"]["anchor"] = json!(new);
    }
    for n in story
        .get_mut("nodes")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        if !meta(n).is_object() {
            continue;
        }
        let m = &mut n["_editor"]["segment"];
        for k in ["anchor", "return_to", "entry"] {
            if m[k] == old {
                m[k] = json!(new);
            }
        }
        if let Some(members) = m.get_mut("members").and_then(Value::as_array_mut) {
            for value in members.iter_mut().filter(|v| **v == old) {
                *value = json!(new);
            }
        }
    }
}
pub(super) fn redirect_all(
    story: &mut Value,
    map: &BTreeMap<String, String>,
    skip: Option<std::ops::Range<usize>>,
) -> Result<()> {
    if let Some(new) = story["start"].as_str().and_then(|old| map.get(old)) {
        story["start"] = json!(new);
    }
    for i in 0..ns(story)?.len() {
        if skip.as_ref().is_some_and(|range| range.contains(&i)) {
            continue;
        }
        let mut n = story["nodes"][i].clone();
        retarget(&mut n, map);
        if let Some(new) = meta(&n)["return_to"].as_str().and_then(|old| map.get(old)) {
            n["_editor"]["segment"]["return_to"] = json!(new);
        }
        if n != story["nodes"][i] {
            lom_core::native_flow::preserve_rewired_action(story, i, &n);
            story["nodes"][i] = n;
        }
    }
    Ok(())
}
pub(super) fn bounds(s: &Value, start: usize) -> Result<(usize, String)> {
    let nodes = ns(s)?;
    let m = meta(nodes.get(start).context(key("context.missing"))?);
    let back = m["return_to"]
        .as_str()
        .filter(|id| find(s, id).is_some())
        .context(key("context.missing"))?
        .to_owned();
    let last = m["members"]
        .as_array()
        .and_then(|m| m.last())
        .and_then(Value::as_str)
        .and_then(|v| find(s, v))
        .context(key("context.missing"))?;
    ensure!(
        last >= start
            && nodes[start..=last]
                .iter()
                .all(|n| origin_index(n).is_none()),
        "{}",
        key("context.missing")
    );
    let inner = nodes[start..=last].iter().map(id).collect::<BTreeSet<_>>();
    let mut exits = BTreeSet::new();
    for i in start..=last {
        exits.extend(
            lom_core::analysis::successors(s, i)
                .into_iter()
                .filter(|v| !inner.contains(v.as_str())),
        );
    }
    ensure!(
        exits.len() == 1 && exits.contains(&back),
        "{}",
        key("context.missing")
    );
    Ok((last, back))
}
fn fresh(s: &Value, prefix: &str) -> String {
    let used = s["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(id)
        .collect::<BTreeSet<_>>();
    (1..)
        .map(|i| format!("{prefix}{i}"))
        .find(|v| !used.contains(v.as_str()))
        .unwrap_or_default()
}
pub(super) fn toggle(s: &Value, start: usize) -> Result<Value> {
    let (last, back) = bounds(s, start)?;
    let first = &s["nodes"][start];
    let mut m = meta(first).clone();
    let mut output = s.clone();
    if let Some(target) = m["entry"].as_str().map(str::to_owned) {
        ensure!(
            first["type"] == "wait"
                && first["seconds"] == 0
                && first["goto"] == back
                && first.as_object().is_some_and(|o| o.len() == 5)
                && s["nodes"][start + 1]["id"] == target,
            "{}",
            key("context.changed_gate")
        );
        m.as_object_mut()
            .context(key("context.missing"))?
            .remove("entry");
        let redirects = BTreeMap::from([(id(first).to_owned(), target)]);
        redirect_all(&mut output, &redirects, None)?;
        output["nodes"]
            .as_array_mut()
            .context(key("context.missing"))?
            .remove(start);
        output["nodes"][start]["_editor"]["segment"] = m;
    } else {
        let gate = fresh(s, "bypass");
        let redirects = BTreeMap::from([(id(first).to_owned(), gate.clone())]);
        redirect_all(&mut output, &redirects, Some(start..last + 1))?;
        m["entry"] = first["id"].clone();
        let nodes = output["nodes"]
            .as_array_mut()
            .context(key("context.missing"))?;
        if let Some(editor) = nodes[start]
            .get_mut("_editor")
            .and_then(Value::as_object_mut)
        {
            editor.remove("segment");
        }
        nodes.insert(
            start,
            json!({"id":gate,"type":"wait","seconds":0,"goto":back,"_editor":{"segment":m}}),
        );
    }
    lom_core::validate::validate_story(&output)?;
    Ok(output)
}
pub(super) fn stage_before(s: &Value, point: usize) -> Result<Value> {
    let all = ns(s)?;
    let goal = id(all.get(point).context(key("context.missing"))?);
    let route = preview::route(s, goal).context(key("context.missing"))?;
    let nodes = all.iter().map(|n| (id(n), n)).collect::<BTreeMap<_, _>>();
    let mut state = preview::initial_state(s);
    for v in route.iter().take_while(|v| v.as_str() != goal) {
        if let Some(n) = nodes.get(v.as_str()) {
            extraction::apply_stage(&mut state, s, n);
        }
    }
    Ok(state)
}
fn restore_actions(story: &Value, block: &[Value], state: &Value) -> Result<Vec<Value>> {
    let snapshot = stages::snapshot(story, state);
    let mut actors = BTreeSet::new();
    let mut layers = BTreeSet::new();
    let mut overlays = BTreeSet::new();
    let mut cameras = BTreeSet::new();
    let mut pictures = BTreeSet::new();
    let mut all_actors = false;
    for n in block
        .iter()
        .flat_map(|n| std::iter::once(n).chain(n["actions"].as_array().into_iter().flatten()))
    {
        let kind = n["type"].as_str().unwrap_or("");
        match kind {
            "say" | "show" | "hide" | "face" | "move" | "rotate" | "offset" | "focus" | "dim"
            | "mood" | "portrait" => {
                if let Some(actor) = n["character"].as_str().filter(|_| n["mode"] != "offscreen") {
                    actors.insert(actor);
                }
                if kind == "dim" && n["all"] == true || kind == "focus" {
                    all_actors = true;
                }
                for cue in n["cues"].as_array().into_iter().flatten() {
                    if let Some(actor) = cue["character"].as_str() {
                        actors.insert(actor);
                    }
                }
            }
            "hide_all" => all_actors = true,
            "sound" if n["kind"] == "env" => {
                layers.insert("sound");
            }
            "music" => {
                layers.insert("music");
                if n["op"] == "stop" || n["name"].as_str().is_some_and(|v| v.starts_with("user:")) {
                    layers.insert("sound");
                }
            }
            "scene" => {
                layers.insert("scene");
                layers.insert("background");
            }
            "overlay" => {
                if let Some(slot) = n["slot"].as_str() {
                    overlays.insert(slot);
                }
            }
            "camera" => {
                if let Some(name) = n["name"].as_str() {
                    cameras.insert(name);
                }
            }
            "cg" if n["kind"] != "march" => {
                if let Some(k) = n["kind"].as_str() {
                    pictures.insert(k);
                }
            }
            "mask" | "transition" | "background" | "custom_cg" | "render_priority" => {
                layers.insert(kind);
            }
            _ => {}
        }
    }
    let mut restore = vec![];
    if layers.contains("scene") {
        ensure!(
            state["view"].is_string() || state["background"].is_string(),
            "{}",
            key("stages.unknown")
        );
        if state["view"] == "out" {
            restore.push(json!({"type":"scene","view":"out"}));
        }
    } else if layers.contains("background") && !state["background"].is_string() {
        restore.push(json!({"type":"background","action":"clear","fade":0}));
    }
    if all_actors {
        actors.extend(
            state["actors"]
                .as_object()
                .into_iter()
                .flat_map(|m| m.keys().map(String::as_str)),
        );
    }
    for actor in &actors {
        if state["actors"].get(actor).is_none() {
            restore.push(json!({"type":"hide","character":actor,"fadeDuration":0}));
        }
    }
    for &slot in &overlays {
        if state["overlays"].get(slot).is_none() {
            restore.push(json!({"type":"overlay","action":"hide","slot":slot,"fade":0}));
        }
    }
    for &name in &cameras {
        if state["camera_filters"].get(name).is_none() {
            restore.push(json!({"type":"camera","name":name,"active":false}));
        }
    }
    for &kind in &pictures {
        if state["official_pictures"].get(kind).is_none() {
            let Some(src) = block
                .iter()
                .find(|n| n["type"] == "cg" && n["kind"] == kind)
            else {
                continue;
            };
            let mut off = src.clone();
            off["action"] = json!("hide");
            if let Some(obj) = off.as_object_mut() {
                for field in ["id", "goto", "_editor", "event_text", "wait_after"] {
                    obj.remove(field);
                }
            }
            restore.push(off);
        }
    }
    if layers.contains("custom_cg") && !state["custom_cg"].is_object() {
        restore.push(json!({"type":"custom_cg","action":"hide","fade":0}));
    }
    if layers.contains("mask") && state["manual_think_mask"] != true {
        restore.push(json!({"type":"mask","show":false}));
    }
    if layers.contains("transition")
        && state["blackout"]["amount"].as_f64().unwrap_or_default() < 1.
    {
        restore.push(json!({"type":"transition","phase":"out","dir":state["blackout"]["dir"]}));
    }
    for r in snapshot {
        let selected = match r["type"].as_str().unwrap_or("") {
            "overlay" => r["slot"].as_str().is_some_and(|s| overlays.contains(s)),
            "camera" => r["name"].as_str().is_some_and(|s| cameras.contains(s)),
            "cg" => r["kind"].as_str().is_some_and(|s| pictures.contains(s)),
            "show" | "move" | "rotate" | "offset" | "mood" | "dim" => {
                r["character"].as_str().is_some_and(|a| actors.contains(a))
            }
            k => layers.contains(k),
        };
        if selected {
            restore.push(r);
        }
    }
    if layers.contains("music") && !state["music"].is_object() {
        restore.push(json!({"type":"music","op":"fadeout","name":"","seconds":0.1}));
    }
    if layers.contains("sound") && !state["env_sound"].is_object() {
        restore.push(json!({"type":"sound","kind":"env","op":"fadeout","name":"","seconds":0.1}));
    }
    Ok(restore)
}
pub(super) fn with_restoration(s: &Value, start: usize) -> Result<(Value, usize)> {
    let (last, back) = bounds(s, start)?;
    let m = meta(&s["nodes"][start]);
    ensure!(
        m["entry"].is_null() && m["restore"] != true,
        "{}",
        key("context.missing")
    );
    let state = stage_before(s, start)?;
    let mut rows = restore_actions(s, &ns(s)?[start..=last], &state)?;
    if rows.is_empty() {
        return Ok((s.clone(), 0));
    }
    let mut used = ns(s)?
        .iter()
        .map(|n| id(n).to_owned())
        .collect::<BTreeSet<_>>();
    let mut members = m["members"]
        .as_array()
        .cloned()
        .context(key("context.missing"))?;
    let mut seq = 1;
    for r in &mut rows {
        while !used.insert(format!("restore{seq}")) {
            seq += 1;
        }
        r["id"] = json!(format!("restore{seq}"));
        r["_editor"]["segment_restore"] = json!(true);
        members.push(r["id"].clone());
    }
    let count = rows.len();
    rows[count - 1]["goto"] = json!(back);
    let mapping = BTreeMap::from([(back.to_owned(), id(&rows[0]).to_owned())]);
    let mut out = s.clone();
    let nodes = out["nodes"]
        .as_array_mut()
        .context(key("context.missing"))?;
    for r in &mut nodes[start..=last] {
        retarget(r, &mapping);
    }
    nodes[start]["_editor"]["segment"]["members"] = json!(members);
    nodes[start]["_editor"]["segment"]["restore"] = json!(true);
    nodes.splice(last + 1..last + 1, rows);
    lom_core::validate::validate_story(&out)?;
    Ok((out, count))
}

#[derive(Default)]
pub(super) struct Cursor {
    open: bool,
    view: SourceView,
    compare: bool,
    focus: bool,
    // Keep the patch search position while browsing its surrounding steps.
    context_scroll: Option<f32>,
}
pub(super) type Views = BTreeMap<String, Cursor>;
fn baseline<'a>(story: &'a Value, n: &Value) -> Option<&'a Value> {
    let old = story["vanilla_import"]["origins"].get(origin_index(n)?)?;
    (old["node"]["type"] == "say").then_some(&old["node"])
}
fn original_hits(s: &Value, filter: &str) -> Vec<usize> {
    let query = crate::i18n::simplified_label(filter).to_lowercase();
    s["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(i, n)| {
            let v = baseline(s, n)?;
            let matches = |value: &Value| {
                value.as_str().is_some_and(|v| {
                    crate::i18n::simplified_label(v)
                        .to_lowercase()
                        .contains(&query)
                })
            };
            (query.is_empty()
                || matches(&v["text"])
                || matches(&v["character"])
                || matches(&n["text"])
                || matches(&s["vanilla_import"]["origins"][origin_index(n)?]["code"]))
            .then_some(i)
        })
        .collect()
}
fn line(n: &Value, c: &Catalog) -> String {
    let who = n["character"].as_str().unwrap_or("");
    let body = n["text"]
        .as_str()
        .or_else(|| n["name"].as_str())
        .or_else(|| n["view"].as_str())
        .unwrap_or("");
    let label = if n["type"] == "say" {
        String::new()
    } else {
        c.node_label(n)
    };
    [label.as_str(), who, body]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("  ")
}
fn rows(s: &Value) -> Vec<(usize, &'static str)> {
    let Some(nodes) = s["nodes"].as_array() else {
        return vec![];
    };
    let returns = nodes
        .iter()
        .filter_map(|n| meta(n)["return_to"].as_str())
        .collect::<BTreeSet<_>>();
    nodes
        .iter()
        .enumerate()
        .filter_map(|(i, n)| {
            let label = if returns.contains(id(n)) {
                "context.return"
            } else if let Some(before) = baseline(s, n) {
                if before["text"] != n["text"] {
                    "context.changed"
                } else {
                    "context.original"
                }
            } else if meta(n)["entry"].is_string() {
                "context.disabled"
            } else if n["_editor"]["segment_restore"] == true {
                "context.restoring"
            } else if origin_index(n).is_some()
                || n["type"] == "native_action" && id(n).contains("_op")
            {
                return None;
            } else if n["type"] == "end" && n["resume_original"] == true {
                "context.rejoin"
            } else {
                "context.added"
            };
            Some((i, label))
        })
        .collect()
}
enum Command {
    Select(usize),
    Compose(usize),
    Toggle(usize),
    Restore(usize),
    Play(usize),
    Back(usize),
}
pub(super) struct Compose {
    chapter: String,
    rev: u64,
    req: SegmentInsertion,
    mode: usize,
    text: String,
    actor: Value,
    restore: bool,
    error: Option<String>,
}
impl Compose {
    fn build(&self, p: &Project) -> Result<(Value, usize, usize)> {
        let mut temp;
        let s = if self.mode == 3 {
            p.stories
                .get(&self.req.chapter)
                .context(key("context.missing"))?
        } else {
            ensure!(!self.text.trim().is_empty(), "{}", key("context.blank"));
            let mut say = if self.mode == 2 {
                self.actor.clone()
            } else {
                json!({"mode":"narrative"})
            };
            say["type"] = json!("say");
            say["text"] = json!(self.text);
            say["id"] = json!("line");
            temp = json!({"story_schema":2,"id":"inline","start":"line","nodes":[say,{"id":"back","type":"end"}]});
            &mut temp
        };
        let (mut next, at, mut count) = segment_insertion::insert_segment(
            self.req.story.clone(),
            s,
            &self.req.anchor,
            self.req.before,
        )?;
        if self.mode == 0 {
            let anchor = find(&next, &self.req.anchor).context(key("context.missing"))?;
            for name in ["mode", "character", "portrait"] {
                if let Some(value) = next["nodes"][anchor].get(name).cloned() {
                    next["nodes"][at][name] = value;
                }
            }
            next["nodes"][at]["inherit_dialog"] = json!(true);
            lom_core::validate::validate_story(&next)?;
        }
        if self.restore {
            let (restored, extra) = with_restoration(&next, at)?;
            count += extra;
            next = restored;
        }
        Ok((next, at, count))
    }
}
impl App {
    pub(super) fn source_at(&mut self, at: usize) {
        let mut view = SourceView::from_story(self.story()).unwrap_or_default();
        let selected = &self.story()["nodes"][at];
        let start = entry(self.story(), at).unwrap_or(at);
        if let Some(anchor) = meta(&self.story()["nodes"][start])["anchor"].as_str() {
            view.anchor = anchor.to_owned();
        } else if baseline(self.story(), selected).is_some() {
            view.anchor = id(selected).to_owned();
        }
        view.target = original::target(self.story()).unwrap_or("").to_owned();
        let cursor = self
            .original_context
            .entry(self.current.clone())
            .or_default();
        cursor.open = true;
        cursor.view = view;
        cursor.focus = true;
    }
    pub(super) fn begin_compose(&mut self, mut req: SegmentInsertion) {
        if !self.apply_pending_drafts() {
            return;
        }
        self.track();
        self.flush();
        let mode = if req.chapter.is_empty() { 0 } else { 3 };
        if req.chapter.is_empty() {
            req.chapter = self
                .project
                .stories
                .iter()
                .find(|(_, s)| original::target(s).is_none())
                .map(|(k, _)| k.clone())
                .unwrap_or_default();
        }
        self.compose = Some(Compose {
            chapter: self.current.clone(),
            rev: self.document_revision,
            req,
            mode,
            text: String::new(),
            actor: json!({"type":"say","mode":"character","character":"player","portrait":"normal"}),
            restore: false,
            error: None,
        });
    }
    pub(super) fn compose_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.compose.take() else {
            return;
        };
        let mut close = false;
        let mut inserted = None;
        let modal = egui::Modal::new(egui::Id::new("inline-original")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 80.).clamp(300., 730.));
            ui.heading(key("context.add"));
            egui::ScrollArea::vertical()
                .id_salt("context-compose-form")
                .max_height(ctx.content_rect().height() * 0.68)
                .show(ui, |ui| {
                    let s = &d.req.story;
                    if let Some(at) = find(s, &d.req.anchor) {
                        let first = at.saturating_sub(12);
                        let last = (at + 13).min(s["nodes"].as_array().map_or(0, Vec::len));
                        if let Some(n) = (first..at)
                            .rev()
                            .map(|i| &s["nodes"][i])
                            .find(|n| n["type"] == "say")
                        {
                            ui.weak(line(n, &self.catalog));
                        }
                        ui.strong(line(&s["nodes"][at], &self.catalog));
                        if let Some(n) = ((at + 1)..last)
                            .map(|i| &s["nodes"][i])
                            .find(|n| n["type"] == "say")
                        {
                            ui.weak(line(n, &self.catalog));
                        }
                    }
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut d.req.before, true, key("vanilla.segment_before"));
                        ui.selectable_value(&mut d.req.before, false, key("vanilla.segment_after"));
                    });
                    ui.horizontal_wrapped(|ui| {
                        for (i, title) in [
                            "context.same",
                            "context.narrate",
                            "context.actor",
                            "context.chapter",
                        ]
                        .iter()
                        .enumerate()
                        {
                            ui.selectable_value(&mut d.mode, i, key(title));
                        }
                    });
                    if d.mode == 3 {
                        let chapters: Vec<_> = self
                            .project
                            .stories
                            .iter()
                            .filter(|(_, v)| original::target(v).is_none())
                            .collect();
                        if chapters.is_empty() {
                            ui.label(key("vanilla.segment_empty"));
                        } else {
                            crate::forms::SearchCombo::from_id_salt("choose-insertion")
                                .width(ui.available_width())
                                .selected_text(
                                    self.project
                                        .stories
                                        .get(&d.req.chapter)
                                        .and_then(|s| s["title"].as_str())
                                        .unwrap_or(&d.req.chapter),
                                )
                                .show_ui(ui, |ui, q| {
                                    for (id, v) in chapters {
                                        let title = v["title"].as_str().unwrap_or(id);
                                        if crate::forms::resource_matches(id, title, q)
                                            && ui
                                                .selectable_value(
                                                    &mut d.req.chapter,
                                                    id.clone(),
                                                    format!("{title} · {id}"),
                                                )
                                                .clicked()
                                        {
                                            ui.close();
                                        }
                                    }
                                });
                        }
                    } else {
                        if d.mode == 2 {
                            for (k, label) in [("character", "人物"), ("portrait", "表情")] {
                                let opts = self.catalog.options(k, &d.actor, &[], &[]);
                                ui.horizontal_wrapped(|ui| {
                                    if crate::forms::pick(ui, &mut d.actor, k, label, opts)
                                        && k == "character"
                                    {
                                        let faces =
                                            self.catalog.options("portrait", &d.actor, &[], &[]);
                                        if !faces.iter().any(|(id, _)| d.actor["portrait"] == *id) {
                                            d.actor["portrait"] = json!(faces
                                                .first()
                                                .map(|v| v.0.as_str())
                                                .unwrap_or("normal"));
                                        }
                                    }
                                });
                            }
                        }
                        ui.add(
                            egui::TextEdit::multiline(&mut d.text)
                                .desired_width(f32::INFINITY)
                                .desired_rows(3)
                                .hint_text(key("context.blank")),
                        );
                    }
                    ui.checkbox(&mut d.restore, key("context.restore"));
                    if d.restore {
                        ui.small(key("context.restore_hint"));
                    }
                    ui.weak(key("context.conversion"));
                    if let Some(e) = &d.error {
                        ui.colored_label(ui.visuals().error_fg_color, e);
                    }
                });
            let valid = d.rev == self.document_revision
                && d.chapter == self.current
                && if d.mode == 3 {
                    !d.req.chapter.is_empty()
                } else {
                    !d.text.trim().is_empty()
                };
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(valid, egui::Button::new(key("context.insert")))
                    .clicked()
                {
                    match d.build(&self.project) {
                        Ok(result) => inserted = Some(result),
                        Err(e) => d.error = Some(crate::error_ui::capture(e)),
                    }
                }
                if ui.button(tr("取消")).clicked() {
                    close = true;
                }
            });
        });
        if let Some((story, at, count)) = inserted {
            self.replace_original(story, at, count);
            self.source_at(at);
        } else if !close && !modal.should_close() {
            self.compose = Some(d);
        }
    }
    fn replace_original(&mut self, story: Value, at: usize, count: usize) {
        self.flush();
        self.project.stories.insert(self.current.clone(), story);
        self.select_step(at, false, false);
        if count > 1 {
            self.multiselect = (at..at + count).collect();
        }
        self.view = View::Stage;
        self.stop_preview();
        self.audio.stop();
        self.needs_compile = true;
        self.track();
        self.flush();
        self.status = key("context.updated");
    }
}

impl App {
    pub(super) fn original_context_ui(&mut self, ui: &mut egui::Ui) {
        let chapter = self.current.clone();
        let mut cursor = self.original_context.remove(&chapter).unwrap_or_else(|| {
            let local = SourceView::from_story(self.story());
            Cursor {
                open: local.is_some(),
                view: local.unwrap_or_default(),
                focus: true,
                ..Default::default()
            }
        });
        ui.toggle_value(&mut cursor.open, key("context.title"));
        if !cursor.open {
            self.original_context.insert(chapter, cursor);
            return;
        }
        let story = self.story();
        let Some(nodes) = story["nodes"].as_array() else {
            return;
        };
        let mut cmd = None;
        let c = &self.catalog;
        let view = &mut cursor.view;
        let mut hit_changed = false;
        if view.target.is_empty() {
            view.target = original::target(story).unwrap_or("").to_owned();
        }
        ui.horizontal_wrapped(|ui| {
            if !view.chapter_filter.is_empty() {
                ui.weak(&view.chapter_filter);
            }
            hit_changed = ui
                .add(
                    egui::TextEdit::singleline(&mut view.filter)
                        .hint_text(key("vanilla.text_search"))
                        .desired_width((ui.available_width() - 150.).max(116.)),
                )
                .changed();
        });
        let hits = original_hits(story, &view.filter);
        let mut current = hits
            .iter()
            .position(|&i| id(&nodes[i]) == view.anchor)
            .or_else(|| hits.iter().position(|&i| i == self.selected))
            .unwrap_or_else(|| {
                if hit_changed {
                    0
                } else {
                    view.hit.min(hits.len().saturating_sub(1))
                }
            });
        ui.horizontal_wrapped(|ui| {
            if hits.is_empty() {
                ui.label(key("vanilla.no_matches"));
                if ui.small_button(key("vanilla.clear_search")).clicked() {
                    view.filter.clear();
                }
            } else {
                if ui
                    .small_button("‹")
                    .on_hover_text(key("context.prev"))
                    .clicked()
                {
                    current = (current + hits.len() - 1) % hits.len();
                    hit_changed = true;
                }
                ui.label(format!("{}/{}", current + 1, hits.len()));
                if ui
                    .small_button("›")
                    .on_hover_text(key("context.next"))
                    .clicked()
                {
                    current = (current + 1) % hits.len();
                    hit_changed = true;
                }
                if ui.small_button(key("context.back")).clicked() {
                    cmd = Some(Command::Back(hits[current]));
                }
            }
            ui.toggle_value(&mut cursor.compare, key("context.compare"));
        });
        if let Some(&i) = hits.get(current) {
            view.anchor = id(&nodes[i]).to_owned();
            view.hit = current;
            if hit_changed {
                cursor.focus = true;
            }
        }
        let items = rows(story);
        let height = (ui.ctx().content_rect().height() * 0.23).clamp(116., 320.);
        let line_height = ui.spacing().interact_size.y.max(23.);
        if cursor.focus {
            if let Some(row) = items
                .iter()
                .position(|(i, _)| nodes[*i]["id"] == view.anchor)
            {
                cursor.context_scroll = Some(
                    (row as f32 * (line_height + ui.spacing().item_spacing.y) - height * 0.38)
                        .max(0.),
                );
            }
            cursor.focus = false;
        }
        let list = egui::ScrollArea::vertical()
            .id_salt(("original-rows", &chapter))
            .max_height(height)
            .auto_shrink([false, false]);
        let list = if let Some(y) = cursor.context_scroll.take() {
            list.vertical_scroll_offset(y)
        } else {
            list
        };
        list.show_rows(ui, line_height, items.len(), |ui, range| {
            // A child wider than the row expands the parent's available width.
            // Keep all insertion buttons on the same edge, even at high UI zoom.
            let right = ui.available_rect_before_wrap().right();
            let add_width = ui.spacing().interact_size.y.max(36.);
            for row in range {
                let (index, label) = items[row];
                let n = &nodes[index];
                let original = baseline(story, n);
                let is_hit = view.anchor == id(n);
                ui.push_id(index, |ui| {
                    ui.horizontal(|ui| {
                        let mut badge = RichText::new(key(label)).small();
                        if is_hit {
                            badge = badge.strong().underline();
                        } else if origin_index(n).is_none() {
                            badge = badge.color(ui.visuals().hyperlink_color);
                        }
                        ui.label(badge);
                        let reserved = if original.is_some() {
                            add_width + ui.spacing().item_spacing.x
                        } else {
                            0.
                        };
                        let width = (right - ui.next_widget_position().x - reserved).max(24.);
                        let mut text = line(n, c);
                        if text.trim().is_empty() {
                            text = id(n).to_owned();
                        }
                        if ui
                            .add_sized(
                                [width, line_height],
                                egui::Button::selectable(
                                    index == self.selected,
                                    (text.clone(), egui::Atom::grow()),
                                )
                                .truncate(),
                            )
                            .on_hover_text(text)
                            .clicked()
                        {
                            cmd = Some(Command::Select(index));
                            if let Some(j) = hits.iter().position(|&v| v == index) {
                                view.anchor = id(n).to_owned();
                                view.hit = j;
                            }
                        }
                        if original.is_some()
                            && ui
                                .add_sized([add_width, line_height], egui::Button::new("＋").small())
                                .on_hover_text(key("context.add"))
                                .clicked()
                        {
                            view.anchor = id(n).to_owned();
                            if let Some(j) = hits.iter().position(|&v| v == index) {
                                view.hit = j;
                            }
                            cmd = Some(Command::Compose(index));
                        }
                    })
                });
            }
        });
        let seg = entry(story, self.selected);
        let anchor = seg
            .and_then(|i| meta(&nodes[i])["anchor"].as_str())
            .and_then(|a| find(story, a))
            .or_else(|| hits.get(current).copied())
            .unwrap_or(self.selected);
        if cursor.compare {
            ui.columns(2, |cols| {
                cols[0].strong(key("context.before"));
                cols[1].strong(key("context.after"));
                let orig = &nodes[anchor];
                if let Some(v) = baseline(story, orig) {
                    cols[0].label(line(v, c));
                }
                if let Some(i) = seg {
                    let m = meta(&nodes[i]);
                    if m["before"] != true {
                        cols[1].label(line(orig, c));
                    }
                    if m["entry"].is_string() {
                        cols[1].weak(key("context.disabled"));
                    } else {
                        for name in m["members"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                        {
                            if let Some(j) = find(story, name) {
                                cols[1].label(format!("＋ {}", line(&nodes[j], c)));
                            }
                        }
                    }
                    if m["before"] == true {
                        cols[1].label(line(orig, c));
                    }
                    if let Some(back) = m["return_to"].as_str() {
                        cols[1].weak(format!("↩ {back}"));
                    }
                } else {
                    cols[1].label(line(orig, c));
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            if ui.small_button(key("context.play")).clicked() {
                cmd = Some(Command::Play(anchor));
            }
            if let Some(i) = seg {
                let m = meta(&nodes[i]);
                let skipped = m["entry"].is_string();
                if ui
                    .small_button(key(if skipped {
                        "context.enable"
                    } else {
                        "context.disable"
                    }))
                    .clicked()
                {
                    cmd = Some(Command::Toggle(i));
                }
                if let Some(back) = m["return_to"].as_str().and_then(|id| find(story, id)) {
                    if ui.small_button(key("context.return_link")).clicked() {
                        cmd = Some(Command::Select(back));
                    }
                }
                if !skipped
                    && m["restore"] != true
                    && ui
                        .small_button(key("context.restore"))
                        .on_hover_text(key("context.restore_hint"))
                        .clicked()
                {
                    cmd = Some(Command::Restore(i));
                }
            }
        });
        ui.separator();
        if matches!(cmd, Some(Command::Back(_))) {
            cursor.focus = true;
        }
        let view = cursor.view.clone();
        self.original_context.insert(chapter, cursor);
        if let Some(command) = cmd {
            match command {
                Command::Select(index) | Command::Back(index) => {
                    self.select_step(index, false, false);
                    self.stop_preview();
                    self.audio.stop();
                }
                Command::Compose(i) => {
                    let mut s = self.story().clone();
                    view.save(&mut s);
                    self.begin_compose(SegmentInsertion {
                        anchor: id(&s["nodes"][i]).to_owned(),
                        story: s,
                        chapter: String::new(),
                        before: false,
                    });
                }
                Command::Toggle(i) => match toggle(self.story(), i) {
                    Ok(next) => self.replace_original(next, i, 1),
                    Err(e) => self.error = Some(crate::error_ui::capture(e)),
                },
                Command::Restore(i) => match with_restoration(self.story(), i) {
                    Ok((_, 0)) => self.status = key("context.unchanged"),
                    Ok((next, _)) => self.replace_original(next, i, 1),
                    Err(e) => self.error = Some(crate::error_ui::capture(e)),
                },
                Command::Play(i) => {
                    if let Some(at) = previous_five(self.story(), i) {
                        self.select_step(at, false, false);
                        self.play_current();
                    } else {
                        self.status = key("extract.unreachable");
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inline_restores_second_hit_and_disabling_skips_all_branches() {
        let source="setsaydialog(saydialogs.narrative)\nsetcharacter(narrative)\nsay(\"起\")\nsay(\"同名\")\nsay(\"二\")\nsay(\"三\")\nsay(\"四\")\nsay(\"五\")\nsay(\"同名\")\nsay(\"续\")\n";
        let s = original::import(source, "main", "Test", "DEMO", &BTreeMap::new()).unwrap();
        let hits = original_hits(&s, "同名");
        assert_eq!(hits.len(), 2);
        assert_eq!(previous_five(&s, hits[1]), Some(hits[0]));
        let dest = id(&s["nodes"][hits[1]]).to_string();
        let mut cursor = SourceView::default();
        cursor.target = "DEMO".into();
        cursor.anchor = dest.clone();
        cursor.filter = "同名".into();
        cursor.chapter_filter = "章".into();
        cursor.scroll = 199.;
        cursor.hit = 1;
        for before in [false, true] {
            let mut story = s.clone();
            cursor.save(&mut story);
            let mut p = Project::new_vanilla_patch("DEMO").unwrap();
            let d = Compose {
                chapter: "main".into(),
                rev: 0,
                req: SegmentInsertion {
                    story,
                    anchor: dest.clone(),
                    chapter: String::new(),
                    before,
                },
                mode: 0,
                text: "加一句".to_owned(),
                actor: Value::Null,
                restore: false,
                error: None,
            };
            let (s, at, count) = d.build(&p).unwrap();
            assert_eq!(count, 2);
            assert_eq!(s["nodes"][at]["inherit_dialog"], true);
            assert_eq!(entry(&s, at + 1), Some(at));
            assert_eq!(s["nodes"][hits[0]]["text"], "同名");
            let walk = |s: &Value| {
                let last = ns(s).unwrap().iter().find(|n| n["text"] == "续").unwrap();
                preview::route(s, id(last))
                    .unwrap()
                    .iter()
                    .filter_map(|a| s["nodes"][find(s, a)?]["text"].as_str().map(str::to_owned))
                    .collect::<Vec<_>>()
            };
            let mut lines = vec!["起", "同名", "二", "三", "四", "五", "同名", "续"];
            lines.insert(if before { 6 } else { 7 }, "加一句");
            assert_eq!(walk(&s), lines);
            let off = toggle(&s, at).unwrap();
            assert!(!walk(&off).iter().any(|line| line == "加一句"));
            assert_eq!(walk(&toggle(&off, at).unwrap()), lines);
            p.stories.insert("main".into(), s.clone());
            let root = tempfile::tempdir().unwrap();
            p.save_to(&root.path().join("source")).unwrap();
            let reopened = Project::open(&root.path().join("source")).unwrap();
            let view = SourceView::from_story(&reopened.stories["main"]).unwrap();
            assert_eq!(
                (
                    view.anchor.as_str(),
                    view.filter.as_str(),
                    view.hit,
                    view.scroll
                ),
                (dest.as_str(), "同名", 1, 199.)
            );
            let package = reopened
                .export(&root.path().join("context.lommod"))
                .unwrap();
            let final_story = Project::open(&package)
                .unwrap()
                .stories
                .remove("main")
                .unwrap();
            assert!(SourceView::from_story(&final_story).is_none());
            assert_eq!(walk(&final_story), lines);
        }
    }
    #[test]
    fn stable_bookmark_prefers_the_key_over_the_first_equal_line() {
        let s=original::import("setsaydialog(saydialogs.narrative)\nsetcharacter(narrative)\nsay(\"一样\")\nsay(\"一样\")","main","Test","DEMO",&BTreeMap::new()).unwrap();
        let hits = original_hits(&s, "一样");
        let k = format!("MOD_test_main_{}", id(&s["nodes"][hits[1]]));
        assert_eq!(
            original::bookmark_node(&s, &k, "一样", "test"),
            Some(hits[1])
        );
    }
}
