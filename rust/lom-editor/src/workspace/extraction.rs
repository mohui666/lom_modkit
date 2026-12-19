//! Build a self-contained, editable performance. Never transplant raw code,
//! local variable bindings, branch decisions or gameplay effects.
use super::*;
use crate::{i18n::key, native_forms::call_name};
use anyhow::{ensure, Result};
use lom_core::{native_instructions, vanilla_import};

fn id(v: &Value) -> &str {
    v["id"].as_str().unwrap_or("")
}
fn kind(v: &Value) -> &str {
    v["type"].as_str().unwrap_or("")
}
fn contains_local(v: &Value) -> bool {
    match v {
        Value::Object(o) => v["kind"] == "local" || o.values().any(contains_local),
        Value::Array(a) => a.iter().any(contains_local),
        _ => false,
    }
}
fn literal(v: &Value) -> Option<&str> {
    (v["kind"] == "literal")
        .then(|| v["value"].as_str())
        .flatten()
}
fn character_handle(mut v: &Value) -> Option<&str> {
    for field in ["gameObject", "holder", "State"] {
        if v["kind"] != "member" || v["field"] != field {
            return None;
        }
        v = &v["object"];
    }
    if call_name(v) != "characters.Get" {
        return None;
    }
    literal(&v["args"][0])
}
fn setting<'a>(ops: &'a [Value], key: &str) -> Option<&'a Value> {
    ops.iter()
        .rev()
        .find(|x| x["target"]["object"]["args"][1]["value"] == key)
        .map(|x| &x["value"])
}
fn block(ops: &[Value]) -> Option<Value> {
    if let [one] = ops {
        let call = &one["expression"];
        match call_name(call).as_str() {
            "luamanager.StopMusic" if call["args"] == json!([]) => {
                return Some(json!({"type":"music","op":"stop","name":""}))
            }
            "luamanager.FadeOutMusic"
                if call["args"][0]["kind"] == "literal" && call["args"][0]["value"].is_number() =>
            {
                return Some(
                    json!({"type":"music","op":"fadeout","name":"","seconds":call["args"][0]["value"]}),
                );
            }
            _ => {}
        }
    }
    match native_instructions::display_block(ops)? {
        "shock" => {
            let actor = character_handle(setting(ops, "ShockPosition")?)?;
            let duration = setting(ops, "ShockDuration")?;
            if duration["kind"] != "literal" || !duration["value"].is_number() {
                return None;
            }
            Some(json!({"type":"shock","character":actor,"duration":duration["value"]}))
        }
        "view" => Some(json!({"type":"scene","view":literal(setting(ops,"ViewName")?)?})),
        "out" => Some(json!({"type":"scene","view":"out"})),
        _ => None,
    }
}
fn original_ops<'a>(story: &'a Value, node: &'a Value) -> &'a [Value] {
    let ops = if kind(node) == "native_action" {
        &node["operations"]
    } else if let Some(i) = vanilla_import::origin_index(node) {
        let source = &story["vanilla_import"]["origins"][i];
        if vanilla_import::comparable(node) != vanilla_import::comparable(&source["node"]) {
            return &[];
        }
        &source["operations"]
    } else {
        return &[];
    };
    ops.as_array().map(Vec::as_slice).unwrap_or(&[])
}
pub(super) fn apply_stage(state: &mut Value, story: &Value, node: &Value) {
    if kind(node) == "native_action" {
        if let Some(op) = block(original_ops(story, node)) {
            preview::apply(state, &op);
        }
    } else {
        preview::apply(state, node);
    }
}
fn simplify_show(n: &Value, ops: &[Value]) -> Option<Vec<Value>> {
    let [one] = ops else { return None };
    let call = &one["expression"];
    if call_name(call) == "stage.showPortrait" {
        return Some(vec![
            json!({"type":"portrait","character":n["character"],"portrait":n["portrait"],"fade_out":0,"fade_in":0}),
        ]);
    }
    if call_name(call) != "stage.show" {
        return None;
    }
    let fields = call["args"][0]["entries"]
        .as_array()?
        .iter()
        .map(|v| Some((literal(&v["key"])?, &v["value"])))
        .collect::<Option<BTreeMap<_, _>>>()?;
    if fields.contains_key("facing")
        && fields
            .keys()
            .all(|k| matches!(*k, "character" | "facing" | "useDefaultSettings"))
    {
        return Some(vec![
            json!({"type":"face","character":n["character"],"facing":n["facing"]}),
        ]);
    }
    let from = literal(fields.get("fromPosition")?)?;
    let to = literal(fields.get("toPosition")?)?;
    if from == to {
        return None;
    }
    let mut out = vec![];
    if fields.contains_key("portrait") || fields.contains_key("facing") {
        let mut first = n.clone();
        first["position"] = json!(from);
        first["moveDuration"] = json!(0);
        out.push(first);
    }
    out.push(
        json!({"type":"move","character":n["character"],"from":from,"to":to,
        "duration":n["moveDuration"].as_f64().unwrap_or(0.)}),
    );
    Some(out)
}
pub(super) fn presentation(n: &Value) -> bool {
    stages::visible(n)
        || matches!(
            kind(n),
            "say"
                | "wait"
                | "face"
                | "portrait"
                | "shock"
                | "hide"
                | "hide_all"
                | "focus"
                | "effect"
                | "sound"
                | "shake"
        )
        || kind(n) == "parallel"
            && n["actions"]
                .as_array()
                .is_some_and(|a| a.iter().all(presentation))
}
fn independent(mut n: Value) -> Value {
    if let Some(o) = n.as_object_mut() {
        for k in ["id", "goto", "_editor", "inherit_dialog", "resume_node"] {
            o.remove(k);
        }
    }
    n
}
fn absorbed(op: &Value) -> bool {
    let e = &op["expression"];
    match call_name(e).as_str() {
        "runwait" => matches!(
            call_name(&e["args"][0]).as_str(),
            "characters.LoadCharacterAsset" | "flowcharts.LoadView"
        ),
        "setsaydialog" | "setcharacter" | "characters.LoadCharacterPortrait" => true,
        _ => false,
    }
}
#[derive(Default)]
pub(super) struct Sequence {
    prefix: Vec<Value>,
    pub(super) actions: Vec<Value>,
    pub(super) dependencies: Vec<String>,
}
fn note(v: &Value, reason: &str) -> String {
    format!("{}  ·  {}", id(v), key(reason))
}
pub(super) fn prepare(story: &Value, from: usize, through: usize) -> Result<Sequence> {
    let ns = story["nodes"].as_array().context(key("extract.range"))?;
    let a = id(ns.get(from).context(key("extract.range"))?);
    let b = id(ns.get(through).context(key("extract.range"))?);
    let index: BTreeMap<_, _> = ns.iter().map(|n| (id(n), n)).collect();
    let route = preview::route_from(story, a, b).context(key("extract.unreachable"))?;
    let mut result = Sequence::default();
    if let Some(prefix) = preview::route(story, a) {
        let mut state = preview::initial_state(story);
        for n in prefix
            .iter()
            .take_while(|i| i.as_str() != a)
            .filter_map(|i| index.get(i.as_str()))
        {
            if matches!(
                kind(n),
                "choice" | "native_branch" | "branch" | "dice" | "raw"
            ) {
                result.dependencies.push(note(n, "extract.prefix_route"));
            }
            apply_stage(&mut state, story, n);
        }
        result.prefix = stages::snapshot(story, &state);
    } else {
        result.dependencies.push(key("extract.no_prefix"));
    }
    let mut elapsed = 0.0_f64;
    for i in &route {
        let n = *index.get(i.as_str()).context(key("extract.range"))?;
        let ops = original_ops(story, n);
        // The native shock block starts asynchronously. The independent
        // editor step already waits for it. Consume only the immediately
        // following native wait, never a separately authored delay.
        let included = std::mem::take(&mut elapsed);
        if included > 0. && kind(n) == "wait" && !ops.is_empty() {
            let seconds = n["seconds"].as_f64().unwrap_or_default();
            if seconds + 1e-6 < included {
                result.dependencies.push(note(n, "extract.overlap"));
            }
            let mut delay = independent(n.clone());
            delay["seconds"] = json!((seconds - included).max(0.));
            if seconds > included || delay["wait_after"].is_number() {
                result.actions.push(delay);
            }
            continue;
        }
        if ops.iter().any(contains_local) {
            result.dependencies.push(note(n, "extract.local"));
        }
        match kind(n) {
            "native_action" => {
                if let Some(mut action) = block(ops) {
                    if let Some(t) = n.get("wait_after") {
                        action["wait_after"] = t.clone();
                    }
                    if kind(&action) == "shock" {
                        elapsed = action["duration"].as_f64().unwrap_or_default();
                    }
                    if kind(&action) == "music" {
                        elapsed = action["seconds"].as_f64().unwrap_or_default();
                    }
                    result.actions.push(action);
                } else if !ops.iter().all(absorbed) {
                    let name = crate::native_forms::summary(n);
                    result
                        .dependencies
                        .push(format!("{}  ·  {name}", note(n, "extract.script")));
                }
            }
            "end" => {}
            "choice" | "branch" | "native_branch" | "dice" => {
                result.dependencies.push(note(n, "extract.branch"));
            }
            "raw" => result.dependencies.push(note(n, "extract.script")),
            _ if presentation(n) => {
                let mut rows = if kind(n) == "show" {
                    simplify_show(n, ops)
                } else {
                    None
                }
                .unwrap_or_else(|| vec![n.clone()]);
                if let (Some(wait), Some(last)) = (n.get("wait_after"), rows.last_mut()) {
                    last["wait_after"] = wait.clone();
                }
                if !ops.is_empty() {
                    if let Some(last) = rows.last().filter(|last| kind(last) == "move") {
                        elapsed = last["duration"].as_f64().unwrap_or_default();
                    }
                }
                result.actions.extend(rows.into_iter().map(independent));
            }
            _ => {
                result
                    .dependencies
                    .push(format!("{}  ·  {}", note(n, "extract.omitted"), kind(n)))
            }
        }
    }
    Ok(result)
}
fn visit_actors(n: &Value, f: &mut impl FnMut(&str, &str)) {
    if let Some(actor) = n["character"].as_str().filter(|s| !s.is_empty()) {
        f(actor, n["portrait"].as_str().unwrap_or(""));
    }
    if let Some(actor) = n["address"]["character"].as_str() {
        f(actor, "");
    }
    for actor in n["exclude_characters"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        f(actor, "");
    }
    for key in ["actions", "cues"] {
        for child in n[key].as_array().into_iter().flatten() {
            visit_actors(child, f);
        }
    }
}
#[derive(Default, Clone)]
pub(super) struct Casting {
    actors: BTreeMap<String, String>,
    faces: BTreeMap<(String, String), String>,
}
impl Casting {
    pub(super) fn apply(&self, n: &mut Value) {
        if let Some(old) = n["character"].as_str() {
            if let Some(new) = self.actors.get(old).filter(|new| new.as_str() != old) {
                let portrait = n["portrait"]
                    .as_str()
                    .and_then(|face| self.faces.get(&(old.to_string(), face.to_string())));
                if let Some(o) = n.as_object_mut() {
                    o.remove("appearance");
                }
                n["character"] = json!(new);
                if let Some(face) = portrait {
                    n["portrait"] = json!(face);
                }
            }
        }
        if let Some(actor) = n["address"]["character"]
            .as_str()
            .and_then(|a| self.actors.get(a))
        {
            n["address"]["character"] = json!(actor);
        }
        for value in n
            .get_mut("exclude_characters")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            if let Some(actor) = value.as_str().and_then(|a| self.actors.get(a)) {
                *value = json!(actor);
            }
        }
        for k in ["actions", "cues"] {
            for child in n
                .get_mut(k)
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
            {
                self.apply(child);
            }
        }
    }
}
impl Sequence {
    fn active(&self, stage: bool, dialogue: bool) -> impl Iterator<Item = &Value> {
        self.prefix.iter().filter(move |_| stage).chain(
            self.actions
                .iter()
                .filter(move |n| dialogue || kind(n) != "say"),
        )
    }
    fn build(&self, c: &Casting, stage: bool, dialogue: bool) -> Result<Value> {
        ensure!(
            self.actions.iter().any(|n| dialogue || kind(n) != "say"),
            "{}",
            key("extract.empty")
        );
        let mut rows = vec![];
        for (i, r) in self.active(stage, dialogue).enumerate() {
            let mut n = r.clone();
            c.apply(&mut n);
            n["id"] = json!(format!("take{}", i + 1));
            rows.push(n);
        }
        rows.push(json!({"id":"done","type":"end"}));
        let s = json!({"story_schema":2,"id":"take","title":key("extract.name"),"start":"take1","nodes":rows});
        lom_core::validate::validate_story(&s)?;
        Ok(s)
    }
}

pub(super) struct Dialog {
    chapter: String,
    rev: u64,
    labels: Vec<String>,
    start: usize,
    end: usize,
    stage: bool,
    dialogue: bool,
    casting: Casting,
    sequence: Result<Sequence>,
    generated: Option<Result<Value>>,
    reviewed: bool,
}
pub(super) fn picker(
    ui: &mut egui::Ui,
    title: &str,
    labels: &[String],
    selected: &mut usize,
) -> bool {
    let old = *selected;
    ui.strong(key(title));
    crate::forms::SearchCombo::from_id_salt(title)
        .width(ui.available_width())
        .selected_text(labels.get(old).cloned().unwrap_or_default())
        .show_ui(ui, |ui, query| {
            for (i, label) in labels.iter().enumerate() {
                if crate::forms::resource_matches("", label, query)
                    && ui.selectable_value(selected, i, label).clicked()
                {
                    ui.close();
                }
            }
        });
    old != *selected
}
pub(super) fn cast_ui(
    ui: &mut egui::Ui,
    c: &Catalog,
    casting: &mut Casting,
    ordered: &[&Value],
) -> (bool, bool) {
    let mut choices: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for n in ordered {
        visit_actors(n, &mut |id, face| {
            let faces = choices.entry(id.to_owned()).or_default();
            if !face.is_empty() {
                faces.insert(face.to_owned());
            }
        });
    }
    let mut changed = false;
    let mut valid = true;
    let mut used = BTreeSet::new();
    for (old, faces) in choices {
        ui.push_id(&old,|ui|{
            let new=casting.actors.entry(old.clone()).or_insert_with(||old.clone());
            let mut row=json!({"type":"show","character":new});
            let opts=c.options("character",&row,&[],&[]);
            let name=opts.iter().find(|(id,_)|id==&old).map(|(_,name)|name).unwrap_or(&old);
            let label=format!("{name}  →");
            if ui.horizontal_wrapped(|ui|crate::forms::pick(ui,&mut row,"character",&label,opts)).inner {
                *new=row["character"].as_str().unwrap_or(&old).to_string();
                casting.faces.retain(|(actor,_),_|actor!=&old);
                changed=true;
            }
            if !used.insert(new.clone()) {valid=false;ui.colored_label(ui.visuals().error_fg_color,key("extract.duplicate"));}
            if *new==old{return;}
            let portraits=c.options("portrait",&row,&[],&[]);
            for face in faces {
                if portraits.iter().any(|(id,_)|id==&face){continue;}
                let k=(old.clone(),face.clone());
                let mut r=json!({"type":"show","character":new,"portrait":casting.faces.get(&k).cloned().unwrap_or_default()});
                ui.push_id(&face,|ui|{
                    ui.horizontal_wrapped(|ui|{
                        let label=format!("{}  {face}  →",key("extract.portrait"));
                        if crate::forms::pick(ui,&mut r,"portrait",&label,portraits.clone()){
                            casting.faces.insert(k.clone(),r["portrait"].as_str().unwrap_or_default().to_owned());
                            changed=true;
                        }
                    });
                });
                if !portraits.iter().any(|(id,_)|r["portrait"]==*id) {valid=false;}
            }
        });
    }
    (changed, valid)
}
impl App {
    pub(super) fn begin_extraction(&mut self) {
        if !self.apply_pending_drafts() {
            return;
        }
        self.track();
        self.flush();
        let s = self.story();
        let Some(ns) = s["nodes"].as_array().filter(|a| !a.is_empty()) else {
            return;
        };
        let start = self
            .multiselect
            .first()
            .copied()
            .unwrap_or(self.selected)
            .min(ns.len() - 1);
        let end = self
            .multiselect
            .last()
            .copied()
            .unwrap_or(start)
            .max(start)
            .min(ns.len() - 1);
        let labels = ns
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let detail = n["text"]
                    .as_str()
                    .or_else(|| n["character"].as_str())
                    .or_else(|| n["name"].as_str())
                    .unwrap_or("");
                format!(
                    "{}  {}  {}  {}",
                    i + 1,
                    id(n),
                    self.catalog.node_label(n),
                    short(detail, 36)
                )
            })
            .collect();
        self.extraction = Some(Dialog {
            chapter: self.current.clone(),
            rev: self.document_revision,
            labels,
            start,
            end,
            stage: true,
            dialogue: false,
            casting: Casting::default(),
            sequence: prepare(s, start, end),
            generated: None,
            reviewed: false,
        });
    }
    pub(super) fn extraction_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.extraction.take() else {
            return;
        };
        let mut close = false;
        let mut create = None;
        let modal = egui::Modal::new(egui::Id::new("original-take")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 100.).clamp(320., 920.));
            ui.heading(key("extract.title"));
            ui.label(key("extract.hint"));
            let range_changed = ui.columns(2, |cols| {
                let a = picker(&mut cols[0], "extract.from", &d.labels, &mut d.start);
                picker(&mut cols[1], "extract.to", &d.labels, &mut d.end) || a
            });
            if range_changed {
                d.sequence = prepare(self.story(), d.start, d.end);
                d.generated = None;
                d.reviewed = false;
            }
            ui.horizontal_wrapped(|ui| {
                let stage = ui.checkbox(&mut d.stage, key("extract.stage")).changed();
                if ui
                    .checkbox(&mut d.dialogue, key("extract.dialogue"))
                    .changed()
                    || stage
                {
                    d.generated = None;
                    d.reviewed = false;
                }
            });
            let mut valid = d.rev == self.document_revision && d.chapter == self.current;
            egui::ScrollArea::vertical()
                .id_salt("take-details")
                .max_height(ctx.content_rect().height() * 0.56)
                .show(ui, |ui| {
                    let seq = match &d.sequence {
                        Ok(q) => q,
                        Err(e) => {
                            ui.colored_label(ui.visuals().error_fg_color, e.to_string());
                            valid = false;
                            return;
                        }
                    };
                    let ordered: Vec<_> = seq.active(d.stage, d.dialogue).collect();
                    ui.separator();
                    let (changed, ok) = cast_ui(ui, &self.catalog, &mut d.casting, &ordered);
                    valid &= ok;
                    if changed {
                        d.generated = None;
                    }
                    if !seq.dependencies.is_empty() {
                        ui.separator();
                        ui.colored_label(ui.visuals().warn_fg_color, key("extract.dependencies"));
                        for item in &seq.dependencies {
                            ui.label(item);
                        }
                        ui.checkbox(&mut d.reviewed, key("extract.review"));
                        valid &= d.reviewed;
                    }
                    ui.separator();
                    ui.strong(format!("{}  ·  {}", key("extract.order"), ordered.len()));
                    let draft = d
                        .generated
                        .get_or_insert_with(|| seq.build(&d.casting, d.stage, d.dialogue));
                    match draft {
                        Err(e) => {
                            valid = false;
                            ui.colored_label(ui.visuals().error_fg_color, e.to_string());
                        }
                        Ok(s) => {
                            for (i, n) in s["nodes"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .take(ordered.len())
                                .enumerate()
                            {
                                let part = if d.stage && i < seq.prefix.len() {
                                    key("extract.setup")
                                } else {
                                    (i + 1).to_string()
                                };
                                let mut parts = vec![part, self.catalog.node_label(n)];
                                for name in [
                                    "character",
                                    "portrait",
                                    "position",
                                    "from",
                                    "to",
                                    "facing",
                                    "view",
                                    "name",
                                    "text",
                                ] {
                                    if let Some(v) = n[name].as_str().filter(|s| !s.is_empty()) {
                                        parts.push(short(v, 42));
                                    }
                                }
                                ui.label(parts.join("  "));
                            }
                        }
                    }
                });
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(valid, egui::Button::new(key("extract.create")))
                    .clicked()
                {
                    create = d.generated.take().and_then(Result::ok);
                }
                if ui.button(tr("取消")).clicked() {
                    close = true;
                }
            });
        });
        if let Some(s) = create {
            self.chapter_dialog = Some(ChapterDialog {
                action: ChapterAction::Duplicate(s),
                name: key("extract.name"),
                error: None,
                focus_name: true,
            });
        } else if !close && !modal.should_close() {
            self.extraction = Some(d);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SAMPLE: &str = r#"
luamanager.PlayMusic("GamePlay_001")
stage.show{character=characters.Get("player"),fromPosition="L",toPosition="L",facing="right",useDefaultSettings=false}
stage.show{character=characters.Get("sister1"),fromPosition="R",toPosition="R",facing="left",useDefaultSettings=false}
stage.show{character=characters.Get("player"),facing="left",useDefaultSettings=false}
stage.show{character=characters.Get("sister1"),facing="right",useDefaultSettings=false}
luamanager.PlaySound("IdeaPop_001")
getvar(flowcharts.common,"ShockPosition").value=characters.Get("sister1").State.holder.gameObject
getvar(flowcharts.common,"ShockDuration").value=0.4
runblock(flowcharts.common,"shock")
setsaydialog(saydialogs.character)
setcharacter(characters.Get("sister1"))
say("还给你。")
"#;
    fn import(source: &str) -> Value {
        let mut s =
            vanilla_import::import(source, "main", "Test", "DEMO", &BTreeMap::new()).unwrap();
        native_instructions::split_imported_actions(&mut s);
        s
    }
    #[test]
    fn two_turns_shock_and_sound_keep_their_order_and_use_new_actors() {
        let s = import(SAMPLE);
        let ns = s["nodes"].as_array().unwrap();
        let start = ns
            .iter()
            .position(|n| {
                n["type"] == "show" && n["character"] == "player" && n["facing"] == "left"
            })
            .unwrap();
        let seq = prepare(&s, start, ns.len() - 1).unwrap();
        assert!(seq.dependencies.is_empty(), "{:?}", seq.dependencies);
        let mut cast = Casting::default();
        cast.actors.insert("sister1".to_owned(), "girl5".to_owned());
        let mut stage = seq.build(&cast, true, false).unwrap();
        let ops = stage["nodes"].as_array().unwrap();
        assert_eq!(
            ops.iter().map(kind).collect::<Vec<_>>(),
            ["show", "show", "music", "face", "face", "sound", "shock", "end"],
            "{ops:?}"
        );
        assert_eq!(ops[6]["duration"], 0.4);
        assert_eq!(ops[6]["character"], "girl5");
        let last = preview::simulate(&stage, "done");
        assert_eq!(last["actors"]["player"]["facing"], "left");
        assert_eq!(last["actors"]["girl5"]["facing"], "right");
        assert_eq!(last["actors"]["girl5"]["position"], "R");
        assert_eq!(last["music"]["name"], "GamePlay_001");
        assert!(last["actors"]["sister1"].is_null());
        let no_stage = seq.build(&cast, false, true).unwrap();
        assert_eq!(no_stage["nodes"][0]["type"], "face");
        assert_eq!(no_stage["nodes"][4]["character"], "girl5");
        assert!(no_stage["nodes"][4].get("inherit_dialog").is_none());
        assert!(stage.get("vanilla_import").is_none());
        stage["id"] = json!("main");
        let mut project = Project::new();
        project.stories.insert("main".to_owned(), stage.clone());
        let dir = tempfile::tempdir().unwrap();
        project.save_to(&dir.path().join("take")).unwrap();
        let reopened = Project::open(&dir.path().join("take")).unwrap();
        let path = reopened.export(&dir.path().join("take.lommod")).unwrap();
        let pkg = Project::open(&path).unwrap();
        assert_eq!(pkg.stories["main"], stage);
    }
    #[test]
    fn native_wait_is_not_paid_twice() {
        for (wait, left) in [(0.4, 0.), (1.4, 1.)] {
            let source = SAMPLE.replace("setsaydialog", &format!("wait({wait})\nsetsaydialog"));
            let s = import(&source);
            let seq = prepare(&s, 0, s["nodes"].as_array().unwrap().len() - 1).unwrap();
            let delays: f64 = seq
                .actions
                .iter()
                .filter(|n| kind(n) == "wait")
                .filter_map(|n| n["seconds"].as_f64())
                .sum();
            assert!((delays - left).abs() < 0.0001);
        }
    }
    #[test]
    fn branches_dynamic_dependencies_and_locals_are_listed_and_not_run() {
        let s=import("local total=3\nif checkpointmanager.Condition(\"OUTER\") then\ntotal=total+4\nluamanager.PlaySound(\"IdeaPop_001\")\nelse\nluamanager.StopMusic()\nend\nmark_progress(total)\nwait(1)");
        let ns = s["nodes"].as_array().unwrap();
        let seq = prepare(&s, 0, ns.len() - 1).unwrap();
        for msg in ["extract.branch", "extract.script", "extract.local"] {
            assert!(
                seq.dependencies.iter().any(|line| line.contains(&key(msg))),
                "{msg}"
            );
        }
        let a = ns.iter().position(|n| n["type"] == "sound").unwrap();
        let b = ns
            .iter()
            .position(|n| block(original_ops(&s, n)).is_some_and(|v| v["op"] == "stop"))
            .expect("stop music");
        let stop = prepare(&s, b, b)
            .unwrap()
            .build(&Casting::default(), false, false)
            .unwrap();
        assert_eq!(stop["nodes"][0]["type"], "music");
        assert!(prepare(&s, a, b).is_err());
        let output = seq.build(&Casting::default(), true, true).unwrap();
        assert!(!output.to_string().contains("total"));
        assert!(output["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|n| matches!(kind(n), "music" | "sound" | "wait" | "end")));
    }
    #[test]
    #[ignore = "Reads the locally installed game. Set LOM_GAME_DIR and optionally LOM_TAKE_OUT to a new project directory."]
    fn installed_performance() {
        let game = PathBuf::from(std::env::var_os("LOM_GAME_DIR").expect("LOM_GAME_DIR"));
        let data = lom_core::game_story::Stories::open(&game, true).unwrap();
        let mut count = 0;
        let mut samples = BTreeMap::new();
        for (target, source) in &data.sources {
            if !source.contains("stage.show")
                || !source.contains("shock")
                || !source.contains("PlaySound")
            {
                continue;
            }
            let Ok(mut s) =
                vanilla_import::import(source, "main", "Test", target, &BTreeMap::new())
            else {
                continue;
            };
            native_instructions::split_imported_actions(&mut s);
            count += 1;
            let ns = s["nodes"].as_array().unwrap();
            for (i, n) in ns.iter().enumerate() {
                let ops = original_ops(&s, n);
                if n["type"] != "native_action"
                    || native_instructions::display_block(ops) != Some("shock")
                {
                    continue;
                }
                let Some(action) = block(ops) else {
                    *samples.entry("dynamic").or_insert(0) += 1;
                    continue;
                };
                *samples.entry("shock").or_insert(0) += 1;
                let actor = action["character"].as_str().unwrap();
                let Some(j) = (i.saturating_sub(3)..(i + 4).min(ns.len()))
                    .find(|&j| ns[j]["type"] == "sound" && ns[j]["kind"] == "sound")
                else {
                    continue;
                };
                let Ok(seq) = prepare(&s, i.min(j), i.max(j)) else {
                    continue;
                };
                if !seq
                    .prefix
                    .iter()
                    .any(|n| kind(n) == "show" && n["character"] == actor)
                    || !seq.actions.iter().any(|n| kind(n) == "sound")
                    || !seq.actions.iter().any(|n| kind(n) == "shock")
                    || seq
                        .actions
                        .iter()
                        .any(|n| !matches!(kind(n), "shock" | "sound" | "wait"))
                {
                    continue;
                }
                let Some(new) =
                    ["player", "sister1", "girl5", "girl2"]
                        .into_iter()
                        .find(|&candidate| {
                            candidate != actor
                                && !seq.prefix.iter().any(|n| n["character"] == candidate)
                        })
                else {
                    continue;
                };
                let mut cast = Casting::default();
                cast.actors.insert(actor.into(), new.into());
                for row in &seq.prefix {
                    if row["character"] == actor {
                        if let Some(p) = row["portrait"].as_str() {
                            cast.faces.insert((actor.into(), p.into()), "normal".into());
                        }
                    }
                }
                let Ok(mut scene) = seq.build(&cast, true, false) else {
                    continue;
                };
                scene["id"] = json!("main");
                let state = preview::simulate(&scene, "done");
                if state["actors"].get(new).is_none() {
                    continue;
                }
                let mut p = Project::new();
                p.stories.insert("main".into(), scene.clone());
                let dir = tempfile::tempdir().unwrap();
                let Ok(path) = p.export(&dir.path().join("scene.lommod")) else {
                    continue;
                };
                assert_eq!(Project::open(&path).unwrap().stories["main"], scene);
                if let Some(folder) = std::env::var_os("LOM_TAKE_OUT") {
                    let path = PathBuf::from(folder);
                    std::fs::create_dir(&path).unwrap();
                    p.save_to(&path).unwrap();
                }
                println!(
                    "Take {target} {}..{} {actor} => {new} [{} steps], actions={:?}",
                    id(&ns[i.min(j)]),
                    id(&ns[i.max(j)]),
                    scene["nodes"].as_array().unwrap().len(),
                    seq.actions.iter().map(kind).collect::<Vec<_>>()
                );
                return;
            }
        }
        panic!("No ready-made shock with sound in {count} scripts {samples:?}");
    }
}
