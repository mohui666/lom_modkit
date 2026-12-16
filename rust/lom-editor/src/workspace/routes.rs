//! Static reverse search over actual fields. Dynamic gates stay unverified.
//! The hint draft never starts from dialogue, option text, identifiers or titles.
use super::flow_edit::{ports, Port};
use super::*;
use crate::forms::Catalog;
use crate::i18n::key;
use crate::playtest::Mode;
use crate::scenario_quick::Names;
type At = (String, usize);
#[derive(Clone)]
struct Incoming {
    from: At,
    port: Port,
}
type EntryPath = (At, Option<usize>, Vec<Incoming>);
struct LinkMap {
    edges: BTreeMap<At, Vec<Incoming>>,
    starts: BTreeMap<At, Vec<Option<usize>>>,
}
#[derive(Clone)]
struct Row {
    at: At,
    visible: bool,
    accepted: [bool; 2],
    text: [String; 2],
}
impl Row {
    fn new(at: &At, hint: &str, full: String) -> Self {
        Self {
            at: at.clone(),
            visible: true,
            accepted: [false; 2],
            text: [key(hint), full],
        }
    }
}
struct Route {
    start: At,
    rows: Vec<Row>,
    choices: Vec<(String, String, usize)>,
}
pub(super) struct Dialog {
    target: At,
    rev: u64,
    routes: Vec<Route>,
    selected: usize,
    full: bool,
    partial: bool,
}
fn cell(n: &Value, field: &str) -> String {
    match &n[field] {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        v => v.to_string(),
    }
}
impl LinkMap {
    fn new(p: &Project) -> Self {
        let mut map = Self {
            edges: BTreeMap::new(),
            starts: BTreeMap::new(),
        };
        let mut entry = BTreeMap::new();
        for (s, story) in &p.stories {
            let Some(nodes) = story["nodes"].as_array() else {
                continue;
            };
            let ids: BTreeMap<_, _> = nodes
                .iter()
                .enumerate()
                .filter_map(|(i, n)| Some((n["id"].as_str()?, i)))
                .collect();
            if let Some(i) = story["start"].as_str().and_then(|start| ids.get(start)) {
                entry.insert(s.clone(), (s.clone(), *i));
            }
            for i in 0..nodes.len() {
                for port in ports(story, i) {
                    if let Some(&j) = ids.get(port.target.as_str()) {
                        map.edges.entry((s.clone(), j)).or_default().push(Incoming {
                            from: (s.clone(), i),
                            port,
                        });
                    }
                }
            }
        }
        let mut called = BTreeSet::new();
        for (s, story) in &p.stories {
            for (i, n) in story["nodes"].as_array().into_iter().flatten().enumerate() {
                if n["type"] != "end" {
                    continue;
                }
                if let Some(start) = n["next_script"].as_str().and_then(|k| entry.get(k)) {
                    called.insert(start.0.clone());
                    map.edges.entry(start.clone()).or_default().push(Incoming {
                        from: (s.clone(), i),
                        port: Port {
                            path: "/next_script".into(),
                            label: String::new(),
                            target: start.0.clone(),
                        },
                    });
                }
            }
        }
        for (i, e) in p
            .scenario
            .as_ref()
            .and_then(|v| v["events"].as_array())
            .into_iter()
            .flatten()
            .enumerate()
        {
            if e["enabled"] == false {
                continue;
            }
            if let Some(at) = e["script"].as_str().and_then(|k| entry.get(k)) {
                map.starts.entry(at.clone()).or_default().push(Some(i));
            }
        }
        for (id, at) in entry {
            if !called.contains(&id)
                || p.manifest["entry"] == id
                || p.stories[&id].get("vanilla_import").is_some()
            {
                map.starts.entry(at).or_insert_with(|| vec![None]);
            }
        }
        map
    }
    fn search(&self, target: &At) -> (Vec<EntryPath>, bool) {
        let mut seen = BTreeSet::from([target.clone()]);
        let mut path = Vec::<Incoming>::new();
        let mut stack = vec![(target.clone(), 0usize)];
        let mut result = vec![];
        let mut partial = false;
        let mut steps = 0;
        while let Some((here, index)) = stack.last_mut() {
            steps += 1;
            if steps > 150_000 || result.len() >= 64 {
                partial = true;
                break;
            }
            if *index == 0 {
                if let Some(entries) = self.starts.get(here) {
                    for event in entries {
                        if result.len() >= 64 {
                            partial = true;
                            break;
                        }
                        result.push((here.clone(), *event, path.iter().rev().cloned().collect()));
                    }
                }
            }
            if let Some(edge) = self.edges.get(here).and_then(|edges| edges.get(*index)) {
                *index += 1;
                if seen.insert(edge.from.clone()) {
                    path.push(edge.clone());
                    stack.push((edge.from.clone(), 0));
                } else {
                    partial = true;
                }
            } else {
                seen.remove(here);
                stack.pop();
                path.pop();
            }
        }
        (result, partial)
    }
}
fn row_for(n: &Value, edge: &Incoming) -> Option<Row> {
    let kind = n["type"].as_str()?;
    let gate = match kind {
        "choice" => (
            "guide.hint_choice",
            format!("{}  {}", key("node.choice"), edge.port.label),
        ),
        "dice" => (
            "guide.hint_random",
            format!(
                "{}  {} · {}",
                key("node.dice"),
                edge.port.label,
                key("guide.random")
            ),
        ),
        "combat" | "battle" | "battle_result" => (
            "guide.hint_battle",
            format!("{} · {}", key(&format!("node.{kind}")), edge.port.label),
        ),
        "raw" | "native_action" | "native_branch" | "block" => (
            "guide.hint_dynamic",
            format!("{} · {}", edge.port.label, key("guide.dynamic")),
        ),
        "branch" | "activity" | "stat_check" | "flag_check" | "talent_check" | "affinity_check"
        | "item_check" | "persistent_check" | "custom_flag_check" | "quest_check" => {
            let fields = [
                "source",
                "character",
                "key",
                "stat",
                "flag",
                "talent",
                "item",
                "quest",
                "op",
                "value",
            ];
            let values = fields
                .iter()
                .map(|f| cell(n, f))
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            (
                "guide.hint_gate",
                format!(
                    "{}  {values} · {}",
                    key(&format!("node.{kind}")),
                    edge.port.label
                ),
            )
        }
        _ => return None,
    };
    Some(Row::new(&edge.from, gate.0, gate.1))
}
fn make(p: &Project, catalog: &Catalog, target: At, rev: u64) -> Dialog {
    let graph = LinkMap::new(p);
    let (paths, partial) = graph.search(&target);
    let names = Names::new(&p.stories, p.scenario.as_ref());
    let mut routes = vec![];
    for (start, event, path) in paths {
        let mut rows = vec![];
        let mut choices = vec![];
        if let Some(event) = event.and_then(|i| p.scenario.as_ref()?.get("events")?.get(i)) {
            rows.push(Row::new(
                &start,
                "guide.hint_date",
                format!(
                    "{} · {} · {}  {}% · {}",
                    names.event(event),
                    crate::scenario_quick::event_summary(event),
                    key("common.scenario.chance"),
                    event["chance"].as_f64().unwrap_or(100.),
                    crate::scenario_advice::describe(&event["when"], &names, catalog)
                ),
            ));
        }
        for edge in &path {
            let node = &p.stories[&edge.from.0]["nodes"][edge.from.1];
            if node["type"] == "choice" {
                if let Some(row) = edge
                    .port
                    .path
                    .split('/')
                    .nth(2)
                    .and_then(|s| s.parse().ok())
                {
                    choices.push((edge.from.0.clone(), cell(node, "id"), row));
                }
            }
            if let Some(row) = row_for(node, edge) {
                rows.push(row);
            }
        }
        let chapter = &p.stories[&target.0];
        let node = &chapter["nodes"][target.1];
        rows.push(Row::new(
            &target,
            "guide.hint_end",
            format!(
                "{} · {} / {}  {}",
                key("guide.goal"),
                chapter["title"].as_str().unwrap_or(&target.0),
                cell(node, "id"),
                cell(node, "title")
            ),
        ));
        routes.push(Route {
            start,
            rows,
            choices,
        });
    }
    Dialog {
        target,
        rev,
        routes,
        selected: 0,
        full: false,
        partial,
    }
}
fn draft(route: &Route, mode: usize) -> String {
    let mut text = format!(
        "# {}\n\n{}\n\n",
        key(if mode == 0 {
            "guide.hints"
        } else {
            "guide.full"
        }),
        key("guide.pending")
    );
    for (i, row) in route.rows.iter().filter(|r| r.visible).enumerate() {
        text.push_str(&format!(
            "{}. {}\n",
            i + 1,
            row.text[mode].replace(['\r', '\n'], " ")
        ));
    }
    text
}
impl App {
    pub(super) fn route_action(&mut self, ui: &mut egui::Ui) {
        if ui.button(key("guide.open")).clicked() {
            ui.close();
            self.track();
            self.flush();
            self.routes = Some(make(
                &self.project,
                &self.catalog,
                (self.current.clone(), self.selected),
                self.document_revision,
            ));
        }
    }
    pub(super) fn routes_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.routes.take() else {
            return;
        };
        if self.document_revision != d.rev {
            self.status = key("review.changed");
            return;
        }
        let mut open = true;
        let mut seek = None;
        let mut play = None;
        let mut save = None;
        egui::Window::new(key("guide.open"))
            .open(&mut open)
            .id(egui::Id::new("reachability"))
            .default_size([730., 545.])
            .resizable(true)
            .show(ctx, |ui| {
                ui.heading(format!(
                    "{} / {}",
                    d.target.0,
                    cell(
                        &self.project.stories[&d.target.0]["nodes"][d.target.1],
                        "id"
                    )
                ));
                ui.label(key("guide.pending"));
                if d.partial || d.routes.is_empty() {
                    ui.colored_label(ui.visuals().warn_fg_color, key("guide.partial"));
                }
                ui.horizontal_wrapped(|ui| {
                    for i in 0..d.routes.len() {
                        ui.selectable_value(
                            &mut d.selected,
                            i,
                            format!("{} {}", key("guide.route"), i + 1),
                        );
                    }
                });
                let Some(route) = d.routes.get_mut(d.selected) else {
                    return;
                };
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(key("guide.play"))
                        .on_hover_text(key("guide.play_hint"))
                        .clicked()
                    {
                        play = Some(Mode::Guided(route.choices.clone()));
                        seek = Some(route.start.clone());
                    }
                    ui.selectable_value(&mut d.full, false, key("guide.hints"));
                    ui.selectable_value(&mut d.full, true, key("guide.full"));
                });
                let mode = usize::from(d.full);
                ui.small(key("guide.approval"));
                egui::ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() * 0.52).min(520.))
                    .show(ui, |ui| {
                        for (i, row) in route.rows.iter_mut().enumerate() {
                            ui.push_id((d.selected, i), |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    if ui
                                        .checkbox(&mut row.visible, key("guide.include"))
                                        .changed()
                                    {
                                        row.accepted = [false; 2];
                                    }
                                    if ui
                                        .link(format!("{} · {}", row.at.0, row.at.1 + 1))
                                        .clicked()
                                    {
                                        seek = Some(row.at.clone());
                                    }
                                    ui.add_enabled(
                                        row.visible,
                                        egui::Checkbox::new(
                                            &mut row.accepted[mode],
                                            key("guide.confirmed"),
                                        ),
                                    );
                                });
                                if ui
                                    .add_enabled(
                                        row.visible,
                                        egui::TextEdit::multiline(&mut row.text[mode])
                                            .desired_width(f32::INFINITY)
                                            .desired_rows(1),
                                    )
                                    .changed()
                                {
                                    row.accepted[mode] = false;
                                }
                                ui.separator();
                            });
                        }
                        ui.collapsing(key("guide.preview"), |ui| {
                            ui.label(draft(route, mode));
                        });
                    });
                let ready = route.rows.iter().any(|r| r.visible)
                    && route
                        .rows
                        .iter()
                        .filter(|r| r.visible)
                        .all(|r| r.accepted[mode] && !r.text[mode].trim().is_empty());
                if ui
                    .add_enabled(ready, egui::Button::new(key("guide.export")))
                    .clicked()
                {
                    save = Some(draft(route, mode));
                }
            });
        if let Some(text) = save {
            if let Some(path) = rfd::FileDialog::new()
                .set_file_name(if d.full { "route.md" } else { "hints.md" })
                .add_filter("Markdown", &["md"])
                .save_file()
            {
                match lom_core::project::atomic_write(&path, text.as_bytes()) {
                    Ok(()) => self.status = path.display().to_string(),
                    Err(e) => self.error = Some(crate::error_ui::capture(e)),
                }
            }
        }
        if let Some((chapter, index)) = seek {
            let id = cell(&self.project.stories[&chapter]["nodes"][index], "id");
            self.go_to_problem(
                ctx,
                crate::error_location::Destination::Story(chapter.clone(), Some(id)),
            );
            if self.current == chapter && self.selected == index {
                if let Some(mode) = play {
                    self.play_mode(true, mode);
                }
            }
        }
        if open {
            self.routes = Some(d);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn routes_cross_chapters_and_hints_never_use_authored_text() {
        let mut p = Project::new();
        p.stories.insert("main".into(),json!({"id":"main","story_schema":2,"start":"q","nodes":[
            {"id":"q","type":"choice","options":[{"text":"送伞","goto":"ok"},{"text":"不送","goto":"ok"}]},
            {"id":"ok","type":"end","next_script":"last"}]}));
        p.stories.insert("last".into(),json!({"id":"last","title":"秘密结局","story_schema":2,"start":"test","nodes":[
            {"id":"test","type":"affinity_check","character":"Sister","op":">=","value":60,"success":"yes","failure":"no"},
            {"id":"yes","type":"say","mode":"narrative","text":"天机"},{"id":"no","type":"end"}]}));
        let map = LinkMap::new(&p);
        let (paths, partial) = map.search(&("last".into(), 1));
        assert!(!partial);
        assert_eq!(paths.len(), 2);
        let (start, _, edges) = &paths[0];
        let rows = edges
            .iter()
            .filter_map(|e| row_for(&p.stories[&e.from.0]["nodes"][e.from.1], e))
            .collect();
        let route = Route {
            start: start.clone(),
            rows,
            choices: vec![],
        };
        let hint = draft(&route, 0);
        let full = draft(&route, 1);
        for secret in ["送伞", "60", "Sister", "天机", "秘密结局"] {
            assert!(!hint.contains(secret));
        }
        assert!(full.contains("送伞") && full.contains("60"));
        let mut preview = crate::tools_panel::prepare_preview(&p, "main", "q").unwrap();
        Mode::Guided(vec![("main".into(), "q".into(), 0)])
            .apply(&mut preview, "main", "q")
            .unwrap();
        assert_eq!(
            preview.stories["main"]["nodes"][0]["options"][0]["text"],
            "▶ 送伞"
        );
        assert_eq!(p.stories["main"]["nodes"][0]["options"][0]["text"], "送伞");
    }
}
