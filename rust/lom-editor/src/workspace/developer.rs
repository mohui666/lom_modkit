//! Per-project developer tools. Independent of the document and the undo journal.
use super::*;
use crate::i18n::key;
use anyhow::{ensure, Result};
use lom_core::devtools;
use std::sync::mpsc;

pub(crate) mod chrome;
mod routes;
mod session;
mod source;
mod tasks;
mod tests_panel;
mod versions;

fn jump(app: &mut App, ui: &mut egui::Ui, s: &str, id: &str) {
    let text = if id.is_empty() {
        s.to_string()
    } else {
        format!("{s}/{id}")
    };
    if ui
        .add_enabled(
            app.project.stories.contains_key(s),
            egui::Button::new(short(&text, 30)).small(),
        )
        .on_hover_text(&text)
        .clicked()
    {
        app.go_to_problem(
            ui.ctx(),
            crate::error_location::Destination::Story(
                s.into(),
                (!id.is_empty()).then(|| id.into()),
            ),
        );
    }
}
fn pretty(ui: &mut egui::Ui, value: &Value) {
    let s = serde_json::to_string_pretty(value).unwrap_or_default();
    if ui.small_button(key("dev.copy")).clicked() {
        ui.ctx().copy_text(s.clone());
    }
    ui.monospace(if s.chars().nth(5500).is_some() {
        format!("{}…", s.chars().take(5500).collect::<String>())
    } else {
        s
    });
}
fn report(ui: &mut egui::Ui, value: &impl serde::Serialize) -> Result<()> {
    named_report(ui, value, "dev.save_report")
}
fn named_report(ui: &mut egui::Ui, value: &impl serde::Serialize, label: &str) -> Result<()> {
    if ui.button(key(label)).clicked() {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("JSON", &["json"])
            .set_file_name("report.json")
            .save_file()
        {
            let file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
                .context("请选择新的报告文件名")?;
            serde_json::to_writer_pretty(&file, value)?;
        }
    }
    Ok(())
}

/// Only immutable snapshots cross the thread boundary. Never wait for a job
/// during a repaint, and never apply its results to a different revision.
struct Job<T> {
    revision: u64,
    receiver: Option<mpsc::Receiver<Result<T>>>,
    value: Option<T>,
}
impl<T> Default for Job<T> {
    fn default() -> Self {
        Self {
            revision: 0,
            receiver: None,
            value: None,
        }
    }
}
impl<T: Send + 'static> Job<T> {
    fn start(
        &mut self,
        ctx: &egui::Context,
        revision: u64,
        run: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<()> {
        ensure!(self.receiver.is_none(), "请等待当前任务完成");
        let (tx, rx) = mpsc::sync_channel(1);
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("lom-dev".into())
            .spawn(move || {
                if tx.send(run()).is_ok() {
                    ctx.request_repaint();
                }
            })?;
        self.receiver = Some(rx);
        self.revision = revision;
        self.value = None;
        Ok(())
    }
    fn busy(&self) -> bool {
        self.receiver.is_some()
    }
    fn poll(&mut self, ui: &mut egui::Ui) -> Result<()> {
        self.try_finish()?;
        if self.busy() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(key("dev.running"));
            });
        }
        Ok(())
    }
    fn try_finish(&mut self) -> Result<()> {
        let Some(rx) = &self.receiver else {
            return Ok(());
        };
        match rx.try_recv() {
            Ok(v) => {
                self.receiver = None;
                self.value = Some(v?);
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.receiver = None;
                anyhow::bail!("后台任务意外结束，请重试");
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
        Ok(())
    }
}
fn save_copy(ui: &mut egui::Ui, job: &mut Job<PathBuf>, project: &Project, rev: u64) -> Result<()> {
    if ui
        .add_enabled(!job.busy(), egui::Button::new(key("dev.save_copy")))
        .clicked()
    {
        if let Some(path) = rfd::FileDialog::new()
            .set_title(key("dev.save_copy"))
            .set_file_name(project.manifest["id"].as_str().unwrap_or("copy"))
            .save_file()
        {
            let mut copy = project.clone();
            job.start(ui.ctx(), rev, move || {
                devtools::save_new(&mut copy, &path)?;
                Ok(path)
            })?;
        }
    }
    job.poll(ui)?;
    if let Some(path) = job.value.as_ref() {
        ui.label(format!("{}  {}", key("dev.done"), path.display()));
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Hash)]
pub(super) enum Page {
    #[default]
    Authoring,
    Debug,
    Media,
    Tests,
    Project,
    Tools,
}
const PAGES: [(Page, &str, &str); 6] = [
    (Page::Authoring, "dev.authoring", "dev-authoring"),
    (Page::Debug, "dev.debug", "dev-debug"),
    (Page::Media, "dev.media", "dev-media"),
    (Page::Tests, "dev.tests", "dev-tests"),
    (Page::Project, "dev.project", "dev-project"),
    (Page::Tools, "dev.tools", "dev-tools"),
];

#[derive(Default)]
pub(super) struct Developer {
    open: bool,
    floating: bool,
    page: Page,
    tests: tests_panel::Testing,
    versions: versions::Versions,
    source: source::Source,
    session: session::Session,
    tasks: tasks::Tasks,
    tool_page: usize,
    confirm: Option<(Option<crate::play_bundle::Format>, Vec<String>)>,
}
impl App {
    pub(super) fn developer_pending(&self) -> bool {
        self.developer.open && self.developer.page == Page::Tests && self.developer.tests.pending()
    }
    pub(super) fn has_dev_draft(&self) -> bool {
        self.developer.source.pending() || self.has_authoring_draft()
    }
    // A draft may change without advancing the committed document revision.
    // Never pass off an older snapshot as a copy of the current work.
    fn snapshot_has_drafts(&self) -> bool {
        self.content_panel.has_pending() || self.advanced.has_pending() || self.has_dev_draft()
    }
    fn snapshot_is_current(&self, revision: u64) -> bool {
        self.document_revision == revision && !self.snapshot_has_drafts()
    }
    fn prepare_dev_snapshot(&mut self) -> bool {
        self.dev_ready_to_write() && self.apply_pending_drafts()
    }
    pub(super) fn dev_source_recovery(&self) -> Value {
        self.developer.source.recovery()
    }
    pub(super) fn restore_dev_source(&mut self, data: &Value) {
        if let Some(source) = source::Source::recovered(self, data) {
            self.developer.source = source;
            self.developer.page = Page::Tools;
            self.developer.tool_page = 0;
            self.developer.open = true;
        }
    }
    pub(super) fn dev_ready_to_write(&mut self) -> bool {
        if !self.authoring_ready_to_write() {
            return false;
        }
        if !self.has_dev_draft() {
            return true;
        }
        self.developer.page = Page::Tools;
        self.developer.open = true;
        self.developer.tool_page = 0;
        self.status = key("dev.dirty");
        false
    }
    pub(super) fn close_dev_session(&mut self) {
        self.developer.session = session::Session::default();
        self.developer.tasks.cancel_play();
    }
    fn open_dev(&mut self, page: Page) {
        if !self.apply_pending_drafts() {
            return;
        }
        self.developer.page = page;
        self.developer.open = true;
    }
    pub(super) fn open_dev_authoring(&mut self) {
        self.open_dev(Page::Authoring);
    }
    pub(super) fn open_dev_debugger(&mut self) {
        self.open_dev(Page::Debug);
    }
    pub(super) fn open_dev_media(&mut self) {
        self.open_dev(Page::Media);
    }
    pub(super) fn dev_capture(&mut self, name: &str) {
        if name == "dev-tasks" {
            self.developer.tool_page = 1;
            self.open_dev(Page::Tools);
        }
        if name == "dev-session" {
            self.developer.tool_page = 2;
            self.open_dev(Page::Tools);
        }
        if self.debug_lab.capture(name) {
            self.open_dev_debugger();
        }
        if let Some(tab) = name.strip_prefix("dev-authoring-") {
            self.authoring_lab.select(tab);
            self.open_dev_authoring();
        }
        if name == "dev-plan" || name == "dev-repro" {
            self.developer.tests.page = if name == "dev-plan" { 1 } else { 2 };
            self.open_dev(Page::Tests);
        }
        if let Some(n) = name
            .strip_prefix("dev-media-")
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|i| *i < 8)
        {
            self.media_lab_select(n);
            self.open_dev_media();
        }
        if let Some(&(page, _, _)) = PAGES.iter().find(|(_, _, id)| *id == name) {
            self.open_dev(page);
        }
    }
    pub(super) fn dev_check_export(&mut self, format: Option<crate::play_bundle::Format>) -> bool {
        if !self.dev_ready_to_write() {
            return false;
        }
        let warnings = export_warnings(&self.project);
        if warnings.is_empty() {
            return true;
        }
        self.developer.confirm = Some((format, warnings));
        false
    }
    fn dev_export_dialog(&mut self, ctx: &egui::Context) {
        let Some((format, warnings)) = self.developer.confirm.take() else {
            return;
        };
        let mut action = None;
        let modal = egui::Modal::new("dev-export-warnings".into()).show(ctx, |ui| {
            ui.heading(key("dev.warn"));
            egui::ScrollArea::vertical()
                .max_height(260.)
                .show(ui, |ui| {
                    for msg in &warnings {
                        ui.label(msg);
                    }
                });
            ui.horizontal(|ui| {
                if ui.button(key("dev.cancel")).clicked() {
                    action = Some(false);
                }
                if ui.button(key("dev.proceed")).clicked() {
                    action = Some(true);
                }
            });
        });
        if action == Some(true) && self.apply_pending_drafts() {
            if warnings != export_warnings(&self.project) && !self.dev_check_export(format) {
                return;
            }
            if let Some(f) = format {
                self.export_player_confirmed(f);
            } else {
                self.export_confirmed();
            }
        } else if action.is_none() && !modal.should_close() {
            self.developer.confirm = Some((format, warnings));
        }
    }
    pub(super) fn developer_menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button(key("dev.menu"), |ui| {
            for (page, label, _) in PAGES {
                if ui
                    .selectable_label(
                        self.developer.open && page == self.developer.page,
                        key(label),
                    )
                    .clicked()
                {
                    ui.close();
                    self.open_dev(page);
                }
            }
            ui.separator();
            if ui
                .add(egui::Button::new(key("dev.toggle")).shortcut_text("Ctrl+Shift+D"))
                .clicked()
            {
                ui.close();
                self.toggle_developer();
            }
        });
    }
    pub(super) fn toggle_developer(&mut self) {
        if self.developer.open {
            self.developer.open = false;
        } else {
            self.open_dev(self.developer.page);
        }
    }
    pub(super) fn developer_frame(&mut self, ctx: &egui::Context) {
        if self.developer.tasks.busy() {
            let mut tasks = std::mem::take(&mut self.developer.tasks);
            tasks.frame(self);
            self.developer.tasks = tasks;
        }
        if self.developer.session.enabled() {
            let mut session = std::mem::take(&mut self.developer.session);
            session.frame(self, ctx);
            self.developer.session = session;
        }
        self.authoring_lab_frame(ctx);
        self.debug_lab_frame(ctx);
        self.media_lab_frame(ctx);
        self.dev_export_dialog(ctx);
        if !self.developer.open || self.movie.showing() || self.desk.is_some() {
            return;
        }
        let size = ctx.available_rect().size();
        if self.developer.floating {
            let mut open = true;
            egui::Window::new(key("dev.menu"))
                .id("developer-window".into())
                .open(&mut open)
                .default_size(size * 0.78)
                .resizable(true)
                .show(ctx, |ui| self.dev_contents(ui));
            self.developer.open &= open;
        } else {
            let max = (size.y - 282.).max(95.);
            let height = (size.y * 0.48).clamp(294., 500.).min(max);
            let visuals = &ctx.style().visuals;
            let fill = if visuals.panel_fill == egui::Color32::TRANSPARENT {
                visuals.window_fill
            } else {
                visuals.window_fill.lerp_to_gamma(visuals.panel_fill, 0.5)
            };
            egui::TopBottomPanel::bottom("developer-dock")
                .resizable(true)
                .frame(
                    egui::Frame::NONE
                        .fill(fill)
                        .inner_margin(egui::Margin::symmetric(12, 8)),
                )
                .default_height(height)
                .height_range(94.0..=max)
                .show(ctx, |ui| self.dev_contents(ui));
        }
    }
    fn dock_controls(&mut self, ui: &mut egui::Ui) {
        if ui
            .small_button(key(if self.developer.floating {
                "dev.dock"
            } else {
                "dev.float"
            }))
            .clicked()
        {
            self.developer.floating = !self.developer.floating;
        }
        if ui
            .small_button(key("dev.close"))
            .on_hover_text("Ctrl+Shift+D")
            .clicked()
        {
            self.developer.open = false;
        }
    }
    fn dev_contents(&mut self, ui: &mut egui::Ui) {
        chrome::tune(ui);
        let size = ui.available_size();
        if size.y < 278. || size.x < 820. {
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("dev-page")
                    .selected_text(key(PAGES
                        .iter()
                        .find(|(page, _, _)| *page == self.developer.page)
                        .map_or("dev.menu", |entry| entry.1)))
                    .show_ui(ui, |ui| {
                        for (page, label, _) in PAGES {
                            if ui
                                .selectable_label(self.developer.page == page, key(label))
                                .clicked()
                            {
                                self.open_dev(page);
                            }
                        }
                    });
                self.dock_controls(ui);
            });
            self.dev_body(ui);
            return;
        }
        // A separate navigation column keeps the selected section and window
        // controls visible even if a long report scrolls out of view.
        let rail = if size.x >= 1150. { 164. } else { 148. };
        let row_height = if size.y >= 340. { 36. } else { 30. };
        let gap = 14.;
        ui.spacing_mut().item_spacing.x = gap;
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(rail, size.y),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(rail);
                    ui.spacing_mut().item_spacing = egui::vec2(6., 4.);
                    ui.add_space(4.);
                    ui.horizontal(|ui| {
                        ui.add_space(8.);
                        chrome::title(ui, key("dev.menu"));
                    });
                    ui.add_space(3.);
                    for (page, label, _) in PAGES {
                        let icon = match page {
                            Page::Authoring => "edit",
                            Page::Debug => "play",
                            Page::Media => "image",
                            Page::Tests => "graph",
                            Page::Project => "list",
                            Page::Tools => "code",
                        };
                        if chrome::nav_row(
                            ui,
                            &key(label),
                            "",
                            icon,
                            self.developer.page == page,
                            row_height,
                        )
                        .clicked()
                        {
                            self.open_dev(page);
                        }
                    }
                    ui.add_space(5.);
                    ui.horizontal_wrapped(|ui| self.dock_controls(ui));
                },
            );
            let rest = (size.x - rail - gap).max(1.);
            ui.allocate_ui_with_layout(
                egui::vec2(rest, size.y),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(rest);
                    ui.spacing_mut().item_spacing.x = 10.;
                    self.dev_body(ui);
                },
            );
        });
    }
    fn dev_body(&mut self, ui: &mut egui::Ui) {
        let page = self.developer.page;
        egui::ScrollArea::vertical()
            .id_salt(("developer-body", page))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.push_id(page, |ui| match page {
                    Page::Authoring => self.authoring_lab_ui(ui),
                    Page::Debug => self.debug_lab_ui(ui),
                    Page::Media => self.media_lab_ui(ui),
                    Page::Tests => {
                        let mut tab = std::mem::take(&mut self.developer.tests);
                        if let Err(e) = tab.show(self, ui) {
                            self.error = Some(crate::error_ui::capture(e));
                        }
                        self.developer.tests = tab;
                    }
                    Page::Project => {
                        let mut tab = std::mem::take(&mut self.developer.versions);
                        if let Err(e) = tab.show(self, ui) {
                            self.error = Some(crate::error_ui::capture(e));
                        }
                        self.developer.versions = tab;
                    }
                    Page::Tools => {
                        chrome::tabs(
                            ui,
                            &mut self.developer.tool_page,
                            &[
                                (0, key("dev.json")),
                                (1, key("dev.tasks")),
                                (2, key("dev.session")),
                            ],
                        );
                        match self.developer.tool_page {
                            1 => {
                                let mut tab = std::mem::take(&mut self.developer.tasks);
                                if let Err(e) = chrome::limit(ui, 840., |ui| {
                                    chrome::pane(ui, |ui| tab.show(self, ui))
                                }) {
                                    self.error = Some(crate::error_ui::capture(e));
                                }
                                self.developer.tasks = tab;
                            }
                            2 => {
                                let mut tab = std::mem::take(&mut self.developer.session);
                                if let Err(e) = chrome::limit(ui, 830., |ui| {
                                    chrome::pane(ui, |ui| tab.show(self, ui))
                                }) {
                                    self.error = Some(crate::error_ui::capture(e));
                                }
                                self.developer.session = tab;
                            }
                            _ => {
                                let mut tab = std::mem::take(&mut self.developer.source);
                                if let Err(e) = chrome::limit(ui, 1030., |ui| {
                                    chrome::pane(ui, |ui| tab.show(self, ui))
                                }) {
                                    self.error = Some(crate::error_ui::capture(e));
                                }
                                self.developer.source = tab;
                            }
                        }
                    }
                });
            });
    }
}

pub(super) fn export_warnings(project: &Project) -> Vec<String> {
    let mut rows = Vec::new();
    for (sid, s) in &project.stories {
        for (first, last) in lom_core::authoring_lab::disabled_ranges(s) {
            rows.push(format!(
                "{} · {sid} / {first} … {last}",
                key("dev.disabled")
            ));
        }
    }
    for file in media_lab::placeholders(project) {
        rows.push(format!("{} · {file}", key("dev.placeholder")));
    }
    rows
}
