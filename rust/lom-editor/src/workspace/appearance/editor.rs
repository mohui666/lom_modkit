use super::*;
use crate::i18n;
use egui::{vec2, Button, ComboBox, DragValue, RichText, Ui};
use paint::{color, default_color};
use rfd::FileDialog;

fn section(ui: &mut Ui, title: &str, show: impl FnOnce(&mut Ui)) {
    let v = ui.visuals();
    egui::Frame::new()
        .fill(v.faint_bg_color)
        .stroke(v.window_stroke)
        .corner_radius(7)
        .inner_margin(11)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.strong(title);
            show(ui);
        });
}

pub(super) fn hex(c: Rgba) -> String {
    format!("#{:02X}{:02X}{:02X}{:02X}", c[0], c[1], c[2], c[3])
}

pub(super) fn parse(s: &str) -> Option<Rgba> {
    let s = s.trim().trim_start_matches('#');
    if !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(s, 16).ok()?;
    match s.len() {
        6 => Some(((n << 8) | 255).to_be_bytes()),
        8 => Some(n.to_be_bytes()),
        _ => None,
    }
}

impl Studio {
    pub(super) fn editor(&mut self, ctx: &egui::Context, scene: &Scene, samples: &[Rgba]) {
        let screen = ctx.content_rect();
        let width = (screen.width() - 62.).clamp(266., 394.);
        let height = (screen.height() - 306.).clamp(135., 498.);
        let mut show = true;
        let mut close = false;
        egui::Window::new(i18n::key("appearance.title"))
            .id(egui::Id::new("appearance-studio"))
            .order(egui::Order::Foreground)
            .default_pos(screen.right_top() + vec2(-width - 50., 54.))
            .resizable(false)
            .collapsible(false)
            .open(&mut show)
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing = vec2(7., 7.);
                ui.spacing_mut().button_padding = vec2(9., 5.);
                ui.spacing_mut().interact_size.y = 28.;
                ui.horizontal(|ui| {
                    ui.label(i18n::tr("名称"));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut self.skin.name)
                                .desired_width(width - 158.)
                                .hint_text(i18n::key("appearance.name")),
                        )
                        .changed()
                    {
                        self.dirty = true;
                    }
                    ui.checkbox(&mut self.preview, i18n::key("appearance.preview"));
                });
                ui.columns(3, |cols| {
                    for (ui, (page, label)) in cols.iter_mut().zip([
                        (Page::Colors, i18n::key("appearance.colors")),
                        (Page::Stickers, i18n::key("appearance.stickers")),
                        (Page::Library, i18n::key("appearance.library")),
                    ]) {
                        if ui
                            .add_sized(
                                [ui.available_width(), 32.],
                                Button::selectable(self.page == page, label),
                            )
                            .clicked()
                        {
                            self.page = page;
                            self.pending_delete = None;
                            self.status.clear();
                        }
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt(("skin-page", self.page as usize))
                    .max_height(height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        match self.page {
                            Page::Colors => self.colors(ui, scene, samples),
                            Page::Stickers => self.stickers(ui, scene),
                            Page::Library => self.library_ui(ui),
                        }
                    });
                ui.separator();
                if self.confirm_discard {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(i18n::key("appearance.dirty"));
                        if ui.button(i18n::key("appearance.discard")).clicked() {
                            match self.restore(ctx) {
                                Ok(()) => close = true,
                                Err(e) => self.status = format!("{e:#}"),
                            }
                        }
                        if ui.button(i18n::tr("继续编辑")).clicked() {
                            self.confirm_discard = false
                        }
                    });
                } else if !self.status.is_empty() {
                    ui.add(egui::Label::new(RichText::new(&self.status).small()).truncate())
                        .on_hover_text(&self.status);
                } else {
                    ui.small(if self.dirty {
                        i18n::key("appearance.autosave_hint")
                    } else {
                        i18n::key("appearance.restore_key")
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(self.dirty, Button::new(i18n::key("appearance.revert")))
                        .on_hover_text(i18n::key("appearance.revert_hint"))
                        .clicked()
                    {
                        match self.restore(ctx) {
                            Ok(()) => self.status = i18n::key("appearance.reverted"),
                            Err(e) => self.status = format!("{e:#}"),
                        }
                    }
                    let copy = ui.button(i18n::key("appearance.save_as")).clicked();
                    let accent = ui.visuals().hyperlink_color;
                    let save = ui
                        .add_sized(
                            [134., 33.],
                            Button::new(
                                RichText::new(i18n::key("appearance.save")).strong().color(
                                    if accent.intensity() > 0.63 {
                                        Color32::BLACK
                                    } else {
                                        Color32::WHITE
                                    },
                                ),
                            )
                            .fill(accent),
                        )
                        .clicked();
                    if save || copy {
                        if copy
                            && self
                                .themes
                                .iter()
                                .any(|(_, name)| name == self.skin.name.trim())
                        {
                            self.skin
                                .name
                                .push_str(&i18n::key("appearance.copy_suffix"));
                        }
                        self.status = match self.save(copy) {
                            Ok(()) => i18n::message(
                                "appearance.applied",
                                &[("name", self.skin.name.to_string())],
                            ),
                            Err(e) => i18n::message(
                                "appearance.save_error",
                                &[("error", format!("{e:#}"))],
                            ),
                        };
                    }
                });
            });
        if !show && self.dirty {
            self.confirm_discard = true
        } else if !show || close {
            self.open = false;
            self.preview = true;
            self.status.clear();
        }
        if self.pick.is_some() {
            self.preview = true;
        }
        if !show || close || self.pick.is_some() {
            ctx.request_repaint()
        }
    }

    fn colors(&mut self, ui: &mut Ui, scene: &Scene, samples: &[Rgba]) {
        ui.horizontal_wrapped(|ui| {
            ui.label(i18n::key("appearance.base"));
            ComboBox::from_id_salt("base")
                .width(134.)
                .selected_text(self.skin.base().label())
                .show_ui(ui, |ui| {
                    for t in Theme::ALL {
                        if ui
                            .selectable_value(&mut self.skin.base, t.id().to_owned(), t.label())
                            .changed()
                        {
                            self.dirty = true;
                            self.hex = None;
                        }
                    }
                });
            if ui
                .button(i18n::key("appearance.clear"))
                .on_hover_text(i18n::key("appearance.clear_hint"))
                .clicked()
            {
                let before = self.skin.rules.len();
                self.skin.rules.retain(|r| r.target != self.target);
                self.dirty |= self.skin.rules.len() != before;
                self.hex = None;
            }
        });
        section(ui, &i18n::key("appearance.scope"), |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .selectable_label(
                        self.target == Target::Window,
                        i18n::key("appearance.global"),
                    )
                    .clicked()
                {
                    self.set_target(Target::Window);
                }
                if ui.button(i18n::key("appearance.pick_panel")).clicked() {
                    self.pick = Some(Pick::Color(false))
                }
                if ui.button(i18n::key("appearance.pick_control")).clicked() {
                    self.pick = Some(Pick::Color(true))
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(i18n::key("appearance.current"));
                let mut selected = self.target;
                ComboBox::from_id_salt("scope")
                    .width(214.)
                    .selected_text(scene.title(self.target))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut selected,
                            Target::Window,
                            i18n::key("appearance.global"),
                        );
                        let mut targets = vec![];
                        for t in scene
                            .panels
                            .iter()
                            .map(|p| p.target)
                            .chain(self.skin.rules.iter().map(|r| r.target))
                        {
                            if t == Target::Window || targets.contains(&t) {
                                continue;
                            }
                            targets.push(t);
                            ui.selectable_value(&mut selected, t, scene.title(t));
                        }
                    });
                if selected != self.target {
                    self.set_target(selected);
                }
            });
        });
        section(ui, &i18n::key("appearance.states"), |ui| {
            ui.horizontal_wrapped(|ui| {
                for (s, name) in [
                    (State::Normal, i18n::key("appearance.normal")),
                    (State::Hover, i18n::key("appearance.hover")),
                    (State::Pressed, i18n::key("appearance.pressed")),
                    (State::Selected, i18n::key("appearance.selected")),
                    (State::Disabled, i18n::key("appearance.disabled")),
                ] {
                    if ui.selectable_value(&mut self.state, s, name).changed() {
                        self.hex = None;
                    }
                }
            });
            self.row(ui, self.state, Slot::Fill, &i18n::key("appearance.fill"));
            self.row(ui, self.state, Slot::Ink, &i18n::key("appearance.ink"));
            self.row(
                ui,
                self.state,
                Slot::Border,
                &i18n::key("appearance.border"),
            );
        });
        if !matches!(self.target, Target::Control { .. }) {
            section(ui, &i18n::key("appearance.regions"), |ui| {
                for (slot, name) in [
                    (Slot::Background, i18n::key("appearance.background")),
                    (Slot::Surface, i18n::key("appearance.surface")),
                    (Slot::Text, i18n::key("appearance.body")),
                    (Slot::Muted, i18n::key("appearance.muted")),
                    (Slot::Input, i18n::key("appearance.input")),
                    (Slot::Faint, i18n::key("appearance.faint")),
                    (Slot::Accent, i18n::key("appearance.accent")),
                    (Slot::Warning, i18n::key("appearance.warning")),
                    (Slot::Error, i18n::key("appearance.error")),
                ] {
                    self.row(ui, State::Normal, slot, &name);
                }
            });
        }
        section(ui, &i18n::key("appearance.replace"), |ui| {
            ui.small(i18n::key("appearance.replace_hint"));
            let mut colors = samples.to_vec();
            for r in &self.skin.rules {
                if r.target != self.target {
                    continue;
                }
                if let Slot::Replace(from) = r.slot {
                    if !colors.contains(&from) {
                        colors.push(from)
                    }
                }
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5., 5.);
                for c in colors {
                    let actual = self
                        .skin
                        .get(self.target, State::Normal, Slot::Replace(c))
                        .unwrap_or(c);
                    let stroke = if self.exact == Some(c) {
                        egui::Stroke::new(2_f32, ui.visuals().hyperlink_color)
                    } else {
                        ui.visuals().window_stroke
                    };
                    if ui
                        .add_sized(
                            [24., 24.],
                            Button::new("").fill(color(actual)).stroke(stroke),
                        )
                        .on_hover_text(hex(c))
                        .clicked()
                    {
                        self.exact = Some(c);
                        self.hex = None;
                    }
                }
            });
            if let Some(c) = self.exact {
                self.row(
                    ui,
                    State::Normal,
                    Slot::Replace(c),
                    &i18n::key("appearance.new_color"),
                );
            }
        });
    }

    fn row(&mut self, ui: &mut Ui, state: State, slot: Slot, name: &str) {
        let value = self.skin.get(self.target, state, slot);
        let fallback = if let Target::Control { panel, .. } = self.target {
            self.skin.get(Target::Panel(panel), state, slot)
        } else {
            None
        };
        let mut c = value
            .or(fallback)
            .or_else(|| {
                if self.target != Target::Window {
                    self.skin.get(Target::Window, state, slot)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| default_color(ui.visuals(), slot, state).to_srgba_unmultiplied());
        ui.push_id(name, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add_sized([85., 26.], egui::Label::new(name));
                let mut changed = ui.color_edit_button_srgba_unmultiplied(&mut c).changed();
                let mut text = self
                    .hex
                    .as_ref()
                    .filter(|x| x.0 == slot)
                    .map_or_else(|| hex(c), |x| x.1.clone());
                let valid = parse(&text).is_some();
                let response = ui
                    .add(
                        egui::TextEdit::singleline(&mut text)
                            .desired_width(103.)
                            .char_limit(9)
                            .text_color(if valid {
                                ui.visuals().text_color()
                            } else {
                                ui.visuals().error_fg_color
                            }),
                    )
                    .on_hover_text(i18n::key("appearance.hex"));
                if response.changed() {
                    if let Some(v) = parse(&text) {
                        c = v;
                        changed = true
                    }
                    self.hex = Some((slot, text));
                }
                if response.lost_focus() {
                    self.hex = None
                }
                if changed {
                    self.skin.set(self.target, state, slot, Some(c));
                    self.dirty = true;
                }
                if ui
                    .add_enabled(
                        value.is_some(),
                        Button::new(if value.is_some() { "重置" } else { "继承" }).small(),
                    )
                    .clicked()
                {
                    self.skin.set(self.target, state, slot, None);
                    self.dirty = true;
                    self.hex = None;
                }
            })
        });
    }

    fn stickers(&mut self, ui: &mut Ui, scene: &Scene) {
        let ctx = ui.ctx().clone();
        ui.horizontal_wrapped(|ui| {
            if ui.button(i18n::key("appearance.add")).clicked() {
                if let Some(paths) = FileDialog::new()
                    .add_filter(
                        i18n::key("appearance.image"),
                        &["png", "jpg", "jpeg", "gif"],
                    )
                    .pick_files()
                {
                    let mut errors = vec![];
                    for p in paths {
                        match self.skin.add(&ctx, &mut self.pictures, &p) {
                            Ok(i) => {
                                self.sticker = i;
                                self.dirty = true;
                                self.preview = true;
                            }
                            Err(e) => errors.push(format!("{}  {e:#}", p.display())),
                        }
                    }
                    self.status = errors.join("\n");
                }
            }
            ui.small(i18n::key("appearance.formats"));
        });
        if self.skin.stickers.is_empty() {
            section(ui, &i18n::key("appearance.place"), |ui| {
                ui.label(i18n::key("appearance.add_hint"));
                ui.label(i18n::key("appearance.pass_hint"));
            });
            return;
        }
        let count = self.skin.stickers.len();
        self.sticker = self.sticker.min(count - 1);
        section(ui, &i18n::key("appearance.layers"), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("stickers")
                .max_height(112.)
                .show(ui, |ui| {
                    for (i, s) in self.skin.stickers.iter_mut().enumerate().rev() {
                        ui.push_id(i, |ui| {
                            ui.horizontal(|ui| {
                                self.dirty |= ui
                                    .checkbox(&mut s.visible, "")
                                    .on_hover_text(i18n::key("appearance.show"))
                                    .changed();
                                if let Some(p) = self.pictures.get(&s.image) {
                                    ui.image((p.texture.id(), vec2(25., 25.)));
                                }
                                let title = format!(
                                    "{}   {}",
                                    if s.behind {
                                        i18n::key("appearance.back")
                                    } else {
                                        i18n::key("appearance.front")
                                    },
                                    s.name
                                );
                                if ui
                                    .add(Button::selectable(self.sticker == i, title).truncate())
                                    .clicked()
                                {
                                    self.sticker = i;
                                }
                            })
                        });
                    }
                });
            ui.horizontal_wrapped(|ui| {
                let up = ui
                    .add_enabled(self.sticker + 1 < count, Button::new(i18n::tr("上移")))
                    .clicked();
                let down = ui
                    .add_enabled(self.sticker > 0, Button::new(i18n::tr("下移")))
                    .clicked();
                if up || down {
                    let next = if up {
                        self.sticker + 1
                    } else {
                        self.sticker - 1
                    };
                    self.skin.stickers.swap(self.sticker, next);
                    self.sticker = next;
                    self.dirty = true;
                }
                if ui.button(i18n::tr("复制")).clicked() {
                    let mut s = self.skin.stickers[self.sticker].clone();
                    s.center[0] = (s.center[0] + 0.04).min(1.);
                    self.skin.stickers.push(s);
                    self.sticker = count;
                    self.dirty = true;
                }
                if ui.button(i18n::tr("移除")).clicked() {
                    self.skin.remove(&mut self.pictures, self.sticker);
                    self.dirty = true;
                    self.sticker = self.sticker.min(self.skin.stickers.len().saturating_sub(1));
                }
            });
        });
        if self.skin.stickers.is_empty() {
            return;
        }
        let target = self.skin.stickers[self.sticker].target;
        section(ui, &i18n::key("appearance.position"), |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .selectable_label(target == Target::Window, i18n::key("appearance.free"))
                    .clicked()
                    && target != Target::Window
                {
                    self.bind(Target::Window);
                }
                if ui.button(i18n::key("appearance.panel")).clicked() {
                    self.pick = Some(Pick::Bind(false));
                }
                if ui.button(i18n::key("appearance.control")).clicked() {
                    self.pick = Some(Pick::Bind(true));
                }
            });
            let s = &mut self.skin.stickers[self.sticker];
            ui.horizontal_wrapped(|ui| {
                ui.label(if s.target == Target::Window {
                    i18n::key("appearance.window")
                } else {
                    scene.title(s.target)
                });
                if ui
                    .add_enabled(
                        !s.fit && scene.resolve(s.target).is_some(),
                        Button::new(i18n::key("appearance.drag")),
                    )
                    .clicked()
                {
                    self.pick = Some(Pick::Move(s.center));
                }
                if ui.button(i18n::key("appearance.center")).clicked() {
                    s.center = [0.5, 0.5];
                    self.dirty = true;
                }
            });
            ui.horizontal_wrapped(|ui| {
                self.dirty |= ui
                    .selectable_value(&mut s.behind, false, i18n::key("appearance.front"))
                    .changed();
                self.dirty |= ui
                    .selectable_value(&mut s.behind, true, i18n::key("appearance.back"))
                    .changed();
                self.dirty |= ui
                    .checkbox(&mut s.fit, i18n::key("appearance.fit"))
                    .changed();
            });
            if !s.fit {
                ui.horizontal_wrapped(|ui| {
                    ui.label(i18n::key("appearance.pivot"));
                    for (n, label) in s.center.iter_mut().zip(["X  ", "Y  "]) {
                        let mut val = *n * 100.;
                        if ui
                            .add(
                                DragValue::new(&mut val)
                                    .speed(0.3)
                                    .range(-1000.0..=1100.)
                                    .custom_formatter(|n, _| format!("{n:.2}"))
                                    .prefix(label)
                                    .suffix(" %"),
                            )
                            .changed()
                        {
                            *n = val / 100.;
                            self.dirty = true;
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(i18n::tr("大小"));
                    let ratio = s.size[0] / s.size[1];
                    for (i, label) in [
                        i18n::key("appearance.width"),
                        i18n::key("appearance.height"),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        if ui
                            .add(
                                DragValue::new(&mut s.size[i])
                                    .speed(1)
                                    .range(1.0..=32768.)
                                    .custom_formatter(|n, _| format!("{n:.1}"))
                                    .prefix(label),
                            )
                            .changed()
                        {
                            if self.proportional {
                                s.size[1 - i] = (if i == 0 {
                                    s.size[0] / ratio
                                } else {
                                    s.size[1] * ratio
                                })
                                .clamp(1., 32768.);
                            }
                            self.dirty = true;
                        }
                    }
                    ui.checkbox(&mut self.proportional, i18n::key("appearance.lock"));
                });
            }
            ui.spacing_mut().slider_width = (ui.available_width() - 154.).max(90.);
            self.dirty |= ui
                .add(
                    egui::Slider::new(&mut s.rotation, -360.0..=360.)
                        .suffix("°")
                        .text(i18n::key("appearance.rotation")),
                )
                .changed();
            let mut opacity = s.opacity as f32 * 100. / 255.;
            if ui
                .add(
                    egui::Slider::new(&mut opacity, 0.0..=100.)
                        .custom_formatter(|n, _| format!("{n:.0}"))
                        .suffix("%")
                        .text(i18n::key("appearance.opacity")),
                )
                .changed()
            {
                s.opacity = (opacity * 255. / 100.).round() as u8;
                self.dirty = true;
            }
        });
        ui.small(i18n::key("appearance.drag_hint"));
    }

    fn library_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        section(ui, &i18n::key("appearance.mine"), |ui| {
            if self.dirty {
                ui.small(i18n::key("appearance.save_first"));
            }
            if self.themes.is_empty() {
                ui.label(i18n::key("appearance.save_hint"));
            }
            let mut switch = None;
            let mut remove = None;
            for (id, name) in &self.themes {
                ui.push_id(*id, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let selected = self.active == Some(*id);
                        if ui
                            .add_enabled(
                                !self.dirty,
                                Button::selectable(selected, name)
                                    .truncate()
                                    .min_size(vec2((ui.available_width() - 143.).max(105.), 29.)),
                            )
                            .clicked()
                        {
                            switch = Some(*id)
                        }
                        if selected {
                            ui.small(i18n::key("appearance.active"));
                        } else if self.pending_delete == Some(*id) {
                            if ui.small_button(i18n::key("appearance.delete")).clicked() {
                                remove = Some(*id);
                            }
                            if ui.small_button(i18n::tr("取消")).clicked() {
                                self.pending_delete = None;
                            }
                        } else if ui.small_button(i18n::tr("删除")).clicked() {
                            self.pending_delete = Some(*id);
                        }
                    })
                });
            }
            if let Some(id) = switch {
                self.status = match self.switch(&ctx, id, true) {
                    Ok(()) => i18n::key("appearance.switched"),
                    Err(e) => format!("{e:#}"),
                };
            }
            if let Some(id) = remove {
                self.status = match std::fs::remove_file(self.library.path(id)) {
                    Ok(()) => {
                        self.themes.retain(|(k, _)| *k != id);
                        i18n::key("appearance.deleted")
                    }
                    Err(e) => i18n::message("appearance.delete_error", &[("error", e.to_string())]),
                };
                self.pending_delete = None;
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(!self.dirty, Button::new(i18n::key("appearance.new")))
                    .clicked()
                {
                    self.replace(None, Skin::blank(self.skin.base()), Pictures::new());
                    self.dirty = true;
                    self.page = Page::Colors;
                    self.status.clear();
                }
                if ui
                    .add_enabled(!self.dirty, Button::new(i18n::key("appearance.builtin")))
                    .clicked()
                {
                    self.disable();
                }
            });
        });
        section(ui, &i18n::key("appearance.share"), |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(!self.dirty, Button::new(i18n::key("appearance.import")))
                    .clicked()
                {
                    if let Some(path) = FileDialog::new()
                        .add_filter(i18n::key("appearance.file"), &["lomtheme"])
                        .pick_file()
                    {
                        self.status = match self.import(&ctx, &path) {
                            Ok(()) => i18n::message(
                                "appearance.imported",
                                &[("name", self.skin.name.to_string())],
                            ),
                            Err(e) => i18n::message(
                                "appearance.import_error",
                                &[("error", format!("{e:#}"))],
                            ),
                        };
                    }
                }
                if ui.button(i18n::key("appearance.export")).clicked() {
                    if let Some(mut path) = FileDialog::new()
                        .add_filter(i18n::key("appearance.file"), &["lomtheme"])
                        .set_file_name("theme.lomtheme")
                        .save_file()
                    {
                        if path.extension().is_none() {
                            path.set_extension("lomtheme");
                        }
                        self.status = match self.skin.write(&path) {
                            Ok(()) => i18n::message(
                                "editor.exported_path",
                                &[("path", path.display().to_string())],
                            ),
                            Err(e) => format!("{e:#}"),
                        };
                    }
                }
            });
            ui.small(i18n::key("appearance.share_hint"));
        });
        ui.small("Ctrl + Alt + T   打开外观设计\nCtrl + Alt + Shift + T   恢复内置外观");
    }

    pub(super) fn import(
        &mut self,
        ctx: &egui::Context,
        path: &std::path::Path,
    ) -> anyhow::Result<()> {
        let (mut skin, pictures) = Skin::read(ctx, path)?;
        let mut i = 2;
        let original = skin.name.clone();
        while self.themes.iter().any(|(_, name)| name == &skin.name) {
            skin.name = format!("{original} ({i})");
            i += 1;
        }
        let id = Uuid::new_v4();
        skin.write(&self.library.path(id))?;
        self.library.select(Some(id))?;
        self.replace(Some(id), skin, pictures);
        self.themes = self.library.list();
        Ok(())
    }
}
