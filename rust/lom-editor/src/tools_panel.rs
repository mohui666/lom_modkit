//! Auxiliary native workflows share the same in-memory project as authoring.
use eframe::egui;
use crate::workspace::debug_lab::{self, Launch};
use lom_core::{content_library, game_tools, project::Project, release};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};

#[path = "original_playtest.rs"]
mod original_playtest;
#[path="mod_library.rs"]
mod mod_library;

fn conflict_panel(ui: &mut egui::Ui, rows: &[lom_core::conflicts::Finding]) {
    use crate::i18n::key;
    use lom_core::conflicts::{Kind, Level};
    let heading = key("conflict.panel");
    if rows.is_empty() {
        ui.weak(format!("{heading} · {}", key("conflict.empty")));
        return;
    }
    let severe = rows.iter().filter(|r| r.level == Level::Direct).count();
    let count = rows.len();
    egui::CollapsingHeader::new(format!(
        "{heading}  ·  {count}  ({} {severe})",
        key("conflict.direct")
    ))
    .id_salt("enabled-mod-overlap")
    .default_open(severe > 0)
    .show(ui, |ui| {
        ui.small(key("conflict.scope"));
        for (i, row) in rows.iter().enumerate() {
            let level = key(match row.level {
                Level::Direct => "conflict.direct",
                Level::Overlap => "conflict.overlap",
                Level::Review => "conflict.review",
            });
            let category = key(match row.kind {
                Kind::Chapter => "conflict.chapter",
                Kind::Character => "conflict.character",
                Kind::Event => "conflict.event",
                Kind::Identity => "conflict.identity",
                Kind::Dynamic => "conflict.dynamic",
                Kind::Invalid => "conflict.invalid",
            });
            let mut text =
                egui::RichText::new(format!("{level}  ·  {category}  ·  {}", row.target));
            if row.level == Level::Direct {
                text = text.color(ui.visuals().error_fg_color);
            }
            egui::CollapsingHeader::new(text)
                .id_salt(("mod-overlap", i, &row.target))
                .show(ui, |ui| {
                    if let Some(owner) = &row.first {
                        ui.label(format!(
                            "{}  {owner}",
                            key(if row.kind == Kind::Chapter {
                                "conflict.winner"
                            } else {
                                "conflict.reject"
                            })
                        ));
                    } else if matches!(row.kind, Kind::Character | Kind::Event | Kind::Dynamic) {
                        ui.weak(key("conflict.check"));
                    }
                    for (owner, items) in &row.changes {
                        ui.strong(owner);
                        for detail in items {
                            ui.label(detail);
                        }
                    }
                });
        }
    });
}

enum JobEvent {
    Progress(Value),
    Finished(Result<Value, String>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ToolPage {
    #[default]
    Editing,
    Previews,
    Library,
    Game,
    Release,
    Maintenance,
}
impl ToolPage {
    pub fn title(self) -> &'static str {
        match self {
            Self::Editing => "批量修改与模板",
            Self::Previews | Self::Library => "素材管理",
            Self::Game => "游戏与 MOD",
            Self::Release => "发布",
            Self::Maintenance => "迁移与诊断",
        }
    }
}

#[derive(Default)]
struct InstalledMods {
    rows: Vec<Value>,
    conflicts: Vec<lom_core::conflicts::Finding>,
    duplicate_ids: std::collections::BTreeSet<String>,
}

impl InstalledMods {
    fn scan(game: &std::path::Path) -> anyhow::Result<Self> {
        let (rows, conflicts) = game_tools::mods_with_conflicts(game)?;
        let mut seen = std::collections::BTreeSet::new();
        let mut duplicate_ids = std::collections::BTreeSet::new();
        for id in rows.iter().filter_map(|row| row["manifest"]["id"].as_str()) {
            if !seen.insert(id) {
                duplicate_ids.insert(id.to_owned());
            }
        }
        Ok(Self { rows, conflicts, duplicate_ids })
    }
}

pub struct ToolsPanel {
    pub page: ToolPage,
    export_requested: bool,
    export_directory: Option<PathBuf>,
    update_check_requested: bool,
    installation: Option<Value>,
    required_revision: Option<u64>,
    requirement: Option<mpsc::Receiver<Result<Option<String>, String>>>,
    minimum: Option<Result<Option<String>, String>>,
    manager:mod_library::Manager,
    mods: Arc<InstalledMods>,
    mod_scan: Option<mpsc::Receiver<anyhow::Result<InstalledMods>>>,
    rescan_mods: bool,
    mods_error: Option<String>,
    pending_remove_mod: Option<(PathBuf, String)>,
    game_loaded: bool,
    refresh_after_job: bool,
    report: Value,
    location: Option<crate::error_location::Destination>,
    result_filter: String,
    package_report: Value,
    package_entry: String,
    library: PathBuf,
    game: PathBuf,
    game_candidates: Vec<PathBuf>,
    runtime: PathBuf,
    ffmpeg: Option<PathBuf>,
    content_id: String,
    content_version: String,
    author: String,
    license: String,
    dependencies: String,
    pending_pack: Option<PathBuf>,
    pending_info: Option<content_library::ContentPackInfo>,
    fixes: Option<release::FixProposal>,
    read_reset: Vec<PathBuf>,
    job: Option<mpsc::Receiver<JobEvent>>,
    report_title: String,
    job_title: String,
    job_started: Option<std::time::Instant>,
    report_open: bool,
    help_open: bool,
    help: crate::help::HelpDocument,
    progress: Value,
    cancel: Arc<AtomicBool>,
    preview_ready: Option<PathBuf>,
    movie_ready: Option<PathBuf>,
    preview_library: Option<PathBuf>,
    preview_library_available: bool,
    effect_ready: VecDeque<(PathBuf, bool)>,
    notification: Option<(String, std::time::Instant)>,
}
// A released single-file editor owns its Host. Saved runtime paths can point
// to a previously extracted editor and are only used by development builds.
fn runtime_path(settings: &Value, bundled: Option<PathBuf>) -> PathBuf {
    bundled
        .or_else(|| {
            settings["rust_runtime_dir"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .filter(|p| {
                    game_tools::HOST_FILES
                        .iter()
                        .all(|name| p.join(name).is_file())
                })
        })
        .unwrap_or_default()
}

impl Default for ToolsPanel {
    fn default() -> Self {
        let settings = lom_core::load_json(settings_path()).unwrap_or(json!({}));
        Self {
            page: ToolPage::default(),
            export_requested: false,
            export_directory: None,
            update_check_requested: false,
            installation: None,
            required_revision: None,
            requirement: None,
            minimum: None,
            manager:Default::default(),
            mods: Arc::default(),
            mod_scan: None,
            rescan_mods: false,
            mods_error: None,
            pending_remove_mod: None,
            game_loaded: false,
            refresh_after_job: false,
            report: Value::Null,
            location: None,
            result_filter: String::new(),
            package_report: Value::Null,
            package_entry: String::new(),
            library: lom_core::content::default_repository_root(),
            game: PathBuf::from(settings["game_dir"].as_str().unwrap_or("")),
            game_candidates: Vec::new(),
            runtime: runtime_path(&settings, crate::components::runtime()),
            ffmpeg: settings["ffmpeg_path"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .or_else(|| {
                    ["/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg"]
                        .into_iter()
                        .map(PathBuf::from)
                        .find(|p| p.is_file())
                }),
            content_id: String::new(),
            content_version: "1.0.0".into(),
            author: String::new(),
            license: String::new(),
            dependencies: String::new(),
            pending_pack: None,
            pending_info: None,
            fixes: None,
            read_reset: vec![],
            job: None,
            report_title: String::new(),
            job_title: String::new(),
            job_started: None,
            report_open: false,
            help_open: false,
            help: Default::default(),
            progress: Value::Null,
            cancel: Arc::new(AtomicBool::new(false)),
            preview_ready: None,
            movie_ready: None,
            preview_library: None,
            preview_library_available: false,
            effect_ready: VecDeque::new(),
            notification: None,
        }
    }
}
impl ToolsPanel {
    pub fn sync_game_host(&mut self) {
        if !cfg!(windows)
            || self.game.as_os_str().is_empty()
            || !self.runtime_available()
            || !game_tools::plugin_dir(&self.game)
                .join("MortalModHost.dll")
                .is_file()
        {
            return;
        }
        let game = self.game.clone();
        let runtime = self.runtime.clone();
        self.refresh_after_job = true;
        self.background("同步游戏 Host", move || {
            game_tools::sync_installed_runtime(&game, &runtime)
        });
        self.report_open = false;
    }

    pub fn game_directory(&self) -> PathBuf {
        self.game.clone()
    }
    pub fn take_location(&mut self) -> Option<crate::error_location::Destination> {
        self.location.take()
    }
    pub fn diagnostic_options(&self) -> release::DiagnosticOptions {
        release::DiagnosticOptions {
            game_root: (!self.game.as_os_str().is_empty()).then(|| self.game.clone()),
            bundled_runtime: (!self.runtime.as_os_str().is_empty())
                .then(|| self.runtime.join("MortalModHost.dll")),
            ..Default::default()
        }
    }
    pub(crate) fn play_from_current(
        &mut self,
        materialize: impl FnOnce() -> Project + Send + 'static,
        script: &str,
        node: &str,
        mode: crate::playtest::Mode,
        debug: Option<Launch>,
    ) -> Option<crate::playtest::Observer> {
        if self.job.is_some() {
            self.report_title = self.job_title.clone();
            self.report_open = true;
            return None;
        }
        let started = std::time::Instant::now();
        let script = script.to_owned();
        let node = node.to_owned();
        let game = self.game.clone();
        let runtime = self.runtime.clone();
        let (observer, sender) = crate::playtest::Observer::new();
        self.background("剧情试玩", move || {
            let project = materialize();
            let result = (|| {
                if game.join("Mortal.exe").is_file() {
                    game_tools::matching_installed_mod(&game, &project.manifest)?;
                }
                play_with_options(
                    project,
                    &script,
                    &node,
                    &game,
                    &runtime,
                    &mode,
                    debug.as_ref(),
                )
            })();
            if let Ok(report) = &result {
                crate::playtest::observe(game, report, started, sender);
            }
            result
        });
        self.report_open = false;
        Some(observer)
    }
    pub(crate) fn take_movie(&mut self) -> Option<PathBuf> {
        self.movie_ready.take()
    }
    pub(crate) fn render_video(
        &mut self,
        prepared: crate::video_render::Prepared,
        output: PathBuf,
    ) {
        let game = self.game.clone();
        let runtime = self.runtime.clone();
        let cancel = self.cancel.clone();
        self.background_progress("生成视频", move |tx| {
            crate::video_render::render(
                prepared,
                &game,
                &runtime,
                &output,
                false,
                cancel,
                move |value| {
                    let _ = tx.send(JobEvent::Progress(value));
                },
            )
        });
    }
    pub(crate) fn play_event(
        &mut self,
        prepared: crate::scenario_test::EventPreview,
        debug: Option<Launch>,
    ) -> Option<crate::playtest::Observer> {
        if self.job.is_some() {
            self.report_open = true;
            return None;
        }
        let started = std::time::Instant::now();
        let game = self.game.clone();
        let runtime = self.runtime.clone();
        let (observer, sender) = crate::playtest::Observer::new();
        self.background("剧情试玩", move || {
            let report = play_event_with_plan(&prepared, &game, &runtime, debug.as_ref())?;
            crate::playtest::observe(game, &report, started, sender);
            Ok(report)
        });
        self.report_open = false;
        Some(observer)
    }
    fn save_setting(&mut self, key: &str, value: Value) -> bool {
        let path = settings_path();
        let result = (|| {
            let mut settings = lom_core::load_json(&path).unwrap_or(json!({}));
            anyhow::ensure!(settings.is_object(), "设置文件不是对象");
            settings[key] = value;
            lom_core::project::atomic_write(&path, &lom_core::stable_json(&settings)?)
        })();
        if let Err(e) = result {
            self.result::<Value>("操作未完成", Err(e));
            false
        } else {
            true
        }
    }
    fn background(
        &mut self,
        title: &str,
        f: impl FnOnce() -> anyhow::Result<Value> + Send + 'static,
    ) {
        self.background_progress(title, move |_| f());
    }
    fn background_progress(
        &mut self,
        title: &str,
        f: impl FnOnce(mpsc::Sender<JobEvent>) -> anyhow::Result<Value> + Send + 'static,
    ) {
        if self.job.is_some() {
            self.report_title = self.job_title.clone();
            self.report_open = true;
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.cancel.store(false, Ordering::Relaxed);
        self.report_title = title.into();
        self.job_started = Some(std::time::Instant::now());
        crate::editor_log::operation!("job.start", job = crate::editor_log::alias(title));
        self.job_title = title.into();
        self.report = Value::Null;
        self.progress = Value::Null;
        self.report_open = true;
        self.job = Some(rx);
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(tx.clone())))
                .map_err(|_| "任务意外退出".to_owned())
                .and_then(|r| r.map_err(|e| crate::error_ui::capture(e)));
            let _ = tx.send(JobEvent::Finished(result));
        });
    }
    fn result<T: serde::Serialize>(&mut self, title: &str, result: anyhow::Result<T>) {
        let value = match result {
            Ok(v) => serde_json::to_value(v).unwrap_or(Value::Null),
            Err(e) => json!({"error":crate::error_ui::capture(e)}),
        };
        self.present(title, value);
    }
    pub fn present(&mut self, title: &str, value: Value) {
        if let Some(error) = value["error"].as_str() {
            log::error!("tool {title}: {error}");
        } else {
            crate::editor_log::operation!(
                "tool.finish",
                tool = crate::editor_log::alias(title),
                ok = value["ok"].as_bool().unwrap_or(true)
            );
        }
        self.report = value;
        self.report_title = title.into();
        self.report_open = true;
    }
    pub fn dialog_open(&self) -> bool {
        self.report_open || self.help_open || self.pending_remove_mod.is_some()
    }
    pub fn open_help(&mut self) {
        self.help.open_guide();
        self.help_open = true;
    }
    pub fn status_ui(&mut self, ui: &mut egui::Ui) {
        if self.job.is_some() {
            ui.separator();
            ui.spinner();
            ui.label(crate::i18n::tr(&self.job_title));
            if ui.small_button(crate::i18n::tr("查看进度或结果")).clicked() {
                self.report_title = self.job_title.clone();
                self.report_open = true;
            }
        }
        if let Some((message, since)) = &self.notification {
            if since.elapsed() < std::time::Duration::from_secs(8) {
                ui.separator();
                if ui
                    .small_button(message)
                    .on_hover_text(crate::i18n::key("usability.status.details"))
                    .clicked()
                {
                    self.report_open = true;
                }
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs(1));
            }
        }
    }
    pub fn take_update_check(&mut self) -> bool {
        std::mem::take(&mut self.update_check_requested)
    }

    pub fn take_preview_library(&mut self) -> Option<PathBuf> {
        self.preview_ready.take()
    }
    pub fn set_preview_library(&mut self, path: Option<PathBuf>) {
        if self.preview_library != path {
            self.preview_library_available = path
                .as_ref()
                .is_some_and(|root| root.join("preview_map.json").is_file());
            self.preview_library = path;
        }
    }
    pub fn take_effect_library(&mut self) -> Option<(PathBuf, bool)> {
        self.effect_ready.pop_front()
    }
    pub fn start_effect_capture(&mut self, names: Option<Vec<String>>) {
        let game = self.game.clone();
        let runtime = self.runtime.clone();
        let cancel = self.cancel.clone();
        let title = if names.is_some() {
            "提取当前特效预览"
        } else {
            "提取全部原版特效（较慢）"
        };
        self.background_progress(title, move |tx| {
            crate::effect_capture::capture(&game, &runtime, names, cancel, move |value| {
                let _ = tx.send(JobEvent::Progress(value));
            })
        });
    }
    pub fn start_extraction_from(&mut self, path: PathBuf) {
        if self.job.is_some() {
            self.report_open = true;
            return;
        }
        let path = if path.file_name().is_some_and(|name| name == "Mortal_Data") {
            path.parent().unwrap_or(&path).to_path_buf()
        } else {
            path
        };
        if let Err(error) = crate::asset_extraction::validate_game(&path) {
            self.result::<Value>("选择游戏目录", Err(error));
            return;
        }
        self.game = path;
        self.installation = None;
        self.game_loaded = false;
        if self.save_setting("game_dir", json!(self.game)) {
            self.start_extraction();
        }
    }
    pub fn start_extraction(&mut self) {
        self.start_image_extraction(
            self.preview_library
                .clone()
                .filter(|_| self.preview_library_available),
        );
    }
    fn start_image_extraction(&mut self, existing: Option<PathBuf>) {
        if self.job.is_some() {
            self.report_open = true;
            return;
        }
        // Validate the installed helper before asking the user to select a game.
        let helper = match crate::asset_extraction::helper_path() {
            Ok(path) => path,
            Err(e) => {
                self.result::<Value>("一键提取游戏资产", Err(e));
                return;
            }
        };
        if crate::asset_extraction::validate_game(&self.game).is_err() {
            let Some(path) = crate::file_dialog::at(Some(&self.game))
                .set_title(crate::i18n::key("common.tools.choose_game_data"))
                .pick_folder()
            else {
                return;
            };
            if let Err(e) = crate::asset_extraction::validate_game(&path) {
                self.result::<Value>("一键提取游戏资产", Err(e));
                return;
            }
            self.game = path;
            self.installation = None;
            self.game_loaded = false;
            if !self.save_setting("game_dir", json!(self.game)) {
                return;
            }
        }
        let game = self.game.clone();
        let cache = settings_path().parent().unwrap().join("game-previews");
        let cancel = self.cancel.clone();
        self.background_progress("一键提取游戏资产", move |tx| {
            crate::asset_extraction::extract(
                &helper,
                &game,
                &cache,
                existing.as_deref(),
                cancel,
                move |v| {
                    let _ = tx.send(JobEvent::Progress(v));
                },
            )
        });
    }
    pub fn show_mod_library(&mut self){self.manager.page=1;}
    pub fn take_mod_open(&mut self)->Option<PathBuf>{self.manager.open.take()}
    pub fn poll(&mut self, ctx: &egui::Context) {
        self.manager.poll(ctx);
        self.poll_mod_scan(ctx);
        loop {
            let Some(receiver) = &self.job else {
                break;
            };
            match receiver.try_recv() {
                Ok(JobEvent::Progress(value)) => {
                    crate::editor_log::operation!(
                        "job.progress",
                        job = crate::editor_log::alias(&self.job_title)
                    );
                    self.progress = value;
                }
                Ok(JobEvent::Finished(result)) => {
                    self.report_title = self.job_title.clone();
                    self.report = result.unwrap_or_else(|error| json!({"error":error}));
                    if let Some(error) = self.report["error"].as_str() {
                        log::error!("job {}: {error}", self.job_title);
                    }
                    let ms = self
                        .job_started
                        .take()
                        .map(|t| t.elapsed().as_millis())
                        .unwrap_or_default();
                    crate::editor_log::operation!(
                        "job.finish",
                        job = crate::editor_log::alias(&self.job_title),
                        ok = self.report["error"].is_null() && self.report["ok"] != false,
                        ms = ms
                    );
                    if self.report["timeline"].is_string() && self.report["ok"] == true {
                        self.movie_ready = self.report["output"].as_str().map(PathBuf::from);
                    }
                    if let Some(path) = self.report["output_dir"].as_str() {
                        self.preview_ready = Some(PathBuf::from(path));
                    }
                    if let Some(path) = self.report["effect_library"].as_str() {
                        self.effect_ready
                            .push_back((PathBuf::from(path), self.report["partial"] == true));
                    }
                    if let Some(paths) = self.report["effect_libraries"].as_array() {
                        self.effect_ready.extend(
                            paths
                                .iter()
                                .filter_map(Value::as_str)
                                .map(|path| (PathBuf::from(path), false)),
                        );
                    }
                    self.job = None;
                    if self.refresh_after_job {
                        self.refresh_after_job = false;
                        if self.game_loaded {
                            self.refresh_game();
                        } else {
                            self.refresh_installation();
                        }
                    }
                    self.report_open = !matches!(self.job_title.as_str(), "同步游戏 Host" | "剧情试玩")
                        || !self.report["error"].is_null();
                    if !self.report_open && self.job_title != "剧情试玩" {
                        self.notification = Some((
                            crate::i18n::key("usability.status.host_synced"),
                            std::time::Instant::now(),
                        ));
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    log::error!("job disconnected {}", self.job_title);
                    self.report_title = self.job_title.clone();
                    self.report = json!({"error":"任务连接已中断，请重新执行"});
                    self.job = None;
                    if self.refresh_after_job {
                        self.refresh_after_job = false;
                        if self.game_loaded {
                            self.refresh_game();
                        } else {
                            self.refresh_installation();
                        }
                    }
                    self.report_open = true;
                }
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        if self.job.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
    pub fn show_dialog(&mut self, ctx: &egui::Context, project: &Project) {
        use crate::i18n::tr;
        if let Some((path, name)) = self.pending_remove_mod.clone() {
            let mut cancel = false;
            let mut remove = false;
            let response = egui::Modal::new(egui::Id::new("remove-installed-mod"))
                .frame(crate::shell::dialog_frame_for(ctx))
                .show(ctx, |ui| {
                    ui.set_width(440.0_f32.min(ctx.content_rect().width() - 64.0).max(240.0));
                    cancel |= crate::shell::dialog_header(ui, &tr("删除 MOD"));
                    ui.label(crate::i18n::message(
                        "common.mod.remove_confirm",
                        &[("name", name.clone())],
                    ));
                    ui.label(path.display().to_string());
                    ui.small(crate::i18n::key("common.mod.remove_scope"));
                    crate::shell::dialog_buttons(ui, |ui| {
                        remove = ui.button(tr("删除 MOD")).clicked();
                        cancel |= ui.button(tr("取消")).clicked();
                    });
                });
            if remove {
                self.pending_remove_mod = None;
                let result = game_tools::remove_mod(&self.game, &path)
                    .map(|_| json!({"message":format!("已删除 MOD：{name}"),"path":path}));
                self.result("删除 MOD", result);
                self.refresh_game();
            } else if cancel || response.should_close() {
                self.pending_remove_mod = None;
            }
            return;
        }
        if self.help_open {
            self.show_help(ctx);
            return;
        }
        if !self.report_open {
            return;
        }
        let running = self.job.is_some() && self.report_title == self.job_title;
        let video = self.report_title == "生成视频";
        let response = egui::Modal::new(egui::Id::new("creation-tool-result"))
            .frame(crate::shell::dialog_frame_for(ctx))
            .show(ctx, |ui| {
                ui.set_width(560.0_f32.min(ctx.content_rect().width() - 64.0).max(240.0));
                if crate::shell::dialog_header(ui, &crate::i18n::tr(&self.report_title)) {
                    self.report_open = false;
                }
                ui.separator();
                if running {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(crate::i18n::tr("正在处理，请稍候…"));
                    });
                    if let Some(message) = self.progress["message"].as_str() {
                        ui.label(crate::i18n::tr(message));
                    }
                    if video {
                        if let (Some(frames), Some(seconds)) = (
                            self.progress["frames"].as_u64(),
                            self.progress["seconds"].as_f64(),
                        ) {
                            ui.label(crate::i18n::message(
                                "video.progress.frames",
                                &[
                                    ("frames", frames.to_string()),
                                    ("seconds", format!("{seconds:.1}")),
                                ],
                            ));
                        }
                    }
                    if let (Some(done), Some(total)) = (
                        self.progress["done"].as_u64(),
                        self.progress["total"].as_u64(),
                    ) {
                        if total > 0 {
                            ui.add(
                                egui::ProgressBar::new(done as f32 / total as f32)
                                    .text(format!("{done} / {total}")),
                            );
                        }
                    }
                    ui.label(crate::i18n::tr("可收起窗口继续编辑，完成后会再次提示。"));
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("creation-result-scroll")
                        .max_height((ctx.content_rect().height() - 180.0).max(100.0))
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.set_max_width(ui.available_width());
                            if self.report["error"].as_str().is_none() {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(crate::tool_report::summary(
                                            &self.report,
                                        ))
                                        .strong(),
                                    )
                                    .wrap(),
                                );
                            }
                            ui.add_space(8.0);
                            crate::tool_report::show(ui, &self.report, 0);
                            if !self.report["error"].is_null() && self.report["partial"] == true {
                                ui.label(crate::i18n::tr(
                                    "已完成的特效缓存仍可使用；本次提取未全部完成。",
                                ));
                            }
                            let mut locations = Vec::new();
                            collect_locations(&self.report, project, &mut locations);
                            if !locations.is_empty() {
                                ui.separator();
                                ui.label(crate::i18n::key("common.tools.fix_button_hint"));
                                for (destination, label) in locations.iter().take(100) {
                                    if ui
                                        .link(format!(
                                            "{} · {}",
                                            destination.label(),
                                            crate::error_ui::text(label)
                                        ))
                                        .clicked()
                                    {
                                        crate::error_location::focus_field(ui.ctx(), label);
                                        self.location = Some(destination.clone());
                                        self.report_open = false;
                                    }
                                }
                            }
                            crate::error_ui::copy_button(ui, || {
                                serde_json::to_string_pretty(&self.report).unwrap_or_default()
                            });
                        });
                }
                ui.separator();
                crate::shell::dialog_buttons(ui, |ui| {
                    if ui
                        .add_sized(
                            [100.0, 30.0],
                            egui::Button::new(crate::i18n::tr(if running {
                                "收起，继续编辑"
                            } else {
                                "知道了"
                            })),
                        )
                        .clicked()
                    {
                        self.report_open = false;
                    }
                    if running
                        && (video
                            || matches!(
                                self.report_title.as_str(),
                                "一键提取游戏资产"
                                    | "提取当前特效预览"
                                    | "提取全部原版特效（较慢）"
                            ))
                        && ui
                            .add_enabled(
                                !self.cancel.load(Ordering::Relaxed),
                                egui::Button::new(if video {
                                    crate::i18n::key("video.cancel")
                                } else {
                                    crate::i18n::tr("取消提取")
                                }),
                            )
                            .clicked()
                    {
                        self.cancel.store(true, Ordering::Relaxed);
                    }
                });
            });
        if response.should_close() {
            self.report_open = false;
        }
    }
    pub fn open_node_help(&mut self, kind: &str) {
        self.help.open_node(kind);
        self.help_open = true;
    }
    fn show_help(&mut self, ctx: &egui::Context) {
        if self.help.show(ctx) {
            self.help_open = false;
        }
    }
    pub(crate) fn needs_requirement(&self, revision: u64) -> bool {
        self.required_revision != Some(revision)
    }
    pub(crate) fn check_requirement(
        &mut self,
        materialize: impl FnOnce() -> Project + Send + 'static,
        revision: u64,
    ) {
        self.required_revision = Some(revision);
        let (tx, rx) = mpsc::channel();
        self.minimum = None;
        self.requirement = Some(rx);
        std::thread::spawn(move || {
            let result = lom_core::package::projected_minimum_host(&materialize())
                .map_err(crate::error_ui::capture);
            let _ = tx.send(result);
        });
    }
    // F5 and video export need the installation verdict immediately. Opening every
    // package is only necessary when the MOD list is actually displayed.
    pub(crate) fn refresh_installation(&mut self) {
        self.game_loaded = false;
        self.mods = Arc::default();
        self.mods_error = None;
        self.installation = (!self.game.as_os_str().is_empty()).then(|| {
            match crate::game_setup::diagnose(&self.game, &self.runtime) {
                Ok(report) => report,
                Err(error) => json!({"error":crate::error_ui::capture(error)}),
            }
        });
    }
    fn game_architecture(&self) -> Option<&str> {
        self.installation.as_ref()?["findings"]
            .as_array()?
            .iter()
            .find(|entry| entry["code"] == "architecture_ok")?["detail"]
            .as_str()
    }
    fn refresh_game(&mut self) {
        self.refresh_installation();
        self.manager.legacy.refresh(&self.game);
        self.game_loaded = true;
        self.start_mod_scan();
    }
    fn start_mod_scan(&mut self) {
        // Coalesce refreshes without ever publishing rows from an earlier directory.
        self.rescan_mods = self.mod_scan.is_some();
        if self.rescan_mods || self.game.as_os_str().is_empty() {
            return;
        }
        let game = self.game.clone();
        let (tx, rx) = mpsc::channel();
        self.mod_scan = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(InstalledMods::scan(&game));
        });
    }
    fn poll_mod_scan(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.mod_scan else { return };
        let result = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(80));
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => Err(anyhow::anyhow!(
                crate::i18n::key("conflict.scan_failed")
            )),
            Ok(result) => result,
        };
        self.mod_scan = None;
        if !self.game_loaded {
            return;
        }
        if self.rescan_mods {
            self.start_mod_scan();
            return;
        }
        match result {
            Ok(mods) => self.mods = Arc::new(mods),
            Err(error) => self.mods_error = Some(crate::error_ui::capture(error)),
        }
    }
    pub fn take_export_request(&mut self) -> bool {
        std::mem::take(&mut self.export_requested)
    }
    pub fn set_export_directory(&mut self, directory: Option<PathBuf>) {
        self.export_directory = directory;
    }
    pub fn export_play_bundle(&mut self, project: &Project) {
        let directory = self.export_directory.clone();
        let _ = self.export_play_bundle_in(
            project,
            directory.as_deref(),
            crate::play_bundle::Format::Zip,
        );
    }
    pub fn export_play_bundle_in(
        &mut self,
        project: &Project,
        directory: Option<&std::path::Path>,
        format: crate::play_bundle::Format,
    ) -> Option<PathBuf> {
        let (extension, suffix, job_title) = match format {
            crate::play_bundle::Format::Zip => ("zip", "play.zip", "导出完整游玩包"),
            crate::play_bundle::Format::Installer => ("exe", "setup.exe", "导出一键安装包"),
        };
        if self.game.join("Mortal.exe").is_file() {
            if let Err(error) = game_tools::matching_installed_mod(&self.game, &project.manifest) {
                self.result::<Value>(job_title, Err(error));
                return None;
            }
        }
        if self.job.is_some() {
            self.report_title = self.job_title.clone();
            self.report_open = true;
            return None;
        }
        let dialog = crate::file_dialog::at(
            directory
                .filter(|directory| directory.is_dir())
                .or_else(|| crate::file_dialog::project_directory(project)),
        )
        .set_title(crate::i18n::key(
            if format == crate::play_bundle::Format::Installer {
                "usability.export.installer_title"
            } else {
                "common.tools.save_play_pack"
            },
        ));
        if let Some(output) = dialog
            .add_filter(extension.to_ascii_uppercase(), &[extension])
            .set_file_name(format!(
                "{}-{suffix}",
                project.manifest["id"].as_str().unwrap_or("mod")
            ))
            .save_file()
        {
            let output = output.with_extension(extension);
            let selected_output = output.clone();
            let project = project.clone();
            let runtime = self.runtime.clone();
            let cancel = self.cancel.clone();
            self.background_progress(job_title, move |sender| {
                crate::play_bundle::export(
                    &project,
                    &output,
                    &runtime,
                    format,
                    &cancel,
                    move |message, current| {
                        let _ = sender.send(JobEvent::Progress(
                            json!({"message":message,"current":current,"total":3}),
                        ));
                    },
                )
            });
            return Some(selected_output);
        }
        None
    }
    pub fn ready_to_play(&self) -> bool {
        self.game_ready()
    }
    fn game_ready(&self) -> bool {
        self.installation.as_ref().is_some_and(|report| {
            report["error"].is_null()
                && report["steam_ready"] == true
                && report["findings"].as_array().is_some_and(|findings| {
                    !findings.is_empty()
                        && !findings
                            .iter()
                            .any(|f| f["severity"] == "error" || f["fixable"] == true)
                })
        })
    }
    fn runtime_available(&self) -> bool {
        game_tools::HOST_FILES
            .iter()
            .all(|name| self.runtime.join(name).is_file())
    }
    fn choose_game(&mut self) {
        if let Some(path) = crate::file_dialog::at(Some(&self.game))
            .set_title(crate::i18n::tr("选择包含 Mortal.exe 的游戏目录"))
            .pick_folder()
        {
            self.select_game(path);
        }
    }
    fn select_game(&mut self, path: PathBuf) {
        if let Err(error) = game_tools::validate_root(&path)
            .and_then(|_| game_tools::game_architecture(&path).map(|_| ()))
        {
            self.result::<Value>("选择游戏目录", Err(error));
            return;
        }
        if self.save_setting("game_dir", json!(path)) {
            self.game = path;
            self.game_candidates.clear();
            self.refresh_game();
        }
    }
    fn locate_game(&mut self) {
        self.game_candidates.clear();
        match lom_core::game_discovery::installed_games() {
            Ok(paths) if paths.len() == 1 => self.select_game(paths[0].clone()),
            Ok(paths) if paths.is_empty() => self.present(
                "一键定位游戏目录",
                json!({
                    "error": crate::i18n::tr("未找到已安装的活侠传，请使用“选择游戏目录”手动指定。")
                }),
            ),
            Ok(paths) => self.game_candidates = paths,
            Err(error) => self.result::<Value>("一键定位游戏目录", Err(error)),
        }
    }
    fn start_setup(&mut self, archive: Option<PathBuf>) {
        if self.job.is_some() {
            self.report_open = true;
            return;
        }
        let game = self.game.clone();
        let runtime = self.runtime.clone();
        self.refresh_after_job = true;
        self.background_progress("一键配置游戏", move |tx| {
            crate::game_setup::configure(&game, &runtime, archive.as_deref(), |message, done| {
                let _ = tx.send(JobEvent::Progress(
                    json!({"message":message,"done":done,"total":4}),
                ));
            })
        });
    }
    fn show_game(&mut self, ui: &mut egui::Ui, project: &Project) {
        ui.horizontal_wrapped(|ui| {
            ui.strong(crate::i18n::tr("编辑器更新"));
            ui.label(format!("v{}", env!("CARGO_PKG_VERSION")));
            if ui
                .add_enabled(
                    self.job.is_none(),
                    egui::Button::new(crate::i18n::tr("检查更新")),
                )
                .clicked()
            {
                self.update_check_requested = true;
            }
        });
        ui.separator();
        use crate::i18n::tr;
        if !cfg!(windows) {
            ui.group(|ui| {
                ui.strong(tr("请在 Windows 版中配置游戏和管理 MOD"));
                ui.label(tr(
                    "Mac 可编辑、预览和导出作品；将导出的 .lommod 带到 Windows 安装。",
                ));
            });
            self.manager.top(ui,false,&[]);
            self.manager.library(ui,false,std::path::Path::new(""));
            return;
        }
        self.show_game_controls(ui, project);
    }
    fn show_game_controls(&mut self, ui: &mut egui::Ui, project: &Project) {
        use crate::i18n::tr;
        if !self.game_loaded {
            self.refresh_game();
        }
        let idle = self.job.is_none();
        let has_game = !self.game.as_os_str().is_empty();
        let ready = self.game_ready();
        self.manager.top(ui,true,&self.mods.rows);
        if self.manager.page==1 {
            if let Some(path)=self.manager.library(ui,idle&&ready,&self.game){
                self.result("安装 MOD",game_tools::install_mod(&self.game,&path,true));
                self.refresh_game();
            }
            return;
        }
        if self.manager.page != 2 {
            self.installed_mods(ui,project,idle,has_game,ready);
            return;
        }
        ui.group(|ui| {
            ui.set_min_width((ui.available_width() - 20.0).max(0.0));
            ui.strong(tr("游戏配置"));
            if has_game {
                ui.add(
                    egui::Label::new(self.game.display().to_string())
                        .wrap()
                        .selectable(true),
                );
                if let Some(architecture) = self.game_architecture() {
                    ui.label(format!("{}: {architecture}", tr("游戏架构")));
                }
            } else {
                ui.label(tr("尚未选择游戏目录"));
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(idle, egui::Button::new(tr("一键定位游戏目录")))
                    .clicked()
                {
                    self.locate_game();
                }
                if ui
                    .add_enabled(
                        idle,
                        egui::Button::new(tr(if has_game {
                            "更换游戏目录"
                        } else {
                            "选择游戏目录"
                        })),
                    )
                    .clicked()
                {
                    self.choose_game();
                }
                if has_game
                    && ui
                        .add_enabled(idle, egui::Button::new(tr("重新检查")))
                        .clicked()
                {
                    self.refresh_game();
                }
            });
            if !self.game_candidates.is_empty() {
                ui.label(tr("找到多个游戏目录，请选择要使用的目录："));
                for path in self.game_candidates.clone() {
                    if ui
                        .add_enabled(idle, egui::Button::new(path.display().to_string()).wrap())
                        .clicked()
                    {
                        self.select_game(path);
                    }
                }
            }
        });
        ui.add_space(10.0);
        if has_game {
            ui.group(|ui| {
                if let Some(report) = &self.installation {
                    for (key, label) in [
                        ("editor", "编辑器版本"),
                        ("bundled_host", "随包 Host 版本"),
                        ("installed_host", "游戏已安装 Host 版本"),
                    ] {
                        ui.label(format!(
                            "{}  {}",
                            tr(label),
                            report["versions"][key].as_str().unwrap_or("尚未读取")
                        ));
                    }
                    if let Some(rx) = &self.requirement {
                        match rx.try_recv() {
                            Ok(value) => { self.minimum = Some(value); self.requirement = None; }
                            Err(mpsc::TryRecvError::Disconnected) => { self.requirement = None; self.minimum = Some(Err(crate::i18n::key("review.failed"))); }
                            Err(mpsc::TryRecvError::Empty) => ui.ctx().request_repaint_after(std::time::Duration::from_millis(80)),
                        }
                    }
                    let installed = report["versions"]["installed_host"].as_str().unwrap_or_default();
                    let bundled = report["versions"]["bundled_host"].as_str().unwrap_or_default();
                    if !installed.is_empty() && !bundled.is_empty() && release::version_greater(bundled, installed) {
                        ui.colored_label(ui.visuals().warn_fg_color, tr("游戏 Host 有新版本。退出游戏后点下方「更新游戏 Host」，再启动游戏。"));
                    }
                    let running = &report["versions"]["running"];
                    let running_host = running["host"].as_str().filter(|_| {
                        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
                        running["time_ms"].as_u64().is_some_and(|at| now.saturating_sub(at) <= 20000)
                    });
                    ui.label(format!("{}  {}", crate::i18n::key("runtime.required"), match &self.minimum {
                        Some(Ok(Some(version))) => version.clone(),
                        Some(Ok(None)) => crate::i18n::key("runtime.unset"),
                        Some(Err(detail)) => format!("{} · {detail}", crate::i18n::key("runtime.invalid")),
                        None => "…".to_string(),
                    }));
                    if let Some(v) = running_host {
                        ui.label(format!("{}  {v}  ·  {}", crate::i18n::key("runtime.loaded"), running["game"].as_str().unwrap_or("")));
                        if installed != v { ui.colored_label(ui.visuals().warn_fg_color, crate::i18n::key("runtime.restart")); }
                    } else {
                        ui.label(crate::i18n::key("runtime.unconfirmed"));
                    }
                    if matches!(&self.minimum, Some(Ok(Some(v))) if release::version_greater(v, installed)) {
                        ui.colored_label(ui.visuals().warn_fg_color, crate::i18n::key("runtime.upgrade"));
                    }
                    ui.small(crate::i18n::key("common.tools.startup_host_hint"));
                }
                if ui
                    .add_enabled(
                        idle && self.runtime_available(),
                        egui::Button::new(crate::i18n::key("common.tools.update_host")),
                    )
                    .clicked()
                {
                    let result = game_tools::is_game_running().and_then(|running| {
                        anyhow::ensure!(!running, "游戏正在运行，请退出后再更新 Host");
                        game_tools::install_runtime(&self.game, &self.runtime)
                    });
                    self.result("更新游戏 Host", result);
                    self.refresh_game();
                }
                if ready {
                    ui.strong(tr("配置就绪，可以安装 MOD 或返回剧情试玩"));
                    if self
                        .installation
                        .as_ref()
                        .is_some_and(|r| r["healthy"] != true)
                    {
                        ui.label(tr("有提醒事项，可查看安装检查结果。"));
                    }
                } else {
                    ui.strong(tr("下一步：完成游戏配置"));
                    ui.label(tr(
                        "自动安装匹配的加载器、配置 Steam 启动并安装 MOD 支持组件。",
                    ));
                    if !self.runtime_available() {
                        ui.colored_label(
                            egui::Color32::from_rgb(179, 55, 49),
                            tr("安装包缺少宿主文件，请在高级维护中选择完整的宿主目录。"),
                        );
                    }
                    if let Some(error) =
                        self.installation.as_ref().and_then(|r| r["error"].as_str())
                    {
                        crate::error_ui::show_with_actions(ui, error);
                    }
                    if ui
                        .add_enabled(
                            idle && self.runtime_available(),
                            egui::Button::new(tr("一键配置游戏"))
                                .fill(ui.visuals().selection.bg_fill),
                        )
                        .clicked()
                    {
                        self.start_setup(None);
                    }
                }
                if ready
                    && ui
                        .add_enabled(
                            idle && self.runtime_available(),
                            egui::Button::new(tr("重新配置游戏环境")),
                        )
                        .clicked()
                {
                    self.start_setup(None);
                }
                if ui
                    .add_enabled(idle, egui::Button::new(tr("查看安装检查结果")))
                    .clicked()
                {
                    self.refresh_game();
                    if let Some(report) = self.installation.clone() {
                        self.present("安装检查", report);
                    }
                }
            });
        }
        ui.add_space(16.0);
        ui.collapsing(tr("高级维护"), |ui| {
            ui.add_enabled_ui(idle, |ui| {
                ui.label(self.runtime.display().to_string());
                if ui.button(tr("选择 C# 宿主所在目录")).clicked() {
                    if let Some(path) = crate::file_dialog::at(Some(&self.runtime)).pick_folder() {
                        if !game_tools::HOST_FILES.iter().all(|name| path.join(name).is_file()) {
                            self.present("选择 C# 宿主所在目录", json!({"error":"所选目录必须同时包含 MortalModHost.dll 和 NVorbis.dll"}));
                        } else {
                            self.runtime = path;
                            self.save_setting("rust_runtime_dir", json!(self.runtime));
                            self.refresh_game();
                        }
                    }
                }
                ui.add_enabled_ui(has_game, |ui| {
                    if ui.add_enabled(self.runtime_available(), egui::Button::new(tr("重新配置游戏"))).clicked() {
                        self.start_setup(None);
                    }
                    if ui.add_enabled(self.runtime_available(), egui::Button::new(tr("使用官方离线压缩包配置…"))).clicked() {
                        if let Some(path) = rfd::FileDialog::new().add_filter("ZIP", &["zip"]).pick_file() {
                            self.start_setup(Some(path));
                        }
                    }
                    if let Some(architecture) = self.game_architecture() {
                        if let Ok(distribution) = game_tools::bepinex_distribution(architecture) {
                            ui.hyperlink_to(tr("下载官方离线压缩包"), distribution.url);
                        }
                    }
                    if ui.button(crate::i18n::key("common.tools.install_repair")).clicked() {
                        self.result("修复宿主安装", game_tools::apply_installation_doctor_fixes(&self.game, &self.runtime));
                        self.refresh_game();
                    }
                    if ui.button(crate::i18n::key("common.tools.steam_repair")).clicked() {
                        self.result("修复 Steam 启动", steam_launch_fix(&self.game));
                        self.refresh_game();
                    }
                    if ui.button(tr("安装 / 更新 C# 宿主")).clicked() {
                        self.result("安装 / 更新 C# 宿主", (|| {
                            anyhow::ensure!(!game_tools::is_game_running()?, "请先退出游戏，再更新宿主");
                            game_tools::install_runtime(&self.game, &self.runtime)
                        })());
                        self.refresh_game();
                    }
                    let rollback = game_tools::plugin_dir(&self.game).join(".runtime_rollback/previous.json").is_file();
                    if ui.add_enabled(rollback, egui::Button::new(tr("恢复上一版 C# 宿主"))).clicked() {
                        self.result("恢复上一版 C# 宿主", (|| {
                            anyhow::ensure!(!game_tools::is_game_running()?, "请先退出游戏，再恢复宿主");
                            game_tools::restore_runtime(&self.game)
                        })());
                        self.refresh_game();
                    }
                });
            });
        });
        ui.collapsing(tr("剧情已读记录"), |ui| {
            ui.add_enabled_ui(idle && has_game, |ui| {
                if ui
                    .button(crate::i18n::key("common.tools.reset_read_choose"))
                    .clicked()
                {
                    if let Some(paths) = crate::file_dialog::at(
                        self.read_reset.first().and_then(|path| path.parent()),
                    )
                    .set_title(crate::i18n::key("common.tools.choose_save"))
                    .add_filter("Universe", &["dat"])
                    .pick_files()
                    {
                        self.read_reset = paths;
                    }
                }
                if !self.read_reset.is_empty() {
                    ui.label(crate::i18n::key("common.tools.reset_read_hint"));
                    for path in &self.read_reset {
                        ui.label(path.display().to_string());
                    }
                    if ui
                        .button(crate::i18n::key("common.tools.reset_read"))
                        .clicked()
                    {
                        let result = (|| {
                            let id = project.manifest["id"]
                                .as_str()
                                .ok_or_else(|| anyhow::anyhow!("作品 ID 未填写"))?;
                            let ids = vec![game_tools::PREVIEW_ID.to_owned()];
                            let keys = std::collections::BTreeMap::from([
                                (
                                    id.to_owned(),
                                    game_tools::build_story_read_keys(id, &project.stories)?,
                                ),
                                (
                                    game_tools::PREVIEW_ID.to_owned(),
                                    game_tools::build_story_read_keys(
                                        game_tools::PREVIEW_ID,
                                        &project.stories,
                                    )?,
                                ),
                            ]);
                            game_tools::reset_story_read_state(id, &self.read_reset, &ids, &keys)
                        })();
                        self.result("重置已读记录", result);
                        self.read_reset.clear();
                    }
                }
            });
        });
    }
    fn installed_mods(&mut self,ui:&mut egui::Ui,project:&Project,idle:bool,has_game:bool,ready:bool){
        use crate::i18n::tr;
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(idle && ready, egui::Button::new(tr("安装 / 更新当前作品")))
                .clicked()
            {
                self.result(
                    "安装 / 更新当前作品",
                    crate::game_setup::install_project(&self.game, project),
                );
                self.refresh_game();
            }
            if ui
                .add_enabled(idle && ready, egui::Button::new(tr("安装 .lommod 文件…")))
                .clicked()
            {
                if let Some(path) =
                    crate::file_dialog::at(crate::file_dialog::project_directory(project))
                        .add_filter("MOD", &["lommod"])
                        .pick_file()
                {
                    self.result("导入 MOD", game_tools::install_mod(&self.game, &path, true));
                    self.refresh_game();
                }
            }
            if ui
                .add_enabled(idle && has_game, egui::Button::new(tr("刷新 MOD 列表")))
                .clicked()
            {
                self.refresh_game();
            }
        });
        if !ready {
            if ui.button(crate::i18n::tr("前往游戏配置，完成后即可安装作品")).clicked(){self.manager.page=2;}
        }
        if has_game && self.mod_scan.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(crate::i18n::key("conflict.scanning"));
            });
        } else if let Some(error) = &self.mods_error {
            crate::error_ui::show_with_actions(ui, error);
        } else if has_game && self.mods.rows.is_empty() {
            ui.label(crate::i18n::tr("还没有安装标准 .lommod 包。"));
        }
        if self.mods_error.is_none() && self.mods.rows.iter().any(|m| m["enabled"] == true) {
            conflict_panel(ui, &self.mods.conflicts);
        }
        // This list is persistent view state, never the last operation's report.
        let mods = Arc::clone(&self.mods);
        let mut visible=0;
        for item in &mods.rows {
            let duplicate=item["manifest"]["id"].as_str().is_some_and(|id|mods.duplicate_ids.contains(id));
            if !self.manager.matches(item,duplicate){continue;}
            visible+=1;
            let Some(path) = item["path"].as_str() else {
                continue;
            };
            let enabled = item["enabled"] == true;
            let name = item["manifest"]["name"].as_str().unwrap_or(path);
            ui.group(|ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(name);
                    if let Some(version)=item["manifest"]["version"].as_str(){ui.weak(format!("v{version}"));}
                    if let Some(author)=item["manifest"]["author"].as_str().filter(|a|!a.is_empty()){ui.weak(author);}
                    ui.label(tr(if enabled { "已启用" } else { "已停用" }));
                    if item["error"].is_null() && ui.button(crate::i18n::tr("打开编辑")).clicked(){self.manager.open=Some(path.into());}
                    if ui
                        .add_enabled(
                            idle && (enabled || item["error"].is_null()),
                            egui::Button::new(tr(if enabled { "停用" } else { "启用" })),
                        )
                        .clicked()
                    {
                        self.result(
                            "更改 MOD 启用状态",
                            game_tools::set_enabled(
                                &self.game,
                                std::path::Path::new(path),
                                !enabled,
                            ),
                        );
                        self.refresh_game();
                    }
                    if item["manifest"]["id"] == project.manifest["id"]
                        && ui
                            .add_enabled(idle && ready, egui::Button::new(tr("更新为当前作品")))
                            .clicked()
                    {
                        self.result(
                            "更新当前作品",
                            crate::game_setup::install_project(&self.game, project),
                        );
                        self.refresh_game();
                    }
                    if ui
                        .add_enabled(idle, egui::Button::new(tr("删除 MOD")))
                        .clicked()
                    {
                        self.pending_remove_mod = Some((PathBuf::from(path), name.to_owned()));
                    }
                });
                if let Some(id) = item["manifest"]["id"].as_str() {
                    ui.small(crate::i18n::message("common.mod.id", &[("id", id.into())]));
                    if mods.duplicate_ids.contains(id) {
                        ui.colored_label(
                            egui::Color32::from_rgb(179, 55, 49),
                            crate::i18n::key("common.mod.duplicate_id"),
                        );
                    }
                }
                if let Some(error) = item["error"].as_str() {
                    crate::error_ui::show_with_actions(ui, error);
                }
            });
        }
        if let Some(path)=self.manager.legacy.show(ui,&self.game,&self.manager.query,self.manager.filter){self.manager.open=Some(path);}
        if visible==0&&!mods.rows.is_empty(){ui.weak("没有符合筛选条件的作品。");}
    }
    pub fn show(&mut self, ui: &mut egui::Ui, project: &mut Project) {
        match self.page {
            ToolPage::Editing => {}
            ToolPage::Previews => self.show_previews(ui),
            ToolPage::Library => self.show_library(ui, project),
            ToolPage::Game => self.show_game(ui, project),
            ToolPage::Release => self.show_release(ui, project),
            ToolPage::Maintenance => self.show_maintenance(ui, project),
        }
        self.show_latest_result(ui, project);
    }
    fn show_previews(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new(crate::i18n::tr("游戏预览素材"))
            .default_open(true)
            .show(ui, |ui| {
                ui.label(crate::i18n::tr(
                    "从自己的游戏中提取立绘、表情和背景，完成后自动用于右侧预览。",
                ));
                if !self.game.as_os_str().is_empty() {
                    ui.label(self.game.display().to_string());
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            self.job.is_none(),
                            egui::Button::new(crate::i18n::tr("一键提取游戏资产")),
                        )
                        .clicked()
                    {
                        self.start_extraction();
                    }
                    if ui
                        .add_enabled(
                            self.job.is_none() && cfg!(windows),
                            egui::Button::new(crate::i18n::tr("提取全部原版特效（较慢）")),
                        )
                        .on_hover_text(crate::i18n::tr(
                            "仅生成尚未缓存的原版粒子帧；全量较慢，日常请在预览中只提取当前特效。",
                        ))
                        .clicked()
                    {
                        self.start_effect_capture(None);
                    }
                    if ui
                        .add_enabled(
                            self.job.is_none(),
                            egui::Button::new(crate::i18n::tr("更换游戏目录")),
                        )
                        .clicked()
                    {
                        if let Some(path) = crate::file_dialog::at(Some(&self.game))
                            .set_title(crate::i18n::key("common.tools.choose_game_data"))
                            .pick_folder()
                        {
                            match crate::asset_extraction::validate_game(&path) {
                                Ok(()) => {
                                    self.game = path;
                                    self.installation = None;
                                    self.game_loaded = false;
                                    self.save_setting("game_dir", json!(self.game));
                                }
                                Err(e) => self.result::<Value>("选择游戏目录", Err(e)),
                            }
                        }
                    }
                });
                ui.small(crate::i18n::tr(
                    "已有图片库只补新增或缺失图片。只读取游戏文件，取消时保留原素材库。",
                ));
                if self.preview_library_available
                    && ui
                        .add_enabled(
                            self.job.is_none(),
                            egui::Button::new(crate::i18n::tr("重新完整提取")).small(),
                        )
                        .clicked()
                {
                    self.start_image_extraction(None);
                }
            });
    }
    fn show_release(&mut self, ui: &mut egui::Ui, project: &mut Project) {
        egui::CollapsingHeader::new(crate::i18n::tr("发布体检与打包"))
            .default_open(true)
            .show(ui, |ui| {
                ui.strong(crate::i18n::tr("1. 检查作品"));
                ui.horizontal_wrapped(|ui| {
                    if ui.button(crate::i18n::tr("编辑体检")).clicked() {
                        self.present(
                            "编辑体检",
                            json!(release::run_preflight(
                                project,
                                release::Profile::Editing,
                                "1.1.3"
                            )),
                        );
                    }
                    if ui.button(crate::i18n::tr("发布体检")).clicked() {
                        self.present(
                            "发布体检",
                            json!(release::run_preflight(
                                project,
                                release::Profile::Release,
                                "1.1.3"
                            )),
                        );
                    }
                    if ui.button(crate::i18n::tr("生成安全修复建议")).clicked() {
                        let fixes = release::propose_safe_fixes(&project.stories);
                        self.present("生成安全修复建议", json!({"changes":fixes.changes}));
                        self.fixes = Some(fixes);
                    }
                });
                if let Some(fixes) = &self.fixes {
                    let changes = fixes.changes.clone();
                    let before = fixes.before.clone();
                    let after = fixes.after.clone();
                    for change in changes {
                        ui.label(change);
                    }
                    if ui
                        .add_enabled(
                            project.stories == before,
                            egui::Button::new(crate::i18n::tr("应用以上安全修复（可撤销）")),
                        )
                        .clicked()
                    {
                        project.stories = after.into();
                        self.fixes = None;
                        self.present(
                            "应用安全修复",
                            json!({"message":"安全修复已应用，可在编辑菜单中撤销"}),
                        );
                    }
                }
                ui.separator();
                ui.strong(crate::i18n::tr("2. 导出作品"));
                ui.small(crate::i18n::key("common.tools.play_pack_complete"));
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(crate::i18n::key("common.tools.export_play_pack_menu"))
                        .clicked()
                    {
                        self.export_play_bundle(project);
                    }
                    if ui.button(crate::i18n::tr("导出 .lommod…")).clicked() {
                        self.export_requested = true;
                    }
                    if ui.button(crate::i18n::tr("生成发布目录")).clicked() {
                        if let Some(path) = crate::file_dialog::at(
                            self.export_directory
                                .as_deref()
                                .filter(|directory| directory.is_dir())
                                .or_else(|| crate::file_dialog::project_directory(project)),
                        )
                        .set_title(crate::i18n::key("common.tools.choose_export_folder"))
                        .pick_folder()
                        {
                            self.result(
                                "生成发布目录",
                                release::build_release_directory(project, &path, "1.1.3"),
                            );
                        }
                    }
                });
            });
        ui.collapsing(crate::i18n::tr("统计与配音覆盖"), |ui| {
            if ui
                .button(crate::i18n::tr("统计类型、引用素材和未使用资源"))
                .clicked()
            {
                let assets = project.assets.keys().cloned().collect::<Vec<_>>();
                self.present(
                    "项目统计",
                    release::statistics_with_manifest(&project.stories, &project.manifest, Some(&assets)),
                );
            }
            if ui
                .button(crate::i18n::tr("按章节和人物检查缺少配音的对白"))
                .clicked()
            {
                self.present(
                    "配音覆盖检查",
                    release::calculate_voice_coverage(&project.stories),
                );
            }
        });
        ui.collapsing(crate::i18n::tr("包检查与水印检测"), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    self.ffmpeg
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| "FFmpeg: PATH".into()),
                );
                if ui
                    .button(crate::i18n::key("common.tools.choose_ffmpeg"))
                    .clicked()
                {
                    if let Some(path) =
                        crate::file_dialog::at(self.ffmpeg.as_ref().and_then(|path| path.parent()))
                            .set_title(crate::i18n::key("common.tools.choose_ffmpeg_file"))
                            .pick_file()
                    {
                        self.ffmpeg = Some(path.clone());
                        self.save_setting("ffmpeg_path", json!(path));
                    }
                }
            });
            if ui.button(crate::i18n::tr("检查 .lommod 包")).clicked() {
                if let Some(path) =
                    crate::file_dialog::at(crate::file_dialog::project_directory(project))
                        .add_filter("Mod", &["lommod"])
                        .pick_file()
                {
                    self.package_report = Value::Null;
                    match inspect_package(&path) {
                        Ok(report) => {
                            self.present("检查 .lommod 包", report.clone());
                            self.package_report = report;
                            self.package_entry.clear();
                        }
                        Err(e) => self.result::<Value>("操作未完成", Err(e)),
                    }
                }
            }
            if self.package_report.is_object() {
                ui.label(crate::i18n::tr(if self.package_report["ok"] == true {
                    "检查通过"
                } else {
                    "检查未通过"
                }));
                if let Some(error) = self.package_report["validation_error"].as_str() {
                    crate::error_ui::show_with_actions(ui, error);
                }
                ui.collapsing("SHA-256", |ui| {
                    ui.monospace(self.package_report["package_sha256"].as_str().unwrap_or(""));
                });
                let entries = self.package_report["entries"].as_array().unwrap();
                if self.package_entry.is_empty() {
                    self.package_entry = entries
                        .iter()
                        .find(|entry| entry["path"] == "manifest.json")
                        .or_else(|| entries.first())
                        .and_then(|entry| entry["path"].as_str())
                        .unwrap_or("")
                        .into();
                }
                crate::forms::SearchCombo::from_id_salt("package-entry")
                    .width(ui.available_width())
                    .selected_text(&self.package_entry)
                    .show_ui(ui, |ui, query| {
                        for e in entries {
                            if let Some(name) = e["path"].as_str() {
                                if !crate::forms::resource_matches(name, "", query) {
                                    continue;
                                }
                                if ui
                                    .selectable_value(&mut self.package_entry, name.into(), name)
                                    .clicked()
                                {
                                    ui.close();
                                }
                            }
                        }
                    });
                if let Some(entry) = entries.iter().find(|e| e["path"] == self.package_entry) {
                    ui.label(format!("{} bytes", entry["size"]));
                    ui.collapsing(crate::i18n::tr("文件校验值"), |ui| {
                        ui.monospace(entry["sha256"].as_str().unwrap_or(""));
                    });
                    if let Some(preview) = entry["preview"].as_str() {
                        let mut preview = preview;
                        egui::ScrollArea::both()
                            .id_salt("entry-preview")
                            .max_height(320.0)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(&mut preview)
                                        .code_editor()
                                        .desired_width(f32::INFINITY),
                                );
                            });
                        if entry["preview_truncated"] == true {
                            ui.label(crate::i18n::tr("预览已截断"));
                        }
                    } else {
                        ui.label(crate::i18n::tr("二进制文件，仅显示大小与哈希"));
                    }
                }
                if !self.package_report["preflight"].is_null() {
                    ui.collapsing(crate::i18n::tr("发布检查"), |ui| {
                        show_report(ui, &self.package_report["preflight"], 0);
                    });
                    ui.collapsing(crate::i18n::tr("未使用资源"), |ui| {
                        show_report(ui, &self.package_report["unused_assets"], 0);
                    });
                }
            }
            if ui
                .add_enabled(
                    self.job.is_none(),
                    egui::Button::new(crate::i18n::tr("从图片检测水印")),
                )
                .clicked()
            {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter(crate::i18n::tr("图片"), &["png", "jpg", "jpeg"])
                    .pick_file()
                {
                    self.background("从图片检测水印", move || {
                        lom_core::watermark::detect_image(
                            &path,
                            lom_core::watermark::DEFAULT_SCALE_FACTORS,
                        )
                    });
                }
            }
            if ui
                .add_enabled(
                    self.job.is_none(),
                    egui::Button::new(crate::i18n::tr("从视频检测水印（FFmpeg）")),
                )
                .clicked()
            {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter(
                        crate::i18n::key("common.tools.video_filter"),
                        &["mp4", "mov", "mkv", "webm", "avi"],
                    )
                    .pick_file()
                {
                    let ffmpeg = self.ffmpeg.clone();
                    self.background("从视频检测水印", move || {
                        lom_core::watermark::detect_video(
                            &path,
                            ffmpeg.as_deref(),
                            2.0,
                            12,
                            lom_core::watermark::DEFAULT_SCALE_FACTORS,
                        )
                    });
                }
            }
        });
    }
    fn show_library(&mut self, ui: &mut egui::Ui, project: &mut Project) {
        egui::CollapsingHeader::new(crate::i18n::tr("共享内容库与 .lomcontent"))
            .default_open(true)
            .show(ui, |ui| {
                ui.label(self.library.display().to_string());
                if ui.button(crate::i18n::tr("选择内容库目录")).clicked() {
                    if let Some(path) = crate::file_dialog::at(Some(&self.library)).pick_folder() {
                        self.library = path;
                    }
                }
                if ui.button(crate::i18n::tr("列出内容")).clicked() {
                    self.result("列出内容", content_library::list_contents(&self.library));
                }
                if ui.button(crate::i18n::tr("检查待导入的内容包")).clicked() {
                    if let Some(path) = crate::file_dialog::at(
                        self.pending_pack
                            .as_ref()
                            .and_then(|path| path.parent())
                            .filter(|directory| directory.is_dir())
                            .or(Some(&self.library)),
                    )
                    .add_filter(
                        crate::i18n::key("common.tools.content_filter"),
                        &["lomcontent"],
                    )
                    .pick_file()
                    {
                        match content_library::inspect_content_pack(&self.library, &path) {
                            Ok(info) => {
                                self.present("检查待导入的内容包", json!(info));
                                self.pending_info = Some(info);
                                self.pending_pack = Some(path);
                            }
                            Err(e) => self.result::<Value>("操作未完成", Err(e)),
                        }
                    }
                }
                if let Some(info) = &self.pending_info {
                    ui.label(crate::i18n::message(
                        "common.tools.content_metadata",
                        &[
                            ("name", info.name.clone()),
                            ("version", info.version.clone()),
                            ("author", info.author.clone()),
                            ("license", info.license.clone()),
                        ],
                    ));
                    if !info.missing_dependencies.is_empty() {
                        ui.label(crate::i18n::message(
                            "common.tools.missing_dependencies",
                            &[("dependencies", info.missing_dependencies.join(", "))],
                        ));
                    }
                    let permitted = info.collision_type.is_none();
                    if !permitted {
                        ui.label(crate::i18n::key("common.tools.library_collision"));
                    }
                    if ui
                        .add_enabled(
                            permitted,
                            egui::Button::new(crate::i18n::tr("导入此内容包")),
                        )
                        .clicked()
                    {
                        if let Some(path) = self.pending_pack.take() {
                            self.result(
                                "导入此内容包",
                                content_library::import_content_pack(&self.library, &path),
                            );
                            self.pending_info = None;
                        }
                    }
                }
                ui.horizontal(|ui| {
                    ui.label(format!("{} *", crate::i18n::tr("内容 ID")));
                    ui.text_edit_singleline(&mut self.content_id);
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.button(crate::i18n::tr("载入共享默认信息")).clicked() {
                        match content_library::content_pack_defaults(
                            &self.library,
                            &self.content_id,
                        ) {
                            Ok(v) => {
                                self.content_version =
                                    v["version"].as_str().unwrap_or("1.0.0").into();
                                self.author = v["author"].as_str().unwrap_or("").into();
                                self.license = v["license"].as_str().unwrap_or("").into();
                                self.dependencies = v["dependencies"]
                                    .as_array()
                                    .map(|a| {
                                        a.iter()
                                            .filter_map(Value::as_str)
                                            .collect::<Vec<_>>()
                                            .join(",")
                                    })
                                    .unwrap_or_default();
                                self.present(
                                    "载入共享默认信息",
                                    json!({"message":"版本、作者、许可和依赖信息已填入表单"}),
                                );
                            }
                            Err(e) => self.result::<Value>("操作未完成", Err(e)),
                        }
                    }
                    if ui.button(crate::i18n::tr("复制此内容到当前项目")).clicked() {
                        self.result(
                            "复制此内容到当前项目",
                            copy_content_to_project(&self.library, &self.content_id, project),
                        );
                    }
                });
                for (label, value) in [
                    ("版本", &mut self.content_version),
                    ("作者", &mut self.author),
                    ("许可", &mut self.license),
                    ("依赖 ID（逗号分隔）", &mut self.dependencies),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(format!(
                            "{}{}",
                            crate::i18n::tr(label),
                            if label == "依赖 ID（逗号分隔）" {
                                ""
                            } else {
                                " *"
                            }
                        ));
                        ui.text_edit_singleline(value);
                    });
                }
                if ui.button(crate::i18n::tr("导出共享内容包")).clicked() {
                    if let Some(path) = crate::file_dialog::at(Some(&self.library))
                        .set_file_name(format!("{}.lomcontent", self.content_id))
                        .save_file()
                    {
                        let deps = json!(self
                            .dependencies
                            .split(',')
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>());
                        self.result(
                            "导出共享内容包",
                            content_library::export_content_pack(
                                &self.library,
                                &path,
                                &self.content_id,
                                &self.content_version,
                                &self.author,
                                &self.license,
                                &deps,
                            ),
                        );
                    }
                }
            });
    }
    fn show_maintenance(&mut self, ui: &mut egui::Ui, project: &mut Project) {
        egui::CollapsingHeader::new(crate::i18n::tr("迁移与诊断")).default_open(true).show(ui,|ui|{
            ui.label(crate::i18n::key("common.tools.migration_hint"));
            if ui.button(crate::i18n::tr("检查并迁移所选 JSON")).clicked(){if let Some(path)=crate::file_dialog::at(crate::file_dialog::project_directory(project)).add_filter("JSON",&["json"]).pick_file(){let kind=match path.file_name().and_then(|s|s.to_str()){Some("manifest.json")=>"manifest",Some("content.json")=>"content",_=>"story"};self.result("迁移旧项目", lom_core::migration::migrate_json_file(&path,kind,None).map(|(result,backup)|json!({"changed":result.changed,"steps":result.steps,"backup":backup})));}}
            if ui.button(crate::i18n::tr("导出脱敏诊断 ZIP")).clicked(){if let Some(path)=crate::file_dialog::at(self.export_directory.as_deref().filter(|directory|directory.is_dir()).or_else(||crate::file_dialog::project_directory(project))).set_file_name("lom-editor-diagnostics.zip").save_file(){let issues=release::run_preflight(project,release::Profile::Editing,"1.1.3");self.result("导出诊断资料", release::export_diagnostic_bundle(&path,project,&issues,&self.diagnostic_options()));}}
        });
    }
    fn show_latest_result(&mut self, ui: &mut egui::Ui, project: &Project) {
        if self.job.is_some() || !self.report_title.is_empty() {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                if self.job.is_some() {
                    ui.spinner();
                }
                ui.strong(crate::i18n::tr(&self.report_title));
                if ui.button(crate::i18n::tr("查看进度或结果")).clicked() {
                    if self.job.is_some() {
                        self.report_title = self.job_title.clone();
                    }
                    self.report_open = true;
                }
            });
            let mut locations = Vec::new();
            collect_locations(&self.report, project, &mut locations);
            if !locations.is_empty() {
                ui.heading(crate::i18n::key("common.tools.fix_findings"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.result_filter)
                        .hint_text(crate::i18n::tr("筛选章节、节点或内容")),
                );
                for (destination, label) in locations {
                    if !self.result_filter.is_empty()
                        && !format!("{destination:?} {label}")
                            .to_lowercase()
                            .contains(&self.result_filter.to_lowercase())
                    {
                        continue;
                    }
                    if ui
                        .link(format!(
                            "{} · {}",
                            destination.label(),
                            crate::error_ui::text(&label)
                        ))
                        .clicked()
                    {
                        crate::error_location::focus_field(ui.ctx(), &label);
                        self.location = Some(destination);
                    }
                }
            }
            if let Some(error) = self.report["error"].as_str() {
                crate::error_ui::show_with_actions(ui, error);
            } else if self.report.as_array().is_some_and(|a| a.is_empty()) {
                ui.label(crate::i18n::tr("未发现问题"));
            }
            egui::CollapsingHeader::new(crate::i18n::tr("完整报告"))
                .default_open(false)
                .show(ui, |ui| show_report(ui, &self.report, 0));
        }
    }
}
impl Drop for ToolsPanel {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
pub(crate) fn steam_launch_fix(root: &std::path::Path) -> anyhow::Result<Vec<String>> {
    #[cfg(windows)]
    {
        let architecture = game_tools::game_architecture(root)?;
        let windows = PathBuf::from(
            std::env::var_os("SystemRoot").ok_or_else(|| anyhow::anyhow!("缺少 SystemRoot"))?,
        );
        let version = game_tools::system_version_dll(&windows, &architecture)?;
        let temp = lom_core::workdir::create()?;
        let doorstop = temp.path().join(format!("win-{architecture}-doorstop.dll"));
        std::fs::write(&doorstop, game_tools::bundled_doorstop(&architecture)?)?;
        game_tools::apply_steam_launch_fix(root, Some(&doorstop), Some(&version))
    }
    #[cfg(not(windows))]
    {
        let _ = root;
        anyhow::bail!("Steam 游戏启动修复仅适用于 Windows")
    }
}
fn settings_path() -> PathBuf {
    lom_core::content::default_repository_root()
        .parent()
        .unwrap()
        .join("settings.json")
}
pub(crate) fn play_with_mode(
    project: Project,
    script: &str,
    node: &str,
    game: &std::path::Path,
    runtime: &std::path::Path,
    mode: &crate::playtest::Mode,
) -> anyhow::Result<Value> {
    play_with_options(project, script, node, game, runtime, mode, None)
}

struct PlaytestRequest<'a> {
    id: &'a str,
    debug: Option<&'a Launch>,
}

fn play_with_options(
    project: Project,
    script: &str,
    node: &str,
    game: &std::path::Path,
    runtime: &std::path::Path,
    mode: &crate::playtest::Mode,
    debug: Option<&Launch>,
) -> anyhow::Result<Value> {
    let id = debug
        .map(|d| d.request.clone())
        .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());
    let request_id = id.as_str();
    let request = PlaytestRequest {
        id: request_id,
        debug,
    };
    match play_project_request(project, script, node, game, runtime, request, mode) {
        Ok(mut result) => {
            result["request_id"] = json!(request_id);
            result["test_mode"] = json!(mode.label());
            Ok(result)
        }
        Err(error) => {
            let message = format!("{error:#}");
            let persisted = game_tools::write_preview_launch_status(
                game, script, node, request_id, "failed", &message,
            );
            let mut result = json!({"ok":false,"request_id":request_id,"state":"failed","message":message,"game_execution_confirmed":false,"visual_review_performed":false});
            match persisted {
                Ok(value) => result["status_file"] = value["status_file"].clone(),
                Err(error) => result["status_persistence_error"] = json!(format!("{error:#}")),
            }
            Ok(result)
        }
    }
}

pub(crate) fn play_event_tracked(
    prepared: &crate::scenario_test::EventPreview,
    game: &std::path::Path,
    runtime: &std::path::Path,
) -> anyhow::Result<Value> {
    play_event_with_plan(prepared, game, runtime, None)
}

fn play_event_with_plan(
    prepared: &crate::scenario_test::EventPreview,
    game: &std::path::Path,
    runtime: &std::path::Path,
    debug: Option<&Launch>,
) -> anyhow::Result<Value> {
    let id = debug
        .map(|d| d.request.clone())
        .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());
    let request_id = id.as_str();
    let script = prepared.event["script"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("事件缺少 script"))?;
    let result = (|| -> anyhow::Result<Value> {
        let temp = lom_core::workdir::create()?;
        let package = temp.path().join("__lom_modkit_preview.lommod");
        prepared.project.export(&package)?;
        let was_running = game_tools::is_game_running()?;
        let runtime = game_tools::install_runtime(game, runtime)?;
        if was_running && runtime["changed"] == true {
            let mut status = game_tools::write_preview_launch_status(
                game,
                script,
                &prepared.event_node,
                request_id,
                "restart_required",
                "Host 刚刚更新，请完整退出游戏后重新执行事件试玩请求",
            )?;
            status["requires_restart"] = json!(true);
            return Ok(status);
        }
        game_tools::remove_preview_packages(game)?;
        game_tools::install_mod(game, &package, true)?;
        let setup = prepared.project.manifest["entry"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("事件测试包缺少入口"))?;
        debug_lab::stage(game, debug)?;
        game_tools::request_tracked_event_preview_with_developer(
            game,
            setup,
            &prepared.event,
            &prepared.event_node,
            prepared.source_script.as_deref(),
            prepared.developer_mode,
            request_id,
        )?;
        if !was_running {
            game_tools::launch_game()?;
        }
        game_tools::read_preview_status(game, request_id)
    })();
    let mut value = match result {
        Ok(value) => value,
        Err(error) => {
            let message = format!("{error:#}");
            let mut value = json!({"state":"failed","message":message});
            match game_tools::write_preview_launch_status(
                game,
                script,
                &prepared.event_node,
                request_id,
                "failed",
                &message,
            ) {
                Ok(status) => value = status,
                Err(error) => value["status_persistence_error"] = json!(format!("{error:#}")),
            }
            value
        }
    };
    value["ok"] = json!(!matches!(
        value["state"].as_str(),
        Some("failed" | "restart_required" | "event_not_triggered")
    ));
    value["request_id"] = json!(request_id);
    value["event_context"] = prepared.context();
    value["game_execution_confirmed"] = json!(value["event_entered"] == true);
    value["visual_review_performed"] = json!(false);
    Ok(value)
}

fn play_project_request(
    project: Project,
    script: &str,
    node: &str,
    game: &std::path::Path,
    runtime: &std::path::Path,
    request: PlaytestRequest<'_>,
    mode: &crate::playtest::Mode,
) -> anyhow::Result<Value> {
    let started = std::time::Instant::now();
    anyhow::ensure!(
        cfg!(windows),
        "游戏接入仅支持 Windows；当前 Mac 可编辑、编译和预览"
    );
    anyhow::ensure!(
        !game.as_os_str().is_empty() && !runtime.as_os_str().is_empty(),
        "请先打开“游戏与 MOD”，选择游戏目录并完成一键配置"
    );
    let issues = release::run_preflight(
        &project,
        release::Profile::Editing,
        env!("CARGO_PKG_VERSION"),
    );
    let errors: Vec<_> = issues
        .into_iter()
        .filter(|issue| issue.severity == "error")
        .collect();
    anyhow::ensure!(
        errors.is_empty(),
        "{}",
        crate::error_location::issue_report(&errors, &project)
    );
    let check_ms = started.elapsed().as_millis();
    let mut report = send_project_preview(project, script, node, game, runtime, request, mode)?;
    report["timing"]["check_ms"] = json!(check_ms);
    Ok(report)
}

fn send_project_preview(
    project: Project,
    script: &str,
    node: &str,
    game: &std::path::Path,
    runtime: &std::path::Path,
    request: PlaytestRequest<'_>,
    mode: &crate::playtest::Mode,
) -> anyhow::Result<Value> {
    let request_id = request.id;
    let started = std::time::Instant::now();
    // The caller has completed preflight. Export and installation still
    // perform their package and ownership checks.
    anyhow::ensure!(
        cfg!(windows),
        "游戏接入仅支持 Windows；当前 Mac 可编辑、编译和预览"
    );
    anyhow::ensure!(
        !game.as_os_str().is_empty() && !runtime.as_os_str().is_empty(),
        "请先打开“游戏与 MOD”，选择游戏目录并完成一键配置"
    );
    let preview = prepare_preview_with_mode(project, script, node, mode)?;
    let temp = lom_core::workdir::create()?;
    let package = temp.path().join("__lom_modkit_preview.lommod");
    preview.export(&package)?;
    let pack = started.elapsed();
    let was_running = game_tools::is_game_running()?;
    let runtime = game_tools::install_runtime(game, runtime)?;
    if was_running && runtime["changed"] == true {
        let id = request_id;
        let mut status = game_tools::write_preview_launch_status(
            game,
            script,
            node,
            id,
            "restart_required",
            "Host 刚刚更新，请完整退出游戏后重新执行试玩请求",
        )?;
        status["ok"] = json!(false);
        status["requires_restart"] = json!(true);
        status["game_execution_confirmed"] = json!(false);
        return Ok(status);
    }
    game_tools::remove_preview_packages(game)?;
    game_tools::install_mod(game, &package, true)?;
    let install = started.elapsed();
    debug_lab::stage(game, request.debug)?;
    game_tools::request_tracked_preview(game, script, node, request_id)?;
    if !was_running {
        game_tools::launch_game()?;
    }
    let send = started.elapsed();
    let mut status = game_tools::read_preview_status(game, request_id)?;
    status["timing"] = json!({"pack_ms":pack.as_millis(),
        "install_ms":(install-pack).as_millis(),"send_ms":(send-install).as_millis()});
    status["ok"] = json!(!matches!(
        status["state"].as_str(),
        Some("failed" | "restart_required")
    ));
    status["game_execution_confirmed"] = json!(matches!(
        status["state"].as_str(),
        Some("chapter_entered" | "node_entered")
    ));
    status["visual_review_performed"] = json!(false);
    Ok(status)
}

pub(crate) fn prepare_preview(
    project: &Project,
    script: &str,
    node: &str,
) -> anyhow::Result<Project> {
    prepare_preview_with_mode(project.clone(), script, node, &crate::playtest::Mode::Normal)
}

pub(crate) fn prepare_preview_with_mode(
    mut preview: Project,
    script: &str,
    node: &str,
    mode: &crate::playtest::Mode,
) -> anyhow::Result<Project> {
    preview.scenario = None; // F5 previews presentation only; it must not advance authored tasks.
    let story = preview
        .stories
        .get_mut(script)
        .ok_or_else(|| anyhow::anyhow!("章节不存在"))?;
    anyhow::ensure!(
        story["nodes"]
            .as_array()
            .is_some_and(|ns| ns.iter().any(|n| n["id"] == node)),
        "节点不存在"
    );
    // Replay builds one prelude from the observed branch before redirecting
    // the entry. A normal F5 prelude here would hide earlier steps from it.
    if !matches!(mode, crate::playtest::Mode::Replay { .. })
        && story.get("vanilla_patch").is_none()
        && story["start"] != node
    {
        if story.get("vanilla_import").is_some() {
            original_playtest::start_at(story, node)?;
        } else {
            let prelude = crate::preview::build_playtest_prelude(story, node);
            story["start"] = json!(prelude
                .first()
                .and_then(|n| n["id"].as_str())
                .unwrap_or(node));
            story["nodes"].as_array_mut().unwrap().extend(prelude);
        }
    }
    let manifest = json!({"format":3,"package_format":3,"story_schema":2,"content_schema":1,"id":game_tools::PREVIEW_ID,"campaign_id":game_tools::PREVIEW_ID,"name":format!("编辑器临时试玩：{script}"),"version":"0.0.0-preview","author":"lom_modkit","description":format!("从 {script}/{node} 开始的临时测试包"),"entry":script,"campaign":{"new_game":true,"disable_official_events":true}});
    crate::playtest::preview_chapter_targets(&mut preview);
    crate::playtest::replace_manifest(&mut preview.manifest, manifest);
    mode.apply(&mut preview, script, node)?;
    Ok(preview)
}

#[test]
fn imported_chapter_preview_jumps_without_changing_the_exported_chapter() {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../lom-core/tests/fixtures/vanilla-import.json"
    ))
    .unwrap();
    let mut project = Project::new_vanilla_patch("DEMO").unwrap();
    let mut story = fixture["story"].clone();
    story["id"] = json!("main");
    project.stories.insert("main".into(), story.clone());
    let start = story["start"].as_str().unwrap();
    assert_eq!(
        prepare_preview(&project, "main", start).unwrap().stories["main"],
        story
    );
    let preview = prepare_preview(&project, "main", "inserted").unwrap();
    let preview_story = &preview.stories["main"];
    assert_eq!(project.stories["main"], story);
    let upgraded = lom_core::native_upgrade::upgrade(&story).unwrap();
    assert_eq!(preview_story["vanilla_import"], upgraded["vanilla_import"]);
    assert!(preview_story["nodes"]
        .as_array()
        .unwrap()
        .ends_with(upgraded["nodes"].as_array().unwrap()));
    let path = crate::preview::route(preview_story, "inserted").unwrap();
    assert!(path[..path.len() - 1]
        .iter()
        .all(|id| id.starts_with("zz_playtest_")));
    assert!(preview_story["start"]
        .as_str()
        .unwrap()
        .starts_with("zz_playtest_"));
    let temp = tempfile::tempdir().unwrap();
    preview.export(&temp.path().join("preview.lommod")).unwrap();
}

#[test]
fn imported_chapter_jump_restores_path_locals_without_running_prior_changes() {
    let source = r#"local options = {"first", "second"}
local selected = choose(options)
setsaydialog(saydialogs.narrative)
if selected == 1 then
    say("first")
else
    statmodifymanager.SetFlag("M20008", 1)
    say("second")
    if selected == 2 then
        say("continuation")
    end
end
"#;
    let story =
        lom_core::vanilla_import::import(source, "main", "test", "DEMO", &Default::default())
            .unwrap();
    let target = story["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["text"] == "second")
        .unwrap()["id"]
        .as_str()
        .unwrap();
    let mut project = Project::new_vanilla_patch("DEMO").unwrap();
    project.stories.insert("main".into(), story.clone());
    let preview = prepare_preview(&project, "main", target).unwrap();
    let preview_story = &preview.stories["main"];
    let prefix = preview_story["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["type"] == "native_action" && node["goto"] == target)
        .unwrap();
    let operations = prefix["operations"].as_array().unwrap();
    assert!(operations
        .iter()
        .any(|op| op["target"]["name"] == "selected" && op["value"]["value"] == 2));
    assert!(operations
        .iter()
        .any(|op| op["expression"]["function"]["name"] == "setsaydialog"));
    let lua = lom_core::native_flow::operations(operations).unwrap();
    assert!(!lua.contains("choose") && !lua.contains("SetFlag") && !lua.contains("say("));
    let temp = tempfile::tempdir().unwrap();
    let package = temp.path().join("preview.lommod");
    preview.export(&package).unwrap();
    assert_eq!(
        Project::open(&package).unwrap().stories["main"],
        *preview_story
    );
}
fn copy_content_to_project(
    root: &std::path::Path,
    id: &str,
    project: &mut Project,
) -> anyhow::Result<Value> {
    let record = content_library::get_content(root, id)?;
    for (path, bytes) in &project.assets {
        if path.ends_with("/content.json") {
            let existing = bytes.json()?;
            anyhow::ensure!(
                existing["id"] != id || existing["type"] == record.content_type,
                "当前项目已有不同类型的同 ID 内容：{id}"
            );
        }
    }
    let files = lom_core::content::listed_content_files(&record.metadata);
    let prefix = lom_core::content::package_content_dir(&record.content_type, id)?;
    let mut additions = lom_core::project::Assets::new();
    additions.insert(
        format!("{prefix}/content.json"),
        lom_core::stable_json(&record.metadata)?,
    );
    for file in files {
        let path = record.folder.join(&file);
        let path = lom_core::package::resolve_confined_file(&record.folder, &path)?;
        let name = format!("{prefix}/{file}");
        let asset = lom_core::project::Asset::from_file(&name, &path)?;
        anyhow::ensure!(!asset.is_empty(), "素材文件为空：{name}");
        additions.insert(name, asset);
    }
    let mut merged = project.assets.clone();
    for (name, asset) in &additions {
        if let Some(old) = project.assets.get(name) {
            anyhow::ensure!(old.same_bytes(asset)?, "项目已有不同内容：{name}");
        } else {
            merged.insert(name.clone(), asset.detached()?);
        }
    }
    project.assets = merged;
    Ok(json!({"added":id,"type":record.content_type}))
}
fn inspect_package(path: &std::path::Path) -> anyhow::Result<Value> {
    let (mut report, project) = lom_core::package::inspect_package_with_project(path)?;
    // Preserve release checks for valid packages while allowing damaged packages
    // to be inspected without opening them as authoring projects.
    if let Some(project) = project {
        let assets = project.assets.keys().cloned().collect::<Vec<_>>();
        report["preflight"] = serde_json::to_value(release::run_preflight(
            &project,
            release::Profile::Release,
            "1.1.3",
        ))?;
        report["unused_assets"] =
            serde_json::to_value(release::unused_project_assets(&project.stories, &project.manifest, &assets))?;
    }
    Ok(report)
}
fn collect_locations(
    value: &Value,
    project: &Project,
    out: &mut Vec<(crate::error_location::Destination, String)>,
) {
    crate::error_location::collect(value, project, out);
    out.retain(|(target, _)| *target != crate::error_location::Destination::Current);
}

fn show_report(ui: &mut egui::Ui, value: &Value, depth: usize) {
    crate::tool_report::show(ui, value, depth);
}
#[cfg(test)]
mod tests {
    #[test]
    fn bundled_host_replaces_a_saved_old_runtime_directory() {
        let root = tempfile::tempdir().unwrap();
        let old = root.path().join("old-1.4.8/runtime");
        std::fs::create_dir_all(&old).unwrap();
        for name in game_tools::HOST_FILES {
            std::fs::write(old.join(name), b"old").unwrap();
        }
        let settings = json!({"rust_runtime_dir":old});
        let bundled = root.path().join("new-1.5.8/runtime");
        assert_eq!(runtime_path(&settings, Some(bundled.clone())), bundled);
        assert_eq!(runtime_path(&settings, None), old);
    }

    use super::*;
    #[test]
    fn report_errors_show_nested_reasons_and_paths_without_expanding_or_copying() {
        let mut panel = ToolsPanel::default();
        panel.present(
            "操作未完成",
            json!({
                "error":"读取素材失败：decoder returned exit code 1",
                "paths":["C:/作品/audio/voice.wav"],
                "findings":[{"issues":[{"error":"嵌套错误：audio source missing"}]}]
            }),
        );
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 1000.0),
                )),
                ..Default::default()
            },
            |ctx| panel.show_dialog(ctx, &Project::new()),
        );
        let update = output.platform_output.accesskit_update.unwrap();
        let text = update
            .nodes
            .iter()
            .filter_map(|(_, node)| node.label().or_else(|| node.value()))
            .collect::<Vec<_>>()
            .join("\n");
        for detail in ["素材无法使用", "C:/作品/audio/voice.wav", "开发者"] {
            assert!(text.contains(detail), "{text}");
        }
        assert!(panel.report["error"]
            .as_str()
            .unwrap()
            .contains("exit code 1"));
        assert!(output.platform_output.commands.is_empty());
    }
    #[test]
    fn startup_host_sync_reports_changes_and_errors_without_a_noop_dialog() {
        for (result, opens) in [
            (Ok(json!({"changed":false})), false),
            (Ok(json!({"changed":true})), false),
            (Err("游戏正在运行".to_owned()), true),
        ] {
            let mut panel = ToolsPanel::default();
            let (tx, rx) = mpsc::channel();
            panel.job = Some(rx);
            panel.job_title = "同步游戏 Host".into();
            panel.report_open = false;
            tx.send(JobEvent::Finished(result)).unwrap();
            panel.poll(&egui::Context::default());
            assert_eq!(panel.report_open, opens);
            assert!(panel.job.is_none());
        }
    }

    #[test]
    fn effect_capture_reports_queue_cached_directories_in_order_and_preserve_partial_errors() {
        let mut panel = ToolsPanel::default();
        let ctx = egui::Context::default();
        let (tx, rx) = mpsc::channel();
        panel.job = Some(rx);
        tx.send(JobEvent::Finished(Ok(json!({"ok":true,"cached":true,
            "effect_libraries":["cache/first","cache/second"]}))))
            .unwrap();
        panel.poll(&ctx);
        assert_eq!(
            panel.take_effect_library(),
            Some((PathBuf::from("cache/first"), false))
        );
        assert_eq!(
            panel.take_effect_library(),
            Some((PathBuf::from("cache/second"), false))
        );
        assert!(panel.take_effect_library().is_none());
        let (tx, rx) = mpsc::channel();
        panel.job = Some(rx);
        tx.send(JobEvent::Finished(Ok(
            json!({"ok":false,"partial":true,"error":"cancelled capture",
            "effect_library":"cache/completed"}),
        )))
        .unwrap();
        panel.poll(&ctx);
        assert_eq!(panel.report["ok"], false);
        assert_eq!(panel.report["error"], "cancelled capture");
        assert_eq!(
            panel.take_effect_library(),
            Some((PathBuf::from("cache/completed"), true))
        );
        assert!(panel.report_open);
    }
    #[cfg(windows)]
    #[test]
    fn windows_game_tools_work_with_an_unusable_system_temp() {
        const SANDBOX: &str = "LOM_MODKIT_TEMP_REGRESSION_ROOT";
        let Some(root) = std::env::var_os(SANDBOX).map(PathBuf::from) else {
            // Isolate process-wide TEMP settings from the rest of the test suite.
            let dir = tempfile::tempdir().unwrap();
            let blocked = dir.path().join("unusable-system-temp");
            std::fs::write(&blocked, b"not a directory").unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "tools_panel::tests::windows_game_tools_work_with_an_unusable_system_temp",
                    "--nocapture",
                ])
                .env(SANDBOX, dir.path())
                .env("TEMP", &blocked)
                .env("TMP", &blocked)
                .env("LOCALAPPDATA", dir.path().join("user-cache"))
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        };
        let error =
            tempfile::NamedTempFile::new().expect_err("system TEMP must actually be unusable");
        println!("system TEMP failure: {error}");
        let workspace = lom_core::workdir::create().unwrap();
        assert!(workspace.path().starts_with(root.join("user-cache")));
        let game = root.join("synthetic-game");
        std::fs::create_dir_all(game.join("Mortal_Data/Managed")).unwrap();
        let mut pe = vec![0u8; 70];
        pe[..2].copy_from_slice(b"MZ");
        pe[60..64].copy_from_slice(&64u32.to_le_bytes());
        pe[64..68].copy_from_slice(b"PE\0\0");
        pe[68..70].copy_from_slice(&0x8664u16.to_le_bytes());
        std::fs::write(game.join("Mortal.exe"), pe).unwrap();
        for name in game_tools::BEPINEX_FILES {
            let path = game.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"synthetic loader dependency").unwrap();
        }
        let runtime = root.join("runtime-fixture");
        std::fs::create_dir(&runtime).unwrap();
        for name in game_tools::HOST_FILES {
            std::fs::write(runtime.join(name), b"synthetic host").unwrap();
        }
        assert_eq!(
            game_tools::install_runtime(&game, &runtime).unwrap()["changed"],
            true
        );
        assert_eq!(
            game_tools::install_runtime(&game, &runtime).unwrap()["changed"],
            false
        );
        steam_launch_fix(&game).unwrap();
        assert!(game_tools::steam_launch_fix_applied(&game).unwrap());
        let preview = prepare_preview(&Project::new(), "main", "say1").unwrap();
        let package = root.join("preview.lommod");
        preview.export(&package).unwrap();
        let installed = game_tools::install_mod(&game, &package, true).unwrap();
        assert!(installed.is_file());
        game_tools::request_preview(&game, "main", "say1").unwrap();
        println!("user-cache workspace, host install/no-op, Steam fix, preview export, package validation/install and preview request succeeded without system TEMP");
    }
    fn wait_for_mod_scan(panel: &mut ToolsPanel) {
        let ctx = egui::Context::default();
        let start = std::time::Instant::now();
        while panel.mod_scan.is_some() {
            assert!(start.elapsed().as_secs() < 60, "MOD scan did not finish");
            panel.poll(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(panel.mods_error, None);
    }

    #[test]
    fn mod_refresh_discards_old_directory_and_coalesces_repeated_requests() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        std::fs::create_dir_all(game.join("Mortal_Data/Managed")).unwrap();
        std::fs::write(game.join("Mortal.exe"), b"fixture").unwrap();
        let project = Project::new();
        let installed = crate::game_setup::install_project(&game, &project).unwrap();
        let file = PathBuf::from(installed["path"].as_str().unwrap());
        std::fs::copy(&file, file.with_file_name("same-id.lommod")).unwrap();
        let mut panel = ToolsPanel::default();
        panel.game = game;
        panel.refresh_installation();
        assert!(panel.mod_scan.is_none());
        assert!(panel.installation.is_some());
        let (tx, rx) = mpsc::channel();
        panel.mod_scan = Some(rx);
        panel.refresh_game();
        panel.refresh_game();
        assert!(panel.rescan_mods);
        tx.send(Ok(InstalledMods {
            rows: vec![json!({"path":"old-directory/previous.lommod"})],
            ..InstalledMods::default()
        })).unwrap();
        panel.poll(&egui::Context::default());
        assert!(panel.mods.rows.is_empty());
        assert!(!panel.rescan_mods);
        wait_for_mod_scan(&mut panel);
        assert_eq!(panel.mods.rows.len(), 2);
        assert!(panel.mods.duplicate_ids.contains(project.manifest["id"].as_str().unwrap()));
        assert!(!panel.mods.conflicts.is_empty());
    }

    #[test]
    #[ignore = "requires LOM_MOD_SCAN_BENCH with an isolated game and installed packages"]
    fn profile_mod_refresh() {
        let mut panel = ToolsPanel::default();
        panel.game = PathBuf::from(std::env::var_os("LOM_MOD_SCAN_BENCH").unwrap());
        let start = std::time::Instant::now();
        panel.refresh_installation();
        let (rows, conflicts) = game_tools::mods_with_conflicts(&panel.game).unwrap();
        let sync = start.elapsed();
        let start = std::time::Instant::now();
        panel.refresh_game();
        let dispatch = start.elapsed();
        assert!(panel.mod_scan.is_some());
        wait_for_mod_scan(&mut panel);
        let total = start.elapsed();
        assert!(!rows.is_empty());
        assert_eq!(rows, panel.mods.rows);
        assert_eq!(conflicts.len(), panel.mods.conflicts.len());
        println!("packages={} findings={} synchronous={sync:?} dispatch={dispatch:?} completed={total:?}",
            rows.len(), conflicts.len());
    }

    #[test]
    fn mod_rows_survive_other_reports_and_refresh_after_toggle() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        std::fs::create_dir_all(game.join("Mortal_Data/Managed")).unwrap();
        std::fs::write(game.join("Mortal.exe"), b"fixture").unwrap();
        let project = Project::new();
        crate::game_setup::install_project(&game, &project).unwrap();
        let mut panel = ToolsPanel::default();
        panel.game = game;
        panel.refresh_game();
        wait_for_mod_scan(&mut panel);
        assert_eq!(panel.mods.rows.len(), 1);
        let row = panel.mods.rows[0].clone();
        panel.present("项目统计", json!({"nodes":2}));
        assert_eq!(panel.mods.rows[0], row);
        let path = std::path::Path::new(row["path"].as_str().unwrap());
        game_tools::set_enabled(&panel.game, path, false).unwrap();
        panel.refresh_game();
        wait_for_mod_scan(&mut panel);
        assert_eq!(panel.mods.rows.len(), 1);
        assert_eq!(panel.mods.rows[0]["enabled"], false);
        assert_eq!(panel.report_title, "项目统计");
        assert_eq!(panel.report["nodes"], 2);
    }
    #[test]
    fn game_readiness_requires_complete_configuration_and_distinguishes_warnings() {
        let mut panel = ToolsPanel::default();
        assert!(!panel.game_ready());
        panel.installation =
            Some(json!({"steam_ready":true,"findings":[{"severity":"ok","fixable":false}]}));
        assert!(panel.game_ready());
        panel.installation.as_mut().unwrap()["findings"][0] =
            json!({"severity":"warning","fixable":false});
        assert!(
            panel.game_ready(),
            "nonfixable warnings must remain visible without an endless setup loop"
        );
        panel.installation.as_mut().unwrap()["findings"][0]["fixable"] = json!(true);
        assert!(!panel.game_ready());
        panel.installation.as_mut().unwrap()["findings"][0] =
            json!({"severity":"error","fixable":false});
        assert!(!panel.game_ready());
        panel.installation.as_mut().unwrap()["findings"][0] =
            json!({"severity":"ok","fixable":false});
        panel.installation.as_mut().unwrap()["steam_ready"] = json!(false);
        assert!(!panel.game_ready());
    }
    #[test]
    fn failed_setup_reloads_current_installation_without_overwriting_its_error() {
        let mut panel = ToolsPanel::default();
        panel.game = PathBuf::new();
        Arc::get_mut(&mut panel.mods).unwrap().rows = vec![json!({"path":"old-game/mod.lommod"})];
        panel.refresh_after_job = true;
        let (tx, rx) = mpsc::channel();
        panel.job = Some(rx);
        panel.job_title = "一键配置游戏".into();
        tx.send(JobEvent::Finished(Err("fixture download failure".into())))
            .unwrap();
        panel.poll(&egui::Context::default());
        assert_eq!(panel.report["error"], "fixture download failure");
        assert!(panel.mods.rows.is_empty());
        assert!(panel.installation.is_none());
        assert!(!panel.refresh_after_job);
        assert!(panel.report_open);
    }
    #[test]
    fn background_completion_reopens_result_after_progress_was_dismissed() {
        let ctx = egui::Context::default();
        let mut panel = ToolsPanel::default();
        let (tx, rx) = mpsc::channel();
        panel.job = Some(rx);
        panel.job_title = "一键提取游戏资产".into();
        panel.report_open = false;
        tx.send(JobEvent::Progress(json!({"done":10,"total":30})))
            .unwrap();
        panel.poll(&ctx);
        assert_eq!(panel.progress["done"], 10);
        assert!(!panel.report_open);
        // Another tool may have displayed a result while the job was minimized.
        panel.present("项目统计", json!({"nodes":20}));
        panel.report_open = false;
        tx.send(JobEvent::Finished(Ok(
            json!({"exported":29,"failed":1,"output_dir":"fixture-cache"}),
        )))
        .unwrap();
        panel.poll(&ctx);
        assert!(panel.report_open);
        assert!(panel.job.is_none());
        assert_eq!(panel.report_title, "一键提取游戏资产");
        assert_eq!(
            panel.take_preview_library(),
            Some(PathBuf::from("fixture-cache"))
        );
        assert!(panel.take_preview_library().is_none());
    }
    #[test]
    fn failed_jobs_and_disconnections_never_replace_preview_library() {
        let mut panel = ToolsPanel::default();
        let ctx = egui::Context::default();
        let (tx, rx) = mpsc::channel();
        panel.job = Some(rx);
        tx.send(JobEvent::Finished(Err(crate::i18n::key(
            "common.quick.cancelled",
        ))))
        .unwrap();
        panel.poll(&ctx);
        assert_eq!(panel.report["error"], "已取消");
        assert!(panel.take_preview_library().is_none());
        let (tx, rx) = mpsc::channel();
        panel.job = Some(rx);
        drop(tx);
        panel.poll(&ctx);
        assert!(panel.report["error"].is_string());
        assert!(panel.take_preview_library().is_none());
    }
    #[test]
    fn report_navigation_resolves_only_existing_targets() {
        let p = Project::new();
        let node = p.stories["main"]["nodes"][0]["id"].as_str().unwrap();
        let report = json!([
            {"story_id":"main","node_id":node,"message":"missing voice"},
            {"story":"main","node":node,"text":"line"},
            {"story_id":"main","message":"chapter issue"},
            {"story_id":"","message":"manifest issue"},
            {"story_id":"missing","node_id":node},
            {"story_id":"main","node_id":"missing"}
        ]);
        let mut result = Vec::new();
        collect_locations(&report, &p, &mut result);
        assert_eq!(
            result,
            vec![
                (
                    crate::error_location::Destination::Story("main".into(), Some(node.into())),
                    "missing voice".into()
                ),
                (
                    crate::error_location::Destination::Story("main".into(), Some(node.into())),
                    "line".into()
                ),
                (
                    crate::error_location::Destination::Story("main".into(), None),
                    "chapter issue".into()
                ),
            ]
        );
    }
    #[test]
    fn preview_package_restores_camera_switches_before_selected_step() {
        let mut project = Project::new();
        project.stories.insert(
            "main".into(),
            json!({"id":"main","start":"on","nodes":[
            {"id":"on","type":"camera","name":"stage-memory","active":true},
            {"id":"off","type":"camera","name":"stage-dream","active":false},
            {"id":"target","type":"say","mode":"narrative","text":"test"},
            {"id":"end","type":"end"}]}),
        );
        let original = project.clone();
        let preview = prepare_preview(&project, "main", "target").unwrap();
        assert_eq!(project, original);
        let story = &preview.stories["main"];
        lom_core::validate::validate_story(story).unwrap();
        let lua = lom_core::codegen::compile_story(story, None, None, None).unwrap();
        let nodes = story["nodes"].as_array().unwrap();
        let prelude = &nodes[4..];
        assert_eq!(prelude.len(), 2);
        assert_eq!(prelude[0]["active"], true);
        assert_eq!(prelude[1]["active"], false);
        assert_eq!(prelude[1]["goto"], "target");
        assert!(lua.contains("maincamera.ActiveVolume(\"stage-memory\", 1)"));
        assert!(lua.contains("maincamera.ActiveVolume(\"stage-dream\", 0)"));
    }
    #[test]
    fn f5_reconstructs_local_flag_writes_but_never_invents_an_earlier_chapter() {
        let mut project = Project::new();
        project.stories.clear();
        project.stories.insert(
            "a".into(),
            json!({"id":"a","start":"before","nodes":[
                {"id":"before","type":"wait","seconds":0.1},
                {"id":"write","type":"custom_flag","key":"test_flag","op":"set","value":1},
                {"id":"leave","type":"end","next_script":"b"}
            ]}),
        );
        for (id, next) in [("b", "c"), ("c", "d")] {
            project.stories.insert(
                id.into(),
                json!({"id":id,"start":"next","nodes":[{"id":"next","type":"end","next_script":next}]}),
            );
        }
        project.stories.insert(
            "d".into(),
            json!({"id":"d","start":"gate","nodes":[
                {"id":"gate","type":"custom_flag_check","key":"test_flag","op":"==","value":1,
                 "success":"yes","failure":"no"},
                {"id":"yes","type":"end"},{"id":"no","type":"end"}
            ]}),
        );
        for (script, node, branch, expected) in [
            ("a", "before", "yes", 1),
            ("a", "leave", "yes", 1),
            ("b", "next", "no", 0),
            ("d", "gate", "no", 0),
        ] {
            let preview = prepare_preview(&project, script, node).unwrap();
            let cases = json!([{"name":node,"story":script,"assert":{
                "reaches_node":branch,"custom_flags":{"test_flag":expected}
            }}]);
            let result = lom_core::analysis::run_story_tests(&preview.stories, &cases).unwrap();
            assert_eq!(result[0]["status"], "pass", "{script}/{node}: {result}");
        }
    }

    #[test]
    fn chapter_start_preview_does_not_reconstruct_unreachable_earlier_steps() {
        let mut project = Project::new();
        project.stories.insert(
            "main".into(),
            json!({"id":"main","start":"intro","nodes":[
            {"id":"unused","type":"camera","name":"stage-memory","active":true},
            {"id":"intro","type":"say","mode":"narrative","text":"开场"},
            {"id":"end","type":"end"}]}),
        );
        let preview = prepare_preview(&project, "main", "intro").unwrap();
        assert_eq!(preview.stories["main"], project.stories["main"]);
    }
    #[test]
    fn preview_package_reconstructs_stage_without_mutating_author_project() {
        let mut project = Project::new();
        project.stories.insert("main".into(),json!({"id":"main","story_schema":2,"start":"show1","nodes":[{"id":"show1","type":"show","character":"player","position":"M"},{"id":"move1","type":"move","character":"player","from":"M","to":"L","duration":1},{"id":"end1","type":"end"}]}));
        let before = project.clone();
        let preview = prepare_preview(&project, "main", "move1").unwrap();
        assert_eq!(project, before);
        assert_eq!(preview.manifest["id"], game_tools::PREVIEW_ID);
        let story = &preview.stories["main"];
        assert!(story["start"].as_str().unwrap().starts_with("zz_playtest_"));
        let prelude = story["nodes"].as_array().unwrap().last().unwrap();
        assert_eq!(prelude["type"], "show");
        assert_eq!(prelude["position"], "M");
        assert_eq!(prelude["goto"], "move1");
        lom_core::validate::validate_story(story).unwrap();
    }
    #[test]
    fn content_copy_checks_all_collisions_before_applying_any_asset() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("assets/user/image/test.pic");
        std::fs::create_dir_all(&folder).unwrap();
        let meta = json!({"schema":1,"content_schema":1,"id":"test.pic","type":"image","name":"Test","files":{"main":"main.png"}});
        std::fs::write(
            folder.join("content.json"),
            lom_core::stable_json(&meta).unwrap(),
        )
        .unwrap();
        std::fs::write(folder.join("main.png"), b"fixture image bytes").unwrap();
        let mut p = Project::new();
        p.assets.insert(
            "assets/user/image/test.pic/main.png".into(),
            b"original".to_vec(),
        );
        let before = p.clone();
        assert!(copy_content_to_project(dir.path(), "test.pic", &mut p).is_err());
        assert_eq!(p, before);
        p.assets.clear();
        copy_content_to_project(dir.path(), "test.pic", &mut p).unwrap();
        assert_eq!(p.assets.len(), 2);
    }
}
