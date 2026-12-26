use super::*;

const KEY: &str = "media_portrait_aliases";
type Aliases = BTreeMap<String, BTreeMap<String, String>>;
fn read(app: &App) -> Result<Aliases> {
    let v = library(app, KEY)?;
    if v.is_null() {
        return Ok(Aliases::new());
    }
    Aliases::deserialize(v).context(key_ref("media_lab.alias_invalid"))
}
use serde::Deserialize;

fn matches_face(c: &Catalog, n: &Value, face: &str) -> bool {
    !face.is_empty()
        && c.options("portrait", n, &[], &[])
            .iter()
            .any(|(id, _)| id == face)
}
/// A replacement character may use different internal expression IDs. Only use
/// an alias if it identifies one unique expression on the new character.
pub(super) struct Transfer(BTreeMap<String, Option<String>>);
impl Transfer {
    pub fn new(app: &App, old: &str, new: &str) -> Result<Self> {
        let mut table = BTreeMap::new();
        for row in read(app)?.into_values() {
            if let (Some(src), Some(dest)) = (row.get(old), row.get(new)) {
                table
                    .entry(src.clone())
                    .and_modify(|existing: &mut Option<String>| {
                        if existing.as_ref() != Some(dest) {
                            *existing = None;
                        }
                    })
                    .or_insert_with(|| Some(dest.clone()));
            }
        }
        Ok(Self(table))
    }
    pub fn remap(&self, expression: &str) -> Result<Option<&str>> {
        match self.0.get(expression) {
            None => Ok(None),
            Some(Some(target)) => Ok(Some(target)),
            Some(None) => anyhow::bail!("{} · {expression}", key_ref("media_lab.ambiguous")),
        }
    }
}

fn assign(app: &mut App, name: &str, actor: &str, face: Option<&str>) -> Result<()> {
    let name = name.trim();
    let mut aliases = read(app)?;
    if let Some(face) = face {
        validate_name(name)?;
        ensure!(
            app.catalog
                .options("character", &Value::Null, &[], &[])
                .iter()
                .any(|(a, _)| a == actor)
                && matches_face(&app.catalog, &json!({"character":actor}), face),
            "{} · {actor} / {face}",
            key_ref("media_lab.actor_missing")
        );
        aliases
            .entry(name.into())
            .or_default()
            .insert(actor.into(), face.into());
    } else if let Some(map) = aliases.get_mut(name) {
        map.remove(actor);
        if map.is_empty() {
            aliases.remove(name);
        }
    }
    save_library(app, KEY, serde_json::to_value(aliases)?)
}

struct Plan {
    chapter: String,
    revision: u64,
    selection: Vec<usize>,
    name: String,
    include_cues: bool,
    changes: Vec<(String, String)>,
    missed: BTreeSet<String>,
}
impl Plan {
    fn build(app: &App, name: &str, include_cues: bool) -> Result<Self> {
        let map = read(app)?
            .remove(name)
            .context(key_ref("media_lab.save_alias_first"))?;
        let mut plan = Self {
            chapter: app.current.clone(),
            revision: app.document_revision,
            selection: app.selected_indices(),
            name: name.into(),
            include_cues,
            changes: Vec::new(),
            missed: BTreeSet::new(),
        };
        let mut valid = BTreeMap::new();
        for i in &plan.selection {
            let step = &app.story()["nodes"][*i];
            let mut visit = |n: &Value, relative: &str| {
                let actor = field(n, "character");
                let eligible = match field(n, "type") {
                    "show" | "portrait" => true,
                    "say" => {
                        matches!(field(n, "mode"), "" | "character" | "think")
                            && n["inherit_dialog"] != true
                    }
                    _ => false,
                };
                if actor.is_empty() || !eligible {
                    return;
                }
                let Some(face) = map.get(actor) else {
                    plan.missed.insert(actor.to_owned());
                    return;
                };
                if !*valid
                    .entry((actor.to_owned(), field(n, "appearance").to_owned()))
                    .or_insert_with(|| matches_face(&app.catalog, n, face))
                {
                    plan.missed.insert(format!("{actor} / {face}"));
                    return;
                }
                if n["portrait"] != *face {
                    plan.changes
                        .push((format!("/nodes/{i}{relative}"), face.clone()));
                }
            };
            visit(step, "");
            let key = match field(step, "type") {
                "parallel" => "actions",
                "say" if include_cues => "cues",
                _ => continue,
            };
            for (j, action) in step[key].as_array().into_iter().flatten().enumerate() {
                visit(action, &format!("/{key}/{j}"));
            }
        }
        Ok(plan)
    }
    fn current(&self, app: &App) -> bool {
        self.chapter == app.current
            && self.revision == app.document_revision
            && self.selection == app.selected_indices()
    }
    fn apply(&self, app: &mut App) -> Result<()> {
        ensure!(
            self.current(app),
            "{}",
            key_ref("media_lab.selection_changed")
        );
        ensure!(
            !self.changes.is_empty(),
            "{}",
            key_ref("media_lab.faces_same")
        );
        let mut story = app.story().clone();
        for (path, face) in &self.changes {
            let n = story
                .pointer_mut(path)
                .context(key_ref("media_lab.selection_changed"))?;
            n["portrait"] = json!(face);
        }
        apply_story(app, story)
    }
}

#[derive(Default)]
pub(super) struct Editor {
    name: String,
    actor: String,
    face: String,
    include_cues: bool,
    plan: Option<Plan>,
    actors: Vec<(String, String)>,
    source: Option<(u64, String)>,
    aliases: Arc<Aliases>,
}
impl Editor {
    fn take_current(&mut self, app: &App) {
        let n = &app.story()["nodes"][app.selected];
        let actor = field(n, "character");
        self.actor = if actor.is_empty() { "player" } else { actor }.to_owned();
        self.face = field(n, "portrait").to_owned();
    }

    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        app: &mut App,
        message: &mut String,
    ) -> Result<()> {
        if self.actor.is_empty() {
            self.take_current(app);
        }
        let source = (app.document_revision, crate::i18n::locale().to_owned());
        if self.source.as_ref() != Some(&source) {
            self.aliases = Arc::new(read(app)?);
            self.actors = app.catalog.options("character", &Value::Null, &[], &[]);
            self.source = Some(source);
        }
        let aliases = self.aliases.clone();
        chrome::title(ui, key_ref("media_lab.alias_link"));
        chrome::note(ui, key_ref("media_lab.alias_help"));
        ui.horizontal_wrapped(|ui| {
            ui.label(key_ref("media_lab.alias"));
            ui.add(
                egui::TextEdit::singleline(&mut self.name)
                    .desired_width(132.)
                    .hint_text(key_ref("media_lab.alias_name")),
            );
            if !aliases.is_empty() {
                egui::ComboBox::from_id_salt("saved")
                    .selected_text(key_ref("media_lab.saved_aliases"))
                    .show_ui(ui, |ui| {
                        for (name, rows) in aliases.iter() {
                            if ui
                                .selectable_value(
                                    &mut self.name,
                                    name.clone(),
                                    format!("{name} · {}", rows.len()),
                                )
                                .clicked()
                            {
                                self.face = rows.get(&self.actor).cloned().unwrap_or_default();
                            }
                        }
                    });
            }
            if ui.button(key_ref("media_lab.current_face")).clicked() {
                self.take_current(app);
            }
        });
        let mut bind = false;
        ui.horizontal_wrapped(|ui| {
            if choose(ui, "actor", &mut self.actor, &self.actors, 190.) {
                self.face.clear();
            }
            let faces = app
                .catalog
                .options("portrait", &json!({"character":self.actor}), &[], &[]);
            if !faces.iter().any(|(id, _)| id == &self.face) {
                self.face = aliases
                    .get(self.name.trim())
                    .and_then(|a| a.get(&self.actor))
                    .cloned()
                    .or_else(|| {
                        faces
                            .iter()
                            .find(|(id, _)| matches!(id.as_str(), "normal" | "normal_1"))
                            .or_else(|| faces.first())
                            .map(|(id, _)| id.clone())
                    })
                    .unwrap_or_default();
            }
            choose(ui, "face", &mut self.face, &faces, 175.);
            bind = ui
                .add_enabled(
                    !self.name.trim().is_empty() && !self.face.is_empty(),
                    chrome::primary(ui, key_ref("media_lab.bind")),
                )
                .clicked();
        });
        if bind {
            assign(app, &self.name, &self.actor, Some(&self.face))?;
            *message = format!(
                "{} · {} / {} → {}",
                key_ref("media_lab.saved"),
                self.name,
                self.actor,
                self.face
            );
            return Ok(());
        }
        let Some(map) = aliases.get(self.name.trim()) else {
            self.plan = None;
            ui.weak(key_ref("media_lab.bind_first"));
            return Ok(());
        };
        let pairs: Vec<_> = map.iter().collect();
        let mut remove = None;
        egui::ScrollArea::vertical()
            .id_salt("bindings")
            .max_height(186.)
            .auto_shrink([false, true])
            .show_rows(ui, 29., pairs.len(), |ui, range| {
                for i in range {
                    let (actor, face) = pairs[i];
                    let caption = self
                        .actors
                        .iter()
                        .find(|(id, _)| id == actor)
                        .map(|(_, s)| s.as_str())
                        .unwrap_or(actor);
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(*actor == self.actor, format!("{caption}  →  {face}"))
                            .on_hover_text(actor)
                            .clicked()
                        {
                            self.actor = actor.clone();
                            self.face = face.clone();
                        }
                        if ui.small_button(key_ref("media_lab.unbind")).clicked() {
                            remove = Some(actor.clone());
                        }
                    });
                }
            });
        if let Some(actor) = remove {
            assign(app, &self.name, &actor, None)?;
            *message = format!("{} · {actor}", key_ref("media_lab.unbound"));
            return Ok(());
        }

        ui.separator();
        chrome::note(ui, key_ref("media_lab.apply_alias_help"));
        ui.checkbox(&mut self.include_cues, key_ref("media_lab.include_cues"));
        if self.plan.as_ref().is_some_and(|p| {
            !p.current(app) || p.name != self.name.trim() || p.include_cues != self.include_cues
        }) {
            self.plan = None;
        }
        if ui
            .button(format!(
                "{} · {}",
                key_ref("media_lab.preview_selected"),
                app.selected_indices().len()
            ))
            .clicked()
        {
            self.plan = Some(Plan::build(app, self.name.trim(), self.include_cues)?);
        }
        let Some(p) = &self.plan else { return Ok(()) };
        if !p.missed.is_empty() {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!(
                    "{} · {}",
                    key_ref("media_lab.skipped_aliases"),
                    p.missed.iter().cloned().collect::<Vec<_>>().join(" / ")
                ),
            );
        }
        if p.changes.is_empty() {
            ui.label(key_ref("media_lab.faces_same"));
            return Ok(());
        }
        egui::ScrollArea::vertical()
            .id_salt("diff")
            .max_height(178.)
            .auto_shrink([false, true])
            .show_rows(ui, 22., p.changes.len(), |ui, range| {
                for (path, face) in &p.changes[range] {
                    if let Some(n) = app.story().pointer(path) {
                        let id = path
                            .split('/')
                            .nth(2)
                            .and_then(|s| s.parse::<usize>().ok())
                            .map(|i| field(&app.story()["nodes"][i], "id"))
                            .unwrap_or("");
                        ui.add(
                            egui::Label::new(format!(
                                "{} · {}    {} → {face}",
                                id,
                                field(n, "character"),
                                n["portrait"].as_str().unwrap_or("—")
                            ))
                            .truncate(),
                        )
                        .on_hover_text(path);
                    }
                }
            });
        if ui
            .add(chrome::primary(
                ui,
                format!("{} · {}", key_ref("media_lab.apply_faces"), p.changes.len()),
            ))
            .clicked()
        {
            p.apply(app)?;
            *message = format!("{} · {}", key_ref("media_lab.applied"), p.changes.len());
            self.plan = None;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    fn add_person(app: &mut App, id: &str, extra: &str) {
        let base = app.project.assets.clone();
        let mut next = base.clone();
        let mut output = Cursor::new(Vec::new());
        image::RgbaImage::new(2, 3)
            .write_to(&mut output, image::ImageFormat::Png)
            .unwrap();
        let data = Asset::from(output.into_inner());
        assets::insert(&mut next,json!({"schema":1,"id":id,"name":id,"type":"character","portraits":{"normal":"base.png",(extra):"face.png"},"files":{"main":"base.png"}}),
            BTreeMap::from([("base.png".into(),data.clone()),("face.png".into(),data)])).unwrap();
        commit_assets(app, &base, next, None).unwrap();
    }

    #[test]
    fn alias_expands_different_faces_per_actor_and_is_undoable() {
        let mut app = super::super::tests::fixture(&egui::Context::default());
        add_person(&mut app, "cast.one", "smile");
        add_person(&mut app, "cast.two", "joy");
        let mut story = app.story().clone();
        story["nodes"] = json!([
            {"id":"line","type":"say","character":"user:cast.one","text":"Hello."},
            {"id":"two","type":"show","character":"user:cast.two","position":"M","portrait":"normal"},
            {"id":"end","type":"end"}
        ]);
        story["_editor"]["keep"] = json!("existing");
        apply_story(&mut app, story).unwrap();
        assign(&mut app, "开心", "user:cast.one", Some("smile")).unwrap();
        assign(&mut app, "开心", "user:cast.two", Some("joy")).unwrap();
        assert!(assign(&mut app, "开心", "user:cast.two", Some("missing")).is_err());
        let aliases = Transfer::new(&app, "user:cast.one", "user:cast.two").unwrap();
        assert_eq!(aliases.remap("smile").unwrap(), Some("joy"));
        assert_eq!(app.story()["_editor"]["keep"], "existing");
        app.multiselect.extend([0, 1]);
        let plan = Plan::build(&app, "开心", false).unwrap();
        app.multiselect.clear();
        assert!(plan.apply(&mut app).is_err());
        app.multiselect.extend([0, 1]);
        plan.apply(&mut app).unwrap();
        assert_eq!(app.story()["nodes"][0]["portrait"], "smile");
        assert_eq!(app.story()["nodes"][1]["portrait"], "joy");
        assert_eq!(app.story()["nodes"][0]["text"], "Hello.");
        app.undo();
        assert_eq!(app.story()["nodes"][1]["portrait"], "normal");
        assert_eq!(read(&app).unwrap()["开心"].len(), 2);
    }

    #[test]
    fn project_aliases_survive_chapter_navigation_and_reject_malformed_data() {
        let mut app = super::super::tests::fixture(&egui::Context::default());
        assign(&mut app, "常态", "player", Some("normal")).unwrap();
        app.project
            .stories
            .insert("side".into(), json!({"id":"side","nodes":[]}));
        app.current = "side".into();
        assert_eq!(read(&app).unwrap()["常态"]["player"], "normal");
        app.project.stories.get_mut("main").unwrap()["_editor"][KEY] = json!({"old":4});
        assert!(assign(&mut app, "常态", "player", None).is_err());
        assert_eq!(app.project.stories["main"]["_editor"][KEY]["old"], 4);
    }
}
