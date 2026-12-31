//! Editor state, initialization and frame composition. See workspace/ for each workflow.
pub(crate) mod address;
mod appearance;
mod authoring_lab;
pub(crate) mod debug_lab;
pub(crate) mod developer;
pub(crate) mod media_lab;
pub(crate) use appearance::cli as appearance_cli;
mod assets;
mod background_save;
mod chapter_navigation;
mod chapter_split;
mod checkpoint_range;
mod checkpoints;
mod clipboard;
mod clipboard_assets;
mod compression;
mod cues;
mod desk;
mod development_library;
mod dialogs;
mod dialogue_tools;
mod echo;
mod editor_shortcuts;
mod extraction;
mod file_drop;
mod flow_edit;
mod font_conversion;
mod history;
mod inventory;
mod legacy_browser;
mod live_compile;
mod migration;
mod native_library;
mod navigation;
mod original_content;
mod original_context;
mod preview_panel;
mod preview_routes;
mod project_actions;
mod project_io;
mod properties;
mod chapter_jump;
mod quick_tools;
mod recordings;
mod recovery;
mod review;
mod revision;
mod routes;
mod screenplay;
mod segment_insertion;
mod settings;
mod stages;
mod step_deletion;
mod steps;
mod tabs;
mod text_edit;
mod text_mod;
mod timeline_audio;
mod tools;
mod usability;
mod video_export;
mod video_review;

use crate::i18n::tr;
use crate::tools_panel::ToolPage;
use crate::{
    authoring,
    forms::{value_editor, Catalog},
    preview::{self, Preview},
};
use anyhow::Context;
use eframe::egui::{self, Color32, RichText, Vec2};
pub(crate) use history::StorySnapshot;
use lom_core::project::Project;
use project_io::{compile_with_assets, open_project, template_project};
use recovery::recovery_owner_active;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
pub(crate) use text_edit::retarget;
use text_edit::{
    chapter_group, rename_story_refs, rename_translations, replace_prose, set_chapter_group, short,
    story_reference_count, valid_id,
};

use crate::shell::{self, style, surface_for as surface};
#[derive(Clone, PartialEq)]
struct Snapshot {
    manifest: Value,
    scenario: Option<Value>,
    stories: BTreeMap<String, std::sync::Arc<history::StorySnapshot>>,
    paths: BTreeMap<String, PathBuf>,
    assets: std::sync::Arc<lom_core::project::Assets>,
}
#[derive(Clone)]
enum Pending {
    New,
    NewAddon,
    NewVanillaPatch,
    OpenVanillaRoutes,
    OpenVanillaBookmark(lom_core::story_bookmarks::Bookmark),
    Template(String),
    FromText(Box<Project>),
    Recover(PathBuf),
    OpenCheckpoint(PathBuf),
    Open(PathBuf),
    EditorUpdate,
    InstallEditorUpdate,
    CloseTab,
    Quit,
}
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
enum Center {
    Node,
    Chapter,
    Initial,
    Manifest,
    Events,
    Tasks,
    Localization,
    Assets,
    Tools,
    Advanced,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    Story,
    Materials,
    Game,
    Release,
}
#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
enum View {
    Stage,
    Portraits,
    Graph,
    Lua,
    Checks,
    Statistics,
}
#[derive(Clone)]
enum ChapterAction {
    New,
    Duplicate(Value),
    NewGroup,
    RenameGroup(String),
}
struct ChapterDialog {
    action: ChapterAction,
    name: String,
    error: Option<String>,
    focus_name: bool,
}
struct DeleteChapterDialog {
    chapter: String,
    replacement: String,
    error: Option<String>,
}
#[derive(Clone)]
enum RenameTarget {
    Node { story: String, node: String },
    Chapter(String),
}
struct RenameDialog {
    target: RenameTarget,
    value: String,
    error: Option<String>,
    focus_name: bool,
}
struct AssetImportDialog {
    extends: String,
    kind: usize,
    name: String,
    paths: Vec<PathBuf>,
    error: Option<String>,
}
impl AssetImportDialog {
    fn select_files(&mut self, paths: Vec<PathBuf>) {
        if self.paths.is_empty() || ![1, 8].contains(&self.kind) {
            self.name = paths
                .first()
                .and_then(|path| path.file_stem())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
        }
        if [1, 8].contains(&self.kind) {
            for path in paths {
                if !self.paths.contains(&path) {
                    self.paths.push(path);
                }
            }
        } else {
            self.paths = paths;
        }
        self.error = None;
    }
}
struct StepDrag {
    chapter: String,
    indices: Vec<usize>,
}

fn step_edge_scroll(rect: egui::Rect, pointer: egui::Pos2) -> f32 {
    if !rect.contains(pointer) {
        return 0.0;
    }
    let edge = 48.0_f32.min(rect.height() / 3.0);
    if edge <= 0.0 {
        return 0.0;
    }
    if pointer.y < rect.top() + edge {
        -600.0 * (1.0 - (pointer.y - rect.top()) / edge)
    } else if pointer.y > rect.bottom() - edge {
        600.0 * (1.0 - (rect.bottom() - pointer.y) / edge)
    } else {
        0.0
    }
}

struct App {
    authoring_lab: authoring_lab::AuthoringLab,
    debug_lab: debug_lab::DebugLab,
    media_lab: media_lab::MediaLab,
    developer: developer::Developer,
    project: Project,
    catalog: Catalog,
    preview: Preview,
    current: String,
    selected: usize,
    multiselect: BTreeSet<usize>,
    selection_anchor: Option<(String, usize)>,
    center: Center,
    scenario_selection: crate::scenario_panel::Selection,
    view: View,
    compact_preview: bool,
    search: String,
    replace: String,
    status: String,
    error: Option<String>,
    original_picker: Option<(String, bool)>,
    log_panel: crate::editor_log::Panel,
    feedback_dialog: Option<crate::feedback::Dialog>,
    text_mod: text_mod::Dialog,
    undo: Vec<history::Entry>,
    redo: Vec<history::Entry>,
    last: Snapshot,
    saved: Snapshot,
    document_dirty: bool,
    document_revision: u64,
    graph_layout_revision: u64,
    live_branch_labels: Option<(String, u64)>,
    chapter_view: Option<(u64, std::sync::Arc<history::ChapterView>)>,
    step_search: Option<history::StepSearch>,
    reading: screenplay::Reading,
    statistics: Option<(u64, Value)>,
    background_save: background_save::State,
    pending_history: Option<history::Entry>,
    last_edit: Instant,
    clipboard: Vec<Value>,
    transfer: Option<clipboard_assets::Transfer>,
    transfer_error: Option<String>,
    inventory: inventory::Panel,
    revision_tools: revision::Tools,
    desk: Option<desk::Window>,
    references: desk::References,
    review: review::History,
    link_draft: Option<flow_edit::Draft>,
    split: Option<chapter_split::Plan>,
    routes: Option<routes::Dialog>,
    file_drop: Option<file_drop::Dialog>,
    recordings: Option<recordings::Dialog>,
    stages: Option<stages::Dialog>,
    node_paste_requested: bool,
    managed_tab: bool,
    tab_action: Option<Pending>,
    pending: Option<Pending>,
    project_choice: Option<project_io::ProjectChoice>,
    allow_close: bool,
    asset_dirty: bool,
    lua: String,
    vanilla: crate::vanilla_panel::Panel,
    migration: Option<migration::Dialog>,
    extraction: Option<extraction::Dialog>,
    original_context: original_context::Views,
    compose: Option<original_context::Compose>,
    flag_reference: crate::vanilla_panel::FlagReference,
    diagnostics: Vec<lom_core::release::PreflightIssue>,
    preflight_tracked: bool,
    problems_open: bool,
    usability: usability::Preferences,
    compression: Option<compression::Dialog>,
    error_issues: Vec<lom_core::release::PreflightIssue>,
    needs_compile: bool,
    live_compile: Option<live_compile::Task>,
    live_cache: live_compile::Cache,
    chapter_dialog: Option<ChapterDialog>,
    delete_chapter_dialog: Option<DeleteChapterDialog>,
    step_delete_dialog: Option<step_deletion::StepDeletion>,
    rename_dialog: Option<RenameDialog>,
    source_browser: Option<legacy_browser::Browser>,
    settings_open: bool,
    settings_page: usize,
    theme: shell::Theme,
    check_updates_on_startup: bool,
    auto_save_project: bool,
    auto_save_seconds: u64,
    auto_save_checkpoints: usize,
    last_auto_save: Instant,
    checkpoint_base: PathBuf,
    checkpoint_range: Option<checkpoint_range::Dialog>,
    checkpoint_entries: Option<Result<Vec<checkpoints::Entry>, String>>,
    settings_error: Option<String>,
    settings_comma_down: bool,
    dialog_ime: bool,
    recovery_dir: PathBuf,
    recovery_paths: BTreeMap<String, PathBuf>,
    recovery_assets: lom_core::project::Assets,
    recovery_candidates: Vec<PathBuf>,
    last_recovery: Instant,
    templates: Value,
    locale: String,
    auto: bool,
    preview_waiting_branch: bool,
    route_picker_open: bool,
    last_step: Instant,
    preview_elapsed: Option<f64>,
    preview_location: (String, usize),
    tools_report: Value,
    screenshot: Option<PathBuf>,
    frame: usize,
    asset_selection: String,
    asset_rows: assets::AssetRows,
    development_panel: development_library::Panel,
    asset_import_dialog: Option<AssetImportDialog>,
    video_dialog: Option<video_export::Dialog>,
    movie: video_review::Review,
    font_conversion_dialog: Option<font_conversion::Dialog>,
    image_import_target: Option<(String, String)>,
    shell: shell::Shell,
    scroll_selection: (String, usize),
    bulk_key: String,
    bulk_draft: Value,
    template_name: String,
    pending_template: Option<(Vec<Value>, Vec<String>)>,
    section_parent: usize,
    recent: Vec<PathBuf>,
    node_search: String,
    steps_panel_open: bool,
    tools_panel: crate::tools_panel::ToolsPanel,
    advanced: crate::advanced::Advanced,
    content_panel: crate::content_panel::ContentPanel,
    audio: crate::audio::Player,
    gallery: crate::forms::gallery::Gallery,
    preview_audio: crate::preview_audio::Timeline,
    preview_sound: bool,
    preview_pace: preview::dialogue::Pace,
    trial_line: Option<Value>,
    preview_buffering: Option<f64>,
    updater: crate::editor_update::Updater,
}
#[cfg(test)]
fn user_root() -> PathBuf {
    crate::test_profile()
}

#[cfg(not(test))]
fn user_root() -> PathBuf {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata).join("lom_modkit");
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support/lom_modkit")
    } else {
        home.join(".local/share/lom_modkit")
    }
}

fn saved_preview_path(
    preferences: &Value,
    legacy_settings: &Path,
) -> anyhow::Result<Option<PathBuf>> {
    let path = if let Some(value) = preferences.get("preview_library_dir") {
        value.as_str().map(PathBuf::from)
    } else if legacy_settings.try_exists().with_context(|| {
        format!(
            "无法载入上次选择的预览素材库设置：{}",
            legacy_settings.display()
        )
    })? {
        // A new preferences file may contain only language or window settings.
        // Its existence must not hide the library selected in older settings.
        let legacy = lom_core::load_json(legacy_settings).with_context(|| {
            format!(
                "无法载入上次选择的预览素材库设置：{}",
                legacy_settings.display()
            )
        })?;
        legacy["preview_library_dir"].as_str().map(PathBuf::from)
    } else {
        None
    };
    Ok(path)
}

fn restore_saved_preview_library(
    preview: &mut Preview,
    preferences: &Value,
    legacy_settings: &Path,
) -> anyhow::Result<()> {
    if let Some(path) = saved_preview_path(preferences, legacy_settings)? {
        preview
            .set_library(&path)
            .with_context(|| format!("无法载入上次选择的预览素材库：{}", path.display()))?;
    }
    Ok(())
}

fn dialog_actions(ui: &mut egui::Ui, primary: &str, enabled: bool) -> (bool, bool) {
    ui.add_space(16.0);
    let primary_text = if ui.visuals().dark_mode {
        Color32::from_rgb(20, 26, 34)
    } else {
        Color32::WHITE
    };
    shell::dialog_buttons(ui, |ui| {
        let submit = ui
            .add_enabled(
                enabled,
                egui::Button::new(RichText::new(tr(primary)).color(primary_text))
                    .fill(shell::accent_for(ui.ctx()))
                    .min_size(Vec2::new(80.0, 30.0)),
            )
            .clicked();
        let cancel = ui
            .add_sized([80.0, 30.0], egui::Button::new(tr("取消")))
            .clicked();
        (submit, cancel)
    })
}
fn snapshot(p: &Project) -> Snapshot {
    Snapshot {
        manifest: p.manifest.clone(),
        scenario: p.scenario.clone(),
        stories: p
            .stories
            .iter()
            .map(|(id, story)| {
                (
                    id.clone(),
                    std::sync::Arc::new(history::StorySnapshot::capture(story, None)),
                )
            })
            .collect(),
        paths: p.paths.clone(),
        assets: std::sync::Arc::new(p.assets.clone()),
    }
}
fn repository() -> PathBuf {
    std::env::var_os("LOM_MODKIT_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| user_root().join("rust"))
}

pub fn run() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let update_job = std::env::var_os("LOM_EDITOR_UPDATE_JOB").map(PathBuf::from);
    let updated = update_job.is_some();
    // The installer passes this only to its restarted editor, including older installers.
    std::env::remove_var("LOM_EDITOR_UPDATE_JOB");
    #[cfg(windows)]
    if let Some(job) = update_job {
        if let Err(error) = lom_core::editor_update::finish_job(&job) {
            eprintln!("更新已完成，临时安装文件清理失败：{error:#}");
        }
    }
    if args.first().map(String::as_str) == Some("--smoke-preview") {
        let path = args.get(1).map(PathBuf::from).unwrap_or_else(|| {
            eprintln!("用法：lom-editor --smoke-preview <项目目录/JSON/lommod>");
            crate::editor_log::exit(2);
        });
        match smoke(&path) {
            Ok(v) => {
                println!("{}", v);
                return Ok(());
            }
            Err(e) => {
                eprintln!("{e:#}");
                crate::editor_log::exit(1);
            }
        }
    }
    let mut renderer = eframe::Renderer::Glow;
    let mut open = None;
    let mut screenshot = None;
    let mut screenshot_panel = None;
    let mut screenshot_routes = Vec::new();
    let mut screenshot_theme = None;
    let mut screenshot_video = None;
    let mut initial_chapter = None;
    let mut initial_node = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--renderer" => {
                i += 1;
                let Some(value) = args.get(i).and_then(|v| v.parse::<eframe::Renderer>().ok())
                else {
                    eprintln!("--renderer 需要 glow 或 wgpu");
                    crate::editor_log::exit(2);
                };
                renderer = value;
            }
            "--screenshot" => {
                i += 1;
                screenshot = args.get(i).map(PathBuf::from);
            }
            "--screenshot-route" => {
                i += 1;
                let Some((from, to)) = args.get(i).and_then(|arg| arg.split_once('=')) else {
                    eprintln!("--screenshot-route 需要 分支ID=目标ID");
                    crate::editor_log::exit(2);
                };
                screenshot_routes.push((from.to_owned(), to.to_owned()));
            }
            "--screenshot-video" => {
                i += 1;
                screenshot_video = args.get(i).map(PathBuf::from);
            }
            "--screenshot-theme" => {
                i += 1;
                screenshot_theme = shell::Theme::ALL
                    .into_iter()
                    .find(|theme| args.get(i).is_some_and(|id| id == theme.id()));
                if screenshot_theme.is_none() {
                    eprintln!("--screenshot-theme 需要有效主题 ID");
                    crate::editor_log::exit(2);
                }
            }
            "--screenshot-panel" => {
                i += 1;
                let panel = args.get(i).map(String::as_str).unwrap_or("");
                if !desk::known(panel)
                    && !panel
                        .strip_prefix("dev-media-")
                        .is_some_and(|s| s.parse::<usize>().is_ok_and(|n| n < 8))
                    && !matches!(
                        panel,
                        "preview-route"
                            | "graph"
                            | "settings"
                            | "appearance"
                            | "stickers"
                            | "defaults"
                            | "content"
                            | "commands"
                            | "problems"
                            | "tabs"
                            | "video"
                            | "development"
                            | "development-levels"
                            | "development-requirements"
                            | "development-csharp"
                            | "support"
                            | "item"
                            | "dev-authoring"
                            | "dev-debug"
                            | "dev-media"
                            | "dev-tests"
                            | "dev-project"
                            | "dev-tools"
                            | "dev-plan"
                            | "dev-repro"
                            | "dev-session"
                            | "dev-tasks"
                            | "dev-authoring-branch"
                            | "dev-authoring-dialogue"
                            | "dev-authoring-library"
                            | "dev-authoring-batch"
                            | "dev-authoring-impact"
                            | "dev-authoring-cast"
                            | "dev-authoring-outline"
                            | "dev-authoring-split"
                            | "dev-debug-stops"
                            | "dev-debug-watch"
                            | "dev-debug-presets"
                            | "dev-debug-changes"
                            | "dev-debug-output"
                            | "dev-debug-picks"
                            | "dev-debug-time"
                            | "dev-debug-extensions"
                            | "dev-debug-callbacks"
                            | "audio"
                            | "game"
                            | "mod-library"
                            | "native-library"
                            | "native-entry"
                            | "compression"
                            | "scene-picker"
                            | "text-mod"
                            | "text-mod-novel"
                    )
                {
                    eprintln!(
                        "--screenshot-panel 需要 preview-route/graph/settings/appearance/stickers/defaults/content/item/dev-authoring/dev-debug/dev-media/dev-tests/dev-plan/dev-repro/dev-project/dev-tools/dev-tasks/dev-session/commands/problems/tabs/video/development/development-levels/development-requirements/development-csharp/support/audio/game/mod-library/native-library/native-entry/compression/scene-picker/text-mod/text-mod-novel"
                    );
                    crate::editor_log::exit(2);
                }
                screenshot_panel = Some(panel.to_owned());
            }
            "--chapter" => {
                i += 1;
                initial_chapter = args.get(i).cloned();
            }
            "--node" => {
                i += 1;
                initial_node = args.get(i).cloned();
            }
            s if !s.starts_with('-') => open = Some(PathBuf::from(s)),
            _ => {}
        }
        i += 1;
    }
    let icon =
        image::load_from_memory(include_bytes!("../../../editor/assets/lom_editor_icon.png"))
            .ok()
            .map(|i| {
                let i = i.into_rgba8();
                egui::IconData {
                    width: i.width(),
                    height: i.height(),
                    rgba: i.into_raw(),
                }
            });
    let mut viewport = shell::viewport();
    let wide_capture = screenshot.is_some() && args.iter().any(|arg| arg == "--wide-capture");
    if screenshot.is_some() {
        viewport = viewport.with_active(false);
        if args.iter().any(|arg| arg == "--narrow-capture") {
            viewport = viewport.with_inner_size([720., 840.]).with_clamp_size_to_monitor_size(false);
        } else if wide_capture {
            viewport = viewport
                .with_inner_size([1660., 980.])
                .with_clamp_size_to_monitor_size(false);
        }
    }
    if let Some(icon) = icon {
        viewport = viewport.with_icon(icon);
    }
    eframe::run_native(
        "活侠传剧情编辑器 · Rust",
        eframe::NativeOptions {
            renderer,
            viewport,
            ..Default::default()
        },
        Box::new(move |cc| {
            let backend = match &cc.wgpu_render_state {
                Some(state) => match state.adapter.get_info().backend {
                    wgpu::Backend::Dx12 => "wgpu-dx12",
                    wgpu::Backend::Metal => "wgpu-metal",
                    wgpu::Backend::Vulkan => "wgpu-vulkan",
                    _ => "wgpu",
                },
                None if cc.gl.is_some() => "glow",
                None => "unknown",
            };
            crate::editor_log::operation!("renderer.ready", backend = backend);
            let mut app = App::new(cc, open, screenshot);
            if wide_capture {
                app.usability.widths = [shell::NAVIGATION_WIDTH, 672.];
            }
            if let Some(chapter) = initial_chapter.filter(|id| app.project.stories.contains_key(id))
            {
                app.current = chapter;
                app.selected = 0;
            }
            if let Some(node) = initial_node {
                if let Some(index) = app.story()["nodes"]
                    .as_array()
                    .and_then(|nodes| nodes.iter().position(|n| n["id"] == node))
                {
                    app.selected = index;
                }
            }
            if app.screenshot.is_some() {
                for (from, to) in screenshot_routes {
                    let story = &app.project.stories[&app.current];
                    app.preview.choose_route(story, app.document_revision, &from, Some(&to));
                    if app.preview.sync_routes(story, app.document_revision).choices().get(&from) != Some(&to) {
                        eprintln!("找不到可预览的分支连线 {from} → {to}");
                        crate::editor_log::exit(2);
                    }
                }
                if let Some(theme) = screenshot_theme {
                    app.theme = theme;
                    shell::apply_theme(&cc.egui_ctx, theme);
                }
                if let Some(path) = screenshot_video {
                    app.movie.load(&cc.egui_ctx, path);
                }
                match screenshot_panel.as_deref() {
                    Some(page) if desk::known(page) => app.open_desk(page),
                    Some("preview-route") => app.route_picker_open = true,
                    Some("graph") => app.view = View::Graph,
                    Some("compression") => app.compression = Some(compression::Dialog::default()),
                    Some("settings") => app.settings_open = true,
                    Some("text-mod") => app.text_mod.example(),
                    Some("text-mod-novel") => app.text_mod.novel(),
                    Some("defaults") => crate::forms::request_default_parameters(&cc.egui_ctx),
                    Some("content") => app.open_global_search(&cc.egui_ctx),
                    Some("game") => app.open_tool_page(ToolPage::Game),
                    Some("mod-library")=>{app.open_tool_page(ToolPage::Game);app.tools_panel.show_mod_library();}
                    Some(panel @ ("development"|"development-levels"|"development-requirements"|"development-csharp")) => {
                        app.development_panel.section = match panel {
                            "development-levels" => 1, "development-requirements" => 2, "development-csharp" => 3, _ => 0
                        };
                        app.center = Center::Assets;
                        app.development_panel.open = true;
                    }
                    Some(panel) if panel.starts_with("dev-") => app.dev_capture(panel),
                    Some(kind @ ("support" | "audio" | "item")) => {
                        app.center = Center::Assets;
                        let prefix = format!("assets/user/{kind}/");
                        if let Some(path) = app.project.assets.keys().find(|path|
                            path.starts_with(&prefix) && path.ends_with("/content.json")) {
                            app.asset_selection = path.clone();
                        }
                    }
                    Some("commands") => app.open_command_palette(&cc.egui_ctx),
                    Some("native-library") => {
                        app.steps_panel_open = true;
                        app.open_native_library(&cc.egui_ctx, "");
                    }
                    Some("native-entry") => app.steps_panel_open = true,
                    Some("scene-picker") => cc.egui_ctx.data_mut(|data| {
                        data.insert_temp(egui::Id::new("capture-scene-picker"), true);
                    }),
                    Some("video") => app.video_dialog = Some(Default::default()),
                    Some("problems") => {
                        app.refresh_full_problems();
                        app.problems_open = true;
                    }
                    _ => (),
                }
            }
            if app.screenshot.is_none() {
                app.tools_panel.sync_game_host();
            }
            if updated {
                app.updater.show_completed();
            } else if app.check_updates_on_startup && app.screenshot.is_none() {
                app.updater.check_on_startup(&cc.egui_ctx);
            }
            let capture = app.screenshot.is_some();
            let mut workspace = tabs::Workspace::new(
                &cc.egui_ctx,
                app,
                screenshot_panel.as_deref() == Some("tabs"),
            );
            workspace.load_appearance(&cc.egui_ctx, !capture || screenshot_theme.is_none(),
                capture.then_some(screenshot_panel.as_deref()).flatten());
            crate::editor_log::operation!("workspace.ready");
            Ok(Box::new(workspace))
        }),
    )
}
fn smoke(path: &Path) -> anyhow::Result<Value> {
    let p = Project::open_for_editing(path)?;
    let catalog = Catalog::new();
    let mut nodes = 0;
    let mut previews = 0;
    let resources = lom_core::validate::catalog_view(&p.assets)?;
    for (id, story) in &p.stories {
        lom_core::validate::validate_story_with_catalog(story, &resources)?;
        let lua = compile_with_assets(&p, story)?;
        anyhow::ensure!(!lua.is_empty(), "空 Lua: {id}");
        for (node, state) in preview::simulated_steps(story) {
            nodes += 1;
            anyhow::ensure!(
                catalog.schema["NODE_SCHEMAS"][node["type"].as_str().unwrap_or("")].is_object(),
                "节点表单缺失"
            );
            anyhow::ensure!(state["actors"].is_object(), "预览状态失败");
            previews += 1;
        }
    }
    Ok(
        json!({"ok":true,"runtime":"native-rust","chapters":p.stories.len(),"nodes":nodes,"preview_states":previews,"simulated_states":previews,
            "checks":{"compilation_passed":true,"node_forms_checked":true,"state_shapes_checked":true,"route_execution_tested":false},
            "rendering_performed":false,"rendered_images":0,"visual_review_performed":false,
            "assessment":crate::preview_report::assessment(&p,&json!({}),Path::new("."))?,
            "schema_node_types":catalog.schema["NODE_SCHEMAS"].as_object().unwrap().len(),"game_tested":false}),
    )
}
impl App {
    fn new(
        cc: &eframe::CreationContext<'_>,
        open: Option<PathBuf>,
        screenshot: Option<PathBuf>,
    ) -> Self {
        Self::from_context(&cc.egui_ctx, open, screenshot)
    }

    fn from_context(
        ctx: &egui::Context,
        open: Option<PathBuf>,
        screenshot: Option<PathBuf>,
    ) -> Self {
        Self::from_context_with_preview(ctx, open, screenshot, None)
    }

    fn from_context_with_preview(
        ctx: &egui::Context,
        open: Option<PathBuf>,
        screenshot: Option<PathBuf>,
        preview: Option<Preview>,
    ) -> Self {
        style(ctx);
        let mut p = Project::new_scenario("sandbox");
        let mut error = None;
        let mut project_choice = None;
        let mut source_browser = None;
        if let Some(path) = open {
            match project_io::project_sources(&path).and_then(|candidates| {
                if candidates.len() == 1 {
                    let source = &candidates[0];
                    if legacy_browser::zip(source) {
                        source_browser = Some(legacy_browser::Browser::open(source, ctx)?);
                    } else {
                        match Project::open_for_editing(source) {
                            Ok(project) => p = project,
                            Err(e) if legacy_browser::directory(source) => {
                                source_browser = Some(
                                    legacy_browser::Browser::open(source, ctx).map_err(|_| e)?,
                                )
                            }
                            Err(e) => return Err(e),
                        }
                    }
                } else {
                    project_choice = Some(project_io::ProjectChoice {
                        directory: path.clone(),
                        candidates,
                        selected: 0,
                    });
                }
                Ok(())
            }) {
                Ok(()) => {}
                Err(e) => error = Some(format!("无法打开 {}\n{e:#}", path.display())),
            }
        }
        let current = p.manifest["entry"]
            .as_str()
            .filter(|id| p.stories.contains_key(*id))
            .map(str::to_owned)
            .unwrap_or_else(|| p.stories.keys().next().cloned().unwrap_or_default());
        let selected = 0;
        let mut catalog = Catalog::new();
        if let Err(e) =
            catalog.configure_parameter_defaults(user_root().join("rust/node-defaults.json"))
        {
            error = Some(crate::error_ui::capture(e));
        }
        catalog.sync_assets(&p.assets);
        catalog.development_library = p.manifest["development_library"].clone();
        catalog.sync_story_titles(&p.stories);
        let snap = snapshot(&p);
        let base = user_root().join("rust/recovery");
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let recovery_dir = base.join(format!("{}-{stamp}", std::process::id()));
        let recovery_candidates = std::fs::read_dir(&base)
            .map(|d| {
                d.filter_map(Result::ok)
                    .map(|e| e.path())
                    .filter(|p| p.join("session.json").is_file() && !recovery_owner_active(p))
                    .collect()
            })
            .unwrap_or_default();
        let prefs = lom_core::load_json(user_root().join("rust/preferences.json"))
            .or_else(|_| lom_core::load_json(user_root().join("settings.json")))
            .unwrap_or(json!({}));
        let theme = shell::Theme::from_id(prefs["ui_theme"].as_str().unwrap_or("mist"));
        shell::apply_theme(ctx, theme);
        if let Some(locale) = prefs["ui_locale"]
            .as_str()
            .or_else(|| prefs["language"].as_str())
        {
            crate::i18n::set_locale(locale);
        }
        let legacy_settings = user_root().join("settings.json");
        let mut library_error = None;
        let mut preview = match preview {
            // Restored tabs share the completed index or the same pending read.
            Some(preview) => preview,
            None if screenshot.is_none() => {
                let path = saved_preview_path(&prefs, &legacy_settings).unwrap_or_else(|e| {
                    library_error = Some(e);
                    None
                });
                Preview::interactive(ctx, path)
            }
            None => {
                let mut preview = Preview::new(&repository());
                library_error =
                    restore_saved_preview_library(&mut preview, &prefs, &legacy_settings).err();
                preview
            }
        };
        if let Some(preview_error) = library_error {
            let message = crate::error_ui::capture(preview_error);
            error = Some(match error {
                Some(previous) => format!("{previous}\n\n{message}"),
                None => message,
            });
        }
        preview.resolution = preview::resolution::from_preferences(&prefs);
        preview.read_size = preview::resolution::read_size(&prefs);
        preview.legacy_character_rotation = prefs["legacy_character_rotation"]
            .as_bool()
            .unwrap_or(false);
        let templates =
            lom_core::load_json(user_root().join("rust/node-templates.json")).unwrap_or(json!({}));
        quick_tools::configure_shortcuts(
            ctx,
            &prefs,
            (!cfg!(test)).then(|| user_root().join("rust/preferences.json")),
        );
        let mut usability = usability::Preferences::load(&prefs);
        if theme.is_studio() && prefs["workspace_widths"].is_null() {
            if let Some(rect) = ctx.input(|i| i.viewport().inner_rect) {
                usability.widths[1] = (rect.width() * 0.405).clamp(shell::PREVIEW_WIDTH, 900.);
            }
        }
        let mut app = Self {
            project: p,
            catalog,
            preview,
            current,
            selected,
            multiselect: BTreeSet::new(),
            selection_anchor: None,
            center: Center::Node,
            scenario_selection: Default::default(),
            view: View::Stage,
            compact_preview: false,
            search: String::new(),
            replace: String::new(),
            status: String::new(),
            error,
            original_picker: None,
            log_panel: Default::default(),
            feedback_dialog: None,
            text_mod: Default::default(),
            undo: vec![],
            redo: vec![],
            last: snap.clone(),
            saved: snap,
            document_dirty: false,
            document_revision: 0,
            graph_layout_revision: 0,
            live_branch_labels: None,
            chapter_view: None,
            step_search: None,
            reading: Default::default(),
            statistics: None,
            background_save: Default::default(),
            pending_history: None,
            last_edit: Instant::now(),
            clipboard: vec![],
            transfer: None,
            transfer_error: None,
            inventory: Default::default(),
            revision_tools: Default::default(),
            desk: None,
            references: Default::default(),
            review: Default::default(),
            authoring_lab: Default::default(),
            debug_lab: Default::default(),
            media_lab: Default::default(),
            developer: Default::default(),
            link_draft: None,
            split: None,
            routes: None,
            file_drop: None,
            recordings: None,
            stages: None,
            node_paste_requested: false,
            managed_tab: false,
            tab_action: None,
            pending: None,
            project_choice,
            allow_close: false,
            asset_dirty: false,
            lua: String::new(),
            vanilla: Default::default(),
            migration: None,
            extraction: None,
            original_context: Default::default(),
            compose: None,
            flag_reference: Default::default(),
            diagnostics: vec![],
            preflight_tracked: false,
            problems_open: false,
            usability,
            compression: None,
            error_issues: vec![],
            needs_compile: true,
            live_compile: None,
            live_cache: Default::default(),
            chapter_dialog: None,
            delete_chapter_dialog: None,
            step_delete_dialog: None,
            rename_dialog: None,
            source_browser,
            settings_open: false,
            settings_page: 0,
            theme,
            check_updates_on_startup: prefs["check_updates_on_startup"].as_bool().unwrap_or(true),
            auto_save_project: prefs["auto_save_project"].as_bool().unwrap_or(true),
            auto_save_seconds: prefs["auto_save_seconds"]
                .as_u64()
                .filter(|seconds| [30, 60, 300, 600].contains(seconds))
                .unwrap_or(300),
            auto_save_checkpoints: prefs["auto_save_checkpoints"]
                .as_u64()
                .and_then(|count| usize::try_from(count).ok())
                .filter(|count| *count <= checkpoints::MAX_COUNT)
                .unwrap_or(0),
            last_auto_save: Instant::now(),
            checkpoint_base: user_root().join("rust/checkpoints"),
            checkpoint_entries: None,
            checkpoint_range: None,
            settings_error: None,
            settings_comma_down: false,
            dialog_ime: false,
            recovery_dir,
            recovery_paths: BTreeMap::new(),
            recovery_assets: lom_core::project::Assets::new(),
            recovery_candidates,
            last_recovery: Instant::now(),
            templates,
            locale: "cht".into(),
            auto: false,
            preview_waiting_branch: false,
            route_picker_open: false,
            last_step: Instant::now(),
            preview_elapsed: None,
            preview_location: (String::new(), usize::MAX),
            tools_report: json!({}),
            screenshot,
            frame: 0,
            asset_selection: String::new(),
            asset_rows: Default::default(),
            development_panel: Default::default(),
            asset_import_dialog: None,
            video_dialog: None,
            movie: Default::default(),
            font_conversion_dialog: None,
            image_import_target: None,
            shell: shell::Shell::from_preferences(&prefs),
            scroll_selection: (String::new(), usize::MAX),
            bulk_key: String::new(),
            bulk_draft: json!({}),
            template_name: String::new(),
            pending_template: None,
            section_parent: 0,
            recent: lom_core::load_json(user_root().join("rust/recent.json"))
                .ok()
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default(),
            node_search: String::new(),
            steps_panel_open: true,
            tools_panel: crate::tools_panel::ToolsPanel::default(),
            advanced: crate::advanced::Advanced::default(),
            content_panel: Default::default(),
            audio: Default::default(),
            gallery: Default::default(),
            preview_audio: Default::default(),
            preview_sound: cfg!(windows),
            preview_pace: Default::default(),
            trial_line: None,
            preview_buffering: None,
            updater: Default::default(),
        };
        app.repair_legacy_portrait_overrides();
        app
    }
}

impl App {
    fn status_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("status")
            .frame(surface(ctx, false))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if shell::studio::active(ctx) {
                        let (r, _) =
                            ui.allocate_exact_size(Vec2::splat(10.), egui::Sense::hover());
                        let c = if self.dirty() {
                            Color32::from_rgb(191, 128, 44)
                        } else {
                            shell::accent_for(ctx)
                        };
                        ui.painter().circle_filled(r.center(), 4., c);
                    }
                    self.save_indicator(ui);
                    if lom_core::hrs::present(&self.project.manifest) || lom_core::hhg::present(&self.project.manifest) {
                        let flag = egui::Id::new("hrs-native-view");
                        if ui.button(if lom_core::hhg::present(&self.project.manifest) { "4.17 原生指令 · 只读" } else { "HRS 原生指令 · 只读" }).clicked() {
                            ctx.data_mut(|d| d.insert_temp(flag,true));
                        }
                    }
                    self.review_button(ui);
                    if !self.status.is_empty() {
                        ui.separator();
                        ui.add(
                            egui::Label::new(RichText::new(&self.status).small()).truncate(),
                        )
                        .on_hover_text(&self.status);
                    }
                    self.tools_panel.status_ui(ui);
                    ui.separator();
                    if ui
                        .selectable_label(
                            self.problems_open,
                            crate::i18n::message(
                                "usability.problems.title",
                                &[("count", self.diagnostics.len().to_string())],
                            ),
                        )
                        .clicked()
                    {
                        self.problems_open = !self.problems_open;
                    }
                });
            });
    }
}

impl eframe::App for App {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.updater.shutdown();
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        self.theme.clear_color()
    }
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if let Err(message) = self.preview.poll_libraries(ctx) {
            self.error = Some(match self.error.take() {
                Some(previous) => format!("{previous}\n\n{message}"),
                None => message,
            });
        }
        self.log_panel.observe(
            &self.current,
            self.selected,
            self.document_revision,
            &self.search,
        );
        self.log_panel.poll(ctx, &mut self.status, &mut self.error);
        self.shell.apply_layout(ctx);
        self.gallery.begin(ctx);
        self.watch_input_method(ctx);
        if self.updater.poll() {
            self.request(Pending::InstallEditorUpdate, ctx);
        }
        self.tools_panel
            .set_export_directory(self.usability.export_directory.clone());
        self.tools_panel
            .set_preview_library(Some(self.preview.library.clone()));
        self.tools_panel.poll(ctx);
        self.poll_review(ctx);
        self.follow_mark(ctx);
        if self.tools_panel.take_update_check() {
            self.updater.check(ctx);
        }
        if std::mem::take(&mut self.preview.extract_requested) {
            self.tools_panel.start_extraction();
        }
        if let Some(names) = self.preview.effect_extract_requested.take() {
            self.tools_panel.start_effect_capture(Some(names));
        }
        while let Some((path, partial)) = self.tools_panel.take_effect_library() {
            match self
                .preview
                .set_effect_library(&path)
                .and_then(|_| crate::effect_capture::remember(&path))
            {
                Ok(()) => {
                    self.status = tr(if partial {
                        "已载入已完成的特效缓存；本次提取未全部完成。"
                    } else {
                        "原版特效预览已载入"
                    })
                }
                Err(error) => self.tools_panel.present(
                    "载入原版特效预览",
                    json!({"error":crate::error_ui::capture(error)}),
                ),
            }
        }
        if let Some(path) = self.tools_panel.take_preview_library() {
            match self.preview.set_library(&path) {
                Ok(()) => {
                    let preference_path = user_root().join("rust/preferences.json");
                    let result = (|| -> anyhow::Result<()> {
                        let mut prefs = lom_core::load_json(&preference_path).unwrap_or(json!({}));
                        anyhow::ensure!(prefs.is_object(), "偏好设置格式不正确");
                        prefs["preview_library_dir"] = json!(path);
                        lom_core::project::atomic_write(
                            &preference_path,
                            &lom_core::stable_json(&prefs)?,
                        )
                    })();
                    if let Err(error) = result {
                        self.error = Some(format!("素材已载入，但无法记住素材位置：{error:#}"));
                    }
                    self.status = tr("提取完成，预览素材已自动载入");
                }
                Err(error) => self.tools_panel.present(
                    "载入预览素材",
                    json!({"error":crate::error_ui::capture(error)}),
                ),
            }
        }
        self.frame += 1;
        if self.frame == 1 {
            crate::forms::configure_resource_preferences(
                ctx,
                user_root().join("rust/resource-pickers.json"),
            );
        }
        self.shell.install(frame);
        if let Err(error) = self.audio.update() {
            self.error = Some(crate::error_ui::capture(error));
        }
        #[cfg(target_os = "macos")]
        if self.frame == 1 {
            if let Err(error) = crate::macos_window::install_settings_menu(ctx) {
                self.error = Some(error);
            }
        }
        if self.chapter_dialog.is_none()
            && !self.text_mod.open
            && self.project_choice.is_none()
            && self.delete_chapter_dialog.is_none()
            && self.step_delete_dialog.is_none()
            && self.rename_dialog.is_none()
            && self.asset_import_dialog.is_none()
            && crate::macos_window::take_settings_request()
        {
            self.settings_open = true;
            self.settings_error = None;
        }
        if !self.managed_tab && ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if self.pending.is_none() {
                self.request(Pending::Quit, ctx);
            }
        }
        if self.source_browser.is_none() {
            self.shortcuts(ctx);
        }
        if self.frame == 1 && self.screenshot.is_none() {
            self.remember_source();
        }
        self.sync_preview_selection();
        if let Some((id, time, play)) = crate::forms::take_parallel_seek(ctx) {
            let step = &self.story()["nodes"][self.selected];
            if (step["type"] == "parallel" || step["type"] == "say") && step["id"] == id {
                self.stop_preview();
                self.view = View::Stage;
                self.preview.cancel_layout_drag();
                self.preview.layout_mode = false;
                self.preview_elapsed = Some(time);
                if play {
                    self.toggle_preview();
                }
            }
        }
        if self.auto && !self.preview_waiting_branch && !preview::animation_window_active(ctx) {
            self.toggle_preview();
        }
        let preview_index = self.selected;
        self.sync_trial(ctx);
        if !self.tick_preview_audio() {
            self.advance_preview();
        }
        if self.selected != preview_index {
            self.sync_trial(ctx);
            self.tick_preview_audio();
        }
        let clean = self.clean_screening();
        if !self.managed_tab && !clean {
            self.toolbar(ctx);
        }
        if !clean {
            self.status_bar(ctx);
            self.problems_panel(ctx);
            self.developer_frame(ctx);
        }
        self.poll_movie(ctx);
        let movie_open = self.movie.showing();
        let desk_open = self.desk.is_some();
        let mut preview_only = false;
        if !movie_open && !desk_open && self.story_panels_visible() {
            self.sidebar(ctx);
            self.step_palette(ctx);
            self.track();
            let story = self.story();
            crate::forms::set_preview_scope(
                ctx,
                &self.current,
                story["nodes"][self.selected]["id"].as_str().unwrap_or(""),
            );
            if ctx.content_rect().width() < 960. {
                preview_only = self.compact_view_switch(ctx);
                if preview_only {
                    self.right(ctx);
                }
            } else {
                self.right(ctx);
            }
        }
        if movie_open {
            self.video_review(ctx);
        } else if desk_open {
            self.desk_body(ctx);
        } else if !preview_only {
            self.center(ctx);
        }
        if let Some((chapter, step)) = echo::take_link(ctx) {
            self.go_to_problem(
                ctx,
                crate::error_location::Destination::Story(chapter, Some(step)),
            );
        }
        self.gallery.finish(
            ctx,
            &mut self.preview,
            &self.project,
            &self.tools_panel.game_directory(),
            self.auto,
        );
        self.flag_reference
            .show(ctx, self.tools_panel.game_directory());
        self.track();
        self.quick_tools(ctx);
        self.transfer_dialog(ctx);
        self.revision_dialogs(ctx);
        self.review_dialog(ctx);
        self.flow_edit_dialog(ctx);
        self.split_dialog(ctx);
        self.routes_dialog(ctx);
        self.stage_dialog(ctx);
        self.checkpoint_range_dialog(ctx);
        self.file_drop_dialog(ctx);
        self.recordings_dialog(ctx);
        self.migration_dialog(ctx);
        self.extraction_dialog(ctx);
        self.original_picker_ui(ctx);
        self.compose_dialog(ctx);
        self.guided_export(ctx);
        self.compression_dialog(ctx);
        self.video_export_dialog(ctx);
        self.font_conversion(ctx);
        self.dialogs(ctx);
        self.source_dialog(ctx);
        legacy_browser::instruction_window(ctx, &self.project.manifest);
        self.poll_background_save(ctx);
        self.tools_panel.show_dialog(ctx, &self.project);
        if let Some(path)=self.tools_panel.take_mod_open(){self.request(Pending::Open(path),ctx);}
        if let Some(message) = ctx
            .data_mut(|data| data.remove_temp::<String>(egui::Id::new("saved-new-step-defaults")))
        {
            self.status = message;
        }
        if let Some(destination) = self.tools_panel.take_location() {
            self.go_to_problem(ctx, destination);
        }
        if let Some(message) =
            ctx.data_mut(|data| data.remove_temp::<String>(egui::Id::new("locate-error-message")))
        {
            crate::error_location::focus_field(ctx, &message);
            self.go_to_problem(ctx, crate::error_location::resolve(&message, &self.project));
        }
        self.autosave();
        self.update_live_compile(ctx);
        self.shell.set_title(
            ctx,
            format!(
                "{}{} · 活侠传剧情编辑器",
                if self.dirty() { "* " } else { "" },
                self.project.manifest["name"].as_str().unwrap_or("新作品")
            ),
        );
        if self.frame == 12 && self.screenshot.is_some() {
            if self.movie.waiting_for_preview()
                || self.references.pending()
                || self.desk_pending()
                || self.developer_pending()
                || (self.center == Center::Assets && self.content_panel.thumbnail_pending(ctx))
            {
                self.frame -= 1;
                ctx.request_repaint_after(Duration::from_millis(35));
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            }
        }
        let screenshots = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| {
                    if let egui::Event::Screenshot { image, .. } = e {
                        Some(image.clone())
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
        });
        if let (Some(path), Some(image)) = (self.screenshot.clone(), screenshots.first()) {
            let bytes: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
            match image::save_buffer(
                &path,
                &bytes,
                image.size[0] as u32,
                image.size[1] as u32,
                image::ColorType::Rgba8,
            ) {
                Ok(()) => {
                    println!("GUI screenshot: {}", path.display());
                    self.allow_close = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Err(e) => {
                    eprintln!("Screenshot failed: {e:#}");
                    self.error = Some(crate::error_ui::capture(e));
                }
            }
            self.screenshot = None;
        }
        if self.auto && !self.preview_waiting_branch {
            // Vsync already paces playback. An extra 16 ms delay can miss the
            // next refresh and halve the frame rate on a 60 Hz display.
            ctx.request_repaint();
        } else {
            let delay = self.idle_repaint_delay();
            if delay != Duration::MAX {
                ctx.request_repaint_after(delay);
            }
        }
    }
}
fn report(ui: &mut egui::Ui, value: &Value, depth: usize) {
    crate::tool_report::show(ui, value, depth);
}
#[cfg(test)]
#[path = "workspace/application_tests.rs"]
mod application_regression_tests;
#[cfg(test)]
#[path = "workspace/unit_tests.rs"]
mod tests;
