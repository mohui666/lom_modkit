use crate::forms::{self, Catalog};
use crate::i18n::{key, message};
use eframe::egui;
use lom_core::story_bookmarks::{self, Bookmark, Timeline};
use lom_core::story_routes::{RouteGraph, ScriptRoutes};
use lom_core::vanilla_patch::{self, Condition, Edit, Patch, TextSite};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    process::Command,
    sync::{mpsc, Arc},
};
#[path = "flag_context.rs"]
mod flag_context;

struct Source {
    text: String,
    sites: Vec<TextSite>,
    menus: std::cell::OnceCell<Vec<lom_core::activity_menu::MenuSite>>,
    translations: BTreeMap<String, String>,
}

#[derive(Default, PartialEq, Eq)]
enum ContentPosition {
    BeforeChapter,
    #[default]
    Sentence,
    FullChapter,
    ActivityMenus,
}

fn segment_picker(ui: &mut egui::Ui, chapters: &[(String, String)], selected: &mut String) -> bool {
    if chapters.is_empty() {
        ui.small(key("vanilla.segment_empty"));
    } else {
        forms::SearchCombo::from_id_salt("insert-story-segment")
            .width(ui.available_width())
            .selected_text(
                chapters
                    .iter()
                    .find(|(id, _)| id == selected)
                    .map(|(id, title)| format!("{title} · {id}"))
                    .unwrap_or_default(),
            )
            .show_ui(ui, |ui, query| {
                for (id, title) in chapters {
                    if forms::resource_matches(id, title, query)
                        && ui
                            .selectable_value(selected, id.clone(), format!("{title} · {id}"))
                            .clicked()
                    {
                        ui.close();
                    }
                }
            });
    }
    ui.small_button(key("vanilla.segment_new")).clicked()
}

/// The local project keeps a stable text occurrence as well as the search
/// fields. These are UI details, never part of the released addon.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct SourceView {
    pub target: String,
    pub filter: String,
    pub chapter_filter: String,
    pub selected: usize,
    pub hit: usize,
    pub scroll: f32,
    pub anchor: String,
    find: String,
    occurrence: usize,
    navigation_filter: String,
}
impl SourceView {
    pub fn from_story(story: &Value) -> Option<Self> {
        let view: Self = serde_json::from_value(story["_editor"]["source_view"].clone()).ok()?;
        let target = lom_core::vanilla_import::target(story)?;
        view.target.eq_ignore_ascii_case(target).then_some(view)
    }
    pub fn save(&self, story: &mut Value) {
        if story["_editor"].is_null() || story["_editor"].is_object() {
            story["_editor"]["source_view"] = json!(self);
        }
    }
    fn position(&self, source: &Source) -> Option<usize> {
        source
            .sites
            .iter()
            .position(|site| site.find == self.find && site.occurrence == self.occurrence)
    }
}

pub(crate) struct SegmentInsertion {
    pub story: Value,
    pub anchor: String,
    pub chapter: String,
    pub before: bool,
}

fn segment_request(
    story: &Value,
    source: &Source,
    site: &TextSite,
    chapter: &str,
    before: bool,
) -> anyhow::Result<SegmentInsertion> {
    use anyhow::Context;
    let text = source.text.strip_prefix('\u{feff}').unwrap_or(&source.text);
    let at = text
        .match_indices(&site.find)
        .nth(site.occurrence - 1)
        .context("原句定位已失效，请重新读取原版章节")?
        .0;
    let mut imported = lom_core::vanilla_import::import_patch(story, text, &source.translations)?;
    lom_core::native_instructions::split_imported_actions(&mut imported);
    let metadata = lom_core::vanilla_import::parse(&imported)?.context("缺少原版来源")?;
    let mut offset = 0;
    let origin = metadata
        .origins
        .iter()
        .position(|origin| {
            let start = offset;
            offset += origin.code.len();
            at >= start && at + site.find.len() <= offset
        })
        .context("无法定位原句对应的步骤")?;
    let anchor = imported["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| lom_core::vanilla_import::origin_index(node) == Some(origin))
        .filter(|node| node["type"] == "say")
        .and_then(|node| node["id"].as_str())
        .context("这句位于不能单独拆分的原版逻辑块内，请选择相邻的可编辑原句")?
        .to_owned();
    if let Some(mut view) = SourceView::from_story(story) {
        view.anchor = anchor.clone();
        view.save(&mut imported);
    }
    Ok(SegmentInsertion {
        story: imported,
        anchor,
        chapter: chapter.to_owned(),
        before,
    })
}
impl Source {
    fn display(&self, site: &TextSite) -> String {
        site.key
            .as_ref()
            .and_then(|key| self.translations.get(key))
            .cloned()
            .unwrap_or_else(|| site.original.clone())
    }
}

/// A separate read-only view; inspecting a flag never replaces or edits the
/// author's current project. The reader and source cache are the existing ones.
#[derive(Default)]
pub(crate) struct FlagReference {
    panel: Panel,
    request: Option<crate::game_flags::ReferenceRequest>,
    filter: String,
    open: bool,
    context: Option<flag_context::SourceContext>,
}

#[cfg(test)]
mod flag_reference_tests {
    use super::*;

    #[test]
    fn game_flag_reference_uses_the_read_only_cache_without_opening_an_authoring_project() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let source = "statmodifymanager.SetFlag(\"M20008\", 1)\n";
        let mut reference = FlagReference {
            panel: Panel {
                navigation_loaded: true,
                routes_attempted: true,
                ..Panel::with_source("chapter", source)
            },
            ..Default::default()
        };
        ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::new("flag-story-reference"),
                crate::game_flags::ReferenceRequest {
                    script: "chapter".into(),
                    flag: "M20008".into(),
                    scripts: vec!["chapter".into()],
                },
            )
        });
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1100.0, 800.0),
                )),
                ..Default::default()
            },
            |ctx| {
                reference.show(ctx, PathBuf::from("unused_cached_game"));
            },
        );
        assert!(reference.open);
        assert!(reference.panel.job.is_none());
        assert_eq!(reference.panel.sources["chapter"].text, source);
        assert!(crate::game_flags::take_reference(&ctx).is_none());
        assert!(output
            .platform_output
            .accesskit_update
            .unwrap()
            .nodes
            .iter()
            .any(|(_, node)| node
                .value()
                .is_some_and(|text| text.contains("SetFlag(\"M20008\", 1)"))));
    }
}

fn bookmark_caption(mark: &Bookmark) -> String {
    if mark.year <= 0 {
        return mark.script.clone();
    }
    let stage = match mark.stage {
        1 => key("vanilla.stage_1"),
        2 => key("vanilla.stage_2"),
        3 => key("vanilla.stage_3"),
        _ => String::new(),
    };
    message(
        "vanilla.bookmark_caption",
        &[
            ("year", mark.year.to_string()),
            ("month", mark.month.to_string()),
            ("stage", stage),
            ("script", mark.script.clone()),
        ],
    )
}

#[derive(Default)]
pub struct Panel {
    game: PathBuf,
    chapters: Vec<String>,
    sources: BTreeMap<String, Source>,
    attempted: BTreeSet<String>,
    catalog_attempted: bool,
    job: Option<mpsc::Receiver<Result<Value, String>>>,
    job_target: Option<String>,
    error: Option<String>,
    active_target: String,
    views: BTreeMap<String, SourceView>,
    restore_view: bool,
    selected_scroll: f32,
    center_hit: bool,
    chapter_filter: String,
    filter: String,
    selected: usize,
    navigation_loaded: bool,
    bookmarks: Vec<Bookmark>,
    timeline: Option<Timeline>,
    navigation_error: Option<String>,
    navigation_status: Option<String>,
    navigation_filter: String,
    timeline_tab: bool,
    routes: Option<ScriptRoutes>,
    graph: Option<Arc<RouteGraph>>,
    route_view: crate::route_map::View,
    routes_attempted: bool,
    requested_bookmark: Option<Bookmark>,
    focus: Option<Bookmark>,
    imported: bool,
    segment_chapters: Vec<(String, String)>,
    segment_chapter: String,
    segment_request: Option<SegmentInsertion>,
    compose: Option<SegmentInsertion>,
    migrate: bool,
    content_position: ContentPosition,
    before_chapter: Option<(String, String)>,
    new_segment: bool,
}

impl Panel {
    pub fn open_content(&mut self) {
        self.timeline_tab = false;
    }
    pub fn take_before_chapter(&mut self) -> Option<(String, String)> {
        self.before_chapter.take()
    }
    pub fn take_new_segment(&mut self) -> bool {
        std::mem::take(&mut self.new_segment)
    }
    pub fn set_segment_chapters(&mut self, chapters: Vec<(String, String)>) {
        if !chapters.iter().any(|(id, _)| id == &self.segment_chapter) {
            self.segment_chapter = chapters
                .first()
                .map(|(id, _)| id.clone())
                .unwrap_or_default();
        }
        self.segment_chapters = chapters;
    }
    pub fn take_migrate(&mut self) -> bool {
        std::mem::take(&mut self.migrate)
    }
    pub fn take_compose(&mut self) -> Option<SegmentInsertion> {
        self.compose.take()
    }
    pub fn take_segment_insertion(&mut self) -> Option<SegmentInsertion> {
        self.segment_request.take()
    }
    pub fn segment_error(&mut self, error: anyhow::Error) {
        self.error = Some(crate::error_ui::capture(error));
    }
    pub fn take_imported(&mut self) -> bool {
        std::mem::take(&mut self.imported)
    }
    pub fn open_routes(&mut self) {
        self.navigation_loaded = false;
        self.timeline_tab = true;
    }
    pub fn route_open(&self) -> bool {
        self.timeline_tab
    }
    pub fn focus_bookmark(&mut self, bookmark: Bookmark) {
        self.navigation_loaded = false;
        self.timeline_tab = false;
        self.content_position = ContentPosition::Sentence;
        if !bookmark.game_dir.as_os_str().is_empty() && self.game != bookmark.game_dir {
            self.game = bookmark.game_dir.clone();
            self.sources.clear();
            self.chapters.clear();
            self.attempted.clear();
            self.catalog_attempted = false;
            self.routes = None;
            self.graph = None;
            self.routes_attempted = false;
            self.job = None;
            self.job_target = None;
            self.active_target.clear();
            self.views.clear();
        }
        self.focus = Some(bookmark);
        self.filter.clear();
    }
    pub fn take_bookmark(&mut self) -> Option<Bookmark> {
        self.requested_bookmark.take()
    }
    fn activate_target(&mut self, target: &str) {
        let target = target.to_ascii_lowercase();
        if self.active_target == target {
            return;
        }
        self.active_target = target.clone();
        self.restore_view = true;
        self.selected_scroll = 0.;
        self.center_hit = false;
        self.selected = 0;
        self.filter.clear();
        self.navigation_status = None;
        self.error = None;
        if !self.sources.contains_key(&target) {
            self.attempted.remove(&target);
        }
        if self
            .focus
            .as_ref()
            .is_some_and(|mark| !mark.script.eq_ignore_ascii_case(&target))
        {
            self.focus = None;
        }
    }
    fn load_navigation(&mut self) {
        self.navigation_loaded = true;
        self.navigation_error = None;
        let root = story_bookmarks::default_root();
        match story_bookmarks::read(&root) {
            Ok(marks) => self.bookmarks = marks,
            Err(error) => self.navigation_error = Some(crate::error_ui::capture(error)),
        }
        match story_bookmarks::read_timeline(&root) {
            Ok(timeline) => self.update_timeline(timeline),
            Err(error) => self.navigation_error = Some(crate::error_ui::capture(error)),
        }
    }
    fn update_timeline(&mut self, timeline: Option<Timeline>) {
        let same_game = self
            .timeline
            .as_ref()
            .zip(timeline.as_ref())
            .is_some_and(|(old, new)| {
                old.game_dir == new.game_dir && old.game_version == new.game_version
            });
        self.timeline = timeline;
        if !same_game {
            self.routes = None;
            self.routes_attempted = false;
        }
        self.graph = self
            .timeline
            .as_ref()
            .zip(self.routes.as_ref())
            .map(|(timeline, routes)| {
                Arc::new(RouteGraph::with_bookmarks(
                    timeline,
                    routes,
                    &self.bookmarks,
                ))
            });
    }
    fn navigation(&mut self, ui: &mut egui::Ui) {
        if !self.navigation_loaded {
            self.load_navigation();
        }
        egui::CollapsingHeader::new(key("vanilla.navigation"))
            .id_salt("vanilla-navigation")
            .default_open(false)
            .open(self.timeline_tab.then_some(true))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.timeline_tab, false, key("vanilla.marks"));
                    ui.selectable_value(&mut self.timeline_tab, true, key("vanilla.routes"));
                    if ui
                        .add_enabled(
                            self.job.is_none(),
                            egui::Button::new(key("vanilla.refresh_navigation")),
                        )
                        .clicked()
                    {
                        self.load_navigation();
                    }
                });
                ui.add(
                    egui::TextEdit::singleline(&mut self.navigation_filter)
                        .desired_width(f32::INFINITY)
                        .hint_text(key("vanilla.navigation_search")),
                );
                let query = self.navigation_filter.to_lowercase();
                if let Some(error) = &self.navigation_error {
                    crate::error_ui::show_with_actions(ui, error);
                }
                if self.timeline_tab {
                    if let (Some(timeline), Some(graph)) = (&self.timeline, &self.graph) {
                        let marks: Vec<_> = self
                            .bookmarks
                            .iter()
                            .filter(|mark| mark.game_dir == timeline.game_dir)
                            .cloned()
                            .collect();
                        if let Some(action) = self.route_view.show(ui, graph, &marks, &query) {
                            self.requested_bookmark = match action {
                                crate::route_map::Action::OpenMark => marks.first().cloned(),
                                crate::route_map::Action::Open(script) => Some(Bookmark {
                                    schema: 1,
                                    script,
                                    text_key: String::new(),
                                    text: String::new(),
                                    game_dir: timeline.game_dir.clone(),
                                    year: 0,
                                    month: 0,
                                    stage: 0,
                                    captured_utc: String::new(),
                                }),
                            };
                        }
                    } else if self.timeline.is_some() {
                        if self.job.is_some() {
                            ui.spinner();
                            ui.label(key("vanilla.reading_routes"));
                        }
                        if let Some(error) = &self.error {
                            crate::error_ui::show_with_actions(ui, error);
                        }
                        if self.job.is_none() && ui.button(key("vanilla.read_routes")).clicked() {
                            self.routes_attempted = false;
                        }
                    } else {
                        ui.label(key("vanilla.routes_need_mark"));
                    }
                } else {
                    ui.small(key("vanilla.marks_hint"));
                    egui::ScrollArea::vertical()
                        .id_salt("original-bookmarks")
                        .max_height(180.0)
                        .show(ui, |ui| {
                            for mark in &self.bookmarks {
                                if !format!("{} {} {}", mark.script, mark.text_key, mark.text)
                                    .to_lowercase()
                                    .contains(&query)
                                {
                                    continue;
                                }
                                let excerpt: String = mark.text.chars().take(56).collect();
                                if ui
                                    .button(format!("{}\n{excerpt}", bookmark_caption(mark)))
                                    .clicked()
                                {
                                    self.requested_bookmark = Some(mark.clone());
                                }
                            }
                            if self.bookmarks.is_empty() {
                                ui.label(key("vanilla.no_marks"));
                            }
                        });
                }
            });
    }
    #[cfg(test)]
    pub fn with_source(target: &str, source: &str) -> Self {
        let mut panel = Self {
            catalog_attempted: true,
            ..Default::default()
        };
        panel.active_target = target.to_ascii_lowercase();
        panel.attempted.insert(target.to_ascii_lowercase());
        panel.sources.insert(
            target.to_ascii_lowercase(),
            Source {
                text: source.into(),
                sites: vanilla_patch::text_sites(source),
                menus: Default::default(),
                translations: BTreeMap::new(),
            },
        );
        panel
    }
    #[cfg(test)]
    pub fn selected_key(&self, target: &str) -> Option<&str> {
        self.sources
            .get(&target.to_ascii_lowercase())?
            .sites
            .get(self.selected)?
            .key
            .as_deref()
    }
    pub fn jump_target(&mut self, ui: &mut egui::Ui, game: PathBuf, target: &mut String) -> bool {
        if self.game.as_os_str().is_empty() {
            self.game = game;
        }
        self.poll();
        if !self.game.as_os_str().is_empty() && !self.catalog_attempted {
            self.read(ui.ctx(), None);
        }
        ui.add(
            egui::TextEdit::singleline(target)
                .hint_text(key("vanilla.chapter_search"))
                .desired_width(f32::INFINITY),
        );
        if self.job.is_some() {
            ui.spinner();
        }
        if self.chapters.is_empty() && self.job.is_none() {
            ui.small(key("vanilla.pick_missing"));
            if ui.button(key("vanilla.pick_retry")).clicked() {
                self.read(ui.ctx(), None);
            }
        }
        let matches: Vec<_> = self
            .chapters
            .iter()
            .filter(|t| crate::game_flags::original_chapter_matches(t, "", target.trim()))
            .collect();
        egui::ScrollArea::vertical().max_height(180.0).show_rows(
            ui,
            ui.text_style_height(&egui::TextStyle::Button) + 6.0,
            matches.len(),
            |ui, range| {
                for i in range {
                    let id = matches[i];
                    if ui.selectable_label(target == id, id).clicked() {
                        target.clone_from(id);
                    }
                }
            },
        );
        lom_core::vanilla_patch::valid_target(target.trim())
            && (self.chapters.is_empty() || self.chapters.iter().any(|t| t == target.trim()))
    }

    pub fn pick_target(
        &mut self,
        ui: &mut egui::Ui,
        game: PathBuf,
        search: &mut String,
        imported: &[String],
        routes: bool,
    ) -> Option<String> {
        if self.game.as_os_str().is_empty() {
            self.game = game;
        }
        self.poll();
        if !self.game.as_os_str().is_empty() && !self.catalog_attempted {
            self.read(ui.ctx(), None);
        }
        ui.label(key("vanilla.pick_hint"));
        let input = ui.add(
            egui::TextEdit::singleline(search)
                .hint_text(key("vanilla.chapter_search"))
                .desired_width(f32::INFINITY),
        );
        if input.changed() {
            crate::editor_log::operation!("original.search");
        }
        let query = search.trim();
        let mut selected = None;
        let known = |s: &str| imported.iter().any(|t| t.eq_ignore_ascii_case(s));
        let valid = lom_core::vanilla_patch::valid_target(query)
            && (!routes || !known(query))
            && (self.chapters.is_empty()
                || known(query)
                || self.chapters.iter().any(|s| s.eq_ignore_ascii_case(query)));
        if self.job.is_some() {
            ui.spinner();
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        if self.chapters.is_empty() && self.job.is_none() {
            ui.label(key("vanilla.pick_missing"));
            if !self.game.as_os_str().is_empty() && ui.button(key("vanilla.pick_retry")).clicked() {
                self.read(ui.ctx(), None);
            }
        }
        let filtered: Vec<_> = imported
            .iter()
            .filter(|_| !routes)
            .chain(self.chapters.iter().filter(|t| !known(t)))
            .filter(|t| crate::game_flags::original_chapter_matches(t, "", query))
            .collect();
        if filtered.is_empty() && self.job.is_none() && !self.chapters.is_empty() {
            ui.label(key("vanilla.pick_empty"));
        }
        egui::ScrollArea::vertical().max_height(220.).show_rows(
            ui,
            ui.spacing().interact_size.y,
            filtered.len(),
            |ui, range| {
                for index in range {
                    let id = filtered[index];
                    let label = if known(id) {
                        format!("{} · {}", id, key("vanilla.pick_existing"))
                    } else {
                        id.clone()
                    };
                    if ui.selectable_label(false, label).clicked() {
                        selected = Some(id.clone());
                    }
                }
            },
        );
        ui.horizontal(|ui| {
            if ui
                .add_enabled(valid, egui::Button::new(key("vanilla.pick_open")))
                .clicked()
                || (valid && input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
            {
                selected = Some(
                    self.chapters
                        .iter()
                        .find(|s| s.eq_ignore_ascii_case(query))
                        .cloned()
                        .unwrap_or_else(|| query.to_owned()),
                );
            }
            if ui.button(crate::i18n::tr("取消")).clicked() {
                ui.close();
            }
        });
        selected
    }

    pub fn next_target(&self, used: &BTreeSet<String>) -> Option<String> {
        self.chapters
            .iter()
            .find(|target| !used.iter().any(|id| id.eq_ignore_ascii_case(target)))
            .cloned()
    }
    fn read(&mut self, ctx: &egui::Context, target: Option<&str>) {
        if self.job.is_some() {
            return;
        }
        if let Some(target) = target {
            self.attempted.insert(target.to_ascii_lowercase());
        } else {
            self.catalog_attempted = true;
        }
        let args = target
            .map(|target| vec!["--story-script".into(), target.into()])
            .unwrap_or_else(|| vec!["--story-list".into()]);
        self.read_request(ctx, self.game.clone(), args, target.map(str::to_owned));
    }
    fn read_routes(&mut self, ctx: &egui::Context) {
        if self.job.is_some() {
            return;
        }
        let Some(timeline) = &self.timeline else {
            return;
        };
        self.routes_attempted = true;
        self.read_request(
            ctx,
            timeline.game_dir.clone(),
            vec!["--story-routes".into()],
            None,
        );
    }
    fn read_request(
        &mut self,
        ctx: &egui::Context,
        game: PathBuf,
        args: Vec<String>,
        target: Option<String>,
    ) {
        self.error = None;
        let helper = match crate::asset_extraction::helper_path() {
            Ok(helper) => helper,
            Err(error) => {
                self.error = Some(crate::error_ui::capture(error));
                return;
            }
        };
        let (sender, receiver) = mpsc::channel();
        self.job = Some(receiver);
        self.job_target = target;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = (|| -> anyhow::Result<Value> {
                let mut command = Command::new(helper);
                command.arg("--game-dir").arg(game).args(args);
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    command.creation_flags(0x08000000);
                }
                let output = command.output()?;
                let event = String::from_utf8(output.stdout)?
                    .lines()
                    .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                    .find(|value| matches!(value["event"].as_str(), Some("result" | "error")))
                    .ok_or_else(|| {
                        anyhow::anyhow!(message(
                            "vanilla.error_no_result",
                            &[(
                                "error",
                                String::from_utf8_lossy(&output.stderr).into_owned()
                            )]
                        ))
                    })?;
                anyhow::ensure!(
                    output.status.success() && event["event"] == "result",
                    "{}",
                    event["message"]
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| key("vanilla.error_read_failed"))
                );
                Ok(event)
            })()
            .map_err(|error| crate::error_ui::capture(error));
            let _ = sender.send(result);
            ctx.request_repaint();
        });
    }
    fn poll(&mut self) {
        let Some(receiver) = &self.job else { return };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(key("vanilla.error_interrupted").into()),
        };
        self.job = None;
        let requested_target = self.job_target.take();
        match &result {
            Ok(_) => crate::editor_log::operation!(
                "original.loaded",
                target = crate::editor_log::alias(requested_target.as_deref().unwrap_or(""))
            ),
            Err(error) => log::error!("original data: {error}"),
        }
        match result {
            Err(error) => {
                if requested_target
                    .as_ref()
                    .is_none_or(|target| target.eq_ignore_ascii_case(&self.active_target))
                {
                    self.error = Some(error);
                }
            }
            Ok(value) => {
                if let Some(routes) = value.get("routes") {
                    match serde_json::from_value::<ScriptRoutes>(routes.clone()) {
                        Ok(routes) => {
                            if let Some(timeline) = &self.timeline {
                                self.graph = Some(Arc::new(RouteGraph::with_bookmarks(
                                    timeline,
                                    &routes,
                                    &self.bookmarks,
                                )));
                            }
                            self.routes = Some(routes);
                        }
                        Err(error) => {
                            self.error = Some(message(
                                "vanilla.error_invalid_routes",
                                &[("error", crate::error_ui::capture(error))],
                            ))
                        }
                    }
                } else if let Some(chapters) = value["chapters"].as_array() {
                    self.chapters = chapters
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect();
                } else if let (Some(target), Some(source)) =
                    (value["target"].as_str(), value["source"].as_str())
                {
                    if requested_target
                        .as_ref()
                        .is_some_and(|requested| !requested.eq_ignore_ascii_case(target))
                    {
                        self.error = Some(key("vanilla.error_wrong_chapter").into());
                        return;
                    }
                    let translations = value["translations"]
                        .as_object()
                        .map(|values| {
                            values
                                .iter()
                                .filter_map(|(key, value)| {
                                    Some((key.clone(), value.as_str()?.to_owned()))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    self.sources.insert(
                        target.to_ascii_lowercase(),
                        Source {
                            text: source.into(),
                            sites: vanilla_patch::text_sites(source),
                            menus: Default::default(),
                            translations,
                        },
                    );
                } else {
                    self.error = Some(key("vanilla.error_incomplete_result").into());
                }
            }
        }
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        story: &mut Value,
        catalog: &Catalog,
        configured_game: PathBuf,
        used: &BTreeSet<String>,
    ) {
        if self.game.as_os_str().is_empty() {
            self.game = configured_game;
        }
        let mut patch: Patch = match serde_json::from_value(story["vanilla_patch"].clone()) {
            Ok(patch) => patch,
            Err(error) => {
                crate::error_ui::show_with_actions(ui, &crate::error_ui::capture(error));
                return;
            }
        };
        self.activate_target(&patch.target);
        self.poll();
        ui.heading(key("vanilla.content_title"));
        ui.label(key("vanilla.content_intro"));
        if let Some(status) = &self.navigation_status {
            ui.label(key(status));
        }
        egui::CollapsingHeader::new(key("vanilla.game_directory"))
            .id_salt("vanilla-game-directory")
            .default_open(self.game.as_os_str().is_empty())
            .show(ui, |ui| {
                if ui
                    .add_enabled(
                        self.job.is_none(),
                        egui::Button::new(key("vanilla.choose_directory")),
                    )
                    .clicked()
                {
                    if let Some(game) = crate::file_dialog::at(Some(&self.game)).pick_folder() {
                        self.game = game;
                        self.chapters.clear();
                        self.sources.clear();
                        self.attempted.clear();
                        self.active_target.clear();
                        self.views.clear();
                        self.catalog_attempted = false;
                        self.routes = None;
                        self.graph = None;
                        self.routes_attempted = false;
                        self.error = None;
                    }
                }
                ui.label(self.game.display().to_string());
            });
        self.navigation(ui);
        if self.timeline_tab {
            if !self.routes_attempted && self.timeline.is_some() {
                self.read_routes(ui.ctx());
            }
            return;
        }
        if !self.game.as_os_str().is_empty() && !self.catalog_attempted {
            self.read(ui.ctx(), None);
        }
        ui.separator();
        ui.strong(key("vanilla.chapter"));
        let display = patch.target.clone();
        ui.add_enabled_ui(
            patch.edits.is_empty() && patch.menus.is_empty() && self.job.is_none(),
            |ui| {
                forms::resource_combo(ui, "vanilla-chapters", &display, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.chapter_filter)
                            .desired_width(f32::INFINITY)
                            .hint_text(key("vanilla.chapter_search")),
                    );
                    let query = crate::i18n::simplified_label(&self.chapter_filter).to_lowercase();
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for target in &self.chapters {
                                if !crate::game_flags::original_chapter_matches(target, "", &query)
                                {
                                    continue;
                                }
                                if ui
                                    .add_enabled(
                                        patch.target.eq_ignore_ascii_case(target)
                                            || !used
                                                .iter()
                                                .any(|id| id.eq_ignore_ascii_case(target)),
                                        egui::Button::selectable(
                                            patch.target.eq_ignore_ascii_case(target),
                                            target,
                                        ),
                                    )
                                    .clicked()
                                {
                                    patch.target = target.clone();
                                    ui.close();
                                }
                            }
                        });
                });
            },
        );
        self.activate_target(&patch.target);
        if patch.target != display && story["title"] == format!("原版章节 · {display}") {
            story["title"] = json!(format!("原版章节 · {}", patch.target));
        }
        if !patch.edits.is_empty() || !patch.menus.is_empty() {
            ui.small(key("vanilla.chapter_has_edits"));
            if !patch.edits.is_empty() && ui.button(key("migrate.title")).clicked() {
                self.migrate = true;
            }
        }
        ui.strong(key("vanilla.content_position"));
        ui.horizontal_wrapped(|ui| {
            for (position, label) in [
                (ContentPosition::BeforeChapter, "vanilla.content_before"),
                (ContentPosition::Sentence, "vanilla.content_sentence"),
                (ContentPosition::FullChapter, "vanilla.content_edit"),
                (ContentPosition::ActivityMenus, "activity.tab"),
            ] {
                ui.selectable_value(&mut self.content_position, position, key(label));
            }
        });
        if self.content_position == ContentPosition::BeforeChapter {
            story["vanilla_patch"] = json!(patch);
            ui.small(key("vanilla.content_before_hint"));
            self.new_segment |=
                segment_picker(ui, &self.segment_chapters, &mut self.segment_chapter);
            if ui
                .add_enabled(
                    !self.segment_chapter.is_empty(),
                    egui::Button::new(key("vanilla.content_create_event")),
                )
                .clicked()
            {
                self.before_chapter = Some((patch.target.clone(), self.segment_chapter.clone()));
            }
            if let Some(error) = &self.error {
                crate::error_ui::show_with_actions(ui, error);
            }
            return;
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    self.job.is_none() && !self.game.as_os_str().is_empty(),
                    egui::Button::new(key("vanilla.reread_chapter")),
                )
                .clicked()
            {
                self.read(ui.ctx(), Some(&patch.target));
            }
            if self.job.is_some() {
                ui.spinner();
                ui.label(key("vanilla.reading_game"));
            }
        });
        if self.job.is_none()
            && !self.game.as_os_str().is_empty()
            && !self.attempted.contains(&patch.target.to_ascii_lowercase())
        {
            self.read(ui.ctx(), Some(&patch.target));
        }
        story["vanilla_patch"] = json!(patch);
        if let Some(error) = &self.error {
            crate::error_ui::show_with_actions(ui, error);
        }
        if self
            .job_target
            .as_ref()
            .is_some_and(|target| target.eq_ignore_ascii_case(&patch.target))
        {
            ui.label(key("vanilla.reading_dialogue"));
            return;
        }
        let Some(source) = self.sources.get(&patch.target.to_ascii_lowercase()) else {
            if self.error.is_none() && self.job.is_none() {
                ui.label(key("vanilla.not_read"));
            }
            return;
        };
        if std::mem::take(&mut self.restore_view) && self.focus.is_none() {
            if let Some(view) = self
                .views
                .get(&self.active_target)
                .cloned()
                .or_else(|| SourceView::from_story(story))
            {
                if let Some(index) = view.position(source) {
                    self.filter = view.filter;
                    self.navigation_filter = view.navigation_filter;
                    self.chapter_filter = view.chapter_filter;
                    self.selected = index;
                    self.selected_scroll = view.scroll.max(0.);
                }
            }
        }
        if self.content_position == ContentPosition::ActivityMenus {
            let menus = source
                .menus
                .get_or_init(|| lom_core::activity_menu::menu_sites(&source.text));
            if crate::activity_menu_ui::original_menus(
                ui,
                catalog,
                &mut patch.menus,
                menus,
                &source.translations,
                &self.segment_chapters,
            ) {
                story["vanilla_patch"] = json!(patch);
            }
            if !menus.is_empty() {
                self.new_segment |= ui.small_button(key("vanilla.segment_new")).clicked();
            }
            return;
        }
        if ui
            .add_enabled(
                patch.menus.is_empty(),
                egui::Button::new(key("vanilla.import_chapter")),
            )
            .on_disabled_hover_text(key("activity.keep_patch"))
            .clicked()
        {
            match lom_core::vanilla_import::import_patch(story, &source.text, &source.translations)
            {
                Ok(mut imported) => {
                    lom_core::native_instructions::split_imported_actions(&mut imported);
                    if let Some(view) = self.views.get(&self.active_target) {
                        if let Some(site) =
                            source.sites.get(view.selected).filter(|s| s.kind == "say")
                        {
                            if let Ok(request) = segment_request(story, source, site, "", false) {
                                let mut view = view.clone();
                                view.anchor = request.anchor;
                                view.save(&mut imported);
                            }
                        }
                    }
                    *story = imported;
                    self.imported = true;
                }
                Err(error) => self.error = Some(crate::error_ui::capture(error)),
            }
            return;
        }
        ui.small(key("vanilla.import_hint"));
        ui.small(crate::i18n::tr("给原版对白添加配音：先点击“导入整章到步骤编辑器”，再选中对应对白，在“对白语音”中选择已导入的音频。"));
        if self.content_position == ContentPosition::FullChapter {
            return;
        }
        if let Some(mark) = self
            .focus
            .take()
            .filter(|mark| mark.script.eq_ignore_ascii_case(&patch.target))
        {
            let mut matches: Vec<_> = source
                .sites
                .iter()
                .enumerate()
                .filter(|(_, site)| {
                    !mark.text_key.is_empty() && site.key.as_deref() == Some(&mark.text_key)
                })
                .map(|(i, _)| i)
                .collect();
            let by_key = !matches.is_empty();
            if !by_key {
                matches = source
                    .sites
                    .iter()
                    .enumerate()
                    .filter(|(_, site)| !mark.text.is_empty() && source.display(site) == mark.text)
                    .map(|(i, _)| i)
                    .collect();
            }
            if let Some(&index) = matches.first() {
                self.selected = index;
                self.center_hit = true;
                if matches.len() > 1 {
                    self.filter = if by_key {
                        mark.text_key.clone()
                    } else {
                        mark.text.clone()
                    };
                }
                self.navigation_status = Some(if matches.len() == 1 {
                    "vanilla.located_line".into()
                } else {
                    "vanilla.multiple_matches".into()
                });
            } else {
                self.selected = 0;
                self.navigation_status =
                    Some(if mark.text_key.is_empty() && mark.text.is_empty() {
                        "vanilla.located_chapter".into()
                    } else {
                        "vanilla.text_not_matched".into()
                    });
            }
        }
        self.selected = self.selected.min(source.sites.len().saturating_sub(1));
        ui.separator();
        ui.strong(key("vanilla.find_original"));
        if ui
            .add(
                egui::TextEdit::singleline(&mut self.filter)
                    .desired_width(f32::INFINITY)
                    .hint_text(key("vanilla.text_search")),
            )
            .changed()
        {
            self.selected_scroll = 0.;
            self.center_hit = true;
        }
        let query = crate::i18n::simplified_label(&self.filter).to_lowercase();
        let hits = source
            .sites
            .iter()
            .enumerate()
            .filter_map(|(index, site)| {
                let label = source.display(site);
                let text = format!(
                    "{label} {} {}",
                    site.original,
                    site.key.as_deref().unwrap_or("")
                );
                (query.is_empty()
                    || crate::i18n::simplified_label(&text)
                        .to_lowercase()
                        .contains(&query))
                .then_some((index, label))
            })
            .collect::<Vec<_>>();
        let mut hit = hits
            .iter()
            .position(|(n, _)| *n == self.selected)
            .unwrap_or(0);
        if let Some((n, _)) = hits.get(hit) {
            self.selected = *n;
        }
        ui.horizontal_wrapped(|ui| {
            ui.small(message(
                "vanilla.text_stats",
                &[
                    ("count", source.sites.len().to_string()),
                    ("edited", patch.edits.len().to_string()),
                ],
            ));
            if !hits.is_empty() {
                if ui
                    .small_button("‹")
                    .on_hover_text(key("context.prev"))
                    .clicked()
                {
                    hit = (hit + hits.len() - 1) % hits.len();
                    self.center_hit = true;
                }
                ui.label(format!("{}/{}", hit + 1, hits.len()));
                if ui
                    .small_button("›")
                    .on_hover_text(key("context.next"))
                    .clicked()
                {
                    hit = (hit + 1) % hits.len();
                    self.center_hit = true;
                }
                self.selected = hits[hit].0;
            }
        });
        let mut compose = false;
        let line_height = ui.spacing().interact_size.y;
        let height = (ui.ctx().content_rect().height() * 0.28).clamp(180., 320.);
        if std::mem::take(&mut self.center_hit) {
            self.selected_scroll =
                (hit as f32 * (line_height + ui.spacing().item_spacing.y) - height * 0.45).max(0.);
        }
        let result = egui::ScrollArea::vertical()
            .id_salt(("vanilla-dialogue-list", &self.active_target))
            .max_height(height)
            .vertical_scroll_offset(self.selected_scroll)
            .auto_shrink([false, false])
            .show_rows(ui, line_height, hits.len(), |ui, rows| {
                for row in rows {
                    let (index, label) = &hits[row];
                    let site = &source.sites[*index];
                    let edited = patch
                        .edits
                        .iter()
                        .any(|e| e.find == site.find && e.occurrence == site.occurrence);
                    ui.push_id(index, |ui| {
                        ui.horizontal(|ui| {
                            let icon = if site.kind == "say" {
                                key("vanilla.dialogue")
                            } else {
                                key("vanilla.option")
                            };
                            ui.weak((row + 1).to_string());
                            let text =
                                format!("{} {}{}", icon, if edited { "● " } else { "" }, label);
                            if ui
                                .add_sized(
                                    [(ui.available_width() - 38.).max(34.), line_height],
                                    egui::Button::selectable(
                                        self.selected == *index,
                                        (text, egui::Atom::grow()),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(label)
                                .clicked()
                            {
                                self.selected = *index;
                                hit = row;
                            }
                            if site.kind == "say"
                                && ui
                                    .add_enabled(
                                        patch.menus.is_empty(),
                                        egui::Button::new("＋").small(),
                                    )
                                    .on_hover_text(key("context.add"))
                                    .clicked()
                            {
                                self.selected = *index;
                                hit = row;
                                compose = true;
                            }
                        })
                    });
                }
            });
        self.selected_scroll = result.state.offset.y;
        if hits.is_empty() && !source.sites.is_empty() {
            ui.label(key("vanilla.no_matches"));
            if ui.button(key("vanilla.clear_search")).clicked() {
                self.filter.clear();
            }
            return;
        }
        let Some(site) = source.sites.get(self.selected) else {
            ui.label(key("vanilla.no_text_sites"));
            return;
        };
        let view = SourceView {
            target: patch.target.clone(),
            filter: self.filter.clone(),
            chapter_filter: self.chapter_filter.clone(),
            navigation_filter: self.navigation_filter.clone(),
            selected: self.selected,
            hit,
            scroll: self.selected_scroll,
            find: site.find.clone(),
            occurrence: site.occurrence,
            anchor: String::new(),
        };
        self.views.insert(self.active_target.clone(), view.clone());
        if compose {
            let mut local = story.clone();
            view.save(&mut local);
            match segment_request(&local, source, site, "", false) {
                Ok(request) => self.compose = Some(request),
                Err(e) => self.error = Some(crate::error_ui::capture(e)),
            }
        }
        let existing = patch
            .edits
            .iter()
            .find(|edit| edit.find == site.find && edit.occurrence == site.occurrence)
            .cloned();
        let mut edit = existing.clone().unwrap_or_else(|| Edit {
            find: site.find.clone(),
            occurrence: site.occurrence,
            kind: site.kind.into(),
            text: None,
            before: String::new(),
            after: String::new(),
            before_condition: None,
            after_condition: None,
        });
        let original = source.display(site);
        ui.separator();
        ui.strong(key("vanilla.edit_original"));
        if let Some(previous) = self
            .selected
            .checked_sub(1)
            .and_then(|n| source.sites.get(n))
        {
            ui.weak(source.display(previous));
        }
        ui.strong(&original);
        if let Some(next) = source.sites.get(self.selected + 1) {
            ui.weak(source.display(next));
        }
        let mut replace = edit.text.is_some();
        if ui
            .checkbox(&mut replace, key("vanilla.replace_original"))
            .changed()
        {
            edit.text = replace.then(|| original.clone());
        }
        if let Some(text) = &mut edit.text {
            ui.add(
                egui::TextEdit::multiline(text)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
        }
        if site.kind == "say" {
            insertion(
                ui,
                "原句前新增对白",
                "vanilla.insert_before",
                &mut edit.before,
                &mut edit.before_condition,
                catalog,
            );
            insertion(
                ui,
                "原句后新增对白",
                "vanilla.insert_after",
                &mut edit.after,
                &mut edit.after_condition,
                catalog,
            );
            ui.small(key("vanilla.insertion_hint"));
        }
        let restore = ui.button(key("vanilla.restore_edit")).clicked();
        if restore || existing.as_ref() != Some(&edit) {
            patch.edits.retain(|previous| {
                previous.find != site.find || previous.occurrence != site.occurrence
            });
            if !restore
                && (edit.text.is_some()
                    || !edit.before.is_empty()
                    || !edit.after.is_empty()
                    || edit.before_condition.is_some()
                    || edit.after_condition.is_some())
            {
                patch.edits.push(edit);
            }
        }
        if site.kind == "say" {
            ui.separator();
            ui.strong(key("vanilla.segment_title"));
            ui.small(key("vanilla.segment_hint"));
            self.new_segment |=
                segment_picker(ui, &self.segment_chapters, &mut self.segment_chapter);
            if !self.segment_chapters.is_empty() {
                let side = ui
                    .horizontal_wrapped(|ui| {
                        if ui.button(key("vanilla.segment_before")).clicked() {
                            Some(true)
                        } else if ui.button(key("vanilla.segment_after")).clicked() {
                            Some(false)
                        } else {
                            None
                        }
                    })
                    .inner;
                if let Some(before) = side {
                    let mut current = story.clone();
                    current["vanilla_patch"] = json!(patch);
                    view.save(&mut current);
                    match segment_request(&current, source, site, &self.segment_chapter, before) {
                        Ok(request) => self.segment_request = Some(request),
                        Err(error) => self.error = Some(crate::error_ui::capture(error)),
                    }
                }
            }
        }
        let orphaned: Vec<_> = patch
            .edits
            .iter()
            .filter(|edit| {
                !source
                    .sites
                    .iter()
                    .any(|site| site.find == edit.find && site.occurrence == edit.occurrence)
            })
            .cloned()
            .collect();
        for orphan in orphaned {
            ui.colored_label(egui::Color32::RED, key("vanilla.orphan_edit"));
            ui.label(format!(
                "{}\n{}\n{}",
                orphan.before,
                orphan.text.as_deref().unwrap_or(""),
                orphan.after
            ));
            let remove = ui
                .push_id((&orphan.find, orphan.occurrence), |ui| {
                    ui.button(key("vanilla.remove_orphan")).clicked()
                })
                .inner;
            if remove {
                patch.edits.retain(|edit| edit != &orphan);
            }
        }
        if story["vanilla_patch"]["edits"] != json!(patch.edits) {
            view.save(story);
            let current = lom_core::patch_context::catalog(&source.text, &source.translations);
            lom_core::patch_context::remember(story, &patch.edits, &current, false);
        }
        story["vanilla_patch"] = json!(patch);
        if let Err(error) = vanilla_patch::parse(story) {
            crate::error_ui::show_with_actions(ui, &crate::error_ui::capture(error));
        }
    }

    pub fn preview(&self, ui: &mut egui::Ui, story: &Value) {
        ui.heading(key("vanilla.preview_title"));
        ui.label(key("vanilla.preview_hint"));
        let Ok(Some(patch)) = vanilla_patch::parse(story) else {
            return;
        };
        ui.label(message(
            "vanilla.preview_stats",
            &[
                ("target", patch.target.clone()),
                ("count", patch.edits.len().to_string()),
            ],
        ));
        if self
            .job_target
            .as_ref()
            .is_some_and(|target| target.eq_ignore_ascii_case(&patch.target))
        {
            ui.label(key("vanilla.reading_selected"));
            return;
        }
        let Some(source) = self.sources.get(&patch.target.to_ascii_lowercase()) else {
            return;
        };
        if let Some(site) = source.sites.get(self.selected) {
            let edit = patch
                .edits
                .iter()
                .find(|edit| edit.find == site.find && edit.occurrence == site.occurrence);
            if let Some(edit) = edit.filter(|edit| !edit.before.is_empty()) {
                preview_insertion(ui, "vanilla.before", &edit.before, &edit.before_condition);
            }
            ui.separator();
            ui.strong(key("vanilla.original_or_option"));
            ui.label(
                edit.and_then(|edit| edit.text.clone())
                    .unwrap_or_else(|| source.display(site)),
            );
            if let Some(edit) = edit.filter(|edit| !edit.after.is_empty()) {
                preview_insertion(ui, "vanilla.after", &edit.after, &edit.after_condition);
            }
        }
        ui.separator();
        egui::CollapsingHeader::new(key("vanilla.view_lua"))
            .id_salt("vanilla-modified-lua")
            .show(ui, |ui| {
                match vanilla_patch::apply(&source.text, &patch.edits) {
                    Ok(mut text) => {
                        egui::ScrollArea::both().max_height(560.0).show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut text)
                                    .code_editor()
                                    .interactive(false)
                                    .desired_width(f32::INFINITY),
                            );
                        });
                    }
                    Err(error) => {
                        crate::error_ui::show_with_actions(ui, &crate::error_ui::capture(error));
                    }
                }
            });
    }
}

fn insertion(
    ui: &mut egui::Ui,
    id: &str,
    label_key: &str,
    text: &mut String,
    condition: &mut Option<Condition>,
    catalog: &Catalog,
) {
    ui.push_id(id, |ui| {
        ui.strong(key(label_key));
        ui.add(
            egui::TextEdit::multiline(text)
                .desired_rows(3)
                .hint_text(key("vanilla.empty_insertion"))
                .desired_width(f32::INFINITY),
        );
        let mut enabled = condition.is_some();
        if ui
            .checkbox(&mut enabled, key("vanilla.condition_enabled"))
            .changed()
        {
            *condition = enabled.then(Condition::default);
        }
        if let Some(condition) = condition {
            let mut node = serde_json::to_value(&*condition).unwrap();
            node["type"] = json!("flag_check");
            for (field_key, label_key, kind) in [
                ("source", "vanilla.field_source", "enum:flag_check_source"),
                ("flag", "vanilla.field_flag", "line"),
            ] {
                catalog.field(
                    ui,
                    &mut node,
                    field_key,
                    &key(label_key),
                    kind,
                    false,
                    &[],
                    &[],
                );
            }
            if node["source"] == "flag_value" {
                catalog.field(
                    ui,
                    &mut node,
                    "op",
                    &key("vanilla.field_comparison"),
                    "enum:check_op",
                    false,
                    &[],
                    &[],
                );
                catalog.field(
                    ui,
                    &mut node,
                    "value",
                    &key("vanilla.field_value"),
                    "int",
                    false,
                    &[],
                    &[],
                );
            } else {
                catalog.field(
                    ui,
                    &mut node,
                    "invert",
                    &key("vanilla.field_invert"),
                    "bool",
                    false,
                    &[],
                    &[],
                );
            }
            node.as_object_mut().unwrap().remove("type");
            *condition = serde_json::from_value(node).unwrap();
        }
    });
}
fn preview_insertion(
    ui: &mut egui::Ui,
    label_key: &str,
    text: &str,
    condition: &Option<Condition>,
) {
    ui.separator();
    ui.strong(key(label_key));
    if let Some(condition) = condition {
        ui.small(if condition.source == "flag_value" {
            message(
                "vanilla.when_value",
                &[
                    ("flag", condition.flag.clone()),
                    ("op", condition.op.clone()),
                    ("value", condition.value.to_string()),
                ],
            )
        } else {
            message(
                if condition.invert {
                    "vanilla.when_false"
                } else {
                    "vanilla.when_true"
                },
                &[("flag", condition.flag.clone())],
            )
        });
    } else {
        ui.small(key("vanilla.unconditional"));
    }
    ui.label(text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segment_request_locates_repeated_unicode_dialogue_and_keeps_existing_edits() {
        let text = "\u{feff}setsaydialog(saydialogs.narrative)\nsetcharacter(narrative)\nsay(\"重复原句\")\nsay(\"重复原句\")\nsay(\"原版尾句\")\n";
        let source = Source {
            text: text.into(),
            sites: vanilla_patch::text_sites(text),
            menus: Default::default(),
            translations: BTreeMap::new(),
        };
        let mut patch = vanilla_patch::new_story("main", "DEMO").unwrap();
        patch["vanilla_patch"]["edits"] = json!([{"find":"say(\"重复原句\")","occurrence":2,"kind":"say","text":"保留改写","before":"保留新增"}]);
        let request = segment_request(&patch, &source, &source.sites[1], "extra", false).unwrap();
        let nodes = request.story["nodes"].as_array().unwrap();
        assert_eq!(
            nodes
                .iter()
                .find(|node| node["id"] == request.anchor)
                .unwrap()["text"],
            "保留改写"
        );
        assert!(nodes.iter().any(|node| node["text"] == "保留新增"));
        assert_eq!(
            nodes
                .iter()
                .filter(|node| node["text"] == "重复原句")
                .count(),
            1
        );
        assert_eq!(
            lom_core::vanilla_import::parse(&request.story)
                .unwrap()
                .unwrap()
                .source(),
            text.trim_start_matches('\u{feff}')
        );
    }

    #[test]
    fn localized_status_templates_preserve_user_identifiers_and_substitute_once() {
        for locale in crate::i18n::LOCALES {
            let stats = crate::i18n::message_for_locale(
                "vanilla.text_stats",
                &[("count", "21".into()), ("edited", "3".into())],
                locale,
            );
            assert!(stats.contains("21") && stats.contains('3'));
            assert!(!stats.contains("{count}") && !stats.contains("{edited}"));
            let condition = crate::i18n::message_for_locale(
                "vanilla.when_value",
                &[
                    ("flag", "USER_{value}".into()),
                    ("op", ">=".into()),
                    ("value", "7".into()),
                ],
                locale,
            );
            assert!(
                condition.contains("USER_{value}")
                    && condition.contains(">=")
                    && condition.contains('7')
            );
            let located = crate::i18n::message_for_locale("vanilla.located_line", &[], locale);
            assert!(!located.is_empty() && located != "vanilla.located_line");
        }
    }

    #[test]
    fn refreshing_navigation_reuses_routes_for_the_same_game_version() {
        let timeline = Timeline {
            schema: 2,
            game_dir: PathBuf::from("game-a"),
            game_version: "1".into(),
            missions: vec![],
        };
        let mut panel = Panel {
            timeline: Some(timeline.clone()),
            routes: Some(ScriptRoutes { scripts: vec![] }),
            routes_attempted: true,
            ..Default::default()
        };
        panel.update_timeline(Some(timeline.clone()));
        assert!(panel.routes.is_some());
        assert!(panel.graph.is_some());
        assert!(panel.routes_attempted);

        let mut updated = timeline;
        updated.game_version = "2".into();
        panel.update_timeline(Some(updated));
        assert!(panel.routes.is_none());
        assert!(panel.graph.is_none());
        assert!(!panel.routes_attempted);
    }

    #[test]
    fn selecting_another_chapter_clears_previous_search_and_read_error() {
        let mut panel = Panel::with_source("OLD", "say(\"旧章\")");
        panel.filter = "旧章的筛选".into();
        panel.error = Some("旧章读取失败".into());
        panel.selected = 17;
        panel.navigation_status = Some("已定位旧章".into());
        panel.attempted.insert("new".into());

        panel.activate_target("NEW");

        assert_eq!(panel.active_target, "new");
        assert!(panel.filter.is_empty());
        assert!(panel.error.is_none());
        assert!(panel.navigation_status.is_none());
        assert_eq!(panel.selected, 0);
        assert!(!panel.attempted.contains("new"));
        assert!(panel.sources.contains_key("old"));
    }

    #[test]
    fn a_previous_chapter_read_error_does_not_block_the_new_chapter() {
        let mut panel = Panel::default();
        panel.activate_target("new");
        let (sender, receiver) = mpsc::channel();
        panel.job = Some(receiver);
        panel.job_target = Some("old".into());
        sender.send(Err("旧章读取失败".into())).unwrap();

        panel.poll();

        assert!(panel.job.is_none());
        assert!(panel.job_target.is_none());
        assert!(panel.error.is_none());
    }

    #[test]
    fn chapter_search_uses_the_panel_width_and_case_insensitive_source() {
        for width in [400.0, 760.0] {
            let mut panel = Panel::with_source("DEMO", "say(\"第一句\")\nsay(\"第二句\")");
            panel.navigation_loaded = true;
            let mut story = vanilla_patch::new_story("main", "demo").unwrap();
            let catalog = Catalog::new();
            let context = egui::Context::default();
            context.enable_accesskit();
            let output = context.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 1200.0),
                    )),
                    ..Default::default()
                },
                |context| {
                    egui::CentralPanel::default().show(context, |ui| {
                        panel.show(ui, &mut story, &catalog, PathBuf::new(), &BTreeSet::new());
                    });
                },
            );
            let nodes = output.platform_output.accesskit_update.unwrap().nodes;
            assert!(nodes
                .iter()
                .any(|(_, node)| node.label() == Some("修改这处原文")));
            let search = nodes
                .iter()
                .find(|(_, node)| node.role() == egui::accesskit::Role::TextInput)
                .unwrap();
            let bounds = search.1.bounds().unwrap();
            assert!(bounds.x1 - bounds.x0 > f64::from(width - 40.0));

            panel.timeline_tab = true;
            let output = context.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 1200.0),
                    )),
                    ..Default::default()
                },
                |context| {
                    egui::CentralPanel::default().show(context, |ui| panel.navigation(ui));
                },
            );
            let nodes = output.platform_output.accesskit_update.unwrap().nodes;
            let search = nodes
                .iter()
                .find(|(_, node)| node.role() == egui::accesskit::Role::TextInput)
                .unwrap();
            let bounds = search.1.bounds().unwrap();
            assert!(bounds.x1 - bounds.x0 > f64::from(width - 70.0));
        }
    }

    #[test]
    fn refreshing_a_chapter_hides_cached_source_editing_until_the_result_arrives() {
        let mut panel = Panel::with_source("DEMO", "say(\"旧读取结果\")");
        panel.navigation_loaded = true;
        let (_sender, receiver) = mpsc::channel();
        panel.job = Some(receiver);
        panel.job_target = Some("DEMO".into());
        let mut story = vanilla_patch::new_story("main", "DEMO").unwrap();
        let catalog = Catalog::new();
        let context = egui::Context::default();
        context.enable_accesskit();
        let output = context.run(egui::RawInput::default(), |context| {
            egui::CentralPanel::default().show(context, |ui| {
                panel.show(ui, &mut story, &catalog, PathBuf::new(), &BTreeSet::new());
            });
        });
        let nodes = output.platform_output.accesskit_update.unwrap().nodes;
        assert!(!nodes
            .iter()
            .any(|(_, node)| node.label() == Some("导入整章到步骤编辑器")));
        assert!(!nodes
            .iter()
            .any(|(_, node)| node.label() == Some("修改这处原文")));
    }

    #[test]
    fn selecting_a_chapter_in_the_dropdown_shows_its_dialogue() {
        let mut panel = Panel::with_source("OLD", "say(\"旧章\")");
        panel.sources.insert(
            "new".into(),
            Source {
                text: "say(\"新章\")".into(),
                sites: vanilla_patch::text_sites("say(\"新章\")"),
                menus: Default::default(),
                translations: BTreeMap::new(),
            },
        );
        panel.chapters = vec!["OLD".into(), "NEW".into()];
        panel.filter = "旧章".into();
        panel.navigation_loaded = true;
        let mut story = vanilla_patch::new_story("main", "OLD").unwrap();
        let catalog = Catalog::new();
        let context = egui::Context::default();
        context.enable_accesskit();
        let draw = |panel: &mut Panel, story: &mut Value, events| {
            context.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(760.0, 1200.0),
                    )),
                    events,
                    ..Default::default()
                },
                |context| {
                    egui::CentralPanel::default().show(context, |ui| {
                        panel.show(ui, story, &catalog, PathBuf::new(), &BTreeSet::new());
                    });
                },
            )
        };
        let click = |output: &egui::FullOutput, role, text: &str| {
            let target = output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .find(|(_, node)| {
                    node.role() == role
                        && (node.label() == Some(text) || node.value() == Some(text))
                })
                .unwrap()
                .0;
            vec![egui::Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::Click,
                    target,
                    data: None,
                },
            )]
        };
        let output = draw(&mut panel, &mut story, vec![]);
        let output = draw(
            &mut panel,
            &mut story,
            click(&output, egui::accesskit::Role::ComboBox, "OLD"),
        );
        let output = draw(
            &mut panel,
            &mut story,
            click(&output, egui::accesskit::Role::Button, "NEW"),
        );
        assert_eq!(story["vanilla_patch"]["target"], "NEW");
        assert!(panel.filter.is_empty());
        assert!(output
            .platform_output
            .accesskit_update
            .unwrap()
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("对白 新章")));
    }
}
