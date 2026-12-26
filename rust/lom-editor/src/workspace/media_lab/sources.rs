//! Stage a replacement without touching either the original file or the open
//! document. Two independent Preview caches render the same story step.
use super::*;
use assets::{Index, Media};
use watch::Watch;

#[derive(Default)]
pub(super) struct Sources {
    watcher: Watch,
    overview: Overview,
    pub focus: Option<String>,
    pub jump: Option<usize>,
    selection: String,
    job: Option<Job<Change>>,
    proposal: Option<Proposal>,
    list: Vec<(String, String)>,
    list_base: Assets,
}

struct Change {
    revision: u64,
    base: Assets,
    next: Arc<Assets>,
    row: Media,
    source: PathBuf,
    root: Option<PathBuf>,
    output: String,
    locations: Vec<(String, usize)>,
    images: Option<(Option<Thumb>, Thumb)>,
}
impl Change {
    fn apply(&self, app: &mut App) -> Result<()> {
        ensure!(
            self.revision == app.document_revision && self.base.same_index(&app.project.assets),
            "{}",
            key_ref("media_lab.project_changed")
        );
        if let Some(root) = &self.root {
            watch::confined(root, &self.source)?;
        }
        let meta = std::fs::symlink_metadata(&self.source)?;
        ensure!(
            meta.is_file() && !assets::link(&meta),
            "{}",
            key_ref("media_lab.regular_file")
        );
        self.base
            .get(&self.row.path)
            .context(key_ref("media_lab.file_missing"))?
            .validate_source()?;
        let staged = self
            .next
            .get(&self.output)
            .context(key_ref("media_lab.file_missing"))?;
        ensure!(
            assets::same_external(staged, &self.source, &AtomicBool::new(false))?,
            "{}",
            key_ref("media_lab.source_changed")
        );
        commit_assets(app, &self.base, (*self.next).clone(), Some(&self.row.key))
    }
}
struct Thumb {
    original: [u32; 2],
    data: egui::ColorImage,
}
impl Thumb {
    fn load(data: &[u8], file: &Path) -> Result<Self> {
        let image = assets::image(data, &assets::extension(file))?;
        let original = [image.width(), image.height()];
        let fit = image.thumbnail(640, 380).into_rgba8();
        let data = egui::ColorImage::from_rgba_unmultiplied(
            [fit.width() as usize, fit.height() as usize],
            &fit,
        );
        Ok(Self { original, data })
    }
    fn upload(self, ctx: &egui::Context, name: &str) -> ([u32; 2], egui::TextureHandle) {
        (
            self.original,
            ctx.load_texture(name, self.data, egui::TextureOptions::LINEAR),
        )
    }
}
type Texture = ([u32; 2], egui::TextureHandle);
struct Proposal {
    change: Change,
    before: Option<Texture>,
    after: Option<Texture>,
    raw: bool,
    views: Option<[Preview; 2]>,
    preview: Project,
    at: usize,
}

fn displays(n: &Value, reference: &str, extra: &str, portraits: &[String]) -> bool {
    let face = |a: &Value| {
        let actor = field(a, "character");
        let portrait = if a["type"] == "show" && field(a, "portrait").is_empty() {
            "normal"
        } else {
            field(a, "portrait")
        };
        (actor == reference || !extra.is_empty() && actor == extra)
            && portraits.iter().any(|p| p == portrait)
    };
    !portraits.is_empty()
        && (lom_core::parallel::actions(n).iter().any(face)
            || n["cues"].as_array().into_iter().flatten().any(face))
}
fn mentions(n: &Value, reference: &str) -> bool {
    match n {
        Value::String(s) => s == reference,
        Value::Array(a) => a.iter().any(|v| mentions(v, reference)),
        Value::Object(o) => o.iter().any(|(k, v)| {
            !matches!(
                k.as_str(),
                "text"
                    | "id"
                    | "goto"
                    | "description"
                    | "label"
                    | "_editor"
                    | "title"
                    | "comment"
                    | "code"
                    | "script"
                    | "lua"
                    | "speaker_name"
                    | "header"
                    | "localization"
            ) && mentions(v, reference)
        }),
        _ => false,
    }
}
fn compare(
    snapshot: &Snapshot,
    rev: u64,
    row: Media,
    source: PathBuf,
    flag: &AtomicBool,
) -> Result<Change> {
    running(flag)?;
    let base = &*snapshot.assets;
    let old = base
        .get(&row.path)
        .context(key_ref("media_lab.file_missing"))?;
    let (updated, images) = if row.audio() {
        let staged = assets::stage_source(&source, flag)?;
        audio::check_audio(&staged, &source)?;
        (staged, None)
    } else {
        let data = assets::bytes(&source)?;
        let after = Thumb::load(&data, &source)?;
        running(flag)?;
        // A broken old image must not prevent the author from repairing it.
        let before = (old.len() <= assets::MAX_BYTES)
            .then(|| old.read().ok())
            .flatten()
            .and_then(|v| Thumb::load(&v, Path::new(&row.file)).ok());
        (Asset::stage(&row.path, data)?, Some((before, after)))
    };
    let locations = locations(snapshot, &row, flag)?;
    let mut next = base.clone();
    let output = assets::replace(&mut next, &row, updated, &source)?;
    Ok(Change {
        revision: rev,
        base: base.clone(),
        next: Arc::new(next),
        row,
        source,
        output,
        locations,
        images,
        root: None,
    })
}

pub(super) fn artwork(ui: &mut egui::Ui, image: &egui::TextureHandle, height: f32) {
    let size = image.size_vec2();
    let width = ui.available_width().max(1.);
    let scale = (width / size.x).min(height / size.y).min(1.);
    let (area, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    if ui.is_rect_visible(area) {
        let fill = ui
            .visuals()
            .window_fill()
            .lerp_to_gamma(ui.visuals().text_color(), 0.055);
        ui.painter().rect_filled(area, 5, fill);
        let rect = egui::Rect::from_center_size(area.center(), size * scale);
        egui::Image::new((image.id(), rect.size()))
            .corner_radius(4)
            .paint_at(ui, rect);
    }
}
fn paint_file(ui: &mut egui::Ui, thumb: Option<&Texture>, title: &str) {
    if let Some(([w, h], image)) = thumb {
        ui.horizontal_wrapped(|ui| {
            chrome::title(ui, title);
            chrome::note(ui, format!("{w} × {h}"));
        });
        artwork(ui, image, 156.);
    } else {
        chrome::note(ui, key_ref("media_lab.bad_original"));
    }
}

fn locations(snapshot: &Snapshot, row: &Media, flag: &AtomicBool) -> Result<Vec<(String, usize)>> {
    let base = &*snapshot.assets;
    let ext = base
        .get(&row.key)
        .context(key_ref("media_lab.file_missing"))?
        .json()?;
    let reference = row.reference();
    let mut locations = Vec::new();
    let mut related = Vec::new();
    let mut compositions = Vec::new();
    for (chapter, s) in &snapshot.stories {
        // A background usually appears before the actors and dialogue. Offer
        // composed examples on the same straight run, stopping at transitions
        // where a different branch could have supplied the visible backdrop.
        let mut held = false;
        for (at, n) in s.steps().enumerate() {
            if at % 128 == 0 {
                running(flag)?;
            }
            if row.kind == "image" {
                for action in lom_core::parallel::actions(n) {
                    match field(action, "type") {
                        "background" => {
                            held = action["image"] == reference
                                && !matches!(field(action, "action"), "hide" | "clear")
                        }
                        "scene" => held = false,
                        _ => {}
                    }
                }
            }
            if displays(n, &reference, field(&ext, "extends"), &row.roles) {
                locations.push((chapter.clone(), at));
            } else if mentions(n, &reference) {
                related.push((chapter.clone(), at));
            } else if held && matches!(field(n, "type"), "say" | "choice") {
                compositions.push((chapter.clone(), at));
            }
            if !field(n, "goto").is_empty()
                || matches!(
                    field(n, "type"),
                    "choice" | "branch" | "end" | "jump" | "battle" | "duel" | "lua" | "raw"
                )
            {
                held = false;
            }
        }
    }
    // Prioritise direct expression uses; other mentions are still useful
    // (position, nearby lines, inherited appearances and shade changes).
    locations.extend(related);
    locations.extend(compositions);
    Ok(locations)
}

fn preferred_example(app: &App, row: &Media, locations: &[(String, usize)]) -> usize {
    if row.kind == "image" {
        if let Some(i) = locations
            .iter()
            .position(|(chapter, at)| chapter == &app.current && *at == app.selected)
        {
            return i;
        }
    }
    0
}

/// Shared by the read-only overview and before/after review. Never change the
/// main editor's selection while browsing examples with the arrows.
fn locations_ui(
    ui: &mut egui::Ui,
    app: &mut App,
    locations: &[(String, usize)],
    selected: &mut usize,
) {
    let count = locations.len();
    if count == 0 {
        ui.weak(key_ref("media_lab.no_refs"));
        return;
    }
    *selected = (*selected).min(count - 1);
    let mut locate = None;
    let compact = ui.available_width() < 463.;
    ui.horizontal_wrapped(|ui| {
        if compact {
            if count > 1 {
                ui.weak(format!("{}/{}", *selected + 1, count));
            }
        } else {
            ui.label(format!("{count} {}", key_ref("media_lab.related")));
        }
        if count > 1 {
            for (key, delta) in [("‹", -1isize), ("›", 1)] {
                if ui.button(key).clicked() {
                    *selected = (*selected as isize + delta).rem_euclid(count as isize) as usize;
                }
            }
            if !compact {
                let mut number = *selected + 1;
                ui.add(egui::DragValue::new(&mut number).range(1..=count));
                *selected = number.saturating_sub(1).min(count - 1);
            }
        }
        let (chapter, at) = &locations[*selected];
        if let Some(n) = app
            .project
            .stories
            .get(chapter)
            .and_then(|s| s["nodes"].get(*at))
        {
            let label = if compact {
                format!("#{} {}", at + 1, short(&app.catalog.node_label(n), 9))
            } else {
                format!(
                    "{} · #{}  {}",
                    short(chapter, 16),
                    at + 1,
                    short(&app.catalog.node_label(n), 24)
                )
            };
            if ui.link(label).on_hover_text(field(n, "id")).clicked() {
                locate = Some((chapter.to_owned(), field(n, "id").to_owned()));
            }
        }
    });
    if let Some((chapter, id)) = locate {
        goto(app, ui, &chapter, &id);
    }
}

#[derive(Default)]
struct Overview {
    selection: Option<(u64, String)>,
    task: Option<Job<Sample>>,
    sample: Option<Sample>,
    picture: Option<(u64, Texture)>,
    view: Option<Preview>,
    at: usize,
}

struct Sample {
    locations: Vec<(String, usize)>,
    bytes: u64,
    thumbnail: Option<Thumb>,
    duration: Option<f64>,
    error: Option<String>,
}
impl Overview {
    fn update(&mut self, app: &App, ctx: &egui::Context, row: &Media) -> Result<()> {
        let asset = app
            .project
            .assets
            .get(&row.path)
            .context(key_ref("media_lab.file_missing"))?;
        let image_revision = asset.revision();
        let selection = (app.document_revision, row.path.clone());
        if self.selection.as_ref() != Some(&selection) {
            // Keep typing a line cheap while this tool is docked. New file
            // selections still start immediately.
            let settle = Duration::from_millis(180);
            if app.screenshot.is_none()
                && self.selection.as_ref().is_some_and(|(_, p)| p == &row.path)
            {
                if let Some(remaining) = settle.checked_sub(app.last_edit.elapsed()) {
                    self.task = None;
                    self.sample = None;
                    ctx.request_repaint_after(remaining);
                    return Ok(());
                }
            }
            self.task = None;
            self.at = 0;
            self.sample = None;
            self.selection = Some(selection);
            if self
                .picture
                .as_ref()
                .is_some_and(|(revision, _)| *revision != image_revision)
            {
                self.picture = None;
            }
            let need_thumbnail = self.picture.is_none();
            let shot = app.last.clone();
            let file = row.clone();
            let prepare = move |flag: &AtomicBool| -> Result<Sample> {
                let asset = shot
                    .assets
                    .get(&file.path)
                    .context(key_ref("media_lab.file_missing"))?;
                let mut sample = Sample {
                    locations: locations(&shot, &file, flag)?,
                    bytes: asset.len(),
                    thumbnail: None,
                    duration: None,
                    error: None,
                };
                running(flag)?;
                if file.audio() {
                    sample.duration = audio::duration(asset, flag).ok();
                } else if need_thumbnail {
                    let read = (|| -> Result<Thumb> {
                        ensure!(
                            asset.len() <= assets::MAX_BYTES,
                            "{}",
                            key_ref("media_lab.size_limit")
                        );
                        Thumb::load(&asset.read()?, Path::new(&file.file))
                    })();
                    match read {
                        Ok(thumb) => sample.thumbnail = Some(thumb),
                        Err(error) => sample.error = Some(format!("{error:#}")),
                    }
                }
                Ok(sample)
            };
            if app.screenshot.is_some() {
                self.loaded(
                    ctx,
                    app,
                    row,
                    image_revision,
                    prepare(&AtomicBool::new(false))?,
                );
            } else {
                self.task = Some(Job::spawn(ctx, prepare)?);
            }
        }
        if let Some(sample) = Job::poll(&mut self.task)? {
            self.loaded(ctx, app, row, image_revision, sample);
        }
        Ok(())
    }
    fn loaded(
        &mut self,
        ctx: &egui::Context,
        app: &App,
        row: &Media,
        revision: u64,
        mut sample: Sample,
    ) {
        self.at = preferred_example(app, row, &sample.locations);
        if let Some(thumb) = sample.thumbnail.take() {
            self.picture = Some((revision, thumb.upload(ctx, "overview-art")));
        }
        self.sample = Some(sample);
    }

    fn show(
        &mut self,
        ui: &mut egui::Ui,
        app: &mut App,
        row: &Media,
        player: &mut crate::audio::Player,
    ) -> Result<()> {
        self.update(app, ui.ctx(), row)?;
        if self.task.is_some() {
            ui.spinner();
        }
        let Some(sample) = &self.sample else {
            return Ok(());
        };
        let height = if ui.available_width() >= 640. {
            let visible = ui.clip_rect().height();
            let controls = if visible <= 330. { 157. } else { 186. };
            (visible - controls).clamp(120., 228.)
        } else {
            (ui.available_width() * 0.4).clamp(164., 220.)
        };
        split(ui, 0.416, |ui, right| {
            pane(ui, |ui| -> Result<()> {
                if right {
                    ui.horizontal_wrapped(|ui| {
                        chrome::title(ui, key_ref("media_lab.example"));
                        locations_ui(ui, app, &sample.locations, &mut self.at);
                    });
                    if let Some((chapter, i)) = sample.locations.get(self.at) {
                        let Some(story) = app.project.stories.get(chapter) else {
                            return Ok(());
                        };
                        let view = self.view.get_or_insert_with(|| still(app));
                        view.prepare_images(&app.last.assets, app.screenshot.is_none());
                        view.resolution = app.preview.resolution;
                        stage(
                            ui,
                            view,
                            &app.project,
                            story,
                            (*i, None),
                            app.document_revision,
                            height,
                        );
                    }
                } else {
                    let with_bytes = ui.available_width() >= 277.;
                    ui.horizontal_wrapped(|ui| {
                        chrome::title(ui, key_ref("media_lab.current_asset"))
                            .on_hover_text(format!("{}\n{}", row.reference(), row.path));
                        if let Some((_, ([w, h], _))) = &self.picture {
                            chrome::note(ui, format!("{w} × {h}"));
                        }
                        if with_bytes {
                            chrome::note(ui, format!("{:.1} KiB", sample.bytes as f64 / 1024.));
                        }
                        if row.placeholder() {
                            ui.weak(key_ref("media_lab.placeholders"));
                        }
                    });
                    if let Some(error) = &sample.error {
                        ui.colored_label(ui.visuals().warn_fg_color, error);
                    }
                    if row.audio() {
                        ui.horizontal_wrapped(|ui| -> Result<()> {
                            if let Some(d) = sample.duration {
                                ui.label(format!("{d:.2} s"));
                            }
                            if ui.button(key_ref("media_lab.listen")).clicked() {
                                app.stop_preview();
                                app.audio.stop();
                                player.play_content(&app.project, &row.reference())?;
                            }
                            if ui.button(key_ref("media_lab.stop_listen")).clicked() {
                                player.stop();
                            }
                            Ok(())
                        })
                        .inner?;
                    } else if let Some((_, (_, image))) = &self.picture {
                        artwork(ui, image, height);
                    }
                    if ui.clip_rect().height() > 396. {
                        ui.add(
                            egui::Label::new(RichText::new(&row.path).small().weak()).truncate(),
                        )
                        .on_hover_text(&row.path);
                    }
                }
                Ok(())
            })
        })
    }
}

impl Proposal {
    fn from_change(ctx: &egui::Context, mut change: Change, app: &App) -> Self {
        let (before, after) = if let Some((before, after)) = change.images.take() {
            (
                before.map(|v| v.upload(ctx, "source-before")),
                Some(after.upload(ctx, "source-after")),
            )
        } else {
            (None, None)
        };
        // Render with the open chapter and a lightweight asset carrier instead
        // of cloning a potentially very large project to replace one file.
        let mut preview = Project::new();
        preview.assets = (*change.next).clone();
        preview.manifest = app.project.manifest.clone();
        let at = preferred_example(app, &change.row, &change.locations);
        Self {
            change,
            before,
            after,
            preview,
            at,
            views: None,
            raw: false,
        }
    }
    fn show(
        &mut self,
        app: &mut App,
        ui: &mut egui::Ui,
        player: &mut crate::audio::Player,
    ) -> Result<()> {
        let row = &self.change.row;
        let before = key_ref("media_lab.before");
        let after = key_ref("media_lab.after");
        if row.audio() {
            ui.horizontal_wrapped(|ui| -> Result<()> {
                if ui.button(before).clicked() {
                    app.stop_preview();
                    app.audio.stop();
                    player.play_content(&app.project, &row.reference())?;
                }
                if ui.button(after).clicked() {
                    app.stop_preview();
                    app.audio.stop();
                    player.play_content(&self.preview, &row.reference())?;
                }
                if ui.button(key_ref("media_lab.stop_listen")).clicked() {
                    player.stop();
                }
                Ok(())
            })
            .inner?;
            locations_ui(ui, app, &self.change.locations, &mut self.at);
            return Ok(());
        }
        if !self.change.locations.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.raw, false, key_ref("media_lab.example"))
                    .on_hover_text(key_ref("media_lab.compare_help"));
                ui.selectable_value(&mut self.raw, true, key_ref("media_lab.source_pair"));
                if !self.raw {
                    locations_ui(ui, app, &self.change.locations, &mut self.at);
                }
            });
        }
        if self.raw || self.change.locations.is_empty() {
            ui.columns(2, |cols| {
                paint_file(&mut cols[0], self.before.as_ref(), before);
                paint_file(&mut cols[1], self.after.as_ref(), after);
            });
            if self.change.locations.is_empty() {
                chrome::note(ui, key_ref("media_lab.no_refs"));
            }
            return Ok(());
        }
        let Some((chapter, at)) = self.change.locations.get(self.at) else {
            return Ok(());
        };
        let Some(story) = app.project.stories.get(chapter) else {
            return Ok(());
        };
        let views = self.views.get_or_insert_with(|| [still(app), still(app)]);
        views[0].prepare_images(&app.last.assets, app.screenshot.is_none());
        views[1].prepare_images(&self.change.next, app.screenshot.is_none());
        let paired = ui.available_width() >= 530.;
        let height = if paired {
            (ui.clip_rect().height() - 241.).clamp(116., 320.)
        } else {
            215.
        };
        let view = |ui: &mut egui::Ui, i: usize, v: &mut Preview| {
            ui.push_id(("compare-stage", i), |ui| {
                ui.label(if i == 0 { before } else { after });
                let project = if i == 0 { &app.project } else { &self.preview };
                stage(
                    ui,
                    v,
                    project,
                    story,
                    (*at, None),
                    app.document_revision,
                    height,
                );
            });
        };
        if paired {
            ui.columns(2, |columns| {
                for (i, v) in views.iter_mut().enumerate() {
                    view(&mut columns[i], i, v);
                }
            });
        } else {
            for (i, v) in views.iter_mut().enumerate() {
                view(ui, i, v);
            }
        }
        if ui.clip_rect().height() > 400. {
            chrome::note(ui, key_ref("media_lab.compare_help"));
        }
        Ok(())
    }
}
impl Sources {
    pub(super) fn suspend(&mut self) {
        self.overview.view = None;
        if let Some(p) = &mut self.proposal {
            p.views = None;
        }
    }
    pub(super) fn choose_file(
        &mut self,
        app: &mut App,
        ctx: &egui::Context,
        row: &Media,
    ) -> Result<bool> {
        let dialog = app.project_dialog();
        let picker = if row.audio() {
            dialog.add_filter("WAV / OGG", &["wav", "ogg"])
        } else if row.kind == "skill" {
            dialog.add_filter("PNG", &["png"])
        } else {
            dialog.add_filter("PNG / JPEG / GIF", lom_core::content::IMAGE_EXTENSIONS)
        };
        let Some(path) = picker.pick_file() else {
            return Ok(false);
        };
        self.begin(app, ctx, row.clone(), path, None)?;
        Ok(true)
    }
    pub fn tick(&mut self, ctx: &egui::Context, base: &Assets) -> Option<Result<usize, String>> {
        self.watcher.tick(ctx, base)
    }
    pub fn changes(&self) -> usize {
        self.watcher.count()
    }
    fn begin(
        &mut self,
        app: &mut App,
        ctx: &egui::Context,
        row: Media,
        path: PathBuf,
        root: Option<PathBuf>,
    ) -> Result<()> {
        ensure!(
            app.apply_pending_drafts(),
            "{}",
            key_ref("media_lab.resolve_drafts")
        );
        app.track();
        let snapshot = app.last.clone();
        let revision = app.document_revision;
        self.proposal = None;
        self.overview = Overview::default();
        self.focus = None;
        self.selection = row.path.clone();
        self.job = Some(Job::spawn(ctx, move |cancel| {
            if let Some(root) = &root {
                watch::confined(root, &path)?;
            }
            let mut change = compare(&snapshot, revision, row, path.clone(), cancel)
                .with_context(|| path.display().to_string())?;
            change.root = root;
            Ok(change)
        })?);
        Ok(())
    }
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        app: &mut App,
        index: &Index,
        message: &mut String,
        player: &mut crate::audio::Player,
    ) -> Result<()> {
        if let Some(change) = Job::poll(&mut self.job)? {
            if change.row.path == self.selection {
                self.proposal = Some(Proposal::from_change(ui.ctx(), change, app));
            }
        }
        if !index.issues.is_empty() {
            ui.collapsing(
                format!(
                    "{} · {}",
                    key_ref("media_lab.index_notices"),
                    index.issues.len()
                ),
                |ui| {
                    for issue in index.issues.iter().take(24) {
                        ui.label(issue);
                    }
                },
            );
        }
        if index.files.is_empty() {
            self.job = None;
            self.proposal = None;
            player.stop();
            self.overview = Overview::default();
            self.list.clear();
            self.list_base = app.project.assets.clone();
            pane(ui, |ui| {
                chrome::title(ui, key_ref("media_lab.no_assets"));
                chrome::note(ui, key_ref("media_lab.need_assets"));
                ui.add_space(4.);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(chrome::primary(ui, key_ref("media_lab.placeholders")))
                        .clicked()
                    {
                        self.jump = Some(1);
                    }
                    if ui.button(key_ref("media_lab.bulk")).clicked() {
                        self.jump = Some(2);
                    }
                });
            });
            if self.watcher.active() {
                self.watcher.ui(app, ui, index)?;
            }
            return Ok(());
        }
        if !self.list_base.same_index(&app.project.assets) {
            self.list = index
                .files
                .iter()
                .map(|r| (r.path.clone(), r.label()))
                .collect();
            self.list_base = app.project.assets.clone();
        }
        if let Some(focus) = self.focus.take() {
            let selection = index
                .files
                .iter()
                .find(|f| f.path == focus || f.key == focus && f.primary)
                .map(|f| f.path.clone())
                .unwrap_or_default();
            if selection != self.selection {
                self.selection = selection;
                self.proposal = None;
                self.job = None;
                player.stop();
            }
        }
        if !index.files.iter().any(|m| m.path == self.selection) {
            self.selection = index
                .files
                .iter()
                .find(|r| r.key == app.asset_selection && r.primary)
                .unwrap_or(&index.files[0])
                .path
                .clone();
        }
        let mut pick = None;
        let working = Job::busy(&mut self.job, ui);
        pane(ui, |ui| {
            ui.horizontal_wrapped(|ui| -> Result<()> {
                let previewing = self.proposal.is_some();
                let full = ui.available_width();
                let width = if full < 614. {
                    (full - 20.).max(120.)
                } else {
                    (full - 356.).clamp(220., 590.)
                };
                if choose(ui, "media_file", &mut self.selection, &self.list, width) {
                    player.stop();
                    self.proposal = None;
                    self.job = None;
                    message.clear();
                }
                if let Some(row) = index.files.iter().find(|m| m.path == self.selection) {
                    let label = key_ref("media_lab.choose_file");
                    let button = if previewing {
                        egui::Button::new(label)
                    } else {
                        chrome::primary(ui, label)
                    };
                    if ui.add_enabled(!working, button).clicked() {
                        pick = Some(row);
                    }
                    if !self.watcher.active() {
                        self.watcher.choose(ui, app)?;
                    }
                    if full >= 1180. && ui.available_width() > 160. {
                        ui.add(egui::Label::new(RichText::new(row.reference()).weak()).truncate())
                            .on_hover_text(&row.path);
                    }
                }
                Ok(())
            })
            .inner
        })?;
        if let Some(row) = pick {
            player.stop();
            if self.choose_file(app, ui.ctx(), row)? {
                message.clear();
            }
        }
        let pending = if self.watcher.active() {
            pane(ui, |ui| self.watcher.ui(app, ui, index))?
        } else {
            None
        };
        if let Some((row, path, root)) = pending {
            player.stop();
            message.clear();
            self.begin(app, ui.ctx(), row, path, Some(root))?;
        }
        let Some(plan) = &mut self.proposal else {
            if self.job.is_none() {
                if let Some(row) = index.files.iter().find(|r| r.path == self.selection) {
                    self.overview.show(ui, app, row, player)?;
                }
            }
            return Ok(());
        };
        if plan.change.revision != app.document_revision
            || !plan.change.base.same_index(&app.project.assets)
            || plan.change.row.path != self.selection
        {
            player.stop();
            self.proposal = None;
            anyhow::bail!("{}", key_ref("media_lab.project_changed"));
        }
        let mut apply = false;
        let mut cancel = false;
        ui.horizontal_wrapped(|ui| {
            apply = ui
                .add(chrome::primary(ui, key_ref("media_lab.confirm_replace")))
                .clicked();
            cancel = ui.button(key_ref("media_lab.discard")).clicked();
            let path = plan.change.source.display().to_string();
            ui.label(short(&path, 54)).on_hover_text(path);
        });
        if apply {
            let change = &plan.change;
            player.stop();
            change.apply(app)?;
            self.watcher.applied(&change.row.path);
            self.selection = change.output.clone();
            *message = format!(
                "{} · {}",
                key_ref("media_lab.replaced"),
                change.row.reference()
            );
            self.proposal = None;
        } else if cancel {
            player.stop();
            self.proposal = None;
        } else {
            pane(ui, |ui| plan.show(app, ui, player))?;
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_held_background_can_show_the_current_composition_without_leaking_across_branches() {
        let ctx = egui::Context::default();
        let mut app = super::super::tests::fixture(&ctx);
        let mut output = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(32, 18, image::Rgba([65, 120, 180, 255]))
            .write_to(&mut output, image::ImageFormat::Png)
            .unwrap();
        assets::insert(
            &mut app.project.assets,
            json!({"schema":1,"type":"image","name":"court","id":"demo.court",
            "files":{"main":"court.png"}}),
            BTreeMap::from([("court.png".into(), Asset::from(output.into_inner()))]),
        )
        .unwrap();
        app.project.stories.get_mut("main").unwrap()["nodes"] = json!([
            {"id":"line","type":"background","action":"show","image":"user:demo.court","fade":0.2},
            {"id":"a","type":"say","mode":"narrative","text":"Example"},
            {"id":"b","type":"choice","options":[{"text":"a","goto":"c"},{"text":"b","goto":"d"}]},
            {"id":"c","type":"say","mode":"narrative","text":"Other branch"},
            {"id":"d","type":"end"}
        ]);
        app.track();
        app.flush();
        app.selected = 2;
        let mut idx = Index::default();
        idx.sync(&app.project.assets);
        let uses = locations(&app.last, &idx.files[0], &AtomicBool::new(false)).unwrap();
        assert_eq!(
            uses,
            vec![("main".into(), 0), ("main".into(), 1), ("main".into(), 2)]
        );
        assert_eq!(preferred_example(&app, &idx.files[0], &uses), 2);
        app.screenshot = Some("unused.png".into());
        let mut overview = Overview::default();
        overview.update(&app, &ctx, &idx.files[0]).unwrap();
        assert!(overview.task.is_none());
        assert!(overview.picture.is_some());
        assert_eq!(overview.at, 2);
    }

    #[test]
    fn overview_resolves_a_thumbnail_and_a_scene_in_wide_and_stacked_layouts() {
        let ctx = egui::Context::default();
        let mut app = super::super::tests::fixture(&ctx);
        let mut output = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(12, 24, image::Rgba([50, 170, 125, 255]))
            .write_to(&mut output, image::ImageFormat::Png)
            .unwrap();
        assets::insert(
            &mut app.project.assets,
            json!({"schema":1,"type":"character","name":"测试","id":"demo.actor",
            "portraits":{"normal":"base.png"},"files":{"main":"base.png"}}),
            BTreeMap::from([("base.png".into(), Asset::from(output.into_inner()))]),
        )
        .unwrap();
        app.project.stories.get_mut("main").unwrap()["nodes"][0] = json!({
                "id":"line","type":"show","character":"user:demo.actor","position":"M","portrait":"normal"
        });
        app.track();
        app.flush();
        let original = app.project.clone();
        let mut index = Index::default();
        index.sync(&app.project.assets);
        let row = &index.files[0];
        let mut overview = Overview::default();
        let mut player = crate::audio::Player::default();
        let started = std::time::Instant::now();
        overview.update(&app, &ctx, row).unwrap();
        while overview.task.is_some() && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(2));
            overview.update(&app, &ctx, row).unwrap();
        }
        assert_eq!(
            overview.sample.as_ref().unwrap().locations.first(),
            Some(&("main".into(), 0))
        );
        assert_eq!(overview.picture.as_ref().unwrap().1 .0, [12, 24]);
        for width in [640., 1260.] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 820.),
                )),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    overview.show(ui, &mut app, row, &mut player).unwrap()
                });
            });
            assert!(overview.view.is_some());
            assert_eq!(app.project, original);
        }
    }
    #[test]
    fn portrait_comparison_uses_distinct_stage_textures_and_rechecks_disk_before_commit() {
        let ctx = egui::Context::default();
        let mut app = super::super::tests::fixture(&ctx);
        let png = |rgb: [u8; 4]| {
            let mut output = std::io::Cursor::new(Vec::new());
            image::RgbaImage::from_pixel(48, 90, image::Rgba(rgb))
                .write_to(&mut output, image::ImageFormat::Png)
                .unwrap();
            output.into_inner()
        };
        let before = [166, 52, 30, 255];
        let after = [50, 170, 125, 255];
        assets::insert(
            &mut app.project.assets,
            json!({"schema":1,"type":"character","name":"测试","id":"demo.actor",
            "portraits":{"normal":"base.png","smile":"face.png"},"files":{"main":"base.png"}}),
            BTreeMap::from([
                ("base.png".into(), Asset::from(png([0, 0, 0, 255]))),
                ("face.png".into(), Asset::from(png(before))),
            ]),
        )
        .unwrap();
        app.project.stories.get_mut("main").unwrap()["nodes"] = json!([
            {"id":"line","type":"show","character":"user:demo.actor","position":"M","portrait":"normal"},
            {"id":"face","type":"parallel","actions":[
                {"type":"portrait","character":"user:demo.actor","portrait":"smile"},
                {"type":"wait","seconds":0.2}]},
            {"id":"bye","type":"end"}
        ]);
        app.track();
        app.flush();
        let original = app.project.clone();
        let mut idx = Index::default();
        idx.sync(&app.project.assets);
        let row = idx
            .files
            .iter()
            .find(|r| r.file == "face.png")
            .unwrap()
            .clone();
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("updated.png");
        std::fs::write(&path, png(after)).unwrap();
        let change = compare(
            &app.last,
            app.document_revision,
            row,
            path.clone(),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(change.locations.first(), Some(&("main".into(), 1)));
        assert!(change.base.same_index(&app.project.assets));
        for (assets, expected) in [
            (app.last.assets.clone(), before),
            (change.next.clone(), after),
        ] {
            let mut view = still(&app);
            view.prepare_images(&assets, false);
            let mut project = Project::new();
            project.assets = (*assets).clone();
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    stage(
                        ui,
                        &mut view,
                        &project,
                        app.story(),
                        (1, None),
                        app.document_revision,
                        428.,
                    );
                });
            });
            assert!(
                out.textures_delta.set.iter().any(|(_, delta)| {
                    let egui::ImageData::Color(image) = &delta.image;
                    image.size == [48, 90] && image.pixels[0].to_array() == expected
                }),
                "{} / {expected:?}",
                view.stage_snapshot
            );
        }
        std::fs::write(&path, png(before)).unwrap();
        assert!(change.apply(&mut app).is_err());
        assert_eq!(app.project, original);
        std::fs::write(&path, png(after)).unwrap();
        change.apply(&mut app).unwrap();
        assert_eq!(app.project.stories, original.stories);
        assert_eq!(
            app.project.assets[&change.output].read().unwrap().as_ref(),
            png(after)
        );
        let revision = app.project.assets[&change.output].revision();
        assert!(change.apply(&mut app).is_err());
        assert_eq!(app.project.assets[&change.output].revision(), revision);
        app.undo();
        assert_eq!(app.project, original);
        assert!(change.apply(&mut app).is_err());
    }
    #[test]
    fn proposal_is_decoded_and_collects_nested_uses_but_ignores_prose() {
        let ctx = egui::Context::default();
        let mut app = super::super::tests::fixture(&ctx);
        let wav = assets::silence(220).unwrap();
        let key=assets::insert(&mut app.project.assets,json!({"schema":1,"type":"audio","id":"test.voice","name":"A","audio_kind":"sound","files":{"main":"a.wav"}}),BTreeMap::from([("a.wav".into(),Asset::from(wav))])).unwrap();
        app.project.stories.get_mut("main").unwrap()["nodes"] = json!([
            {"type":"say","id":"intro","text":"user:test.voice","_editor":{"test":"user:test.voice"}},
            {"type":"parallel","id":"t","actions":[{"type":"sound","name":"user:test.voice"}]}
        ]);
        app.track();
        let mut index = Index::default();
        index.sync(&app.project.assets);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.wav");
        std::fs::write(&path, assets::silence(500).unwrap()).unwrap();
        let flag = AtomicBool::new(false);
        let plan = compare(
            &app.last,
            app.document_revision,
            index.files[0].clone(),
            path.clone(),
            &flag,
        )
        .unwrap();
        assert_eq!(plan.locations, vec![("main".into(), 1)]);
        assert!(plan.base.same_index(&app.project.assets));
        assert_eq!(plan.next[&key].json().unwrap()["files"]["main"], "a.wav");
        assert_ne!(
            plan.next[&plan.output].len(),
            app.project.assets[&plan.output].len()
        );
        let source = std::fs::read(&path).unwrap();
        commit_assets(&mut app, &plan.base, (*plan.next).clone(), None).unwrap();
        assert_eq!(source, std::fs::read(&path).unwrap());
        std::fs::write(&path, &source[..source.len() / 2]).unwrap();
        assert!(compare(
            &app.last,
            app.document_revision,
            index.files[0].clone(),
            path.clone(),
            &flag
        )
        .is_err());
        std::fs::write(&path, b"broken").unwrap();
        assert!(compare(
            &app.last,
            app.document_revision,
            index.files[0].clone(),
            path,
            &flag
        )
        .is_err());
    }
}
