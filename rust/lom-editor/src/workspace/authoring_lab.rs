//! Project-local writing tools. Shared commands always go through checked
//! history entries. Nothing in the dock participates in story compilation.
use super::*;
use crate::workspace::developer::chrome;
use anyhow::{ensure, Result};
use lom_core::authoring_lab as lab;
use std::collections::VecDeque;
mod actions;
mod batch;
mod branch;
mod dialogue;
mod library;
mod outline;
mod split;
mod symbols;
#[cfg(test)]
mod tests;

const PAGES: &[(&str, &str)] = &[
    ("branch", "分支与选区"),
    ("dialogue", "对白与演出"),
    ("library", "片段与模板"),
    ("batch", "批量修改"),
    ("impact", "变量与影响"),
    ("cast", "替换人物"),
    ("outline", "章节大纲"),
    ("split", "双栏编辑"),
];

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Recipes {
    inherit: BTreeSet<String>,
    templates: BTreeMap<String, lab::Template>,
    queries: BTreeMap<String, lab::Query>,
    #[serde(skip)]
    loaded: bool,
    #[serde(skip)]
    read_error: Option<String>,
}
impl Recipes {
    fn path() -> PathBuf {
        user_root().join("rust").join("authoring-recipes.json")
    }
    fn load(&mut self) {
        if self.loaded {
            return;
        }
        match std::fs::read(Self::path()) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(value) => *self = value,
                Err(error) => {
                    self.read_error = Some(crate::i18n::message(
                        "authoring.panel.read_error",
                        &[("error", (error).to_string())],
                    ))
                }
            },
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                self.read_error = Some(e.to_string())
            }
            Err(_) => {}
        }
        self.loaded = true;
    }
    fn save(&self) -> Result<()> {
        if let Some(err) = &self.read_error {
            anyhow::bail!("{err}");
        }
        let path = Self::path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        lom_core::project::atomic_write(&path, &serde_json::to_vec_pretty(self)?)
    }
}

#[derive(Default)]
pub(super) struct AuthoringLab {
    page: usize,
    recipes: Recipes,
    branch: branch::Branch,
    dialogue: dialogue::Dialogue,
    library: library::Library,
    batch: batch::Batch,
    cast: batch::Cast,
    variables: symbols::Variables,
    outline: outline::Outline,
    split: split::Split,
    history: actions::History,
    repeat: Option<actions::Repeat>,
    clips: VecDeque<actions::Clip>,
    error: Option<String>,
}

impl AuthoringLab {
    pub(super) fn select(&mut self, name: &str) {
        self.page = PAGES.iter().position(|p| p.0 == name).unwrap_or(0);
        if name == "branch" {
            self.branch.mode = 0;
        }
        self.error = None;
    }
    fn show(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<()> {
        let max_width = match PAGES[self.page].0 {
            "split" => 1320.,
            "branch" => 1210.,
            "batch" | "cast" | "impact" => 1110.,
            _ => 1020.,
        };
        ui.set_max_width(ui.available_width().min(max_width));
        let tabs: Vec<_> = PAGES
            .iter()
            .enumerate()
            .map(|(i, &(page, name))| {
                let title = if ui.available_width() < 750. {
                    crate::i18n::key(&format!("authoring.short.{page}"))
                } else {
                    tr(name)
                };
                (i, title)
            })
            .collect();
        if chrome::tabs(ui, &mut self.page, &tabs) {
            self.error = None;
        }
        let page = PAGES[self.page].0;
        let navigate = self.history.can_go(false) || self.history.can_go(true);
        if navigate
            || self.repeat.is_some()
            || matches!(page, "branch" | "dialogue" | "library" | "outline")
        {
            ui.horizontal_wrapped(|ui| {
                match page {
                    "branch" => {
                        mode_picker(
                            ui,
                            &mut self.branch.mode,
                            &[
                                (0, crate::i18n::key("authoring.branch.wrap")),
                                (1, crate::i18n::key("authoring.branch.side")),
                                (2, crate::i18n::key("authoring.branch.stash")),
                                (3, crate::i18n::key("authoring.branch.cleanup")),
                            ],
                        );
                    }
                    "dialogue" => mode_picker(
                        ui,
                        &mut self.dialogue.pasted,
                        &[
                            (false, crate::i18n::key("authoring.dialogue.cycle")),
                            (true, crate::i18n::key("authoring.dialogue.script")),
                        ],
                    ),
                    "library" => mode_picker(
                        ui,
                        &mut self.library.mode,
                        &[
                            (
                                0,
                                crate::i18n::message(
                                    "authoring.library.clipboard",
                                    &[("v0", self.clips.len().to_string())],
                                ),
                            ),
                            (1, crate::i18n::key("authoring.library.template")),
                            (2, crate::i18n::key("authoring.library.linked")),
                        ],
                    ),
                    "outline" => mode_picker(
                        ui,
                        &mut self.outline.creating,
                        &[
                            (false, crate::i18n::key("authoring.outline.outline")),
                            (true, crate::i18n::key("authoring.outline.create")),
                        ],
                    ),
                    _ => {}
                }
                if matches!(page, "branch" | "dialogue" | "library" | "outline") {
                    let current = txt(app.story(), "title");
                    let current = if current.trim().is_empty() {
                        app.current.as_str()
                    } else {
                        current
                    };
                    ui.weak(crate::i18n::message(
                        "authoring.branch.scope",
                        &[
                            ("v0", short(current, 25)),
                            ("v1", (app.selected + 1).to_string()),
                            ("count", app.multiselect.len().max(1).to_string()),
                        ],
                    ))
                    .on_hover_text(&app.current);
                }
                if navigate {
                    if ui
                        .add_enabled(
                            self.history.can_go(false),
                            egui::Button::new(crate::i18n::key("authoring.panel.back")),
                        )
                        .on_hover_text(crate::i18n::key("authoring.panel.back_key"))
                        .clicked()
                    {
                        self.navigate(app, false);
                    }
                    if ui
                        .add_enabled(
                            self.history.can_go(true),
                            egui::Button::new(crate::i18n::key("authoring.panel.forward")),
                        )
                        .on_hover_text(crate::i18n::key("authoring.panel.forward_key"))
                        .clicked()
                    {
                        self.navigate(app, true);
                    }
                }
                if let Some(repeat) = &self.repeat {
                    if ui
                        .small_button(format!("F4 · {}", repeat.title(&app.catalog)))
                        .clicked()
                    {
                        if let Err(err) = self.repeat_last(app) {
                            self.error = Some(format!("{err:#}"));
                        }
                    }
                }
            });
        }
        if let Some(err) = &self.error {
            if ui
                .horizontal_wrapped(|ui| {
                    let close = ui
                        .small_button(crate::i18n::key("authoring.panel.dismiss"))
                        .clicked();
                    ui.colored_label(ui.visuals().error_fg_color, err);
                    close
                })
                .inner
            {
                self.error = None;
            }
        }
        if let Some(note) = &self.recipes.read_error {
            ui.colored_label(ui.visuals().warn_fg_color, note);
        }
        // A pending draft may belong to a regular chapter while the main
        // editor is currently showing a patch. Always keep the draft visible.
        let draft_visible = (page == "split" && self.split.dirty())
            || (page == "branch" && self.branch.mode == 1 && self.branch.compare.dirty());
        if app.is_vanilla_patch() && !draft_visible {
            ui.label(crate::i18n::key("authoring.panel.patch"));
            return Ok(());
        }
        ui.push_id(page, |ui| match page {
            "branch" => self.branch.show(app, ui),
            "dialogue" => chrome::pane(ui, |ui| self.dialogue.show(app, ui, &mut self.recipes)),
            "library" => chrome::pane(ui, |ui| {
                self.library
                    .show(app, ui, &mut self.recipes, &mut self.clips)
            }),
            "batch" => self.batch.show(app, ui, &mut self.recipes),
            "impact" => chrome::pane(ui, |ui| self.variables.show(app, ui, &mut self.history)),
            "cast" => chrome::pane(ui, |ui| self.cast.show(app, ui)),
            "outline" => chrome::pane(ui, |ui| self.outline.show(app, ui)),
            _ => chrome::pane(ui, |ui| self.split.show(app, ui)),
        })
        .inner
    }
}
fn mode_picker<T: Copy + PartialEq>(ui: &mut egui::Ui, current: &mut T, entries: &[(T, String)]) {
    let Some((_, label)) = entries.iter().find(|(v, _)| v == current) else {
        return;
    };
    egui::ComboBox::from_id_salt("authoring-operation")
        .selected_text(egui::RichText::new(label).strong())
        .width(150.)
        .show_ui(ui, |ui| {
            for (value, name) in entries {
                ui.selectable_value(current, *value, name);
            }
        });
}
impl App {
    pub(super) fn has_authoring_draft(&self) -> bool {
        self.authoring_lab.split.dirty() || self.authoring_lab.branch.compare.dirty()
    }
    pub(super) fn authoring_ready_to_write(&mut self) -> bool {
        if !self.has_authoring_draft() {
            return true;
        }
        self.open_dev_authoring();
        if self.authoring_lab.split.dirty() {
            self.authoring_lab.select("split");
        } else {
            self.authoring_lab.select("branch");
            self.authoring_lab.branch.mode = 1;
        }
        self.status = crate::i18n::key("authoring.split.pending");
        false
    }
    pub(super) fn authoring_recovery(&self) -> Value {
        let state = &self.authoring_lab;
        if !self.has_authoring_draft() {
            return Value::Null;
        }
        let mut value = json!({"schema":1,"project":self.project.manifest["id"],"campaign":self.project.manifest["campaign_id"]});
        if state.split.dirty() {
            value["split"] = json!(state.split);
        }
        if state.branch.compare.dirty() {
            value["compare"] = json!(state.branch.compare);
        }
        value
    }
    pub(super) fn restore_authoring(&mut self, data: &Value) {
        if data.is_null() {
            return;
        }
        let valid = data["schema"] == 1
            && data["project"] == self.project.manifest["id"]
            && data["campaign"] == self.project.manifest["campaign_id"];
        let mut invalid = !valid;
        if valid {
            if let Some(raw) = data.get("split") {
                if let Some(split) = split::Split::recover(raw) {
                    self.authoring_lab.split = split;
                } else {
                    invalid = true;
                }
            }
            if let Some(raw) = data.get("compare") {
                if let Some(compare) = split::Compare::recover(raw) {
                    self.authoring_lab.branch.compare = compare;
                } else {
                    invalid = true;
                }
            }
        }
        self.authoring_ready_to_write();
        if invalid {
            self.status = crate::i18n::key("authoring.split.recovery_invalid");
        }
    }
    pub(super) fn authoring_lab_ui(&mut self, ui: &mut egui::Ui) {
        let mut dock = std::mem::take(&mut self.authoring_lab);
        dock.recipes.load();
        let rev = self.document_revision;
        if let Err(error) = dock.show(self, ui) {
            dock.error = Some(format!("{error:#}"));
            ui.ctx().request_repaint();
        } else if self.document_revision != rev {
            dock.error = None;
        }
        self.authoring_lab = dock;
    }
    pub(super) fn authoring_lab_frame(&mut self, ctx: &egui::Context) {
        if self.movie.showing() || self.desk.is_some() {
            return;
        }
        self.authoring_lab.recipes.load();
        let mut history = std::mem::take(&mut self.authoring_lab.history);
        history.visit(self);
        self.authoring_lab.history = history;
        // History also changes on idle frames (e.g. a programmatic selection).
        // Only inspect popup, modal and keyboard focus for a navigation gesture.
        let navigating = ctx.input(|input| {
            input.pointer.button_pressed(egui::PointerButton::Extra1)
                || input.pointer.button_pressed(egui::PointerButton::Extra2)
                || input.events.iter().any(|event| {
                    matches!(event, egui::Event::Key {
                        key: egui::Key::ArrowLeft | egui::Key::ArrowRight,
                        pressed: true,
                        modifiers,
                        ..
                    } if modifiers.matches_logically(egui::Modifiers::ALT))
                })
        });
        if !navigating {
            return;
        }
        if egui::Popup::is_any_open(ctx) || ctx.memory(|m| m.top_modal_layer().is_some()) {
            return;
        }
        let typing = ctx.wants_keyboard_input();
        if let Some(forward) = ctx.input_mut(|input| {
            if input.pointer.button_pressed(egui::PointerButton::Extra1) {
                Some(false)
            } else if input.pointer.button_pressed(egui::PointerButton::Extra2) {
                Some(true)
            } else if !typing
                && !input
                    .events
                    .iter()
                    .any(|e| matches!(e, egui::Event::Ime(_)))
            {
                if input.consume_key(egui::Modifiers::ALT, egui::Key::ArrowLeft) {
                    Some(false)
                } else if input.consume_key(egui::Modifiers::ALT, egui::Key::ArrowRight) {
                    Some(true)
                } else {
                    None
                }
            } else {
                None
            }
        }) {
            let mut dock = std::mem::take(&mut self.authoring_lab);
            dock.navigate(self, forward);
            self.authoring_lab = dock;
        }
    }
}

fn txt<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}
fn id(n: &Value) -> &str {
    txt(n, "id")
}
fn kind(n: &Value) -> &str {
    txt(n, "type")
}
fn label(app: &App, n: &Value) -> String {
    let name = app.catalog.node_label(n);
    let line = screenplay::line(&app.project, n);
    let desc = line.trim();
    if desc.is_empty() || desc == name {
        name
    } else {
        format!("{name} · {}", short(desc, 42))
    }
}
fn check_range(indices: &[usize]) -> Result<(usize, usize)> {
    let (&first, &last) = indices
        .first()
        .zip(indices.last())
        .context(crate::i18n::key("authoring.panel.select"))?;
    ensure!(
        indices
            .windows(2)
            .all(|w| w[0].checked_add(1) == Some(w[1])),
        crate::i18n::key("authoring.panel.shift")
    );
    Ok((first, last))
}
fn range(app: &App) -> Result<(usize, usize)> {
    let set = &app.multiselect;
    let len = app.story()["nodes"].as_array().map_or(0, Vec::len);
    let Some((&first, &last)) = set.first().zip(set.last()) else {
        ensure!(
            app.selected < len,
            crate::i18n::key("authoring.panel.select")
        );
        return Ok((app.selected, app.selected));
    };
    ensure!(last < len, crate::i18n::key("authoring.panel.select"));
    // The set contains unique sorted indices. No need to copy every selected
    // row on every frame just to decide whether there is a gap.
    ensure!(
        last - first == set.len() - 1,
        crate::i18n::key("authoring.panel.shift")
    );
    Ok((first, last))
}
fn locate(p: &Project, chapter: &str, key: &str) -> Option<usize> {
    p.stories.get(chapter)?["nodes"]
        .as_array()?
        .iter()
        .position(|n| id(n) == key)
}
fn go(app: &mut App, chapter: &str, key: &str) -> bool {
    let Some(at) = locate(&app.project, chapter, key) else {
        return false;
    };
    if !app.open_center(Center::Node) {
        return false;
    }
    app.current = chapter.to_owned();
    app.search.clear();
    app.reveal_for_reading(at, key.to_owned());
    app.auto = false;
    app.sync_preview_selection();
    true
}
fn message(app: &mut App, text: impl Into<String>) {
    app.status = text.into();
}
fn commit(app: &mut App, edits: lab::Edits, note: &str) -> Result<()> {
    let before = app.document_revision;
    ensure!(
        app.apply_pending_drafts(),
        crate::i18n::key("authoring.panel.pending")
    );
    ensure!(
        before == app.document_revision,
        crate::i18n::key("authoring.batch.stale")
    );
    for story in edits.stories.values() {
        authoring::validate_sections(story)?;
    }
    edits.check(&app.project, &app.catalog.data)?;
    app.track();
    app.flush();
    let old_id = id(&app.story()["nodes"][app.selected]).to_owned();
    edits.apply(&mut app.project);
    if let Some(pos) = locate(&app.project, &app.current, &old_id) {
        app.selected = pos;
    } else {
        app.selected = app.selected.min(
            app.story()["nodes"]
                .as_array()
                .map_or(0, |v| v.len().saturating_sub(1)),
        );
    }
    app.multiselect.clear();
    app.track();
    app.flush();
    message(app, note);
    Ok(())
}
/// SearchCombo owns the scroll area. Reserve space for off-screen results in
/// that same viewport so a 20k-step chapter need not create 20k buttons or
/// resolve 20k character names each time the pointer moves.
fn list_row_height(ui: &egui::Ui) -> f32 {
    ui.spacing()
        .interact_size
        .y
        .max(ui.text_style_height(&egui::TextStyle::Button) + 2. * ui.spacing().button_padding.y)
}
fn menu_rows(
    ui: &mut egui::Ui,
    count: usize,
    mut describe: impl FnMut(usize) -> (bool, String, String),
) -> Option<usize> {
    let height = list_row_height(ui);
    let stride = height + ui.spacing().item_spacing.y;
    let y = ui.cursor().top();
    let viewport = ui.clip_rect();
    let start = (((viewport.top() - y) / stride).floor() as usize)
        .saturating_sub(1)
        .min(count);
    let end = (((viewport.bottom() - y) / stride).ceil() as usize)
        .saturating_add(1)
        .min(count)
        .max(start);
    ui.add_space(start as f32 * stride);
    ui.skip_ahead_auto_ids(start);
    let mut picked = None;
    for i in start..end {
        let (selected, label, detail) = describe(i);
        let response = ui.add_sized(
            [ui.available_width(), height],
            egui::Button::selectable(selected, label).truncate(),
        );
        if response.clicked() {
            picked = Some(i);
            ui.close();
        }
        if !detail.is_empty() {
            response.on_hover_text(detail);
        }
    }
    if end < count {
        ui.add_space((count - end) as f32 * stride - ui.spacing().item_spacing.y);
    }
    picked
}

fn fit_picker(ui: &mut egui::Ui, width: f32) {
    // A popup is a child UI; the parent cannot wrap its contents after
    // measuring it. Start the next line before opening the child.
    let remaining = ui.available_size_before_wrap().x;
    if remaining < width && remaining < ui.available_width() {
        ui.end_row();
    }
}
fn choices(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash,
    choice: &mut String,
    opts: &[(String, String)],
    empty: &str,
    width: f32,
) -> bool {
    let placeholder = tr(empty);
    let empty = placeholder.as_str();
    let label = opts
        .iter()
        .find(|(k, _)| k == choice)
        .map(|(_, s)| s.as_str())
        .unwrap_or_else(|| {
            if choice.is_empty() {
                empty
            } else {
                choice.as_str()
            }
        });
    let mut changed = false;
    fit_picker(ui, width);
    crate::forms::SearchCombo::from_id_salt(ui.make_persistent_id(salt))
        .selected_text(short(label, 26))
        .width(width.min(ui.available_width().max(72.)))
        .show_ui(ui, |ui, query| {
            if !empty.is_empty() && ui.selectable_label(choice.is_empty(), empty).clicked() {
                choice.clear();
                changed = true;
                ui.close();
            }
            let matches = (!query.is_empty()).then(|| {
                opts.iter()
                    .enumerate()
                    .filter_map(|(i, (key, name))| {
                        crate::forms::resource_matches(key, name, query).then_some(i)
                    })
                    .collect::<Vec<_>>()
            });
            let count = matches.as_ref().map_or(opts.len(), Vec::len);
            let row = |i| &opts[matches.as_ref().map_or(i, |list| list[i])];
            if let Some(i) = menu_rows(ui, count, |i| {
                let (key, name) = row(i);
                (key == choice, short(name, 64), format!("{name}\n{key}"))
            }) {
                choice.clone_from(&row(i).0);
                changed = true;
            }
        });
    changed
}
fn chapter_choice(ui: &mut egui::Ui, app: &App, choice: &mut String, all: bool) -> bool {
    let chapters = app
        .project
        .stories
        .iter()
        .map(|(sid, s)| (sid.clone(), format!("{} · {sid}", txt(s, "title"))))
        .collect::<Vec<_>>();
    choices(
        ui,
        "chapter",
        choice,
        &chapters,
        if all { "全部章节" } else { "" },
        if all {
            (ui.available_width() - 147.).clamp(120., 200.)
        } else {
            200.
        },
    )
}
fn step_choice(
    ui: &mut egui::Ui,
    app: &App,
    sid: &str,
    choice: &mut String,
    empty: &str,
    exclude: Option<(usize, usize)>,
) -> bool {
    let Some(s) = app.project.stories.get(sid) else {
        return false;
    };
    let selected = if choice.is_empty() {
        empty
    } else {
        choice.as_str()
    };
    let mut changed = false;
    fit_picker(ui, 180.);
    crate::forms::SearchCombo::from_id_salt(ui.make_persistent_id("step"))
        .selected_text(short(selected, 22))
        .width(180.)
        .show_ui(ui, |ui, query| {
            if !empty.is_empty() && ui.selectable_label(choice.is_empty(), empty).clicked() {
                choice.clear();
                changed = true;
                ui.close();
            }
            let nodes = s["nodes"].as_array().map(Vec::as_slice).unwrap_or_default();
            let (first, skipped) = exclude
                .filter(|&(a, b)| a <= b && b < nodes.len())
                .map_or((nodes.len(), 0), |(a, b)| (a, b - a + 1));
            let real = |i| if i < first { i } else { i + skipped };
            let display = |index: usize| {
                format!(
                    "{}  {} · {}",
                    index + 1,
                    id(&nodes[index]),
                    label(app, &nodes[index])
                )
            };
            let matches = if query.is_empty() {
                None
            } else {
                use std::sync::Arc;
                type Matches = (egui::Id, Arc<Vec<usize>>);
                let slot = ui.make_persistent_id("authoring-step-matches");
                let key = egui::Id::new((
                    query,
                    sid,
                    first,
                    skipped,
                    nodes.len(),
                    app.document_revision,
                    txt(&app.project.manifest, "id"),
                    crate::i18n::locale(),
                ));
                let old = ui.data_mut(|d| d.get_temp::<Matches>(slot));
                if let Some((_, indices)) = old.filter(|(old, _)| *old == key) {
                    Some(indices)
                } else {
                    let indices = Arc::new(
                        (0..nodes.len() - skipped)
                            .map(real)
                            .filter(|&i| {
                                crate::forms::resource_matches(id(&nodes[i]), &display(i), query)
                            })
                            .collect::<Vec<_>>(),
                    );
                    ui.data_mut(|d| d.insert_temp(slot, (key, indices.clone())));
                    Some(indices)
                }
            };
            let count = matches.as_ref().map_or(nodes.len() - skipped, |v| v.len());
            let index = |i| matches.as_ref().map_or_else(|| real(i), |v| v[i]);
            if let Some(i) = menu_rows(ui, count, |i| {
                let at = index(i);
                let title = display(at);
                (choice == id(&nodes[at]), title.clone(), title)
            }) {
                *choice = id(&nodes[index(i)]).to_owned();
                changed = true;
            }
        });
    changed
}
fn fields<'a>(catalog: &'a Catalog, node_kind: &str) -> &'a [Value] {
    catalog.schema["NODE_SCHEMAS"][node_kind]["fields"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
}
fn field_name<'a>(catalog: &'a Catalog, n: &Value, key: &'a str) -> &'a str {
    fields(catalog, kind(n))
        .iter()
        .find(|r| r[0] == key)
        .and_then(|r| r[1].as_str())
        .unwrap_or(key)
}
fn field_ui(
    ui: &mut egui::Ui,
    catalog: &Catalog,
    n: &mut Value,
    key: &str,
    name: Option<&str>,
    optional: bool,
) -> bool {
    let Some(f) = fields(catalog, kind(n)).iter().find(|r| r[0] == key) else {
        return false;
    };
    let label = name.unwrap_or_else(|| f[1].as_str().unwrap_or(key));
    let control = f[2].as_str().unwrap_or("str");
    ui.push_id(key, |ui| {
        catalog.field(ui, n, key, label, control, optional, &[], &[])
    })
    .inner
}
fn row_preview(ui: &mut egui::Ui, app: &App, block: &[Value], height: f32) {
    let row_height = list_row_height(ui).max(23.);
    egui::ScrollArea::vertical()
        .id_salt("steps-preview")
        .max_height(height)
        .show_rows(ui, row_height, block.len(), |ui, range| {
            for i in range {
                let n = &block[i];
                ui.horizontal(|ui| {
                    crate::forms::gallery::step_avatar(
                        ui,
                        n,
                        Vec2::splat(23.),
                        egui::Sense::hover(),
                    );
                    ui.add(egui::Label::new(format!("{:02}  {}", i + 1, label(app, n))).truncate());
                });
            }
        });
}
#[derive(Default)]
struct Insert {
    position: String,
    port: usize,
}
impl Insert {
    fn picker(&mut self, ui: &mut egui::Ui, app: &App) {
        let n = &app.story()["nodes"][app.selected];
        let anchor = format!("{}:{}", app.current, id(n));
        if self.position != anchor {
            self.position = anchor;
            self.port = 0;
        }
        let exits = flow_edit::ports(app.story(), app.selected);
        ui.horizontal_wrapped(|ui| {
            ui.small(crate::i18n::message(
                "authoring.panel.position",
                &[
                    ("v0", (app.selected + 1).to_string()),
                    ("v1", (id(n)).to_string()),
                ],
            ));
            if exits.len() > 1 {
                self.port = self.port.min(exits.len() - 1);
                egui::ComboBox::from_id_salt("exit")
                    .selected_text(&exits[self.port].label)
                    .show_ui(ui, |ui| {
                        for (i, e) in exits.iter().enumerate() {
                            ui.selectable_value(
                                &mut self.port,
                                i,
                                format!("{} → {}", e.label, e.target),
                            );
                        }
                    });
            } else if let Some(exit) = exits.first() {
                self.port = 0;
                ui.small(crate::i18n::message(
                    "authoring.panel.rejoin",
                    &[("v0", (exit.target).to_string())],
                ));
            } else {
                ui.small(crate::i18n::key("authoring.panel.no_exit"));
            }
        });
    }
    fn build(&self, app: &App, block: Vec<Value>) -> Result<(Value, usize)> {
        ensure!(
            block.iter().all(lab::simple_step),
            crate::i18n::key("authoring.panel.linear")
        );
        ensure!(
            !lab::is_disabled(&app.story()["nodes"][app.selected]),
            crate::i18n::key("authoring.panel.inactive")
        );
        let ports = flow_edit::ports(app.story(), app.selected);
        let port = ports
            .get(self.port)
            .context(crate::i18n::key("authoring.panel.no_target"))?;
        let count = block.len();
        let (mut next, at) = flow_edit::splice(app.story(), app.selected, port, block)?;
        // Preserve normal sequential editing whenever a physical successor is identical.
        for index in at..at + count {
            let n = &next["nodes"][index];
            if n["goto"] == next["nodes"][index + 1]["id"] && n["goto"].is_string() {
                let mut implicit = n.clone();
                if let Some(obj) = implicit.as_object_mut() {
                    obj.remove("goto");
                }
                if lom_core::analysis::follows_next(&implicit) {
                    next["nodes"][index] = implicit;
                }
            }
        }
        Ok((next, at))
    }
    fn run(&self, app: &mut App, block: Vec<Value>) -> Result<usize> {
        let count = block.len();
        let (next, at) = self.build(app, block)?;
        app.apply_story_edit(next)?;
        app.select_step(at + count - 1, false, false);
        message(
            app,
            crate::i18n::message(
                "authoring.panel.inserted",
                &[("count", (count).to_string())],
            ),
        );
        Ok(at)
    }
}

#[test]
fn idle_history_keeps_selection_and_respects_ime_and_event_modifiers() {
    let ctx = egui::Context::default();
    let mut app = tests::app(&ctx);
    let frame = |app: &mut App, events| {
        let _ = ctx.run(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ctx| app.authoring_lab_frame(ctx),
        );
    };
    let arrow = |key, pressed, modifiers| egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    };
    use egui::{Key, Modifiers};
    for index in [0, 1] {
        app.select_step(index, false, false);
        frame(&mut app, vec![]);
    }
    frame(
        &mut app,
        vec![
            egui::Event::Ime(egui::ImeEvent::Preedit("拼".into())),
            arrow(Key::ArrowLeft, true, Modifiers::ALT),
        ],
    );
    frame(&mut app, vec![arrow(Key::ArrowLeft, false, Modifiers::ALT)]);
    assert_eq!(app.selected, 1);
    frame(&mut app, vec![arrow(Key::ArrowLeft, true, Modifiers::NONE)]);
    assert_eq!(app.selected, 1);
    // Alt can be released by the end of the frame. consume_key uses the
    // event's own modifiers, including extra Shift, and accepts key repeat.
    frame(
        &mut app,
        vec![arrow(
            Key::ArrowLeft,
            true,
            Modifiers::ALT | Modifiers::SHIFT,
        )],
    );
    assert_eq!(app.selected, 0);
    frame(&mut app, vec![arrow(Key::ArrowRight, true, Modifiers::ALT)]);
    assert_eq!(app.selected, 1);
}
