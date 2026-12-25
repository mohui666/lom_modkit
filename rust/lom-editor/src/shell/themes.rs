use super::{egui, Color32, Vec2, ACCENT, TEXT};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Theme {
    #[default]
    Classic,
    Mist,
    Sky,
    Graphite,
    Dusk,
    Cloud,
    Rose,
    Sand,
    Amber,
    Harbor,
    Midnight,
    Light,
    Dark,
    WarmPaper,
    Bamboo,
    Christmas,
}
impl Theme {
    pub const ALL: [Self; 16] = [
        Self::Cloud,
        Self::Rose,
        Self::Sand,
        Self::Amber,
        Self::Harbor,
        Self::Midnight,
        Self::Sky,
        Self::Graphite,
        Self::Mist,
        Self::Dusk,
        Self::Classic,
        Self::Light,
        Self::Dark,
        Self::WarmPaper,
        Self::Bamboo,
        Self::Christmas,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Mist => "mist",
            Self::Sky => "sky",
            Self::Graphite => "graphite",
            Self::Dusk => "dusk",
            Self::Cloud => "cloud",
            Self::Rose => "rose",
            Self::Sand => "sand",
            Self::Amber => "amber",
            Self::Harbor => "harbor",
            Self::Midnight => "midnight",
            Self::Light => "light",
            Self::Dark => "dark",
            Self::WarmPaper => "warm-paper",
            Self::Bamboo => "bamboo",
            Self::Christmas => "christmas",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Classic => "经典",
            Self::Mist => "青岚",
            Self::Sky => "晴空",
            Self::Graphite => "石墨",
            Self::Dusk => "暮霞",
            Self::Cloud => "云白",
            Self::Rose => "樱雪",
            Self::Sand => "赤陶",
            Self::Amber => "琥珀",
            Self::Harbor => "深海",
            Self::Midnight => "极夜",
            Self::Light => "浅色",
            Self::Dark => "深色",
            Self::WarmPaper => "暖纸色",
            Self::Bamboo => "竹青色",
            Self::Christmas => "圣诞夜",
        }
    }

    pub fn is_dark(self) -> bool {
        matches!(
            self,
            Self::Dark | Self::Graphite | Self::Harbor | Self::Amber | Self::Midnight
        )
    }

    pub fn is_studio(self) -> bool {
        matches!(
            self,
            Self::Mist | Self::Sky | Self::Rose | Self::Sand | Self::Christmas
        ) || self.compact()
    }

    pub fn compact(self) -> bool {
        matches!(
            self,
            Self::Graphite | Self::Dusk | Self::Cloud | Self::Amber | Self::Harbor | Self::Midnight
        )
    }

    pub fn picker(ui: &mut egui::Ui, current: &mut Self) -> bool {
        let mut clicked = false;
        let gap = ui.spacing().item_spacing.x;
        let columns = if ui.available_width() >= 410. { 3 } else { 2 };
        let width = (ui.available_width() + gap) / columns as f32 - gap;
        for row in Self::ALL.chunks(columns) {
            ui.horizontal(|ui| {
                for &choice in row {
                    let selected = *current == choice;
                    let colors = choice.palette();
                    let label = crate::i18n::tr(choice.label());
                    let response =
                        ui.add_sized([width, 34.], egui::Button::selectable(selected, label));
                    let p = ui.painter();
                    let center = response.rect.left_center() + egui::vec2(16., 0.);
                    let swatch = egui::Rect::from_center_size(center, egui::vec2(16., 16.));
                    p.rect_filled(swatch, 3, colors.surface);
                    p.rect_filled(
                        egui::Rect::from_min_size(swatch.min, egui::vec2(16., 6.)),
                        2,
                        if choice.is_studio() {
                            super::studio::header_color(choice)
                        } else {
                            colors.canvas
                        },
                    );
                    p.line_segment(
                        [center + egui::vec2(-5., 3.), center + egui::vec2(5., 3.)],
                        egui::Stroke::new(2.0_f32, colors.accent),
                    );
                    p.rect_stroke(
                        swatch,
                        3,
                        egui::Stroke::new(
                            1.0_f32,
                            ui.visuals().weak_text_color().gamma_multiply(0.45),
                        ),
                        egui::StrokeKind::Inside,
                    );
                    if selected {
                        p.rect_stroke(
                            response.rect,
                            5,
                            egui::Stroke::new(1.5_f32, ui.visuals().hyperlink_color),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if response.clicked() {
                        clicked = true;
                        *current = choice;
                    }
                }
            });
        }
        clicked
    }

    pub fn from_id(id: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|theme| theme.id() == id)
            .unwrap_or_default()
    }

    pub fn clear_color(self) -> [f32; 4] {
        if self == Self::Classic {
            [0.94, 0.94, 0.92, 1.0]
        } else {
            self.palette().canvas.to_normalized_gamma_f32()
        }
    }

    fn palette(self) -> Palette {
        let rgb = Color32::from_rgb;
        match self {
            Self::Mist => Palette {
                canvas: rgb(237, 235, 230),
                surface: rgb(255, 254, 251),
                text: rgb(44, 45, 52),
                muted: rgb(103, 101, 101),
                input: rgb(250, 249, 246),
                faint: rgb(246, 244, 239),
                button: rgb(250, 249, 246),
                hover: rgb(241, 236, 228),
                active: rgb(228, 221, 209),
                border: rgb(224, 220, 212),
                hover_border: rgb(167, 146, 119),
                accent: super::studio::INDIGO,
                selection: rgb(230, 233, 241),
                selection_text: rgb(46, 58, 81),
                warning: rgb(143, 86, 33),
                error: rgb(178, 57, 45),
            },
            Self::Sky => Palette {
                canvas: rgb(228, 240, 252),
                surface: rgb(255, 255, 255),
                text: rgb(35, 53, 77),
                muted: rgb(83, 107, 136),
                input: rgb(248, 251, 255),
                faint: rgb(242, 248, 255),
                button: rgb(246, 250, 255),
                hover: rgb(224, 240, 255),
                active: rgb(205, 229, 255),
                border: rgb(208, 226, 244),
                hover_border: rgb(93, 164, 244),
                accent: rgb(26, 104, 193),
                selection: rgb(216, 236, 255),
                selection_text: rgb(22, 79, 155),
                warning: rgb(146, 85, 14),
                error: rgb(182, 41, 64),
            },
            Self::Graphite => Palette {
                canvas: rgb(21, 21, 22),
                surface: rgb(36, 36, 37),
                text: rgb(222, 222, 222),
                muted: rgb(169, 169, 171),
                input: rgb(28, 28, 29),
                faint: rgb(41, 41, 42),
                button: rgb(48, 48, 50),
                hover: rgb(57, 58, 60),
                active: rgb(61, 72, 82),
                border: rgb(64, 64, 66),
                hover_border: rgb(112, 123, 134),
                accent: rgb(149, 190, 227),
                selection: rgb(55, 74, 91),
                selection_text: rgb(240, 245, 248),
                warning: rgb(245, 191, 115),
                error: rgb(255, 141, 144),
            },
            Self::Dusk => Palette {
                canvas: rgb(220, 216, 229),
                surface: rgb(255, 253, 255),
                text: rgb(57, 48, 72),
                muted: rgb(111, 95, 123),
                input: rgb(251, 248, 253),
                faint: rgb(247, 243, 251),
                button: rgb(249, 246, 252),
                hover: rgb(244, 230, 247),
                active: rgb(235, 218, 242),
                border: rgb(230, 219, 236),
                hover_border: rgb(183, 139, 193),
                accent: rgb(122, 77, 152),
                selection: rgb(238, 224, 248),
                selection_text: rgb(99, 54, 131),
                warning: rgb(146, 83, 40),
                error: rgb(176, 46, 80),
            },
            Self::Cloud => Palette {
                canvas: rgb(219, 221, 224),
                surface: rgb(255, 255, 255),
                text: rgb(39, 42, 46),
                muted: rgb(102, 105, 109),
                input: rgb(248, 249, 250),
                faint: rgb(244, 245, 246),
                button: rgb(246, 247, 248),
                hover: rgb(236, 238, 241),
                active: rgb(223, 226, 230),
                border: rgb(224, 226, 228),
                hover_border: rgb(149, 155, 163),
                accent: rgb(65, 73, 86),
                selection: rgb(226, 229, 233),
                selection_text: rgb(45, 53, 64),
                ..Self::Mist.palette()
            },
            Self::Rose => Palette {
                canvas: rgb(244, 233, 236),
                surface: rgb(255, 253, 254),
                text: rgb(67, 50, 59),
                muted: rgb(121, 97, 108),
                input: rgb(252, 248, 249),
                faint: rgb(251, 244, 246),
                button: rgb(252, 247, 248),
                hover: rgb(247, 230, 235),
                active: rgb(239, 212, 221),
                border: rgb(235, 221, 226),
                hover_border: rgb(203, 146, 166),
                accent: rgb(164, 63, 97),
                selection: rgb(246, 223, 231),
                selection_text: rgb(135, 48, 79),
                ..Self::Mist.palette()
            },
            Self::Sand => Palette {
                canvas: rgb(239, 232, 222),
                surface: rgb(255, 253, 248),
                text: rgb(64, 52, 45),
                muted: rgb(117, 99, 84),
                input: rgb(250, 246, 240),
                faint: rgb(248, 243, 235),
                button: rgb(251, 247, 241),
                hover: rgb(245, 231, 217),
                active: rgb(239, 216, 195),
                border: rgb(231, 220, 208),
                hover_border: rgb(190, 144, 113),
                accent: rgb(161, 77, 45),
                selection: rgb(244, 224, 205),
                selection_text: rgb(125, 56, 31),
                ..Self::Mist.palette()
            },
            Self::Amber => Palette {
                canvas: rgb(24, 22, 20),
                surface: rgb(41, 38, 34),
                text: rgb(234, 228, 217),
                muted: rgb(188, 178, 165),
                input: rgb(33, 31, 28),
                faint: rgb(48, 45, 40),
                button: rgb(53, 49, 44),
                hover: rgb(68, 60, 50),
                active: rgb(85, 68, 51),
                border: rgb(75, 68, 59),
                hover_border: rgb(148, 117, 77),
                accent: rgb(235, 193, 130),
                selection: rgb(87, 69, 46),
                selection_text: rgb(255, 241, 220),
                ..Self::Graphite.palette()
            },
            Self::Harbor => Palette {
                canvas: rgb(15, 23, 31),
                surface: rgb(29, 40, 50),
                text: rgb(225, 234, 242),
                muted: rgb(163, 182, 199),
                input: rgb(22, 33, 43),
                faint: rgb(35, 49, 61),
                button: rgb(40, 56, 69),
                hover: rgb(48, 73, 92),
                active: rgb(53, 81, 105),
                border: rgb(57, 78, 96),
                hover_border: rgb(99, 139, 170),
                accent: rgb(137, 200, 238),
                selection: rgb(43, 80, 107),
                selection_text: rgb(228, 245, 255),
                ..Self::Graphite.palette()
            },
            Self::Midnight => Palette {
                canvas: rgb(8, 8, 9),
                surface: rgb(20, 20, 22),
                text: rgb(226, 225, 230),
                muted: rgb(163, 162, 172),
                input: rgb(14, 14, 16),
                faint: rgb(27, 27, 30),
                button: rgb(35, 35, 39),
                hover: rgb(48, 48, 54),
                active: rgb(66, 61, 86),
                border: rgb(56, 56, 61),
                hover_border: rgb(119, 109, 157),
                accent: rgb(193, 179, 244),
                selection: rgb(65, 57, 88),
                selection_text: rgb(243, 240, 255),
                ..Self::Graphite.palette()
            },
            Self::Classic | Self::Light => Palette {
                canvas: rgb(238, 242, 246),
                surface: rgb(255, 255, 255),
                text: rgb(36, 49, 61),
                muted: rgb(90, 106, 120),
                input: rgb(255, 255, 255),
                faint: rgb(244, 247, 250),
                button: rgb(244, 247, 251),
                hover: rgb(230, 240, 250),
                active: rgb(210, 230, 246),
                border: rgb(179, 193, 206),
                hover_border: rgb(57, 123, 183),
                accent: rgb(36, 110, 168),
                selection: rgb(205, 223, 243),
                selection_text: rgb(20, 76, 119),
                warning: rgb(142, 94, 12),
                error: rgb(181, 51, 51),
            },
            Self::Dark => Palette {
                canvas: rgb(23, 28, 36),
                surface: rgb(32, 40, 50),
                text: rgb(231, 238, 245),
                muted: rgb(173, 185, 200),
                input: rgb(20, 26, 34),
                faint: rgb(42, 51, 64),
                button: rgb(42, 53, 67),
                hover: rgb(52, 75, 99),
                active: rgb(53, 95, 131),
                border: rgb(95, 115, 139),
                hover_border: rgb(126, 177, 227),
                accent: rgb(141, 196, 242),
                selection: rgb(50, 90, 126),
                selection_text: rgb(238, 248, 255),
                warning: rgb(245, 199, 133),
                error: rgb(255, 155, 155),
            },
            Self::WarmPaper => Palette {
                canvas: rgb(233, 226, 211),
                surface: rgb(250, 244, 231),
                text: rgb(79, 68, 54),
                muted: rgb(120, 105, 84),
                input: rgb(255, 249, 238),
                faint: rgb(242, 233, 216),
                button: rgb(245, 237, 223),
                hover: rgb(238, 224, 197),
                active: rgb(230, 209, 173),
                border: rgb(182, 169, 144),
                hover_border: rgb(167, 131, 77),
                accent: rgb(138, 99, 47),
                selection: rgb(232, 212, 173),
                selection_text: rgb(95, 64, 34),
                warning: rgb(143, 90, 21),
                error: rgb(165, 66, 50),
            },
            Self::Christmas => Palette {
                canvas: rgb(225, 234, 228),
                surface: rgb(255, 251, 241),
                text: rgb(26, 58, 49),
                muted: rgb(82, 104, 92),
                input: rgb(255, 254, 249),
                faint: rgb(239, 244, 234),
                button: rgb(229, 239, 230),
                hover: rgb(209, 229, 215),
                active: rgb(187, 216, 200),
                border: rgb(161, 183, 161),
                hover_border: rgb(53, 117, 90),
                accent: rgb(165, 35, 60),
                selection: rgb(249, 225, 177),
                selection_text: rgb(91, 33, 37),
                warning: rgb(139, 84, 16),
                error: rgb(158, 25, 44),
            },
            Self::Bamboo => Palette {
                canvas: rgb(224, 235, 229),
                surface: rgb(242, 248, 242),
                text: rgb(40, 71, 59),
                muted: rgb(87, 113, 101),
                input: rgb(250, 255, 250),
                faint: rgb(231, 241, 233),
                button: rgb(234, 243, 235),
                hover: rgb(217, 234, 221),
                active: rgb(198, 223, 204),
                border: rgb(155, 184, 168),
                hover_border: rgb(92, 143, 118),
                accent: rgb(44, 117, 85),
                selection: rgb(197, 222, 204),
                selection_text: rgb(37, 78, 54),
                warning: rgb(138, 100, 30),
                error: rgb(164, 69, 59),
            },
        }
    }
}

struct Palette {
    canvas: Color32,
    surface: Color32,
    text: Color32,
    muted: Color32,
    input: Color32,
    faint: Color32,
    button: Color32,
    hover: Color32,
    active: Color32,
    border: Color32,
    hover_border: Color32,
    accent: Color32,
    selection: Color32,
    selection_text: Color32,
    warning: Color32,
    error: Color32,
}

fn classic_visuals() -> egui::Visuals {
    let mut visuals = egui::Visuals::light();
    visuals.panel_fill = Color32::TRANSPARENT;
    visuals.window_fill = Color32::from_rgb(249, 249, 247);
    visuals.extreme_bg_color = Color32::from_white_alpha(195);
    visuals.faint_bg_color = Color32::from_black_alpha(3);
    visuals.override_text_color = Some(TEXT);
    visuals.selection.bg_fill = Color32::from_rgb(218, 232, 244);
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, Color32::from_rgb(39, 89, 137));
    visuals.widgets.active.bg_fill = Color32::from_rgb(204, 224, 244);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(204, 224, 244);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(226, 238, 249);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(226, 238, 249);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(246, 249, 252);
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(246, 249, 252);
    for widget in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.noninteractive,
    ] {
        widget.corner_radius = egui::CornerRadius::same(5);
        widget.bg_stroke = egui::Stroke::new(1.0_f32, Color32::from_black_alpha(22));
        widget.fg_stroke.color = TEXT;
    }
    visuals.widgets.inactive.bg_stroke.color = Color32::from_rgb(150, 164, 178);
    visuals.widgets.hovered.bg_stroke.color = Color32::from_rgb(65, 118, 169);
    visuals.widgets.active.bg_stroke.color = ACCENT;
    visuals.widgets.noninteractive.bg_stroke.color = Color32::from_black_alpha(17);
    visuals.window_corner_radius = egui::CornerRadius::same(12);
    visuals.window_stroke = egui::Stroke::new(1.0_f32, Color32::from_black_alpha(22));
    visuals
}

fn themed_visuals(theme: Theme) -> egui::Visuals {
    if theme == Theme::Classic {
        return classic_visuals();
    }
    let palette = theme.palette();
    let mut visuals = if theme.is_dark() {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.panel_fill = palette.canvas;
    visuals.window_fill = palette.surface;
    visuals.override_text_color = Some(palette.text);
    visuals.weak_text_color = Some(palette.muted);
    visuals.extreme_bg_color = palette.input;
    visuals.text_edit_bg_color = Some(palette.input);
    visuals.faint_bg_color = palette.faint;
    visuals.code_bg_color = palette.faint;
    visuals.hyperlink_color = palette.accent;
    visuals.warn_fg_color = palette.warning;
    visuals.error_fg_color = palette.error;
    visuals.selection.bg_fill = palette.selection;
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, palette.selection_text);
    visuals.text_cursor.stroke.color = palette.accent;
    for (widget, fill, stroke) in [
        (
            &mut visuals.widgets.noninteractive,
            palette.surface,
            palette.border,
        ),
        (
            &mut visuals.widgets.inactive,
            palette.button,
            palette.border,
        ),
        (
            &mut visuals.widgets.hovered,
            palette.hover,
            palette.hover_border,
        ),
        (&mut visuals.widgets.active, palette.active, palette.accent),
        (&mut visuals.widgets.open, palette.active, palette.accent),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = egui::Stroke::new(1.0_f32, stroke);
        widget.fg_stroke.color = palette.text;
        widget.corner_radius = egui::CornerRadius::same(5);
    }
    visuals.window_corner_radius = egui::CornerRadius::same(12);
    visuals.window_stroke = egui::Stroke::new(1.0_f32, palette.border);
    visuals.window_shadow = egui::epaint::Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(if theme.is_dark() { 90 } else { 36 }),
    };
    visuals
}

/// Switch colors without reloading the installed fonts. Each context owns its
/// visuals; another editor or a parallel test retains its own selected theme.
pub fn apply_theme(ctx: &egui::Context, theme: Theme) {
    let egui_theme = if theme.is_dark() {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_theme(egui_theme);
    ctx.data_mut(|data| data.insert_temp(egui::Id::new("editor-theme"), theme));
    let mut style = (*ctx.style()).clone();
    style.visuals = themed_visuals(theme);
    style.spacing.item_spacing = Vec2::new(12.0, 8.0);
    style.spacing.interact_size.y = 30.0;
    style.spacing.text_edit_width = 180.0;
    style.spacing.scroll = egui::style::ScrollStyle::solid();
    style.spacing.icon_width = 14.0;
    style.spacing.icon_width_inner = 8.0;
    style.spacing.button_padding = Vec2::new(11.0, 7.0);
    style
        .text_styles
        .insert(egui::TextStyle::Body, egui::FontId::proportional(13.0));
    style
        .text_styles
        .insert(egui::TextStyle::Button, egui::FontId::proportional(14.0));
    style
        .text_styles
        .insert(egui::TextStyle::Heading, egui::FontId::proportional(19.0));
    let defaults = egui::Style::default();
    style.animation_time = defaults.animation_time;
    style.text_styles.insert(
        egui::TextStyle::Small,
        defaults.text_styles[&egui::TextStyle::Small].clone(),
    );
    if theme.is_studio() {
        style.spacing.item_spacing = Vec2::new(8., 7.);
        style.spacing.button_padding = Vec2::new(10., 6.);
        style.spacing.scroll.bar_width = 5.;
        style.spacing.scroll.bar_inner_margin = 4.;
        style.spacing.icon_width = 16.;
        style.animation_time = 0.18;
        style
            .text_styles
            .insert(egui::TextStyle::Body, egui::FontId::proportional(14.0));
        style
            .text_styles
            .insert(egui::TextStyle::Small, egui::FontId::proportional(12.0));
        let compact = theme.compact();
        if compact {
            style.spacing.item_spacing = Vec2::new(7., 5.);
            style.spacing.button_padding = Vec2::new(8., 4.);
            style.spacing.interact_size.y = 26.;
            style.animation_time = 0.12;
        }
        let w = &mut style.visuals.widgets;
        for widget in [
            &mut w.inactive,
            &mut w.hovered,
            &mut w.active,
            &mut w.open,
            &mut w.noninteractive,
        ] {
            widget.corner_radius = egui::CornerRadius::same(if compact { 3 } else { 7 });
            widget.expansion = 0.;
        }
    }
    ctx.set_style_of(egui_theme, style);
    ctx.request_repaint();
}

pub fn accent_for(ctx: &egui::Context) -> Color32 {
    ctx.style().visuals.widgets.active.bg_stroke.color
}

pub fn surface_for(ctx: &egui::Context, content: bool) -> egui::Frame {
    let visuals = &ctx.style().visuals;
    if content && super::studio::theme(ctx).compact() {
        return super::surface(true)
            .fill(visuals.window_fill)
            .inner_margin(egui::Margin::symmetric(11, 9))
            .outer_margin(egui::Margin::same(1))
            .corner_radius(0);
    }
    if content && super::studio::active(ctx) {
        return super::surface(true).fill(visuals.window_fill);
    }
    if visuals.panel_fill == Color32::TRANSPARENT {
        return super::surface(content);
    }
    super::surface(content).fill(if content {
        visuals.window_fill
    } else {
        visuals.panel_fill
    })
}

pub fn dialog_frame_for(ctx: &egui::Context) -> egui::Frame {
    let visuals = &ctx.style().visuals;
    if visuals.panel_fill == Color32::TRANSPARENT {
        return super::dialog_frame();
    }
    super::dialog_frame()
        .fill(visuals.window_fill)
        .stroke(visuals.window_stroke)
        .shadow(visuals.window_shadow)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(foreground: Color32, background: Color32) -> f32 {
        let luminance = |color: Color32| {
            let channel = |value: u8| {
                let value = value as f32 / 255.0;
                if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            let [r, g, b, _] = color.to_array();
            0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
        };
        let a = luminance(foreground);
        let b = luminance(background);
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn themes_round_trip_and_keep_readable_context_local_styles() {
        assert_eq!(Theme::from_id(""), Theme::Classic);
        assert_eq!(Theme::from_id("future-theme"), Theme::Classic);
        let classic = egui::Context::default();
        apply_theme(&classic, Theme::Classic);
        let classic_fill = classic.style().visuals.window_fill;
        let ctx = egui::Context::default();
        for theme in Theme::ALL {
            assert_eq!(Theme::from_id(theme.id()), theme);
            assert!(!theme.label().is_empty());
            apply_theme(&ctx, theme);
            let style = ctx.style();
            let visuals = &style.visuals;
            let _ = ctx.run(
                egui::RawInput {
                    system_theme: Some(egui::Theme::Light),
                    ..Default::default()
                },
                |_| {},
            );
            assert_eq!(
                ctx.style().visuals.window_fill,
                visuals.window_fill,
                "{theme:?}"
            );
            assert_eq!(classic.style().visuals.window_fill, classic_fill);
            assert!(!classic.style().visuals.dark_mode);
            assert_eq!(visuals.dark_mode, theme.is_dark());
            if theme.is_studio() {
                for toolbar in [false, true] {
                    let (bg, fg) = super::super::studio::action_colors(
                        theme,
                        visuals.hyperlink_color,
                        toolbar,
                    );
                    assert!(
                        contrast(fg, bg) >= 4.5,
                        "{theme:?} action button, toolbar={toolbar}"
                    );
                }
                assert!(
                    contrast(visuals.hyperlink_color, visuals.window_fill) >= 4.5,
                    "{theme:?} link"
                );
            }
            for background in [
                visuals.window_fill,
                visuals.widgets.inactive.bg_fill,
                visuals.widgets.hovered.bg_fill,
                visuals.widgets.active.bg_fill,
            ] {
                assert!(
                    contrast(visuals.text_color(), background) >= 4.5,
                    "{theme:?}: {background:?}"
                );
            }
            assert!(contrast(visuals.selection.stroke.color, visuals.selection.bg_fill) >= 4.5);
            if theme == Theme::Classic {
                assert_eq!(
                    surface_for(&ctx, true).fill,
                    super::super::surface(true).fill
                );
                assert_eq!(
                    dialog_frame_for(&ctx).fill,
                    super::super::dialog_frame().fill
                );
                assert_eq!(
                    visuals.widgets.inactive.bg_stroke.color,
                    Color32::from_rgb(150, 164, 178)
                );
            } else {
                assert_eq!(surface_for(&ctx, true).fill, visuals.window_fill);
                assert_eq!(surface_for(&ctx, false).fill, visuals.panel_fill);
                assert_eq!(dialog_frame_for(&ctx).fill, visuals.window_fill);
                assert_eq!(
                    theme.clear_color(),
                    visuals.panel_fill.to_normalized_gamma_f32()
                );
            }
        }
    }
}
