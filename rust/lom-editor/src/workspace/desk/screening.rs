use super::*;
use lom_core::{analysis::successors, vanilla_import::origin_index};
use preview::dialogue::Pace;

fn roots(s: &Value) -> Vec<usize> {
    nodes(s)
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            n["_editor"]["segment"]["members"].is_array()
                && n["_editor"]["segment"]["entry"].is_null()
        })
        .map(|(i, _)| i)
        .collect()
}
/// Rebuild a read-only baseline using the recorded node identities. Keep the
/// original's implicit edges, including edges that a MOD split or rewired.
fn pair(s: &Value, at: usize) -> Result<(Value, usize, usize)> {
    let head = original_context::entry(s, at).unwrap_or(at);
    let start = original_context::previous_five(s, head).unwrap_or(head);
    let common = preview::route(s, field(&s["nodes"][head], "id")).unwrap_or_default();
    if let Some(origins) = s["vanilla_import"]["origins"].as_array() {
        let mut items = vec![];
        let mut by_id = std::collections::HashMap::with_capacity(nodes(s).len());
        for (i, n) in nodes(s).iter().enumerate() {
            if let Some(id) = n["id"].as_str() {
                by_id.entry(id).or_insert(i);
            }
        }
        for (i, origin) in origins.iter().enumerate() {
            let mut item = origin["node"].clone();
            let id = field(&item, "id").to_owned();
            ensure!(!id.is_empty(), "{}", t("no_origin"));
            item["_editor"]["vanilla_origin"] = json!(i);
            items.push(item);
        }
        let from = common
            .iter()
            .position(|k| s["nodes"][start]["id"] == *k)
            .unwrap_or_default();
        let mut source = s.clone();
        let mut pair = None;
        for id in common
            .iter()
            .take(from + 1)
            .rev()
            .chain(common.iter().skip(from + 1))
        {
            if let Some(&m) = by_id.get(id.as_str()) {
                if let Some(o) = origin_index(&nodes(s)[m]).filter(|&i| i < items.len()) {
                    pair = Some((o, m));
                    break;
                }
            }
        }
        source["start"] = items.first().context(t("no_origin"))?["id"].clone();
        source["nodes"] = Value::Array(items);
        let (o, m) = pair.unwrap_or((
            0,
            nodes(s)
                .iter()
                .position(|n| n["id"] == s["start"])
                .unwrap_or(0),
        ));
        return Ok((source, o, m));
    }
    ensure!(roots(s).contains(&head), "{}", t("no_origin"));
    let original = original_context::toggle(s, head)?;
    let id = if start == head {
        &original["nodes"][head]["id"]
    } else {
        &s["nodes"][start]["id"]
    };
    let o = nodes(&original)
        .iter()
        .position(|n| n["id"] == *id)
        .context(t("no_origin"))?;
    Ok((original, o, start))
}

pub(super) fn clean_view(a: &App) -> Preview {
    let mut v = a.preview.for_another_project(Path::new("."));
    v.resolution = a.preview.resolution;
    v.stage_only = true;
    v
}
struct Player {
    s: Value,
    viewer: Preview,
    first: usize,
    at: usize,
    elapsed: f64,
    visits: usize,
    done: bool,
    ids: std::collections::HashMap<String, usize>,
    audio: crate::preview_audio::Timeline,
    listen: bool,
    started: bool,
}
impl Player {
    fn new(a: &App, s: Value, first: usize, listen: bool) -> Self {
        let ids = nodes(&s)
            .iter()
            .enumerate()
            .map(|(i, n)| (field(n, "id").to_owned(), i))
            .collect();
        Self {
            s,
            viewer: clean_view(a),
            first,
            at: first,
            elapsed: 0.,
            visits: 0,
            done: false,
            ids,
            audio: Default::default(),
            listen,
            started: false,
        }
    }
    fn reset(&mut self) {
        self.viewer.reset_routes();
        self.at = self.first;
        self.elapsed = 0.;
        self.done = false;
        self.visits = 0;
        self.audio.stop();
        self.started = false;
    }
    fn set_listen(&mut self, listen: bool) {
        if self.listen != listen {
            self.audio.stop();
            self.started = false;
            self.listen = listen;
        }
    }
    fn advance(&mut self, chosen: Option<&str>) {
        let targets = successors(&self.s, self.at);
        let next = chosen.or_else(|| (targets.len() == 1).then(|| targets[0].as_str()));
        if let Some((id, &at)) = next
            .and_then(|id| Some((id, self.ids.get(id)?)))
            .filter(|_| self.visits < 4096)
        {
            let n = &self.s["nodes"][self.at];
            let now = field(n, "id");
            if targets.len() > 1 {
                self.viewer.choose_route(&self.s, 1, now, Some(id));
            }
            self.viewer.prefer_incoming(&self.s, 1, now, id);
            self.at = at;
            self.elapsed = 0.;
            self.visits += 1;
            self.done = false;
            if self.listen && self.started {
                self.audio
                    .enter(field(&self.s, "id"), &self.s["nodes"][self.at]);
            }
        } else {
            self.done = true;
            self.audio.pause();
        }
    }
    fn tick(&mut self, a: &App, playing: bool, dt: f64) {
        if self.done {
            return;
        }
        let routes = self.viewer.sync_screening(&self.s, 1);
        if self.listen {
            if !self.started {
                let line = &self.s["nodes"][self.at];
                let path = routes.node_path(field(line, "id"));
                self.audio
                    .begin_line(field(&self.s, "id"), &self.s, line, &path);
                self.started = true;
            }
            self.audio.update_at(
                &a.project,
                &a.tools_panel.game_directory(),
                playing,
                self.elapsed,
            );
        }
        if !playing || self.listen && self.audio.buffering() {
            return;
        }
        self.elapsed += dt;
        let node = &self.s["nodes"][self.at];
        if self.elapsed
            >= Pace::Standard.duration(node).max(0.04)
                + node["wait_after"].as_f64().unwrap_or_default()
            && (!self.listen || !self.audio.waiting_for_voice())
        {
            self.advance(None);
        }
    }
    fn draw(&mut self, a: &App, ui: &mut egui::Ui, clean: bool) -> bool {
        let n = &self.s["nodes"][self.at];
        if !clean {
            ui.small(format!(
                "{}   ·   {:.1} s",
                a.catalog.node_label(n),
                self.elapsed
            ));
        }
        let h = if clean {
            ui.ctx().content_rect().height()
        } else {
            (ui.available_width() * 0.5625).min(ui.ctx().content_rect().height() * 0.47)
        };
        ui.allocate_ui(Vec2::new(ui.available_width(), h), |ui| {
            ui.set_max_height(h);
            self.viewer
                .show_versioned(ui, &a.project, &self.s, self.at, Some(self.elapsed), 1);
        });
        if !clean {
            if let Some(e) = self.audio.warnings().last() {
                ui.weak(short(e, 90)).on_hover_text(e);
            }
            if self.done {
                let options = successors(&self.s, self.at);
                if options.len() > 1 && self.visits < 4096 {
                    for id in options {
                        if let Some(&at) = self.ids.get(&id) {
                            let title = n["options"]
                                .as_array()
                                .and_then(|opts| opts.iter().find(|v| v["goto"] == id))
                                .map(|v| field(v, "text"))
                                .unwrap_or("");
                            if ui
                                .button(format!(
                                    "{} → {}",
                                    title,
                                    a.catalog.node_label(&self.s["nodes"][at])
                                ))
                                .clicked()
                            {
                                self.advance(Some(&id));
                                return true;
                            }
                        }
                    }
                } else {
                    ui.label(t(if self.visits >= 4096 {
                        "partial"
                    } else {
                        "finished"
                    }));
                }
            }
        }
        false
    }
}
pub(super) struct Cinema {
    original: Option<Player>,
    current: Player,
    playing: bool,
    last: Instant,
    clean: bool,
    sound: usize,
}
impl Cinema {
    pub(super) fn new(a: &App, compare: bool) -> Result<Self> {
        ensure!(a.selected < nodes(a.story()).len(), "{}", t("need_step"));
        let (old, first) = if compare {
            let (s, o, m) = pair(a.story(), a.selected)?;
            (Some(Player::new(a, s, o, false)), m)
        } else {
            (None, a.selected)
        };
        Ok(Self {
            original: old,
            current: Player::new(a, a.story().clone(), first, a.preview_sound),
            playing: !compare,
            last: Instant::now(),
            clean: !compare,
            sound: if a.preview_sound { 1 } else { 0 },
        })
    }
}
impl Panel for Cinema {
    fn suspend(&mut self) {
        self.playing = false;
        for player in std::iter::once(&mut self.current).chain(&mut self.original) {
            player.viewer.reset_images();
            player.audio.stop();
            player.started = false;
        }
    }
    fn clean(&self) -> bool {
        self.clean
    }
    fn draw(&mut self, a: &mut App, ui: &mut egui::Ui) -> Result<Action> {
        if self.clean {
            if ui.input(|i| i.key_pressed(egui::Key::Space)) {
                self.playing = !self.playing;
            }
            if ui.input(|i| i.key_pressed(egui::Key::ArrowRight)) {
                self.current.advance(None);
            }
            if ui.input(|i| i.key_pressed(egui::Key::Tab)) {
                self.clean = false;
                return Ok(Action::Stay);
            }
        } else {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(primary(ui, if self.playing { "pause" } else { "play" }))
                    .clicked()
                {
                    self.playing = !self.playing;
                }
                if ui.button(t("replay")).clicked() {
                    self.current.reset();
                    if let Some(p) = self.original.as_mut() {
                        p.reset();
                    }
                    self.playing = true;
                }
                if self.original.is_none() && ui.button(t("screen")).clicked() {
                    if self.current.done {
                        self.current.reset();
                    }
                    self.clean = true;
                    self.playing = true;
                }
                ui.separator();
                ui.label(t("listen"));
                tool_tab(ui, &mut self.sound, 0, t("mute"));
                tool_tab(ui, &mut self.sound, 1, "MOD".into());
                if self.original.is_some() {
                    tool_tab(ui, &mut self.sound, 2, t("vanilla"));
                }
            });
            ui.weak(t(if self.original.is_some() {
                "compare_note"
            } else {
                "screen_note"
            }));
        }
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f64().min(0.15);
        self.last = now;
        self.current.set_listen(self.sound == 1);
        if let Some(v) = &mut self.original {
            v.set_listen(self.sound == 2);
        }
        let busy = self.current.audio.buffering()
            || self.original.as_ref().is_some_and(|v| v.audio.buffering());
        let delta = if busy { 0. } else { dt };
        self.current.tick(a, self.playing, delta);
        if let Some(old) = self.original.as_mut() {
            old.tick(a, self.playing, delta);
            ui.columns(2, |cols| {
                cols[0].strong(t("vanilla"));
                cols[1].strong("MOD");
                self.playing |= old.draw(a, &mut cols[0], false);
                self.playing |= self.current.draw(a, &mut cols[1], false);
            });
        } else {
            self.playing |= self.current.draw(a, ui, self.clean);
        }
        if self.current.done && self.original.as_ref().is_none_or(|p| p.done) {
            self.playing = false;
            self.clean = false;
        }
        if self.playing {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
        Ok(Action::Stay)
    }
}

fn values(state: &Value) -> BTreeMap<String, Value> {
    let mut fields = stages::comparable(state);
    for k in [
        "camera_filters",
        "camera_filter_exclusions",
        "render_priorities",
        "official_pictures",
        "overlays",
        "custom_cg",
        "dimming_modes",
        "mood_overrides",
    ] {
        if let Some(obj) = state[k].as_object() {
            for (name, v) in obj {
                if !v.is_null() && v != false {
                    fields.insert(format!("{k}/{name}"), v.clone());
                }
            }
        } else {
            fields.insert(k.into(), state[k].clone());
        }
    }
    fields
}
struct PathDiff {
    via: String,
    changes: Vec<(String, Value, Value)>,
}
fn diff(s: &Value, start: usize) -> Result<(Vec<PathDiff>, bool)> {
    let (last, back) = original_context::bounds(s, start)?;
    let state = original_context::stage_before(s, start)?;
    let initial = values(&state);
    let ids = nodes(s)
        .iter()
        .enumerate()
        .map(|(i, n)| (field(n, "id"), i))
        .collect::<BTreeMap<_, _>>();
    let mut todo = vec![(start, state, BTreeSet::new(), String::new())];
    let mut rows = vec![];
    let mut budget = 12000;
    let mut partial = false;
    while let Some((mut i, mut state, mut visited, mut via)) = todo.pop() {
        if rows.len() >= 64 || budget == 0 {
            partial = true;
            break;
        }
        loop {
            if budget == 0 || !(start..=last).contains(&i) || !visited.insert(i) {
                partial = true;
                break;
            }
            budget -= 1;
            let node = &s["nodes"][i];
            if matches!(
                field(node, "type"),
                "raw" | "native_action" | "combat" | "battle"
            ) {
                partial = true;
            }
            extraction::apply_stage(&mut state, s, node);
            let next = successors(s, i);
            if next.is_empty() {
                partial = true;
                break;
            }
            let mut single = None;
            for id in &next {
                if id == &back {
                    let actual = values(&state);
                    let mut changes = vec![];
                    for name in initial.keys().chain(actual.keys()).collect::<BTreeSet<_>>() {
                        let a = initial.get(name).cloned().unwrap_or_default();
                        let b = actual.get(name).cloned().unwrap_or_default();
                        if a != b {
                            changes.push((name.clone(), a, b));
                        }
                    }
                    rows.push(PathDiff {
                        via: if via.is_empty()
                            || via.rsplit(" → ").next() == Some(field(node, "id"))
                        {
                            format!(
                                "{} → {back}",
                                if via.is_empty() {
                                    field(node, "id")
                                } else {
                                    &via
                                }
                            )
                        } else {
                            format!("{via} → {} → {back}", field(node, "id"))
                        },
                        changes,
                    });
                } else if let Some(&to) = ids.get(id.as_str()) {
                    if next.len() == 1 {
                        single = Some(to)
                    } else if todo.len() < 64 {
                        let from = if via.is_empty() {
                            field(node, "id")
                        } else {
                            &via
                        };
                        todo.push((to, state.clone(), visited.clone(), format!("{from} → {id}")));
                    } else {
                        partial = true;
                    }
                } else {
                    partial = true;
                }
            }
            if let Some(to) = single {
                i = to;
            } else {
                break;
            }
            if via.is_empty() {
                via = field(node, "id").into();
            }
        }
    }
    Ok((rows, partial))
}
fn change_name(a: &App, name: &str) -> String {
    let (layer, id) = name.split_once('/').unwrap_or((name, ""));
    let title = match layer {
        "actor" => return preview::character_display_name(&a.project, id),
        "blackout" => key("node.transition"),
        "music" => key("node.music"),
        "env_sound" => key("node.sound"),
        "view" => key("field.scene"),
        "camera_filters" | "camera_filter_exclusions" => key("node.camera"),
        "render_priorities" => t("priority"),
        "overlays" | "official_pictures" => key("node.overlay"),
        "custom_cg" => key("node.custom_cg"),
        "dimming_modes" => key("node.dim"),
        "mood_overrides" => key("node.mood"),
        _ => layer.to_owned(),
    };
    if id.is_empty() {
        title
    } else {
        format!("{title} · {id}")
    }
}

fn property_name(k: &str) -> String {
    match k {
        "offset_x" => key("field.x"),
        "offset_y" => key("field.y"),
        "rotation" => key("node.rotate"),
        "layout_scale" => key("field.scale"),
        "position" | "portrait" | "facing" | "appearance" | "dimmed" | "name" | "active"
        | "duration" | "image" | "scale" | "x" | "y" | "action" => key(&format!("field.{k}")),
        _ => k.to_owned(),
    }
}

fn stage_value(catalog: &Catalog, k: &str, v: &Value) -> String {
    use crate::i18n::term;
    if k.starts_with("actor/") && v.is_object() {
        let details = ["position", "portrait", "facing"]
            .into_iter()
            .filter(|field| v[*field].is_string())
            .map(|field| stage_value(catalog, field, &v[field]))
            .collect::<Vec<_>>();
        if !details.is_empty() {
            return details.join(" · ");
        }
    }
    match v {
        Value::Null => "—".into(),
        Value::Bool(on) => key(if *on { "variables.yes" } else { "variables.no" }),
        Value::Number(_) => v.to_string(),
        Value::String(id) => match (k, id.as_str()) {
            (_, "") => "—".into(),
            ("position", _) => term("positions", id, id),
            ("portrait", _) => term("portraits", id, id),
            ("facing", "left" | "right") => key(&format!("facing.{id}")),
            (_, _) if id.starts_with("user:") => ["user_voices", "user_images", "user_pictures"]
                .iter()
                .flat_map(|table| catalog.data[*table].as_array().into_iter().flatten())
                .find(|entry| entry["id"] == *id)
                .and_then(|entry| entry["name"].as_str())
                .unwrap_or(id)
                .to_string(),
            ("view", _) => term("views", id, id),
            ("env_sound", _) => term("env_sounds", id, id),
            _ => id.clone(),
        },
        Value::Array(list) => {
            let parts: Vec<_> = list
                .iter()
                .filter(|item| !item.is_null())
                .map(|item| stage_value(catalog, k, item))
                .collect();
            if parts.is_empty() {
                "—".into()
            } else {
                parts.join(" · ")
            }
        }
        Value::Object(obj) => obj
            .iter()
            .map(|(name, val)| {
                format!(
                    "{} {}",
                    property_name(name),
                    stage_value(catalog, name, val)
                )
            })
            .collect::<Vec<_>>()
            .join(" · "),
    }
}

// Keep the unchanged parts of a portrait out of the comparison. A single
// position edit should show a single row, even if the full actor has 20 keys.
fn change_rows(a: &App, name: &str, before: &Value, after: &Value) -> Vec<[String; 3]> {
    let title = change_name(a, name);
    if let (Some(left), Some(right)) = (before.as_object(), after.as_object()) {
        return left
            .keys()
            .chain(right.keys())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|k| left.get(*k) != right.get(*k))
            .map(|k| {
                [
                    format!("{title} · {}", property_name(k)),
                    stage_value(&a.catalog, k, &before[k]),
                    stage_value(&a.catalog, k, &after[k]),
                ]
            })
            .collect();
    }
    vec![[
        title,
        stage_value(&a.catalog, name, before),
        stage_value(&a.catalog, name, after),
    ]]
}

pub(super) struct Return {
    heads: Vec<usize>,
    focus: usize,
    results: Option<(Vec<PathDiff>, bool)>,
}
impl Return {
    pub(super) fn new(a: &App) -> Result<Self> {
        let heads = roots(a.story());
        let focus = original_context::entry(a.story(), a.selected)
            .filter(|id| heads.contains(id))
            .or_else(|| heads.first().copied())
            .context(t("no_segment"))?;
        Ok(Self {
            heads,
            focus,
            results: None,
        })
    }
}
impl Panel for Return {
    fn draw(&mut self, a: &mut App, ui: &mut egui::Ui) -> Result<Action> {
        let s = a.story();
        ui.label(t("handback"));
        egui::ComboBox::from_id_salt("segment")
            .selected_text(a.catalog.node_label(&s["nodes"][self.focus]))
            .show_ui(ui, |ui| {
                for &i in &self.heads {
                    let n = &s["nodes"][i];
                    if ui
                        .selectable_value(
                            &mut self.focus,
                            i,
                            format!("{} · {}", field(n, "id"), a.catalog.node_label(n)),
                        )
                        .changed()
                    {
                        self.results = None;
                    }
                }
            });
        if self.results.is_none() {
            self.results = Some(diff(s, self.focus)?);
        }
        let (rows, partial) = self.results.as_ref().unwrap();
        if *partial {
            ui.colored_label(ui.visuals().warn_fg_color, t("partial"));
        }
        for path in rows {
            ui.separator();
            ui.strong(&path.via);
            if path.changes.is_empty() {
                ui.label(t("no_delta"));
                continue;
            }
            ui.columns(3, |cols| {
                for (col, head) in
                    cols.iter_mut()
                        .zip(["changed_item", "entry_state", "exit_state"])
                {
                    col.weak(t(head));
                }
            });
            for (name, before, after) in &path.changes {
                for [what, left, right] in change_rows(a, name, before, after) {
                    ui.columns(3, |cols| {
                        cols[0].strong(what).on_hover_text(name);
                        cols[1].label(left).on_hover_text(before.to_string());
                        cols[2].label(right).on_hover_text(after.to_string());
                    });
                }
            }
        }
        if rows.iter().any(|p| !p.changes.is_empty())
            && s["nodes"][self.focus]["_editor"]["segment"]["restore"] != true
            && ui.add(primary(ui, "restore_stage")).clicked()
        {
            let (draft, n) = original_context::with_restoration(s, self.focus)?;
            ensure!(n > 0, "{}", t("cannot_restore"));
            return Ok(Action::Apply(draft));
        }
        Ok(Action::Stay)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compare_uses_saved_original_even_when_text_is_revised() {
        let s = json!({"id":"s","start":"new","nodes":[{"id":"new","type":"say","text":"new","_editor":{"vanilla_origin":0}}],
            "vanilla_import":{"origins":[{"node":{"id":"old","type":"say","text":"old"}}]}});
        let (old, x, y) = pair(&s, 0).unwrap();
        assert_eq!(old["nodes"][x]["text"], "old");
        assert_eq!(s["nodes"][y]["text"], "new");
    }
    #[test]
    #[ignore = "read-only check against the local installation in LOM_GAME_DIR"]
    fn compare_an_installed_chapter_against_its_imported_source() {
        let folder = PathBuf::from(std::env::var_os("LOM_GAME_DIR").unwrap());
        let scripts = lom_core::game_story::Stories::open(&folder, true)
            .unwrap()
            .sources;
        let key = "S0003_01";
        let source = &scripts[key];
        let translations = lom_core::game_story::translations(&folder, source).unwrap();
        let mut s =
            lom_core::vanilla_import::import(source, "main", key, key, &translations).unwrap();
        let at = nodes(&s)
            .iter()
            .position(|n| n["type"] == "say" && origin_index(n).is_some())
            .unwrap();
        let origin = origin_index(&s["nodes"][at]).unwrap();
        let original = s["nodes"][at]["text"].clone();
        assert!(!original.as_str().unwrap().is_empty());
        s["nodes"][at]["text"] = json!("（试读）");
        let (old, left, right) = pair(&s, at).unwrap();
        assert_eq!(old["nodes"][origin]["text"], original);
        assert_ne!(s["nodes"][at]["text"], original);
        assert_eq!(origin_index(&s["nodes"][right]), Some(left));
        eprintln!(
            "Compared {key}, {} original steps, {} imported steps",
            nodes(&old).len(),
            nodes(&s).len()
        );
    }

    #[test]
    fn each_inserted_branch_reports_its_own_residual_layers() {
        let s = json!({"id":"s","start":"pick","nodes":[{"id":"pick","type":"choice","options":[{"goto":"a"},{"goto":"b"}],"_editor":{"segment":{"return_to":"r","members":["pick","a","b"]}}},
            {"id":"a","type":"show","character":"player","position":"L1","goto":"r"},
            {"id":"b","type":"music","name":"example","goto":"r"},{"id":"r","type":"end"}]});
        let (paths, partial) = diff(&s, 0).unwrap();
        assert!(!partial);
        assert_eq!(paths.len(), 2);
        assert!(paths
            .iter()
            .any(|p| p.changes.iter().any(|(k, _, _)| k == "actor/player")));
        assert!(paths
            .iter()
            .any(|p| p.changes.iter().any(|(k, _, _)| k == "music")));
    }
}
