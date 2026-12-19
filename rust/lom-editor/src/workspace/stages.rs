//! Reusable stage snapshots and per-incoming-edge corrections. Stored actions
//! are a whitelist of visual state and looping audio, never game state.
use super::flow_edit::{ports, splice, Port};
use super::*;
use crate::i18n::key;
use anyhow::{ensure, Result};

pub(super) fn visible(n: &Value) -> bool {
    match n["type"].as_str().unwrap_or_default() {
        "show" | "move" | "rotate" | "offset" | "dim" | "mood" | "camera" | "scene"
        | "background" | "custom_cg" | "overlay" | "mask" | "transition" | "render_priority"
        | "music" => true,
        "sound" => n["kind"] == "env",
        "cg" => n["kind"] != "march",
        _ => false,
    }
}
fn clean(mut n: Value) -> Value {
    if let Some(o) = n.as_object_mut() {
        for field in ["id", "goto", "wait_after", "_editor", "delay"] {
            o.remove(field);
        }
    }
    n
}
pub(super) fn snapshot(story: &Value, state: &Value) -> Vec<Value> {
    preview::stage_steps(story, state.clone(), "")
        .into_iter()
        .filter(visible)
        .map(clean)
        .collect()
}
fn frozen(block: &[Value]) -> Value {
    let mut ns = block.to_vec();
    ns.push(json!({"type":"wait","seconds":0}));
    for (i, n) in ns.iter_mut().enumerate() {
        n["id"] = json!(format!("still{i}"));
    }
    json!({"id":"still","start":"still0","nodes":ns})
}
fn save(story: &Value, name: &str, block: &[Value]) -> Result<Value> {
    let name = name.trim();
    ensure!(
        !name.is_empty() && !block.is_empty() && block.iter().all(visible),
        "{}",
        key("stages.empty")
    );
    let mut s = story.clone();
    let saved = &mut s["_editor"]["stages"];
    if saved.is_null() {
        *saved = json!([]);
    }
    let list = saved.as_array_mut().context("无效的舞台清单")?;
    ensure!(
        !list.iter().any(|v| v["name"] == name),
        "{}",
        key("stages.duplicate")
    );
    list.push(json!({"name":name,"actions":block}));
    Ok(s)
}
fn restore(
    story: &Value,
    at: usize,
    port: Option<&Port>,
    block: Vec<Value>,
) -> Result<(Value, usize)> {
    ensure!(block.iter().all(visible), "{}", key("stages.empty"));
    if let Some(p) = port {
        return splice(story, at, p, block);
    }
    // Prepend at the chapter entrance. Jumps to the old start within the
    // chapter continue to target that step, without replaying a scene setup.
    ensure!(
        story.get("vanilla_import").is_none() && story.get("vanilla_patch").is_none(),
        "{}",
        key("stages.next")
    );
    let mut tmp = story.clone();
    let first = story["start"].as_str().context("缺少章节入口")?;
    let ns = tmp["nodes"].as_array_mut().context("缺少步骤")?;
    ns.insert(
        0,
        json!({"id":"temporary_anchor","type":"wait","seconds":0,"goto":first}),
    );
    let port = ports(&tmp, 0).into_iter().next().context("缺少章节入口")?;
    let (mut s, _) = splice(&tmp, 0, &port, block)?;
    s["start"] = s["nodes"][0]["goto"].clone();
    s["nodes"].as_array_mut().context("缺少步骤")?.remove(0);
    Ok((s, 0))
}
fn actor_ops(block: &[Value], id: &str) -> Vec<Value> {
    block
        .iter()
        .filter(|n| {
            n["character"] == id
                && matches!(
                    n["type"].as_str(),
                    Some("show" | "move" | "offset" | "rotate" | "dim" | "mood")
                )
        })
        .cloned()
        .collect()
}
fn outfit(
    c: &Catalog,
    state: &Value,
    block: &[Value],
    old: &str,
    to: &str,
    expression: &str,
) -> Result<Vec<Value>> {
    let mut ops = actor_ops(block, old);
    let show = ops
        .first_mut()
        .filter(|n| n["type"] == "show")
        .context("未找到在场人物")?;
    ensure!(
        c.appearance_options(show).iter().any(|(id, _)| id == to),
        "{}",
        key("stages.choose")
    );
    let prev = show["portrait"].clone();
    c.select_appearance(show, to);
    let id = show["character"].clone();
    ensure!(
        id == old || state["actors"].get(id.as_str().unwrap_or("")).is_none(),
        "{}",
        key("stages.already")
    );
    let chosen = if expression.is_empty() {
        prev
    } else {
        json!(expression)
    };
    ensure!(
        c.options("portrait", show, &[], &[])
            .iter()
            .any(|(k, _)| chosen == *k),
        "{}",
        key("stages.missing")
    );
    show["portrait"] = chosen;
    for n in &mut ops {
        n["character"] = id.clone();
    }
    if !ops.iter().any(|n| n["type"] == "dim") {
        ops.push(json!({"type":"dim","character":id,"dimmed":false,"mode":"until_dialogue"}));
    }
    ops.insert(0, json!({"type":"hide","character":old,"fadeDuration":0}));
    Ok(ops)
}

struct PathState {
    index: usize,
    port: Port,
    state: Value,
    sources: BTreeMap<String, usize>,
    block: Vec<Value>,
    still: Value,
}
fn paths(story: &Value, at: usize) -> (Vec<PathState>, bool) {
    let mut result = vec![];
    let Some(ns) = story["nodes"].as_array() else {
        return (result, true);
    };
    let target = &story["nodes"][at]["id"];
    let ids: BTreeMap<_, _> = ns
        .iter()
        .enumerate()
        .filter_map(|(i, n)| Some((n["id"].as_str()?, i)))
        .collect();
    let mut partial = false;
    for (i, n) in ns.iter().enumerate() {
        for p in ports(story, i).into_iter().filter(|p| *target == p.target) {
            if result.len() >= 32 {
                return (result, true);
            }
            let Some(walk) = preview::route(story, n["id"].as_str().unwrap_or("")) else {
                partial = true;
                continue;
            };
            if walk.iter().any(|id| *target == *id) {
                partial = true;
                continue;
            }
            let mut sources = BTreeMap::new();
            let mut state = preview::initial_state(story);
            for id in walk {
                let Some(&j) = ids.get(id.as_str()) else {
                    continue;
                };
                let old = state.clone();
                preview::apply(&mut state, &ns[j]);
                for field in ["blackout", "music", "env_sound", "view", "background"] {
                    if state[field] != old[field] {
                        sources.insert(field.to_owned(), j);
                    }
                }
                for cid in [&old, &state]
                    .iter()
                    .flat_map(|s| s["actors"].as_object().into_iter().flat_map(|m| m.keys()))
                {
                    if old["actors"][cid] != state["actors"][cid] {
                        sources.insert(format!("actor/{cid}"), j);
                    }
                }
            }
            let block = snapshot(story, &state);
            let still = frozen(&block);
            result.push(PathState {
                index: i,
                port: p,
                state,
                sources,
                block,
                still,
            });
        }
    }
    (result, partial)
}
pub(super) fn comparable(s: &Value) -> BTreeMap<String, Value> {
    let mut result = BTreeMap::new();
    result.insert("blackout".into(), s["blackout"]["amount"].clone());
    result.insert("music".into(), s["music"]["name"].clone());
    result.insert("env_sound".into(), s["env_sound"]["name"].clone());
    result.insert("view".into(), json!([s["view"], s["background"]]));
    for (id, v) in s["actors"].as_object().into_iter().flatten() {
        result.insert(format!("actor/{id}"), v.clone());
    }
    result
}
fn align(from: &PathState, to: &PathState, fields: &BTreeSet<String>) -> Result<Vec<Value>> {
    let mut ops = vec![];
    for k in fields {
        let t = &to.state;
        let s = &from.state;
        match k.as_str(){
            "blackout"=>ops.push(json!({"type":"transition","phase":if t["blackout"]["amount"]==1.0 {"in"}else{"out"},"dir":if t["blackout"]["amount"]==1.0{&t["blackout"]["dir"]}else{&s["blackout"]["dir"]}})),
            "music"|"env_sound"=>{
                if t[k].is_object(){ops.push(t[k].clone());}
                else if k=="music"{ops.push(json!({"type":"music","op":"fadeout","name":"","seconds":0.1}));}
                else{ops.push(json!({"type":"sound","kind":"env","op":"fadeout","name":"","seconds":0.1}));}
                if k=="music" && !fields.contains("env_sound") && s["env_sound"].is_object() && t[k]["name"].as_str().is_some_and(|n|n.starts_with("user:")){
                    ops.push(s["env_sound"].clone());
                }
            }
            "view"=>{
                ensure!(t["view"].is_string()||t["background"].is_string(),"{}",key("stages.unknown"));
                ops.extend(to.block.iter().filter(|n|n["type"]=="scene" || n["type"]=="background").cloned());
            }
            _=>if let Some(id)=k.strip_prefix("actor/"){
                if s["actors"].get(id).is_some(){ops.push(json!({"type":"hide","character":id}));}
                let mut a=actor_ops(&to.block,id);
                if !a.is_empty() && !a.iter().any(|n|n["type"]=="dim"){
                    a.push(json!({"type":"dim","character":id,"dimmed":false,"mode":"until_dialogue"}));
                }
                ops.extend(a);
            }
        }
    }
    ops.sort_by_key(|n| match n["type"].as_str() {
        Some("music") => 1,
        Some("sound") => 2,
        _ => 0,
    });
    Ok(ops)
}
type Saved = (String, Vec<Value>);
pub(super) struct Dialog {
    rev: u64,
    chapter: String,
    at: usize,
    mode: usize,
    name: String,
    block: Vec<Value>,
    state: Value,
    saved: Vec<Saved>,
    item: usize,
    ports: Vec<Port>,
    exit: usize,
    paths: Vec<PathState>,
    partial: bool,
    source: usize,
    reference: usize,
    fields: BTreeSet<String>,
    actor: String,
    variant: String,
    portrait: String,
    viewer: Preview,
}
fn summary(v: &Value) -> String {
    if v.is_null() {
        return "—".into();
    }
    if let Some(s) = v.as_str() {
        return s.to_owned();
    }
    if v.is_object() {
        let mut line = [
            "portrait",
            "position",
            "facing",
            "appearance",
            "layout_scale",
        ]
        .into_iter()
        .filter_map(|k| {
            v[k].as_str()
                .map(str::to_owned)
                .or_else(|| v[k].as_f64().map(|n| format!("{n}%")))
        })
        .collect::<Vec<_>>()
        .join(" · ");
        line.push_str(&format!(
            "  ({}, {})  {}°",
            v["offset_x"], v["offset_y"], v["rotation"]
        ));
        if v["dimmed"] == true {
            line.push_str(&format!(" · {}", key("node.dim")));
        }
        return line;
    }
    if let Some(a) = v.as_array() {
        return a
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" / ");
    }
    if v == 1.0 {
        key("stages.covered")
    } else {
        key("stages.opened")
    }
}
fn pick(
    ui: &mut egui::Ui,
    name: &str,
    list: impl IntoIterator<Item = String>,
    idx: &mut usize,
) -> bool {
    let items = list.into_iter().collect::<Vec<_>>();
    let old = *idx;
    egui::ComboBox::from_id_salt(name)
        .selected_text(items.get(*idx).cloned().unwrap_or_default())
        .show_ui(ui, |ui| {
            for (i, text) in items.iter().enumerate() {
                ui.selectable_value(idx, i, text);
            }
        });
    old != *idx
}
fn still_view(ui: &mut egui::Ui, viewer: &mut Preview, p: &Project, story: &Value) {
    let width = ui.available_width();
    ui.allocate_ui(Vec2::new(width, (width * 0.5625).min(335.)), |ui| {
        ui.set_max_size(Vec2::new(width, (width * 0.5625).min(335.)));
        let end = story["nodes"]
            .as_array()
            .map_or(0, |a| a.len().saturating_sub(1));
        viewer.show(ui, p, story, end, None);
    });
}
impl Dialog {
    fn new(a: &App, mode: usize) -> Self {
        let s = a.story();
        let at = a.selected;
        let id = s["nodes"][at]["id"].as_str().unwrap_or("");
        let state = preview::simulate(s, id);
        let block = snapshot(s, &state);
        let mut saved = vec![];
        for (chapter, story) in &a.project.stories {
            for v in story["_editor"]["stages"].as_array().into_iter().flatten() {
                if let (Some(name), Some(ops)) = (v["name"].as_str(), v["actions"].as_array()) {
                    if !ops.is_empty() && ops.iter().all(visible) {
                        saved.push((format!("{chapter} / {name}"), ops.clone()));
                    }
                }
            }
        }
        let (paths, partial) = if mode == 2 {
            paths(s, at)
        } else {
            (vec![], false)
        };
        let mut viewer = a.preview.for_another_project(Path::new("."));
        viewer.stage_only = true;
        viewer.library = a.preview.library.clone();
        viewer.mapping = a.preview.mapping.clone();
        viewer.resolution = a.preview.resolution;
        let ports = ports(s, at);
        let exit = usize::from(!ports.is_empty());
        Self {
            rev: a.document_revision,
            chapter: a.current.clone(),
            at,
            mode,
            name: id.into(),
            state,
            block,
            saved,
            item: 0,
            ports,
            exit,
            paths,
            partial,
            source: 0,
            reference: 1,
            fields: Default::default(),
            actor: String::new(),
            variant: String::new(),
            portrait: String::new(),
            viewer,
        }
    }
    fn compare(
        &mut self,
        ui: &mut egui::Ui,
        p: &Project,
        seek: &mut Option<usize>,
    ) -> Option<Result<(Value, usize)>> {
        ui.label(key("stages.approx"));
        if self.paths.len() < 2 {
            ui.label(key("stages.single"));
            return None;
        }
        if self.partial {
            ui.colored_label(ui.visuals().warn_fg_color, key("guide.partial"));
        }
        let labels = self
            .paths
            .iter()
            .map(|v| format!("{} · {}", v.index + 1, v.port.label))
            .collect::<Vec<_>>();
        ui.columns(2, |cols| {
            for (i, idx) in [&mut self.source, &mut self.reference]
                .into_iter()
                .enumerate()
            {
                let ui = &mut cols[i];
                ui.label(key(if i == 0 { "stages.from" } else { "stages.to" }));
                if pick(ui, &format!("route{i}"), labels.clone(), idx) {
                    self.fields.clear();
                }
                still_view(ui, &mut self.viewer, p, &self.paths[*idx].still);
            }
        });
        let src = &self.paths[self.source];
        let dst = &self.paths[self.reference];
        let left = comparable(&src.state);
        let right = comparable(&dst.state);
        let all = left.keys().chain(right.keys()).collect::<BTreeSet<_>>();
        egui::ScrollArea::vertical()
            .max_height(235.)
            .show(ui, |ui| {
                for k in all {
                    let (x, y) = (
                        left.get(k).unwrap_or(&Value::Null),
                        right.get(k).unwrap_or(&Value::Null),
                    );
                    if x == y {
                        continue;
                    }
                    ui.horizontal_wrapped(|ui| {
                        let name = match k.as_str() {
                            "blackout" => key("node.transition"),
                            "view" => key("node.background"),
                            "music" => key("node.music"),
                            "env_sound" => key("node.sound"),
                            _ => k.trim_start_matches("actor/").to_string(),
                        };
                        let mut checked = self.fields.contains(k);
                        if ui.checkbox(&mut checked, name).changed() {
                            if checked {
                                self.fields.insert(k.clone());
                            } else {
                                self.fields.remove(k);
                            }
                        }
                        for (j, (path, v)) in [(src, x), (dst, y)].into_iter().enumerate() {
                            if j == 1 {
                                ui.label("→");
                            }
                            if ui.link(summary(v)).clicked() {
                                let mut index = path.sources.get(k).copied();
                                if k == "view" {
                                    index = index.max(path.sources.get("background").copied());
                                }
                                *seek = Some(index.unwrap_or(path.index));
                            }
                        }
                    });
                }
            });
        if ui
            .add_enabled(
                !self.fields.is_empty(),
                egui::Button::new(key("stages.align")),
            )
            .clicked()
        {
            return Some(
                align(src, dst, &self.fields)
                    .and_then(|ops| splice(&p.stories[&self.chapter], src.index, &src.port, ops)),
            );
        }
        None
    }
    fn change_costume(&mut self, ui: &mut egui::Ui, c: &Catalog) -> Option<Vec<Value>> {
        let names = c
            .options("character", &Value::Null, &[], &[])
            .into_iter()
            .collect::<BTreeMap<_, _>>();
        ui.horizontal_wrapped(|ui| {
            for n in self
                .block
                .iter()
                .filter(|n| n["type"] == "show" && c.appearance_options(n).len() >= 2)
            {
                let id = n["character"].as_str().unwrap_or_default();
                if ui
                    .selectable_value(
                        &mut self.actor,
                        id.to_owned(),
                        names.get(id).map_or(id, String::as_str),
                    )
                    .changed()
                {
                    self.variant.clear();
                    self.portrait.clear();
                }
            }
        });
        let Some(n) = self
            .block
            .iter()
            .find(|n| n["type"] == "show" && n["character"] == self.actor)
        else {
            ui.label(key("stages.choose"));
            return None;
        };
        ui.horizontal_wrapped(|ui| {
            for (id, label) in c.appearance_options(n) {
                if ui.selectable_value(&mut self.variant, id, label).changed() {
                    self.portrait.clear();
                }
            }
        });
        if self.variant.is_empty() {
            return None;
        }
        let mut copy = n.clone();
        c.select_appearance(&mut copy, &self.variant);
        let choices = c.options("portrait", &copy, &[], &[]);
        let same = choices.iter().any(|(id, _)| n["portrait"] == *id);
        if self.portrait.is_empty() && same {
            self.portrait = n["portrait"].as_str().unwrap_or_default().into();
        }
        ui.label(format!(
            "{} · {} → {}",
            self.actor,
            summary(&n["portrait"]),
            summary(&copy["character"])
        ));
        if !same {
            ui.colored_label(ui.visuals().warn_fg_color, key("stages.missing"));
        }
        egui::ScrollArea::vertical()
            .max_height(130.)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (id, label) in choices {
                        ui.selectable_value(&mut self.portrait, id, label);
                    }
                })
            });
        if self.portrait.is_empty() {
            return None;
        }
        match outfit(
            c,
            &self.state,
            &self.block,
            &self.actor,
            &self.variant,
            &self.portrait,
        ) {
            Ok(ops) => Some(ops),
            Err(e) => {
                ui.colored_label(ui.visuals().warn_fg_color, e.to_string());
                None
            }
        }
    }
}
impl App {
    pub(super) fn stage_action(&mut self, ui: &mut egui::Ui) {
        for (mode, name) in [
            "stages.save",
            "stages.restore",
            "stages.compare",
            "stages.swap",
        ]
        .iter()
        .enumerate()
        {
            if ui.button(key(name)).clicked() {
                ui.close();
                self.track();
                self.flush();
                self.stages = Some(Dialog::new(self, mode));
            }
        }
    }
    pub(super) fn stage_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.stages.take() else {
            return;
        };
        if self.current != d.chapter || self.document_revision != d.rev {
            self.status = key("review.changed");
            return;
        }
        let mut open = true;
        let mut apply = None;
        let mut seek = None;
        let title = key([
            "stages.save",
            "stages.restore",
            "stages.compare",
            "stages.swap",
        ][d.mode]);
        egui::Window::new(&title)
            .id(egui::Id::new(("stage_kit", d.mode)))
            .open(&mut open)
            .default_width(if d.mode == 2 { 920. } else { 570. })
            .show(ctx, |ui| {
                ui.small(format!(
                    "{}  ·  {} {}",
                    d.chapter,
                    d.at + 1,
                    key("stages.note")
                ));
                if d.mode == 2 {
                    apply = d.compare(ui, &self.project, &mut seek);
                    return;
                }
                if d.mode == 0 {
                    ui.text_edit_singleline(&mut d.name);
                    still_view(ui, &mut d.viewer, &self.project, &frozen(&d.block));
                    if ui
                        .add_enabled(
                            !d.block.is_empty() && !d.name.trim().is_empty(),
                            egui::Button::new(title),
                        )
                        .clicked()
                    {
                        apply = Some(save(self.story(), &d.name, &d.block).map(|s| (s, d.at)));
                    }
                    return;
                }
                let mut list = d
                    .ports
                    .iter()
                    .map(|p| format!("{} → {}", p.label, p.target))
                    .collect::<Vec<_>>();
                if d.mode == 1 {
                    list.insert(0, key("stages.entrance"));
                } else if list.is_empty() {
                    ui.label(key("stages.next"));
                    return;
                }
                let mut index = if d.mode == 1 {
                    d.exit
                } else {
                    d.exit.saturating_sub(1)
                };
                pick(ui, "stage_placement", list, &mut index);
                d.exit = if d.mode == 1 { index } else { index + 1 };
                let ops = if d.mode == 1 {
                    if d.saved.is_empty() {
                        ui.label(key("stages.no_saved"));
                        return;
                    }
                    pick(
                        ui,
                        "stage_tpl",
                        d.saved.iter().map(|s| s.0.clone()),
                        &mut d.item,
                    );
                    d.saved[d.item].1.clone()
                } else {
                    let Some(b) = d.change_costume(ui, &self.catalog) else {
                        return;
                    };
                    b
                };
                let mut all = if d.mode == 3 { d.block.clone() } else { vec![] };
                all.extend_from_slice(&ops);
                still_view(ui, &mut d.viewer, &self.project, &frozen(&all));
                if ui.button(title).clicked() {
                    let port = d.exit.checked_sub(1).and_then(|i| d.ports.get(i));
                    apply = Some(if d.mode == 1 {
                        restore(self.story(), d.at, port, ops)
                    } else {
                        port.context("当前步骤没有出口")
                            .and_then(|p| splice(self.story(), d.at, p, ops))
                    });
                }
            });
        if let Some(index) = seek {
            self.select_step(index, false, false);
        }
        if let Some(result) = apply {
            match result.and_then(|(s, i)| {
                self.apply_story_edit(s)?;
                self.select_step(i, false, false);
                Ok(())
            }) {
                Ok(()) => {
                    open = false;
                    self.status = key("stages.done");
                }
                Err(e) => self.error = Some(crate::error_ui::capture(e)),
            }
        }
        if open {
            self.stages = Some(d);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capture_keeps_stage_and_loops_but_never_replays_logic() {
        let s = json!({"id":"main","start":"a","nodes":[
            {"id":"a","type":"show","character":"girl5","portrait":"special1","position":"L","scale":120,"facing":"left"},
            {"id":"b","type":"offset","character":"girl5","x":30,"y":50,"absolute":true,"scale":120},
            {"id":"c","type":"music","name":"GamePlay_001"},{"id":"d","type":"sound","name":"once"},
            {"id":"e","type":"flag","key":"coin","value":12},{"id":"f","type":"affinity","character":"girl5","value":50},
            {"id":"g","type":"item","key":"gift"},{"id":"h","type":"dim","character":"girl5","dimmed":true},
            {"id":"i","type":"background","action":"set","image":"user:night"},{"id":"j","type":"end"}]});
        let state = preview::simulate(&s, "i");
        let ops = snapshot(&s, &state);
        assert!(ops.iter().all(|n| matches!(
            n["type"].as_str(),
            Some("background" | "show" | "offset" | "dim" | "music")
        )));
        let saved = save(&s, "night", &ops).unwrap();
        assert!(save(&saved, "night", &ops).is_err());
        assert!(restore(&s, 0, None, vec![json!({"type":"affinity"})]).is_err());
        let dest = json!({"id":"dest","start":"fin","nodes":[{"id":"fin","type":"end"}]});
        let (dest, _) = restore(&dest, 0, None, ops).unwrap();
        let fresh = preview::simulate(&dest, "fin");
        for k in ["actors", "music", "background"] {
            assert_eq!(fresh[k], state[k], "{k}");
        }
        assert_eq!(fresh["actors"]["girl5"]["dimmed"], true);
        assert_eq!(fresh["music"]["name"], "GamePlay_001");
        assert_eq!(fresh["background"], "user:night");
    }
    #[test]
    fn outfit_insertion_roundtrips_after_moving_and_dimming() {
        let original = json!({"id":"main","story_schema":2,"start":"scene","nodes":[
            {"id":"scene","type":"scene","view":"temple_day"},
            {"id":"stage","type":"show","character":"girl5","portrait":"special1","position":"L1","facing":"left","fadeDuration":0.1},
            {"id":"side","type":"show","character":"sister1","portrait":"normal","position":"R1","facing":"right","fadeDuration":0.1},
            {"id":"offset","type":"offset","character":"girl5","x":55,"y":-24,"absolute":true,"scale":114,"duration":0.1},
            {"id":"shade","type":"dim","character":"girl5","dimmed":true,"mode":"until_dialogue"},
            {"id":"before","type":"wait","seconds":1.2},
            {"id":"after","type":"wait","seconds":1.4},
            {"id":"done","type":"end"}
        ]});
        let state = preview::simulate(&original, "before");
        let ops = outfit(
            &Catalog::new(),
            &state,
            &snapshot(&original, &state),
            "girl5",
            "girl5_9",
            "",
        )
        .unwrap();
        let (story, _) = splice(&original, 5, &ports(&original, 5)[0], ops).unwrap();
        let mut project = Project::new();
        project.stories.insert("main".into(), story.clone());
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("outfit.lommod");
        project.export(&output).unwrap();
        let reopened = Project::open(&output).unwrap();
        let result = preview::simulate(&reopened.stories["main"], "after");
        for key in [
            "portrait",
            "position",
            "facing",
            "layout_scale",
            "offset",
            "dimmed",
        ] {
            assert_eq!(
                result["actors"]["girl5_9"][key], state["actors"]["girl5"][key],
                "{key}"
            );
        }
        assert_eq!(result["actors"]["sister1"], state["actors"]["sister1"]);
    }

    #[test]
    fn switch_prefers_same_expression_and_requires_explicit_replacement() {
        let catalog = Catalog::new();
        for portrait in ["special1", "special5"] {
            let story = json!({"id":"main","start":"a","nodes":[
                {"id":"a","type":"show","character":"girl5","position":"L","portrait":portrait,"scale":114,"facing":"left"},
                {"id":"b","type":"dim","character":"girl5","dimmed":true},{"id":"fin","type":"end"}]});
            let state = preview::simulate(&story, "b");
            let block = snapshot(&story, &state);
            let swap = outfit(&catalog, &state, &block, "girl5", "girl5_9", "");
            assert_eq!(swap.is_ok(), portrait == "special1");
            let ops = swap.unwrap_or_else(|_| {
                outfit(&catalog, &state, &block, "girl5", "girl5_9", "normal").unwrap()
            });
            let (new, _) = splice(&story, 1, &ports(&story, 1)[0], ops).unwrap();
            lom_core::validate::validate_story_with_catalog(&new, &catalog.data).unwrap();
            let after = preview::simulate(&new, "fin");
            assert_eq!(after["actors"].as_object().unwrap().len(), 1);
            let person = &after["actors"]["girl5_9"];
            assert_eq!(
                person["portrait"],
                if portrait == "special1" {
                    "special1"
                } else {
                    "normal"
                }
            );
            for k in ["position", "facing", "layout_scale", "dimmed"] {
                assert_eq!(person[k], state["actors"]["girl5"][k]);
            }
            assert!(state["actors"]["girl5"].is_object());
        }
    }
    #[test]
    fn reveal_one_arm_keeps_its_distinct_performer_and_music() {
        let s = json!({"id":"main","start":"choice","nodes":[
            {"id":"choice","type":"choice","options":[{"text":"A","goto":"a"},{"text":"B","goto":"b"}]},
            {"id":"a","type":"show","character":"girl5","position":"L","portrait":"normal"},
            {"id":"sa","type":"music","name":"GamePlay_001"},
            {"id":"ta","type":"transition","phase":"in","dir":"lr","goto":"j"},
            {"id":"b","type":"show","character":"player","position":"R","portrait":"normal"},
            {"id":"sb","type":"music","name":"GamePlay_002","goto":"j"},
            {"id":"j","type":"end"}]});
        let (before, partial) = paths(&s, 6);
        assert!(!partial);
        assert_eq!(before.len(), 2);
        let ops = align(&before[0], &before[1], &BTreeSet::from(["blackout".into()])).unwrap();
        assert_eq!(ops.len(), 1);
        let (new, _) = splice(&s, 3, &before[0].port, ops).unwrap();
        let (after, _) = paths(&new, 7);
        assert_eq!(after.len(), 2);
        for i in 0..2 {
            assert_eq!(after[i].state["blackout"]["amount"], 0.0);
            for k in ["actors", "music"] {
                assert_eq!(before[i].state[k], after[i].state[k]);
            }
        }
    }
}
