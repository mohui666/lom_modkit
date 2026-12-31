//! Per-tab media tools. Files selected on disk are input only. Changes are
//! staged in the same asset index as the content form and enter normal undo.
mod aliases;
mod assets;
mod audio;
mod cast;
mod checks;
mod scene;
mod sources;
mod tracks;
mod watch;

pub(crate) fn decode_content_image(data: &[u8], ext: &str) -> anyhow::Result<image::DynamicImage> {
    assets::image(data, ext)
}

#[cfg(test)]
mod tests;

use super::*;
use crate::i18n::key_ref;
use crate::workspace::developer::chrome;
use anyhow::{ensure, Result};
use lom_core::project::{Asset, Assets};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};

const TABS: [&str; 8] = [
    "media_lab.updates",
    "media_lab.placeholders",
    "media_lab.bulk",
    "media_lab.aliases",
    "media_lab.stage",
    "media_lab.tracks",
    "media_lab.volume",
    "media_lab.compare",
];
const COMPACT_TABS: [&str; 8] = [
    "media_lab.updates_short",
    "media_lab.placeholder_short",
    "media_lab.bulk_short",
    "media_lab.alias_short",
    "media_lab.stage_short",
    "media_lab.tracks_short",
    "media_lab.sound_short",
    "media_lab.sizes_short",
];
pub(super) fn launcher() -> &'static str {
    key_ref("media_lab.launcher")
}

pub(crate) fn placeholders(project: &Project) -> Vec<String> {
    assets::placeholders(&project.assets)
}
#[derive(Default)]
pub(super) struct MediaLab {
    page: usize,
    session: Option<Box<Studio>>,
}

#[derive(Default)]
struct Studio {
    index: assets::Index,
    sources: sources::Sources,
    placeholder: assets::Placeholder,
    cast: cast::Cast,
    scene: scene::Scene,
    tracks: tracks::Tracks,
    audio: audio::Audio,
    audition: crate::audio::Player,
    active_page: usize,
    checks: checks::Sizes,
    message: String,
    error: String,
    visited: Option<u64>,
}
impl Studio {
    fn suspend(&mut self) {
        self.visited = None;
        if self.audition.playing() {
            self.audition.stop();
        }
        self.scene.suspend();
        self.sources.suspend();
        self.checks.suspend();
    }
}

impl App {
    pub(super) fn media_lab_select(&mut self, idx: usize) {
        self.media_lab.page = idx.min(TABS.len() - 1);
        if let Some(s) = &mut self.media_lab.session {
            s.error.clear();
            s.message.clear();
            if idx == 0 {
                s.sources.focus = Some(self.asset_selection.clone());
            }
        }
    }

    pub(super) fn suspend_media_lab(&mut self) {
        if let Some(s) = &mut self.media_lab.session {
            s.suspend();
        }
    }

    pub(super) fn media_lab_frame(&mut self, ctx: &egui::Context) {
        let Some(s) = &mut self.media_lab.session else {
            return;
        };
        if s.visited
            .is_some_and(|frame| frame.saturating_add(1) < ctx.cumulative_frame_nr())
        {
            s.suspend();
        } else if s.audition.playing() {
            if let Err(error) = s.audition.update() {
                s.error = format!("{error:#}");
                s.message.clear();
            }
            ctx.request_repaint_after(Duration::from_millis(60));
        }
        if let Some(status) = s.sources.tick(ctx, &self.project.assets) {
            match status {
                Ok(n) if n > 0 => {
                    self.status = format!("{} · {n}", key_ref("media_lab.updates_found"));
                }
                Err(e) => {
                    self.status = format!("{} · {e}", key_ref("media_lab.watch_paused"));
                    s.error = e;
                }
                _ => {}
            }
        }
    }

    pub(super) fn media_lab_ui(&mut self, ui: &mut egui::Ui) {
        let mut state = std::mem::take(&mut self.media_lab);
        let studio = state
            .session
            .get_or_insert_with(|| Box::new(Studio::default()));
        studio.visited = Some(ui.ctx().cumulative_frame_nr());
        studio.index.sync(&self.project.assets);
        // Leave the available space to the stage, timeline and visual comparisons.
        if matches!(state.page, 1 | 2 | 3 | 6) {
            ui.set_max_width(ui.available_width().min(1080.));
        }
        let names = if ui.available_width() < 820. {
            &COMPACT_TABS
        } else {
            &TABS
        };
        let tabs = names
            .iter()
            .enumerate()
            .map(|(i, key)| {
                let count = studio.sources.changes();
                let label = if i == 0 && count > 0 {
                    format!("{} · {count}", key_ref(key))
                } else {
                    key_ref(key).to_owned()
                };
                (i, label)
            })
            .collect::<Vec<_>>();
        if chrome::tabs(ui, &mut state.page, &tabs) {
            studio.error.clear();
            studio.message.clear();
        }
        if studio.active_page != state.page {
            studio.suspend();
            studio.active_page = state.page;
        }
        if !studio.error.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(ui.visuals().error_fg_color, &studio.error);
                if ui.small_button("×").clicked() {
                    studio.error.clear();
                }
            });
        } else if !studio.message.is_empty() {
            ui.label(RichText::new(&studio.message).color(shell::accent_for(ui.ctx())));
        }
        let result = ui
            .push_id(("media_lab", state.page), |ui| {
                if state.page == 0 {
                    return studio.sources.ui(
                        ui,
                        self,
                        &studio.index,
                        &mut studio.message,
                        &mut studio.audition,
                    );
                }
                pane(ui, |ui| match state.page {
                    1 => studio
                        .placeholder
                        .ui(ui, self, &studio.index, &mut studio.message),
                    2 => studio.cast.folder_ui(ui, self, &mut studio.message),
                    3 => studio.cast.alias_ui(ui, self, &mut studio.message),
                    4 => studio.scene.ui(ui, self, &mut studio.message),
                    5 => studio
                        .tracks
                        .ui(ui, self, &studio.index, &mut studio.message),
                    6 => studio.audio.ui(
                        ui,
                        self,
                        &studio.index,
                        &mut studio.message,
                        &mut studio.audition,
                    ),
                    _ => studio.checks.ui(ui, self),
                })
            })
            .inner;
        if let Err(e) = result {
            studio.error = format!("{e:#}");
            studio.message.clear();
        } else if !studio.message.is_empty() {
            studio.error.clear();
        }
        if let Some(next) = studio.sources.jump.take() {
            state.page = next;
            studio.message.clear();
            studio.error.clear();
            ui.ctx().request_repaint();
        }
        if let Some(file) = studio.placeholder.replace.take() {
            if let Some(row) = studio.index.files.iter().find(|m| m.path == file) {
                match studio.sources.choose_file(self, ui.ctx(), row) {
                    Ok(true) => {
                        state.page = 0;
                        studio.error.clear();
                        studio.message.clear();
                    }
                    Err(error) => {
                        studio.error = format!("{error:#}");
                        studio.message.clear();
                    }
                    _ => {}
                }
            }
        }
        self.media_lab = state;
    }
}

/// The stage renderer needs 120 logical pixels even for a thumbnail. Retain
/// that minimum by shrinking padding on shallow docks, never clipping the art.
fn pane<R>(ui: &mut egui::Ui, body: impl FnOnce(&mut egui::Ui) -> R) -> R {
    if ui.clip_rect().height() > 330. {
        return chrome::pane(ui, body);
    }
    chrome::surface(ui)
        .inner_margin(egui::Margin::symmetric(9, 4))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 5.;
            body(ui)
        })
        .inner
}

/// Keep the document and inspector next to one another on wide panes.
/// A single callback allows both sides to use the same preview/selection.
fn split(
    ui: &mut egui::Ui,
    ratio: f32,
    mut body: impl FnMut(&mut egui::Ui, bool) -> Result<()>,
) -> Result<()> {
    if ui.available_width() < 640. {
        body(ui, false)?;
        body(ui, true)?;
        return Ok(());
    }
    let total = (ui.available_width() - ui.spacing().item_spacing.x).max(0.);
    let first = (total * ratio).round();
    ui.horizontal_top(|ui| -> Result<()> {
        for (right, width) in [(false, first), (true, total - first)] {
            ui.allocate_ui_with_layout(
                egui::vec2(width, 0.),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_min_width(width);
                    body(ui, right)
                },
            )
            .inner?;
        }
        Ok(())
    })
    .inner
}

fn field<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}
fn nodes(v: &Value) -> &[Value] {
    v["nodes"].as_array().map(Vec::as_slice).unwrap_or_default()
}

fn still(app: &App) -> Preview {
    let mut v = app.preview.for_another_project(Path::new("."));
    v.resolution = app.preview.resolution;
    v.stage_only = true;
    v.legacy_character_rotation = app.preview.legacy_character_rotation;
    v
}

fn stage(
    ui: &mut egui::Ui,
    view: &mut Preview,
    p: &Project,
    story: &Value,
    (at, elapsed): (usize, Option<f64>),
    rev: u64,
    max_height: f32,
) {
    let width = ui.available_width().max(160.);
    let height = (width * view.resolution[1] as f32 / view.resolution[0].max(1) as f32)
        .min(max_height)
        .max(120.);
    ui.allocate_ui(Vec2::new(width, height), |ui| {
        ui.set_max_size(Vec2::new(width, height));
        if view.stage_only {
            let fill = ui
                .visuals()
                .window_fill()
                .lerp_to_gamma(ui.visuals().text_color(), 0.055);
            ui.painter().rect_filled(
                egui::Rect::from_min_size(ui.min_rect().min, Vec2::new(width, height)),
                5,
                fill,
            );
        }
        if at < nodes(story).len() {
            view.missing_images.clear();
            view.show_versioned(ui, p, story, at, elapsed, rev);
        }
    });
    if !view.missing_images.is_empty() {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!(
                "{} · {}",
                key_ref("media_lab.missing_images"),
                view.missing_images.len()
            ),
        )
        .on_hover_text(
            view.missing_images
                .iter()
                .take(12)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }
}

fn goto(app: &mut App, ui: &egui::Ui, chapter: &str, id: &str) {
    app.go_to_problem(
        ui.ctx(),
        crate::error_location::Destination::Story(chapter.to_owned(), Some(id.to_owned())),
    );
}

fn commit_assets(app: &mut App, base: &Assets, next: Assets, selected: Option<&str>) -> Result<()> {
    ensure!(
        app.apply_pending_drafts(),
        "{}",
        key_ref("media_lab.resolve_drafts")
    );
    ensure!(
        app.project.assets.same_index(base),
        "{}",
        key_ref("media_lab.asset_changed")
    );
    if next.same_index(base) {
        return Ok(());
    }
    lom_core::content::character_extensions(&next)?;
    app.track();
    app.flush();
    app.stop_preview();
    app.audio.stop();
    app.content_panel.reset();
    app.project.assets = next;
    if let Some(key) = selected {
        app.asset_selection = key.into();
    }
    app.asset_dirty = true;
    app.track();
    app.flush();
    Ok(())
}

fn apply_story(app: &mut App, story: Value) -> Result<()> {
    let revision = app.document_revision;
    ensure!(
        app.apply_pending_drafts(),
        "{}",
        key_ref("media_lab.resolve_drafts")
    );
    // A test draft can write chapter metadata. Don't overwrite it with a
    // story cloned before it was accepted.
    ensure!(
        revision == app.document_revision,
        "{}",
        key_ref("media_lab.project_changed")
    );
    ensure!(
        story["id"] == app.current,
        "{}",
        key_ref("media_lab.chapter_changed")
    );
    compile_with_assets(&app.project, &story)?;
    app.stop_preview();
    app.apply_story_edit(story)
}

/// A dropped job cannot write any project data. Cancellation is checked between
/// files and during long decodes. Results always carry their source asset index.
struct Job<T> {
    result: mpsc::Receiver<Result<T>>,
    cancel: Arc<AtomicBool>,
}
impl<T: Send + 'static> Job<T> {
    fn spawn(
        ctx: &egui::Context,
        run: impl FnOnce(&AtomicBool) -> Result<T> + Send + 'static,
    ) -> Result<Self> {
        let (tx, result) = mpsc::sync_channel(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("media-tools".into())
            .spawn(move || {
                let reply = run(&flag);
                if tx.send(reply).is_ok() {
                    ctx.request_repaint();
                }
            })?;
        Ok(Self { result, cancel })
    }
    fn poll(job: &mut Option<Self>) -> Result<Option<T>> {
        let Some(task) = job.as_ref() else {
            return Ok(None);
        };
        let response = match task.result.try_recv() {
            Ok(r) => r.map(Some),
            Err(mpsc::TryRecvError::Empty) => return Ok(None),
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(anyhow::anyhow!("{}", key_ref("media_lab.worker_failed")))
            }
        };
        *job = None;
        response
    }
    fn busy(job: &mut Option<Self>, ui: &mut egui::Ui) -> bool {
        if job.is_none() {
            return false;
        }
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(key_ref("media_lab.busy"));
            if ui.button(key_ref("media_lab.cancel")).clicked() {
                *job = None;
            }
        });
        true
    }
}
impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
fn running(flag: &AtomicBool) -> Result<()> {
    ensure!(
        !flag.load(Ordering::Relaxed),
        "{}",
        key_ref("media_lab.cancelled")
    );
    Ok(())
}
fn choose(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    value: &mut String,
    options: &[(String, String)],
    width: f32,
) -> bool {
    let mut changed = false;
    let name = options
        .iter()
        .find(|(k, _)| k == value)
        .map(|(_, s)| s.as_str())
        .unwrap_or(value.as_str())
        .to_owned();
    crate::forms::SearchCombo::from_id_salt(id)
        .width(width)
        .selected_text(name)
        .show_ui(ui, |ui, q| {
            for (k, label) in options {
                if crate::forms::resource_matches(k, label, q)
                    && ui
                        .selectable_value(value, k.clone(), label)
                        .on_hover_text(k)
                        .changed()
                {
                    changed = true;
                }
            }
        });
    changed
}
fn validate_name(name: &str) -> Result<()> {
    ensure!(
        !name.trim().is_empty()
            && name.chars().count() <= 80
            && !name.chars().any(char::is_control),
        "{}",
        key_ref("media_lab.name_length")
    );
    Ok(())
}

/// Per-project authoring data lives next to other non-runtime editor metadata.
/// Prefer an existing owner even after changing the entry chapter or sorting.
fn library_owner<'a>(app: &'a App, key: &str) -> &'a str {
    let entry = field(&app.project.manifest, "entry");
    let has = |story: &Value| story["_editor"].get(key).is_some();
    if app.project.stories.get(entry).is_some_and(has) {
        return entry;
    }
    if let Some((id, _)) = app.project.stories.iter().find(|(_, s)| has(s)) {
        return id;
    }
    if app.project.stories.contains_key(entry) {
        entry
    } else {
        &app.current
    }
}

fn library<'a>(app: &'a App, key: &str) -> Result<&'a Value> {
    let owner = library_owner(app, key);
    let editor = &app
        .project
        .stories
        .get(owner)
        .context(key_ref("media_lab.no_chapter"))?["_editor"];
    ensure!(
        (editor.is_null() || editor.is_object()) && editor.get(key).is_none_or(Value::is_object),
        "{} · {owner} / _editor / {key}",
        key_ref("media_lab.invalid_data")
    );
    Ok(&editor[key])
}

fn save_library(app: &mut App, key: &str, value: Value) -> Result<()> {
    ensure!(
        value.is_object() && app.apply_pending_drafts(),
        "{}",
        key_ref("media_lab.resolve_drafts")
    );
    if library(app, key)? == &value {
        return Ok(());
    }
    let owner = library_owner(app, key).to_owned();
    app.track();
    app.flush();
    let s = app
        .project
        .stories
        .get_mut(&owner)
        .context(key_ref("media_lab.no_chapter"))?;
    ensure!(
        s.is_object(),
        "{} · {owner}",
        key_ref("media_lab.invalid_data")
    );
    s["_editor"][key] = value;
    app.track();
    app.flush();
    Ok(())
}
