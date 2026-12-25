//! Editor-only appearance. One studio follows the workspace across project tabs.
pub(crate) mod cli;
mod editor;
mod model;
mod paint;
mod scene;
#[cfg(test)]
mod tests;

use crate::shell::{self, Theme};
use eframe::egui::{self, Color32, Pos2, Rect};
use model::*;
use scene::Scene;
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Clone, Copy)]
enum Request {
    Open,
    Builtin(Theme),
    Reset,
}

#[derive(Default)]
struct Capture {
    active: bool,
    down: bool,
    released: Option<Pos2>,
    cancel: bool,
    request: Option<Request>,
}

impl egui::Plugin for Capture {
    fn debug_name(&self) -> &'static str {
        "appearance picker"
    }
    fn input_hook(&mut self, input: &mut egui::RawInput) {
        use egui::{Event, Key, PointerButton};
        input.events.retain(|event| match event {
            Event::Key {
                key: Key::T,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } if modifiers.ctrl && modifiers.alt => {
                self.request = Some(if modifiers.shift {
                    Request::Reset
                } else {
                    Request::Open
                });
                false
            }
            Event::Key {
                key: Key::Escape,
                pressed: true,
                ..
            } if self.active => {
                self.cancel = true;
                false
            }
            Event::PointerButton {
                button,
                pressed,
                pos,
                ..
            } if self.active => {
                if *button == PointerButton::Primary {
                    if *pressed {
                        self.down = true
                    } else if self.down {
                        self.down = false;
                        self.released = Some(*pos)
                    }
                } else if !*pressed {
                    self.cancel = true
                }
                false
            }
            Event::MouseWheel { .. } | Event::Touch { .. } if self.active => false,
            _ => true,
        });
        if self.active && !input.focused {
            self.cancel = true
        }
    }
}

pub(super) fn open(ctx: &egui::Context) {
    if let Some(p) = ctx.plugin_opt::<Capture>() {
        p.lock().request = Some(Request::Open)
    }
    ctx.request_repaint();
}

pub(super) fn builtin(ctx: &egui::Context, theme: Theme) {
    if let Some(p) = ctx.plugin_opt::<Capture>() {
        p.lock().request = Some(Request::Builtin(theme))
    }
    ctx.request_repaint();
}

#[derive(Clone, Copy, PartialEq)]
enum Pick {
    Color(bool),
    Bind(bool),
    Move([f32; 2]),
}

#[derive(PartialEq, Clone, Copy)]
enum Page {
    Colors,
    Stickers,
    Library,
}

pub(super) struct Studio {
    library: Library,
    builtin: Theme,
    themes: Vec<(Uuid, String)>,
    active: Option<Uuid>,
    skin: Skin,
    pictures: Pictures,
    open: bool,
    dirty: bool,
    preview: bool,
    page: Page,
    status: String,
    pick: Option<Pick>,
    target: Target,
    state: State,
    sticker: usize,
    proportional: bool,
    exact: Option<Rgba>,
    hex: Option<(Slot, String)>,
    pending_delete: Option<Uuid>,
    confirm_discard: bool,
}

impl Studio {
    pub(super) fn load(
        ctx: &egui::Context,
        root: PathBuf,
        builtin: Theme,
        use_saved: bool,
    ) -> Self {
        ctx.add_plugin(Capture::default());
        let library = Library(root);
        let mut this = Self {
            builtin,
            library,
            themes: Vec::new(),
            active: None,
            skin: Skin::blank(builtin),
            pictures: Pictures::new(),
            open: false,
            dirty: false,
            preview: true,
            page: Page::Colors,
            status: String::new(),
            pick: None,
            target: Target::Window,
            state: State::Normal,
            sticker: 0,
            proportional: true,
            exact: None,
            hex: None,
            pending_delete: None,
            confirm_discard: false,
        };
        if use_saved {
            if let Some(id) = this.library.active() {
                if let Err(e) = this.switch(ctx, id, false) {
                    this.status = format!("自定义主题读取失败，已使用内置配色。{e:#}");
                }
            }
        }
        this
    }

    pub(super) fn show_designer(&mut self, ctx: &egui::Context, stickers: bool) {
        self.page = if stickers {
            Page::Stickers
        } else {
            Page::Colors
        };
        open(ctx);
    }

    fn replace(&mut self, id: Option<Uuid>, skin: Skin, pictures: Pictures) {
        self.skin = skin;
        self.active = id;
        self.pictures = pictures;
        self.target = Target::Window;
        self.sticker = 0;
        self.state = State::Normal;
        self.dirty = false;
        self.preview = true;
        self.pick = None;
        self.hex = None;
        self.exact = None;
        self.pending_delete = None;
        self.confirm_discard = false;
    }

    fn switch(&mut self, ctx: &egui::Context, id: Uuid, persist: bool) -> anyhow::Result<()> {
        let (skin, pictures) = Skin::read(ctx, &self.library.path(id))?;
        if persist {
            self.library.select(Some(id))?;
        }
        self.replace(Some(id), skin, pictures);
        Ok(())
    }

    fn restore(&mut self, ctx: &egui::Context) -> anyhow::Result<()> {
        if let Some(id) = self.library.active() {
            self.switch(ctx, id, false)
        } else {
            self.replace(None, Skin::blank(self.builtin), Pictures::new());
            Ok(())
        }
    }

    fn save(&mut self, as_new: bool) -> anyhow::Result<()> {
        let id = self.active.filter(|_| !as_new).unwrap_or_else(Uuid::new_v4);
        self.skin.name = self.skin.name.trim().into();
        self.skin.write(&self.library.path(id))?;
        self.library.select(Some(id))?;
        self.active = Some(id);
        self.dirty = false;
        self.preview = true;
        self.confirm_discard = false;
        self.themes = self.library.list();
        Ok(())
    }

    fn disable(&mut self) {
        self.replace(None, Skin::blank(self.builtin), Pictures::new());
        self.status = match self.library.select(None) {
            Ok(()) => "已恢复内置配色，已保存的主题仍在主题库中。".into(),
            Err(e) => format!("本次已恢复，保存设置失败。{e:#}"),
        };
    }

    pub(super) fn begin(&mut self, ctx: &egui::Context, theme: &mut Theme) {
        let request = ctx.plugin::<Capture>().lock().request.take();
        match request {
            Some(Request::Reset) => {
                self.disable();
                self.open = false;
            }
            Some(Request::Builtin(t)) => {
                self.builtin = t;
                self.disable();
                self.open = false;
            }
            Some(Request::Open) => {
                self.themes = self.library.list();
                self.open = true;
                self.pick = None;
            }
            None => {}
        }
        let base = if self.preview {
            self.skin.base()
        } else {
            self.builtin
        };
        if *theme != base || shell::studio::theme(ctx) != base {
            *theme = base;
            shell::apply_theme(ctx, base);
        }
        if self.needs_controls() {
            ctx.enable_accesskit();
        }
    }

    fn needs_controls(&self) -> bool {
        self.open
            || self.skin.rules.iter().any(|r| {
                matches!(r.target, Target::Control { .. })
                    || matches!(r.slot, Slot::Fill | Slot::Border | Slot::Ink)
            })
            || self
                .skin
                .stickers
                .iter()
                .any(|s| s.visible && matches!(s.target, Target::Control { .. }))
    }

    pub(super) fn finish(&mut self, ctx: &egui::Context, clean: bool) {
        if clean || (!self.open && self.active.is_none()) {
            if self.pick.is_some() {
                self.cancel_move()
            }
            ctx.plugin::<Capture>().lock().active = false;
            return;
        }
        let scene = Scene::read(ctx, self.needs_controls());
        if self.pick.is_some() {
            self.picking(ctx, &scene)
        }
        let samples = if self.preview {
            scene.paint(
                ctx,
                &self.skin,
                &mut self.pictures,
                (self.open && self.page == Page::Colors).then_some(self.target),
            )
        } else {
            Vec::new()
        };
        if self.open && self.pick.is_none() {
            self.editor(ctx, &scene, &samples);
        }
        let plugin = ctx.plugin::<Capture>();
        let mut capture = plugin.lock();
        if !capture.active && self.pick.is_some() {
            capture.down = false;
            capture.cancel = false;
            capture.released = None;
        }
        capture.active = self.pick.is_some();
    }

    fn cancel_move(&mut self) {
        if let Some(Pick::Move(previous)) = self.pick {
            if let Some(s) = self.skin.stickers.get_mut(self.sticker) {
                s.center = previous;
            }
        }
        self.pick = None;
    }

    fn picking(&mut self, ctx: &egui::Context, scene: &Scene) {
        let (cancel, down, release) = {
            let plugin = ctx.plugin::<Capture>();
            let mut capture = plugin.lock();
            (
                std::mem::take(&mut capture.cancel),
                capture.down,
                capture.released.take(),
            )
        };
        if cancel {
            self.cancel_move();
            ctx.request_repaint();
            return;
        }
        let pos = release.or_else(|| ctx.pointer_hover_pos());
        let Some(mode) = self.pick else { return };
        let painter = ctx.debug_painter();
        let mut message;
        let mut focus = None;
        match mode {
            Pick::Move(_) => {
                message = "拖动或单击放置贴图".to_owned();
                let s = &mut self.skin.stickers[self.sticker];
                if let Some(e) = scene.resolve(s.target) {
                    if let Some(p) = pos.filter(|_| down || release.is_some()) {
                        let offset = (p - e.rect.min) / e.rect.size();
                        s.center = [offset.x.clamp(-10., 11.), offset.y.clamp(-10., 11.)];
                    }
                    focus = Some(s.rect(e.rect));
                    if release.is_some() {
                        self.pick = None;
                        self.dirty = true;
                    }
                } else {
                    message = "绑定目标未显示，请先切回对应页面".into()
                }
            }
            Pick::Color(widget) | Pick::Bind(widget) => {
                message = if widget {
                    "点选控件"
                } else {
                    "点选区域"
                }
                .into();
                if let Some(e) = pos.and_then(|p| scene.pick(p, widget)) {
                    focus = Some(e.clip);
                    message.push_str(&format!("  ·  {}", scene.title(e.target)));
                    if release.is_some() {
                        if matches!(mode, Pick::Color(_)) {
                            self.set_target(e.target);
                        } else {
                            self.bind(e.target);
                        }
                        self.pick = None;
                    }
                }
            }
        }
        if let Some(rect) = focus {
            painter.rect_stroke(
                rect.expand(2.),
                5,
                egui::Stroke::new(4_f32, Color32::from_rgb(23, 40, 69)),
                egui::StrokeKind::Outside,
            );
            painter.rect_stroke(
                rect.expand(3.),
                5,
                egui::Stroke::new(2_f32, Color32::from_rgb(104, 224, 222)),
                egui::StrokeKind::Outside,
            );
        }
        let screen = ctx.content_rect();
        let center = if pos.is_some_and(|p| p.y < screen.top() + 76.) {
            screen.center_bottom() - egui::vec2(0., 42.)
        } else {
            screen.center_top() + egui::vec2(0., 42.)
        };
        let text = format!("{message}     ·     Esc 取消");
        let galley = painter.layout_no_wrap(text, egui::FontId::proportional(15.), Color32::WHITE);
        let rect = Rect::from_center_size(center, galley.size());
        painter.rect_filled(
            rect.expand2(egui::vec2(20., 12.)),
            12,
            Color32::from_rgb(23, 40, 69),
        );
        painter.galley(rect.min, galley, Color32::WHITE);
        ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        if self.pick.is_none() {
            ctx.request_repaint();
        }
    }

    fn set_target(&mut self, target: Target) {
        self.target = target;
        self.exact = None;
        self.hex = None;
        self.state = State::Normal;
    }

    fn bind(&mut self, target: Target) {
        let s = &mut self.skin.stickers[self.sticker];
        s.target = target;
        s.center = [0.5, 0.5];
        self.dirty = true;
    }
}
