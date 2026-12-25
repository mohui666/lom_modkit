use super::*;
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
        egui::Window::new("外观设计")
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
                    ui.label("名称");
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut self.skin.name)
                                .desired_width(width - 158.)
                                .hint_text("输入主题名称"),
                        )
                        .changed()
                    {
                        self.dirty = true;
                    }
                    ui.checkbox(&mut self.preview, "实时预览");
                });
                ui.columns(3, |cols| {
                    for (ui, (page, label)) in cols.iter_mut().zip([
                        (Page::Colors, "界面配色"),
                        (Page::Stickers, "贴图布置"),
                        (Page::Library, "主题库"),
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
                        ui.label("还有未保存的修改");
                        if ui.button("放弃并关闭").clicked() {
                            match self.restore(ctx) {
                                Ok(()) => close = true,
                                Err(e) => self.status = format!("{e:#}"),
                            }
                        }
                        if ui.button("继续编辑").clicked() {
                            self.confirm_discard = false
                        }
                    });
                } else if !self.status.is_empty() {
                    ui.add(egui::Label::new(RichText::new(&self.status).small()).truncate())
                        .on_hover_text(&self.status);
                } else {
                    ui.small(if self.dirty {
                        "有未保存的修改   ·   保存后下次启动自动使用"
                    } else {
                        "Ctrl + Alt + Shift + T   恢复内置配色"
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(self.dirty, Button::new("撤销修改"))
                        .on_hover_text("恢复上次保存的整套外观")
                        .clicked()
                    {
                        match self.restore(ctx) {
                            Ok(()) => self.status = "已撤销未保存的修改".into(),
                            Err(e) => self.status = format!("{e:#}"),
                        }
                    }
                    let copy = ui.button("另存为").clicked();
                    let accent = ui.visuals().hyperlink_color;
                    let save = ui
                        .add_sized(
                            [134., 33.],
                            Button::new(RichText::new("保存并应用").strong().color(
                                if accent.intensity() > 0.63 {
                                    Color32::BLACK
                                } else {
                                    Color32::WHITE
                                },
                            ))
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
                            self.skin.name.push_str(" 副本");
                        }
                        self.status = match self.save(copy) {
                            Ok(()) => format!("已应用「{}」，可在主题库中切换。", self.skin.name),
                            Err(e) => format!("保存失败。{e:#}"),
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
            ui.label("基础主题");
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
                .button("清空当前范围")
                .on_hover_text("只移除当前对象的颜色覆盖")
                .clicked()
            {
                let before = self.skin.rules.len();
                self.skin.rules.retain(|r| r.target != self.target);
                self.dirty |= self.skin.rules.len() != before;
                self.hex = None;
            }
        });
        section(ui, "应用范围", |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .selectable_label(self.target == Target::Window, "全局")
                    .clicked()
                {
                    self.set_target(Target::Window);
                }
                if ui.button("点选区域").clicked() {
                    self.pick = Some(Pick::Color(false))
                }
                if ui.button("点选控件").clicked() {
                    self.pick = Some(Pick::Color(true))
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("当前");
                let mut selected = self.target;
                ComboBox::from_id_salt("scope")
                    .width(214.)
                    .selected_text(scene.title(self.target))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut selected, Target::Window, "全局");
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
        section(ui, "控件状态", |ui| {
            ui.horizontal_wrapped(|ui| {
                for (s, name) in [
                    (State::Normal, "常规"),
                    (State::Hover, "悬停"),
                    (State::Pressed, "按下"),
                    (State::Selected, "选中"),
                    (State::Disabled, "禁用"),
                ] {
                    if ui.selectable_value(&mut self.state, s, name).changed() {
                        self.hex = None;
                    }
                }
            });
            self.row(ui, self.state, Slot::Fill, "底色");
            self.row(ui, self.state, Slot::Ink, "文字和图标");
            self.row(ui, self.state, Slot::Border, "边框");
        });
        if !matches!(self.target, Target::Control { .. }) {
            section(ui, "区域与内容", |ui| {
                for (slot, name) in [
                    (Slot::Background, "面板背景"),
                    (Slot::Surface, "卡片和窗口"),
                    (Slot::Text, "正文"),
                    (Slot::Muted, "辅助文字"),
                    (Slot::Input, "输入框"),
                    (Slot::Faint, "弱背景"),
                    (Slot::Accent, "强调色"),
                    (Slot::Warning, "警告"),
                    (Slot::Error, "错误"),
                ] {
                    self.row(ui, State::Normal, slot, name);
                }
            });
        }
        section(ui, "按原色替换", |ui| {
            ui.small("从当前范围选取原色，替换同色的界面元素。");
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
                self.row(ui, State::Normal, Slot::Replace(c), "替换色");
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
                    .on_hover_text("输入 #RRGGBB 或 #RRGGBBAA，最后两位是透明度");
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
            if ui.button("＋ 添加贴图").clicked() {
                if let Some(paths) = FileDialog::new()
                    .add_filter("图片", &["png", "jpg", "jpeg", "gif"])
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
            ui.small("PNG  /  JPG  /  GIF    可多选");
        });
        if self.skin.stickers.is_empty() {
            section(ui, "把图片放在喜欢的位置", |ui| {
                ui.label("添加图片后，拖动到窗口任意位置，或绑定到区域与控件。");
                ui.label("平时贴图不拦截点击，跟随主题一起保存。");
            });
            return;
        }
        let count = self.skin.stickers.len();
        self.sticker = self.sticker.min(count - 1);
        section(ui, "图层   ·   同层上方优先", |ui| {
            egui::ScrollArea::vertical()
                .id_salt("stickers")
                .max_height(112.)
                .show(ui, |ui| {
                    for (i, s) in self.skin.stickers.iter_mut().enumerate().rev() {
                        ui.push_id(i, |ui| {
                            ui.horizontal(|ui| {
                                self.dirty |= ui
                                    .checkbox(&mut s.visible, "")
                                    .on_hover_text("显示贴图")
                                    .changed();
                                if let Some(p) = self.pictures.get(&s.image) {
                                    ui.image((p.texture.id(), vec2(25., 25.)));
                                }
                                let title = format!(
                                    "{}   {}",
                                    if s.behind { "背景" } else { "前景" },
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
                    .add_enabled(self.sticker + 1 < count, Button::new("上移"))
                    .clicked();
                let down = ui
                    .add_enabled(self.sticker > 0, Button::new("下移"))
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
                if ui.button("复制").clicked() {
                    let mut s = self.skin.stickers[self.sticker].clone();
                    s.center[0] = (s.center[0] + 0.04).min(1.);
                    self.skin.stickers.push(s);
                    self.sticker = count;
                    self.dirty = true;
                }
                if ui.button("移除").clicked() {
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
        section(ui, "贴图位置", |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .selectable_label(target == Target::Window, "自由放置")
                    .clicked()
                    && target != Target::Window
                {
                    self.bind(Target::Window);
                }
                if ui.button("绑定区域").clicked() {
                    self.pick = Some(Pick::Bind(false));
                }
                if ui.button("绑定控件").clicked() {
                    self.pick = Some(Pick::Bind(true));
                }
            });
            let s = &mut self.skin.stickers[self.sticker];
            ui.horizontal_wrapped(|ui| {
                ui.label(if s.target == Target::Window {
                    "跟随窗口".into()
                } else {
                    scene.title(s.target)
                });
                if ui
                    .add_enabled(
                        !s.fit && scene.resolve(s.target).is_some(),
                        Button::new("拖动定位"),
                    )
                    .clicked()
                {
                    self.pick = Some(Pick::Move(s.center));
                }
                if ui.button("居中").clicked() {
                    s.center = [0.5, 0.5];
                    self.dirty = true;
                }
            });
            ui.horizontal_wrapped(|ui| {
                self.dirty |= ui.selectable_value(&mut s.behind, false, "前景").changed();
                self.dirty |= ui.selectable_value(&mut s.behind, true, "背景").changed();
                self.dirty |= ui.checkbox(&mut s.fit, "铺满目标").changed();
            });
            if !s.fit {
                ui.horizontal_wrapped(|ui| {
                    ui.label("中心");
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
                    ui.label("大小");
                    let ratio = s.size[0] / s.size[1];
                    for (i, label) in ["宽 ", "高 "].into_iter().enumerate() {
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
                    ui.checkbox(&mut self.proportional, "等比");
                });
            }
            ui.spacing_mut().slider_width = (ui.available_width() - 154.).max(90.);
            self.dirty |= ui
                .add(
                    egui::Slider::new(&mut s.rotation, -360.0..=360.)
                        .suffix("°")
                        .text("旋转"),
                )
                .changed();
            let mut opacity = s.opacity as f32 * 100. / 255.;
            if ui
                .add(
                    egui::Slider::new(&mut opacity, 0.0..=100.)
                        .custom_formatter(|n, _| format!("{n:.0}"))
                        .suffix("%")
                        .text("不透明度"),
                )
                .changed()
            {
                s.opacity = (opacity * 255. / 100.).round() as u8;
                self.dirty = true;
            }
        });
        ui.small("拖动时单击即可放置，Esc 取消。平时点击可穿透贴图。");
    }

    fn library_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        section(ui, "我的主题", |ui| {
            if self.dirty {
                ui.small("请先保存或撤销修改，再切换或导入主题。");
            }
            if self.themes.is_empty() {
                ui.label("在配色或贴图页编辑后，点「保存并应用」即可加入主题库。");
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
                            ui.small("使用中");
                        } else if self.pending_delete == Some(*id) {
                            if ui.small_button("确认删除").clicked() {
                                remove = Some(*id);
                            }
                            if ui.small_button("取消").clicked() {
                                self.pending_delete = None;
                            }
                        } else if ui.small_button("删除").clicked() {
                            self.pending_delete = Some(*id);
                        }
                    })
                });
            }
            if let Some(id) = switch {
                self.status = match self.switch(&ctx, id, true) {
                    Ok(()) => "已切换主题".into(),
                    Err(e) => format!("{e:#}"),
                };
            }
            if let Some(id) = remove {
                self.status = match std::fs::remove_file(self.library.path(id)) {
                    Ok(()) => {
                        self.themes.retain(|(k, _)| *k != id);
                        "已删除主题".into()
                    }
                    Err(e) => format!("删除失败。{e}"),
                };
                self.pending_delete = None;
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(!self.dirty, Button::new("新建主题"))
                    .clicked()
                {
                    self.replace(None, Skin::blank(self.skin.base()), Pictures::new());
                    self.dirty = true;
                    self.page = Page::Colors;
                    self.status.clear();
                }
                if ui
                    .add_enabled(!self.dirty, Button::new("恢复内置外观"))
                    .clicked()
                {
                    self.disable();
                }
            });
        });
        section(ui, "主题分享", |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(!self.dirty, Button::new("导入主题…"))
                    .clicked()
                {
                    if let Some(path) = FileDialog::new()
                        .add_filter("LOM 编辑器主题", &["lomtheme"])
                        .pick_file()
                    {
                        self.status = match self.import(&ctx, &path) {
                            Ok(()) => format!("已导入并应用「{}」", self.skin.name),
                            Err(e) => format!("导入失败。{e:#}"),
                        };
                    }
                }
                if ui.button("导出当前主题…").clicked() {
                    if let Some(mut path) = FileDialog::new()
                        .add_filter("LOM 编辑器主题", &["lomtheme"])
                        .set_file_name("theme.lomtheme")
                        .save_file()
                    {
                        if path.extension().is_none() {
                            path.set_extension("lomtheme");
                        }
                        self.status = match self.skin.write(&path) {
                            Ok(()) => format!("已导出到 {}", path.display()),
                            Err(e) => format!("{e:#}"),
                        };
                    }
                }
            });
            ui.small("一个 .lomtheme 文件包含配色和所用贴图。导入会创建独立副本，保留已有主题。");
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
