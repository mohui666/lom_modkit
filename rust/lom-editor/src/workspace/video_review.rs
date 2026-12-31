//! Local MP4 review. Seeking requests a still frame. Playback uses two bounded decoders.
//! Notes stay with an execution occurrence even if a retake changes its time.
use super::*;
use crate::{
    i18n::key,
    video_render::{
        self as video,
        timeline::{self, Document},
    },
};
use std::sync::mpsc::{self, Receiver, TryRecvError};

fn label(s: &str) -> String {
    key(&format!("movie.{s}"))
}
fn clock(frame: u32, fps: u32) -> String {
    let seconds = frame / fps;
    format!(
        "{:02}:{:02}.{:03}",
        seconds / 60,
        seconds % 60,
        (frame % fps * 1000).div_ceil(fps)
    )
}
fn parse_clock(value: &str, fps: u32, frames: u32) -> Option<u32> {
    let value = value.trim().replace('：', ":");
    let (minutes, seconds) = match value.split_once(':') {
        Some((min, sec)) => {
            let sec = sec.parse::<f64>().ok()?;
            if !(0.0..60.0).contains(&sec) {
                return None;
            }
            (min.parse::<u32>().ok()?, sec)
        }
        None => (0, value.parse::<f64>().ok()?),
    };
    let t = minutes as f64 * 60.0 + seconds;
    let f = (t * fps as f64).floor() as u32;
    (t.is_finite() && t >= 0.0 && f < frames).then_some(f)
}
#[derive(Default)]
struct Pane {
    stream: Option<video::stream::Frames>,
    job: Option<(u32, Receiver<Result<egui::ColorImage, String>>)>,
    image: Option<(u32, Result<egui::TextureHandle, String>)>,
}
impl Pane {
    fn ready(&mut self, doc: &Document, frame: u32) -> anyhow::Result<bool> {
        if matches!(&self.image,Some((f,Ok(_))) if frame==*f) {
            return Ok(true);
        }
        self.job = None;
        video::stream::Frames::prepare(&mut self.stream, &doc.path, frame, doc.index.settings.fps)
    }
    fn commit(&mut self, ctx: &egui::Context, frame: u32) {
        if matches!(&self.image,Some((f,Ok(_))) if frame==*f) {
            return;
        }
        if let Some((id, image)) = self.stream.as_mut().and_then(|s| s.take()) {
            debug_assert_eq!(frame, id);
            let options = egui::TextureOptions::LINEAR;
            if let Some((at, Ok(texture))) = self.image.as_mut() {
                texture.set(image, options);
                *at = id;
            } else {
                self.image = Some((id, Ok(ctx.load_texture("movie frame", image, options))));
            }
        }
    }
    fn render(
        &mut self,
        ui: &mut egui::Ui,
        document: &Document,
        frame: u32,
        width: f32,
    ) -> egui::Response {
        if let Some((requested, rx)) = self.job.take() {
            match rx.try_recv() {
                Ok(data) if requested == frame => {
                    self.image = Some((
                        frame,
                        data.map(|p| {
                            ui.ctx()
                                .load_texture("recorded frame", p, egui::TextureOptions::LINEAR)
                        }),
                    ));
                }
                Err(TryRecvError::Empty) => self.job = Some((requested, rx)),
                Err(TryRecvError::Disconnected) => {
                    self.image = Some((requested, Err(label("invalid"))))
                }
                Ok(_) => {}
            }
        }
        let size = egui::vec2(width, width * 9.0 / 16.0);
        if let Some((_, data)) = self.image.as_ref().filter(|(last, _)| *last == frame) {
            return match data {
                Ok(texture) => {
                    let image = ui.add(
                        egui::Image::new((texture.id(), size))
                            .alt_text(format!("{} · {}", label("frame"), frame))
                            .sense(egui::Sense::click()),
                    );
                    let pos = image.hover_pos().map(|point| point - image.rect.min);
                    image.on_hover_ui_at_pointer(|ui| {
                        if let Some(pos) = pos {
                            let pixel = pos * (1280. / size.x);
                            let width = (ui.ctx().content_rect().width() - 64.).clamp(200., 680.);
                            let area = egui::vec2(width, 176.);
                            let start = (pixel - area * 0.5)
                                .clamp(egui::Vec2::ZERO, egui::vec2(1280., 720.) - area);
                            let unit = egui::vec2(1280., 720.);
                            let uv =
                                egui::Rect::from_min_size((start / unit).to_pos2(), area / unit);
                            ui.set_max_width(width);
                            ui.add(egui::Image::new((texture.id(), area)).uv(uv));
                        }
                    })
                }
                Err(err) => ui.add_sized(size, egui::Label::new(err)),
            };
        }
        if self.job.is_none() && self.stream.is_none() {
            let (tx, rx) = mpsc::channel();
            let path = document.path.clone();
            let fps = document.index.settings.fps;
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let _ = tx.send(video::picture(&path, frame, fps).map_err(|e| e.to_string()));
                ctx.request_repaint();
            });
            self.job = Some((frame, rx));
        }
        ui.ctx().request_repaint_after(Duration::from_millis(60));
        ui.add_sized(size, egui::Spinner::new())
    }
}

#[derive(Default)]
pub(super) struct Review {
    pub open: bool,
    loading: Option<Receiver<Result<Document, String>>>,
    loading_previous: Option<Receiver<Result<Document, String>>>,
    current: Option<Document>,
    previous: Option<Document>,
    now: Pane,
    then: Pane,
    compare: bool,
    frame: u32,
    clock: String,
    text: String,
    edit: Option<usize>,
    steps: bool,
    error: Option<String>,
    selected_visit: Option<usize>,
    follow: bool,
    playback: Option<Playback>,
}
struct Playback {
    next: Instant,
    frame: u32,
}
fn fetch(ctx: &egui::Context, path: PathBuf) -> Receiver<Result<Document, String>> {
    let (tx, rx) = mpsc::channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(Document::open(&path).map_err(|e| format!("{e:#}")));
        ctx.request_repaint();
    });
    rx
}
impl Review {
    pub(super) fn showing(&self) -> bool {
        self.open
    }
    pub(super) fn dismiss(&mut self) {
        self.open = false;
        self.suspend();
        self.loading = None;
        self.loading_previous = None;
    }
    pub(super) fn suspend(&mut self) {
        self.playback = None;
        self.now = Pane::default();
        self.then = Pane::default();
    }
    fn pause_movie(&mut self) {
        self.playback = None;
        self.now.stream = None;
        self.then.stream = None;
    }
    fn play_movie(&mut self, ctx: &egui::Context) -> anyhow::Result<()> {
        let Some(clock) = self.playback.as_mut() else {
            return Ok(());
        };
        let Some(doc) = self.current.as_ref() else {
            return Ok(());
        };
        let now = Instant::now();
        if now < clock.next {
            ctx.request_repaint_after(clock.next - now);
            return Ok(());
        }
        let wanted = clock.frame;
        let paired = self
            .previous
            .as_ref()
            .filter(|_| self.compare)
            .and_then(|old| {
                doc.index
                    .matching_frame(&old.index, wanted, None)
                    .map(|f| (old, f))
            });
        let mut ready = self.now.ready(doc, wanted)?;
        if let Some((old, f)) = paired {
            ready &= self.then.ready(old, f)?;
        } else {
            self.then.stream = None;
        }
        if !ready {
            ctx.request_repaint_after(Duration::from_millis(5));
            return Ok(());
        }
        self.now.commit(ctx, wanted);
        if let Some((_, f)) = paired {
            self.then.commit(ctx, f);
        }
        self.frame = wanted;
        self.selected_visit = None;
        self.follow = true;
        let period = Duration::from_secs_f64(1. / doc.index.settings.fps.max(1) as f64);
        clock.frame += 1;
        if clock.frame >= doc.index.frames {
            self.pause_movie();
        } else {
            clock.next = (clock.next + period).max(now);
            ctx.request_repaint_after(clock.next.saturating_duration_since(now));
        }
        Ok(())
    }
    pub(super) fn waiting_for_preview(&self) -> bool {
        self.open
            && (self.loading.is_some()
                || self.loading_previous.is_some()
                || self.now.job.is_some()
                || self.then.job.is_some() && self.compare)
    }
    pub(super) fn load(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.pause_movie();
        self.open = true;
        self.loading = Some(fetch(ctx, path));
        self.error = None;
    }
    fn poll(&mut self, ctx: &egui::Context, project: &Project) {
        for previous in [false, true] {
            let slot = if previous {
                &mut self.loading_previous
            } else {
                &mut self.loading
            };
            let Some(rx) = slot.take() else { continue };
            match rx.try_recv() {
                Err(TryRecvError::Empty) => {
                    *slot = Some(rx);
                    ctx.request_repaint_after(Duration::from_millis(50));
                }
                Err(TryRecvError::Disconnected) => self.error = Some(label("invalid")),
                Ok(Err(e)) => {
                    self.error = Some(e);
                    self.compare = false;
                }
                Ok(Ok(d)) if !d.index.belongs_to(project) => {
                    self.error = Some(label("wrong"));
                    self.compare = false;
                }
                Ok(Ok(d)) if previous => {
                    self.previous = Some(d);
                    self.then = Pane::default();
                }
                Ok(Ok(d)) => {
                    let first = d.index.notes.first();
                    let frame = first.and_then(|n| d.index.note_frame(n)).unwrap_or(0);
                    let selected_visit =
                        first.and_then(|n| d.index.visit_index(&n.story, &n.node, n.occurrence));
                    let steps = d.index.notes.is_empty();
                    *self = Self {
                        open: true,
                        current: Some(d),
                        selected_visit,
                        frame,
                        steps,
                        follow: true,
                        ..Self::default()
                    };
                }
            }
        }
    }
    fn choose_step(&mut self, script: &str, node: &str) {
        self.pause_movie();
        let Some(doc) = &self.current else { return };
        let idx = &doc.index;
        let here = self
            .selected_visit
            .unwrap_or_else(|| idx.index_at(self.frame));
        if let Some((i, v)) = idx
            .visits
            .iter()
            .enumerate()
            .skip(here + 1)
            .chain(idx.visits.iter().enumerate().take(here + 1))
            .find(|(_, v)| v.story == script && v.node == node)
        {
            self.frame = v.frame;
            self.selected_visit = Some(i);
            self.follow = true;
            self.steps = true;
            self.error = None;
        } else {
            self.error = Some(label("missing"));
        }
    }
}

impl App {
    pub(super) fn open_movie(&mut self, ctx: &egui::Context) {
        self.leave_desk();
        self.stop_preview();
        self.movie.open = true;
        if self.movie.current.is_some() {
            let node = self.story()["nodes"][self.selected]["id"]
                .as_str()
                .unwrap_or("")
                .to_string();
            self.movie.choose_step(&self.current, &node);
        } else if self.movie.loading.is_none() {
            self.choose_movie(ctx);
        }
    }
    fn choose_movie(&mut self, ctx: &egui::Context) {
        let directory = self
            .movie
            .current
            .as_ref()
            .and_then(|d| d.path.parent())
            .or_else(|| crate::file_dialog::project_directory(&self.project));
        if let Some(path) = crate::file_dialog::at(directory)
            .add_filter("MP4", &["mp4"])
            .pick_file()
        {
            self.movie.load(ctx, path);
        }
    }
    fn retake(&mut self) {
        if !self.apply_pending_drafts() || !self.check_before_run_or_export() {
            return;
        }
        let Some(old) = self.movie.current.as_ref() else {
            return;
        };
        if !old.index.belongs_to(&self.project) {
            self.movie.error = Some(label("wrong"));
            return;
        }
        let ready = (|| -> anyhow::Result<_> {
            let output = timeline::next_output(&old.path)?;
            let mut settings = old.index.settings.clone();
            settings.background = true;
            let mut job =
                video::prepare(&self.project, &old.index.script, &old.index.node, settings)?;
            job.reuse_from = Some(old.path.clone());
            Ok((job, output))
        })();
        match ready {
            Ok((job, output)) => {
                self.tools_panel.refresh_installation();
                if !self.tools_panel.ready_to_play() {
                    self.movie.pause_movie();
                    self.movie.dismiss();
                    self.open_tool_page(ToolPage::Game);
                    self.status = key("video.setup_required");
                    return;
                }
                self.stop_preview();
                self.audio.stop();
                self.flush();
                self.tools_panel.render_video(job, output);
            }
            Err(e) => self.movie.error = Some(crate::error_ui::capture(e)),
        }
    }

    pub(super) fn poll_movie(&mut self, ctx: &egui::Context) {
        if !self.tools_panel.dialog_open() && !self.clean_screening() {
            if let Some(path) = self.tools_panel.take_movie() {
                self.movie.load(ctx, path);
            }
        }
    }
    pub(super) fn video_review(&mut self, ctx: &egui::Context) {
        if self.error.is_some() || self.tools_panel.dialog_open() || self.video_dialog.is_some() {
            self.movie.pause_movie();
        }
        self.movie.poll(ctx, &self.project);
        if self.screenshot.is_some() && !self.movie.compare && self.movie.error.is_none() {
            if let Some(path) = self.movie.current.as_ref().and_then(|d| {
                d.index
                    .previous
                    .as_ref()
                    .map(|name| d.path.with_file_name(name))
            }) {
                self.movie.loading_previous = Some(fetch(ctx, path));
                self.movie.compare = true;
            }
        }
        if !self.movie.open {
            self.movie.pause_movie();
            return;
        }
        if let Err(e) = self.movie.play_movie(ctx) {
            self.movie.error = Some(crate::error_ui::capture(e));
            self.movie.pause_movie();
        }
        let mut opened = true;
        let mut choose = false;
        let mut retake = false;
        let mut selected = false;
        let mut jump = None;
        let review = &mut self.movie;
        let size = ctx.content_rect().size();
        let frame = egui::Frame::NONE
            .fill(ctx.style().visuals.window_fill)
            .inner_margin(egui::Margin::symmetric(24, 15));
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
            desk::tool_controls(ui);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(format!("← {}", crate::i18n::key("desk.back")))
                    .on_hover_text("Esc")
                    .clicked()
                {
                    opened = false;
                }
                ui.separator();
                ui.strong(label("title"));
                ui.weak(crate::i18n::key("desk.by_visit"));
            });
            ui.separator();
            if !egui::Popup::is_any_open(ctx)
                && !ctx.wants_keyboard_input()
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                opened = false;
            }
            ui.horizontal_wrapped(|ui| {
                choose = ui.button(label("open")).clicked();
                if let Some(doc) = &review.current {
                    selected = ui
                        .button(label("match"))
                        .on_hover_text(label("jump_hint"))
                        .clicked();
                    retake = ui
                        .add_enabled(review.loading.is_none(), egui::Button::new(label("retake")))
                        .on_hover_text(label("hint"))
                        .clicked();
                    if ui.button(crate::i18n::key("desk.pick_video")).clicked() {
                        if let Some(path) = crate::file_dialog::at(doc.path.parent())
                            .add_filter("MP4", &["mp4"])
                            .pick_file()
                        {
                            review.compare = true;
                            review.loading_previous = Some(fetch(ctx, path));
                            review.previous = None;
                            review.then = Pane::default();
                            review.error = None;
                        }
                    }
                    if let Some(name) = &doc.index.previous {
                        if ui.checkbox(&mut review.compare, label("compare")).changed()
                            && review.compare
                            && review.previous.is_none()
                            && review.loading_previous.is_none()
                        {
                            review.loading_previous =
                                Some(fetch(ctx, doc.path.with_file_name(name)));
                        }
                    } else if review.previous.is_some() {
                        ui.checkbox(&mut review.compare, label("compare"));
                    }
                    if ui
                        .add_enabled(
                            review.loading_previous.is_none(),
                            shell::studio::play_button(
                                ctx,
                                crate::i18n::key(if review.playback.is_some() {
                                    "desk.pause"
                                } else {
                                    "desk.play_video"
                                }),
                            ),
                        )
                        .clicked()
                    {
                        if review.playback.is_some() {
                            review.pause_movie();
                        } else {
                            let frame = if review.frame + 1 >= doc.index.frames {
                                0
                            } else {
                                review.frame
                            };
                            review.playback = Some(Playback {
                                next: Instant::now(),
                                frame,
                            });
                            ctx.request_repaint();
                        }
                    }
                }
            });
            if review.loading.is_some() || review.loading_previous.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(label("loading"));
                });
            }
            if let Some(e) = &review.error {
                crate::error_ui::show(ui, e);
            }
            if review.current.is_none() {
                ui.label(label("sidecar"));
                return;
            }
            egui::ScrollArea::vertical()
                .id_salt("movie-content")
                .max_height(ui.available_height().max(160.0))
                .show(ui, |ui| {
                    jump = review.content(ui, size.y, &self.catalog);
                });
        });
        desk::tool_cursor(ctx);
        self.movie.open = opened;
        if !opened {
            self.movie.dismiss();
        }
        if choose {
            self.choose_movie(ctx);
        }
        if retake {
            self.retake();
        }
        if selected {
            let id = self.story()["nodes"][self.selected]["id"]
                .as_str()
                .unwrap_or("")
                .to_owned();
            self.movie.choose_step(&self.current, &id);
        }
        if let Some((s, n)) = jump {
            if self
                .project
                .stories
                .get(&s)
                .and_then(|story| story["nodes"].as_array())
                .is_some_and(|nodes| nodes.iter().any(|node| node["id"] == n))
            {
                self.go_to_problem(
                    ctx,
                    crate::error_location::Destination::Story(s.clone(), Some(n.clone())),
                );
                if self.current == s && self.story()["nodes"][self.selected]["id"] == n {
                    self.movie.dismiss();
                }
            } else {
                self.movie.error = Some(label("gone"));
            }
        }
    }
}

impl Review {
    fn content(
        &mut self,
        ui: &mut egui::Ui,
        h: f32,
        catalog: &Catalog,
    ) -> Option<(String, String)> {
        let doc = self.current.as_mut()?;
        let idx = &doc.index;
        let fps = idx.settings.fps;
        let mut jump = None;
        let mut seek = None;
        let mut change = None;
        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong(doc.path.file_name().unwrap_or_default().to_string_lossy())
                .on_hover_text(doc.path.display().to_string());
            ui.label(format!(
                "{} · {} · {} FPS",
                idx.version(),
                idx.revision().chars().take(10).collect::<String>(),
                fps
            ));
            if idx.previous.is_some() {
                let kept = idx.reused_prefix + idx.reused_suffix;
                ui.label(format!(
                    "{} {:.2}s · {} {:.2}s",
                    label("reused"),
                    kept as f64 / fps as f64,
                    label("fresh"),
                    (idx.frames - kept) as f64 / fps as f64
                ));
            }
            match idx.reason.as_str() {
                "duration" | "stage" => {
                    ui.small(label(&format!("reason.{}", idx.reason)));
                }
                "context" | "route" | "replay" | "structure" => {
                    ui.small(label("reason.full"));
                }
                _ => {}
            }
        });
        let available = ui.available_width();
        let paired = self.compare && self.previous.is_some();
        let width = if paired {
            let half = (available - ui.spacing().item_spacing.x - 2.0) * 0.5;
            // Leave the timeline and the seek controls visible on laptop screens.
            half.min((h * 0.32).max(148.) * 16. / 9.)
        } else {
            available.min((h * 0.355).clamp(140.0, 360.0) * 16.0 / 9.0)
        };
        let mut hit = false;
        ui.horizontal(|ui| {
            let used = if paired {
                width * 2. + ui.spacing().item_spacing.x
            } else {
                width
            };
            if available > used + 2. {
                ui.add_space((available - used) * 0.5);
            }
            ui.vertical(|ui| {
                ui.set_width(width);
                if paired {
                    ui.label(format!("{}  {}", label("current"), clock(self.frame, fps)));
                }
                hit = self.now.render(ui, doc, self.frame, width).double_clicked();
            });
            if let Some(old) = self.previous.as_ref().filter(|_| paired) {
                ui.vertical(|ui| {
                    ui.set_width(width);
                    if let Some(frame) =
                        idx.matching_frame(&old.index, self.frame, self.selected_visit)
                    {
                        ui.label(format!(
                            "{}  {}",
                            label("previous"),
                            clock(frame, old.index.settings.fps)
                        ));
                        self.then.render(ui, old, frame, width);
                    } else {
                        ui.label(label("no_previous"));
                    }
                });
            }
        });
        ui.spacing_mut().slider_width = (available - 12.0).max(100.);
        if ui
            .add(
                egui::Slider::new(&mut self.frame, 0..=idx.frames - 1)
                    .show_value(false)
                    .trailing_fill(true),
            )
            .changed()
        {
            self.playback = None;
            self.now.stream = None;
            self.then.stream = None;
            self.selected_visit = None;
            self.follow = true;
        }
        ui.horizontal_wrapped(|ui| {
            ui.monospace(format!(
                "{} / {}",
                clock(self.frame, fps),
                clock(idx.frames, fps)
            ));
            if ui.button("−1").on_hover_text(label("frame")).clicked() {
                seek = Some((self.frame.saturating_sub(1), None));
            }
            ui.label(format!("{} {}", label("frame"), self.frame));
            if ui.button("+1").on_hover_text(label("frame")).clicked() {
                seek = Some(((self.frame + 1).min(idx.frames - 1), None));
            }
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.clock)
                    .desired_width(85.)
                    .hint_text("01:23"),
            );
            if ui.button(label("seek")).clicked()
                || field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
            {
                match parse_clock(&self.clock, fps, idx.frames) {
                    Some(f) => {
                        seek = Some((f, None));
                        self.error = None;
                    }
                    None => self.error = Some(label("invalid")),
                }
            }
        });
        let active = self
            .selected_visit
            .unwrap_or_else(|| idx.index_at(self.frame));
        let v = &idx.visits[active];
        ui.horizontal_wrapped(|ui| {
            let line = format!(
                "{} · {} {} · {}",
                v.location(),
                label("executed"),
                v.occurrence,
                catalog.label(&v.kind)
            );
            if hit
                || ui.selectable_label(true, line).double_clicked()
                || ui.button(label("jump")).clicked()
            {
                jump = Some((v.story.clone(), v.node.clone()));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.text)
                    .hint_text(label("note"))
                    .desired_width((available - 240.).max(120.))
                    .char_limit(1500),
            );
            if ui
                .add_enabled(
                    !self.text.trim().is_empty(),
                    egui::Button::new(label("add")),
                )
                .clicked()
            {
                let updated = if let Some(n) = self.edit.and_then(|i| idx.notes.get(i)) {
                    let mut n = n.clone();
                    n.text = self.text.trim().to_owned();
                    Ok(n)
                } else {
                    idx.note(self.frame, &self.text).map(|mut n| {
                        n.story.clone_from(&v.story);
                        n.node.clone_from(&v.node);
                        n.occurrence = v.occurrence;
                        n
                    })
                };
                match updated {
                    Ok(n) => change = Some((self.edit, Some(n))),
                    Err(e) => self.error = Some(e.to_string()),
                }
            }
            if self.edit.is_some() && ui.button(label("cancel")).clicked() {
                self.text.clear();
                self.edit = None;
            }
        });
        ui.horizontal_wrapped(|ui| {
            shell::studio::tool_tab(
                ui,
                &mut self.steps,
                false,
                format!("{} ({})", label("notes"), idx.notes.len()),
            );
            if shell::studio::tool_tab(
                ui,
                &mut self.steps,
                true,
                format!("{} ({})", label("steps"), idx.visits.len()),
            )
            .clicked()
            {
                self.follow = true;
            }
            ui.label(label("jump_hint"));
        });
        let mut area = egui::ScrollArea::vertical()
            .id_salt(("movie-list", self.steps))
            .max_height(154.)
            .auto_shrink([false, true]);
        if self.steps {
            let row_height = ui.spacing().interact_size.y.max(30.0);
            if self.follow {
                area = area.vertical_scroll_offset(
                    (active as f32 * (row_height + ui.spacing().item_spacing.y) - 52.).max(0.),
                );
                self.follow = false;
            }
            area.show_rows(ui, row_height, idx.visits.len(), |ui, rows| {
                for i in rows {
                    let v = &idx.visits[i];
                    let caption = format!(
                        "{}   {}   ·   {} {}    {}",
                        clock(v.frame, fps),
                        v.location(),
                        label("executed"),
                        v.occurrence,
                        catalog.label(&v.kind)
                    );
                    let size = Vec2::new(ui.available_width(), row_height);
                    let row = desk::list_row(ui, size, active == i, caption);
                    if row.clicked() {
                        seek = Some((v.frame, Some(i)));
                    }
                    if row.double_clicked() {
                        jump = Some((v.story.clone(), v.node.clone()));
                    }
                }
            });
        } else {
            let row_height = ui.spacing().interact_size.y.max(30.);
            area.show_rows(ui, row_height, idx.notes.len(), |ui, rows| {
                for i in rows {
                    let n = &idx.notes[i];
                    let frame = idx.note_frame(n);
                    let time = frame
                        .map(|f| clock(f, fps))
                        .unwrap_or_else(|| label("detached"));
                    ui.horizontal(|ui| {
                        let caption = format!(
                            "{time}   {}/{} ×{}   {}",
                            n.story, n.node, n.occurrence, n.text
                        );
                        let size = Vec2::new((ui.available_width() - 150.).max(80.), row_height);
                        if let Some(f) = frame {
                            let row = desk::list_row(ui, size, f == self.frame, caption)
                                .on_hover_text(&n.text);
                            if row.clicked() {
                                seek = Some((f, idx.visit_index(&n.story, &n.node, n.occurrence)));
                            }
                            if row.double_clicked() {
                                jump = Some((n.story.clone(), n.node.clone()));
                            }
                        } else {
                            ui.add_sized(size, egui::Label::new(caption).truncate())
                                .on_hover_text(&n.text);
                        }
                        if ui.small_button(label("edit")).clicked() {
                            self.edit = Some(i);
                            self.text.clone_from(&n.text);
                            if let Some(f) = frame {
                                seek = Some((f, idx.visit_index(&n.story, &n.node, n.occurrence)));
                            }
                        }
                        if ui.small_button(label("remove")).clicked() {
                            remove = Some(i);
                        }
                    });
                }
            });
        }
        if let Some((f, i)) = seek {
            self.playback = None;
            self.now.stream = None;
            self.then.stream = None;
            self.frame = f;
            self.selected_visit = i;
            self.follow = i.is_none();
        }
        if let Some(i) = remove {
            change = Some((Some(i), None));
        }
        if let Some((i, n)) = change {
            match doc.change_note(i, n) {
                Ok(()) => {
                    self.edit = None;
                    self.text.clear();
                    self.steps = false;
                    self.error = None;
                }
                Err(e) => self.error = Some(e.to_string()),
            }
        }
        jump
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[cfg(windows)]
    #[ignore = "set LOM_EDITOR_COMPONENTS and LOM_LIVE_QA to the Windows render fixtures"]
    fn paired_native_movies_commit_the_same_visit_from_both_decoders() {
        let folder = PathBuf::from(std::env::var_os("LOM_LIVE_QA").unwrap());
        let current = Document::open(&folder.join("after.mp4")).unwrap();
        let previous = Document::open(&folder.join("before.mp4")).unwrap();
        let mut review = Review {
            open: true,
            current: Some(current),
            previous: Some(previous),
            compare: true,
            playback: Some(Playback {
                next: Instant::now(),
                frame: 0,
            }),
            ..Review::default()
        };
        let ctx = egui::Context::default();
        let mut shown = 0;
        let mut shifted = false;
        let deadline = Instant::now() + Duration::from_secs(60);
        while let Some(clock) = &mut review.playback {
            assert!(Instant::now() < deadline, "playback stuck at {shown}");
            clock.next = Instant::now();
            review.play_movie(&ctx).unwrap();
            if review.now.image.is_none() || review.frame < shown {
                std::thread::sleep(Duration::from_millis(3));
                continue;
            }
            let now = &review.current.as_ref().unwrap().index;
            let then = &review.previous.as_ref().unwrap().index;
            let paired = now.matching_frame(then, shown, None).unwrap();
            assert_eq!(review.frame, shown);
            assert!(matches!(&review.now.image,Some((at, Ok(_))) if *at == shown));
            assert!(matches!(&review.then.image,Some((at, Ok(_))) if *at == paired));
            shifted |= shown != paired;
            shown += 1;
        }
        assert!(shifted, "use a retake with a different duration");
        assert_eq!(shown, review.current.as_ref().unwrap().index.frames);
        assert!(review.now.stream.is_none() && review.then.stream.is_none());
    }

    #[test]
    fn reviewing_at_83_seconds_can_save_a_note_and_double_click_back_to_the_line() {
        use crate::video_render::timeline::tests::{first, fixture};
        use egui::accesskit::{Action, ActionRequest, Role};
        let root = tempfile::tempdir().unwrap();
        let project = fixture();
        let path = first(&project, root.path());
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::new(&cc, None, None);
        app.install(project);
        app.movie.current = Some(Document::open(&path).unwrap());
        app.movie.open = true;
        app.movie.clock = "1:23".to_string();
        // Keep the decoder out of this UI test. The index and note file are read from disk.
        let texture = ctx.load_texture(
            "movie test",
            egui::ColorImage::filled([16, 9], egui::Color32::GRAY),
            egui::TextureOptions::LINEAR,
        );
        let mut time = 1.0;
        let mut draw = |app: &mut App, events| {
            time += 0.03;
            app.movie.now.image = Some((app.movie.frame, Ok(texture.clone())));
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1240., 960.),
                    )),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| app.video_review(ctx),
            )
        };
        let click = |result: &egui::FullOutput, caption: &str| {
            let target = result
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .find(|(_, n)| n.role() == Role::Button && n.label() == Some(caption))
                .unwrap()
                .0;
            vec![egui::Event::AccessKitActionRequest(ActionRequest {
                action: Action::Click,
                target,
                data: None,
            })]
        };
        draw(&mut app, vec![]);
        let initial = draw(&mut app, vec![]);
        draw(&mut app, click(&initial, &label("seek")));
        assert_eq!(app.movie.frame, 2490);
        app.movie.text = "检查这句的停顿".to_owned();
        let frame = draw(&mut app, vec![]);
        draw(&mut app, click(&frame, &label("add")));
        let updated = Document::open(&path).unwrap();
        assert_eq!(updated.index.notes.len(), 1);
        assert_eq!(updated.index.notes[0].node, "rain");
        assert_eq!(updated.index.notes[0].offset, 12);
        let result = draw(&mut app, vec![]);
        let caption = format!("{} · 2490", label("frame"));
        let rect = result
            .platform_output
            .accesskit_update
            .unwrap()
            .nodes
            .into_iter()
            .find_map(|(_, n)| {
                (n.label() == Some(caption.as_str()))
                    .then(|| n.bounds())
                    .flatten()
            })
            .expect("displayed frame");
        let pos = egui::pos2(
            ((rect.x0 + rect.x1) / 2.) as f32,
            ((rect.y0 + rect.y1) / 2.) as f32,
        );
        for pressed in [true, false, true, false] {
            draw(
                &mut app,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::default(),
                    },
                ],
            );
        }
        assert!(!app.movie.open);
        assert_eq!(app.story()["nodes"][app.selected]["id"], "rain");
        app.selected = 2;
        app.movie.open = true;
        draw(&mut app, vec![]);
        let frame = draw(&mut app, vec![]);
        draw(&mut app, click(&frame, &label("match")));
        assert_eq!(app.movie.frame, 2553);
    }

    #[test]
    fn time_labels_roundtrip_to_the_same_frame() {
        for fps in [30, 60] {
            for f in [
                0,
                1,
                2,
                29,
                30,
                31,
                58,
                59,
                60,
                83 * fps + 4,
                3600 * fps - 1,
            ] {
                assert_eq!(parse_clock(&clock(f, fps), fps, 3600 * fps), Some(f));
            }
            for text in ["1:23", "01：23", "83"] {
                assert_eq!(parse_clock(text, fps, 90 * fps), Some(83 * fps));
            }
            for text in ["1:60", "-1", "NaN", "inf", "60:00", "1:2:3"] {
                assert_eq!(parse_clock(text, fps, 3600 * fps), None);
            }
        }
    }
}
