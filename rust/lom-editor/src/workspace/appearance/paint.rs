//! Restyle final editor paint lists, including the custom-painted toolbar and tabs.
//! Leave shared styles, image textures, preview offscreen renderers and the designer untouched.
use super::*;
use egui::{
    epaint::Mesh,
    layers::{PaintList, ShapeIdx},
    vec2, Pos2, Shape,
};
use scene::{Element, Scene};
use std::collections::{HashMap, HashSet};

pub(super) fn color(c: Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])
}

pub(super) fn default_color(v: &egui::Visuals, slot: Slot, state: State) -> Color32 {
    let w = match state {
        State::Pressed => v.widgets.active,
        State::Hover => v.widgets.hovered,
        _ => v.widgets.inactive,
    };
    match slot {
        Slot::Background => v.panel_fill,
        Slot::Surface => v.window_fill,
        Slot::Input => v.text_edit_bg_color(),
        Slot::Faint => v.faint_bg_color,
        Slot::Text => v.text_color(),
        Slot::Muted => v.weak_text_color(),
        Slot::Accent => v.hyperlink_color,
        Slot::Warning => v.warn_fg_color,
        Slot::Error => v.error_fg_color,
        Slot::Replace(c) => color(c),
        other => {
            let base = match (other, state) {
                (Slot::Fill, State::Selected) => v.selection.bg_fill,
                (_, State::Selected) => v.selection.stroke.color,
                (Slot::Fill, _) => w.bg_fill,
                (Slot::Ink, _) => w.fg_stroke.color,
                _ => w.bg_stroke.color,
            };
            if state == State::Disabled {
                v.disable(base)
            } else {
                base
            }
        }
    }
}

fn bounds(s: &Shape) -> Rect {
    match s {
        Shape::Rect(r) => r.rect,
        Shape::Text(t) => Rect::from_min_size(t.pos, t.galley.size()),
        _ => s.visual_bounding_rect(),
    }
}

fn covers(r: Rect, b: Rect) -> bool {
    (r.min - b.min).abs().max_elem() <= 4. && (r.max - b.max).abs().max_elem() <= 4.
}

fn editable(s: &Shape) -> bool {
    match s {
        Shape::Rect(r) => r.brush.is_none() && r.blur_width == 0.,
        Shape::Mesh(_) | Shape::Callback(_) | Shape::Noop => false,
        _ => true,
    }
}

struct Palette<'a> {
    rules: &'a [(Target, &'a Rule)],
    base: &'a egui::Visuals,
    panel: Option<&'a Element>,
    widget: Option<&'a Element>,
}

impl Palette<'_> {
    fn find(&self, slot: Slot) -> Option<Color32> {
        let state = match slot {
            Slot::Ink | Slot::Fill | Slot::Border => self.widget.map_or(State::Normal, |w| w.state),
            _ => State::Normal,
        };
        let mut result = None;
        let mut priority = 0;
        for (target, rule) in self.rules {
            if rule.slot != slot || rule.state != state {
                continue;
            }
            let rank = match target {
                Target::Window => 1,
                Target::Panel(_) if self.panel.is_some_and(|p| p.target == *target) => 2,
                Target::Control { .. } if self.widget.is_some_and(|e| e.target == *target) => 3,
                _ => continue,
            };
            if rank >= priority {
                priority = rank;
                result = Some(color(rule.color))
            }
        }
        result
    }

    fn semantic(&self, c: Color32) -> Option<Color32> {
        let v = self.base;
        if c == v.warn_fg_color {
            self.find(Slot::Warning)
        } else if c == v.error_fg_color {
            self.find(Slot::Error)
        } else if c == v.hyperlink_color || c == v.text_cursor.stroke.color {
            self.find(Slot::Accent)
        } else if c == v.weak_text_color() {
            self.find(Slot::Muted)
        } else {
            None
        }
    }

    fn change(&self, s: &mut Shape) {
        let v = self.base;
        let interactive = self
            .widget
            .is_some_and(|w| !w.label || self.rules.iter().any(|(t, _)| *t == w.target));
        let ink = interactive.then(|| self.find(Slot::Ink)).flatten();
        let border = self.find(Slot::Border);
        match s {
            Shape::Rect(r) => {
                let bg = self.panel.is_some_and(|p| covers(r.rect, p.rect));
                let control = self.widget.is_some_and(|p| covers(r.rect, p.rect));
                if r.fill != Color32::TRANSPARENT || control || bg {
                    let input = r.fill == v.extreme_bg_color || r.fill == v.text_edit_bg_color();
                    let new = if bg {
                        self.find(Slot::Background)
                    } else if control
                        && interactive
                        && input
                        && self.widget.is_some_and(|w| w.state == State::Normal)
                    {
                        let own = self.widget.and_then(|w| {
                            self.rules.iter().find(|(t, r)| {
                                *t == w.target && r.slot == Slot::Fill && r.state == State::Normal
                            })
                        });
                        own.map(|(_, r)| color(r.color))
                            .or_else(|| self.find(Slot::Input))
                            .or_else(|| self.find(Slot::Fill))
                    } else if control && interactive {
                        self.find(Slot::Fill)
                    } else {
                        None
                    };
                    let original = r.fill;
                    if let Some(c) = new.or_else(|| self.semantic(original)).or_else(|| {
                        if original == v.extreme_bg_color || original == v.text_edit_bg_color() {
                            self.find(Slot::Input)
                        } else if original == v.faint_bg_color || original == v.code_bg_color {
                            self.find(Slot::Faint)
                        } else if original == v.window_fill {
                            self.find(Slot::Surface)
                        } else if original == v.panel_fill {
                            self.find(Slot::Background)
                        } else {
                            None
                        }
                    }) {
                        r.fill = c;
                    }
                }
                if let Some(c) = border {
                    if r.stroke.width > 0. {
                        r.stroke.color = c;
                    } else if control
                        && self.rules.iter().any(|(t, rule)| {
                            self.widget.is_some_and(|e| e.target == *t) && rule.slot == Slot::Border
                        })
                    {
                        r.stroke = egui::Stroke::new(1_f32, c);
                    }
                }
            }
            Shape::Text(t) => {
                let original = text_color(t);
                if let Some(c) = ink
                    .or_else(|| self.semantic(original))
                    .or_else(|| self.find(Slot::Text))
                {
                    t.override_text_color = Some(c);
                    if ink.is_some() {
                        t.opacity_factor = 1.;
                    }
                }
            }
            Shape::Vec(items) => {
                for item in items {
                    if editable(item) {
                        self.change(item)
                    }
                }
            }
            _ => {
                let accent = v.hyperlink_color;
                let accent_new = self.find(Slot::Accent);
                let substitute = ink.or(border);
                if substitute.is_some() || accent_new.is_some() {
                    egui::epaint::shape_transform::adjust_colors(s, move |c| {
                        if *c != Color32::TRANSPARENT && *c != Color32::PLACEHOLDER {
                            *c = if *c == accent {
                                accent_new.or(substitute)
                            } else {
                                substitute
                            }
                            .unwrap_or(*c);
                        }
                    });
                }
            }
        }
    }
}

fn text_color(t: &egui::epaint::TextShape) -> Color32 {
    t.override_text_color
        .or_else(|| {
            t.galley
                .job
                .sections
                .first()
                .map(|s| s.format.color)
                .filter(|c| *c != Color32::PLACEHOLDER)
        })
        .unwrap_or(t.fallback_color)
}

fn samples(s: &Shape, mut add: impl FnMut(Color32)) {
    match s {
        Shape::Text(t) => add(text_color(t)),
        Shape::Rect(r) => {
            add(r.fill);
            if r.stroke.width > 0. {
                add(r.stroke.color)
            }
        }
        Shape::LineSegment { stroke, .. } => add(stroke.color),
        Shape::Circle(c) => {
            add(c.fill);
            add(c.stroke.color)
        }
        Shape::Path(p) => add(p.fill),
        _ => {}
    }
}

fn picture(s: &Sticker, p: &Picture, anchor: Rect) -> Shape {
    let rect = s.rect(anchor);
    let mut mesh = Mesh::with_texture(p.texture.id());
    mesh.add_rect_with_uv(
        rect,
        Rect::from_min_size(Pos2::ZERO, vec2(1., 1.)),
        Color32::from_white_alpha(s.opacity),
    );
    mesh.rotate(
        egui::emath::Rot2::from_angle(s.rotation.to_radians()),
        rect.center(),
    );
    Shape::mesh(mesh)
}

struct Insert {
    index: usize,
    clip: Rect,
    shape: Shape,
}

fn insert(list: &mut PaintList, mut inserts: Vec<Insert>) {
    if inserts.is_empty() {
        return;
    }
    inserts.sort_by_key(|s| s.index);
    let mut inserts = inserts.into_iter().peekable();
    let old = std::mem::take(list);
    for (i, item) in old.all_entries().enumerate() {
        while let Some(s) = inserts.next_if(|s| s.index <= i) {
            list.add(s.clip, s.shape);
        }
        list.add(item.clip_rect, item.shape.clone());
    }
    for s in inserts {
        list.add(s.clip, s.shape);
    }
}

impl Scene {
    pub fn paint(
        &self,
        ctx: &egui::Context,
        skin: &Skin,
        pictures: &mut Pictures,
        sample: Option<Target>,
    ) -> Vec<Rgba> {
        let mut updated = HashSet::new();
        for s in &skin.stickers {
            if s.visible && self.resolve(s.target).is_some() && updated.insert(s.image) {
                if let Some(p) = pictures.get_mut(&s.image) {
                    p.animate(ctx)
                }
            }
        }
        let rules: Vec<_> = skin
            .rules
            .iter()
            .filter_map(|r| self.resolve(r.target).map(|e| (e.target, r)))
            .collect();
        let exact = rules
            .iter()
            .any(|(_, r)| matches!(r.slot, Slot::Replace(_)));
        let base = ctx.style();
        let mut counts = HashMap::<Rgba, usize>::new();
        let sample = sample.and_then(|t| self.resolve(t)).map(|e| e.target);
        ctx.graphics_mut(|g| {
            for &layer in &self.layers {
                let Some(list) = g.get_mut(layer) else {
                    continue;
                };
                let mut inserts = vec![];
                let mut backgrounds = HashMap::new();
                let mut first = HashMap::new();
                let scan = sample.is_some()
                    || !rules.is_empty()
                    || skin.stickers.iter().any(|s| s.visible && s.behind);
                let length = if scan { list.next_idx().0 } else { 0 };
                for i in 0..length {
                    list.mutate_shape(ShapeIdx(i), |item| {
                        if !editable(&item.shape) {
                            return;
                        }
                        let rect = bounds(&item.shape);
                        let clipped = rect.intersect(item.clip_rect);
                        if !clipped.is_finite() || !clipped.is_positive() {
                            return;
                        }
                        let panel = self.panel(layer, clipped.center());
                        let widget = self.control(layer, rect);
                        for e in panel.into_iter().chain(widget) {
                            first.entry(e.target).or_insert(i);
                            if matches!(item.shape, Shape::Rect(_)) && covers(rect, e.rect) {
                                backgrounds.entry(e.target).or_insert(i + 1);
                            }
                        }
                        let pal = Palette {
                            rules: &rules,
                            base: &base.visuals,
                            panel,
                            widget,
                        };
                        if sample.is_some_and(|t| {
                            t == Target::Window
                                || panel.is_some_and(|e| e.target == t)
                                || widget.is_some_and(|e| e.target == t)
                        }) {
                            samples(&item.shape, |c| {
                                if c.a() > 0 && c != Color32::PLACEHOLDER {
                                    *counts.entry(c.to_srgba_unmultiplied()).or_default() += 1;
                                }
                            });
                        }
                        if !rules.is_empty() {
                            pal.change(&mut item.shape);
                            if exact {
                                for (t, rule) in &rules {
                                    let Slot::Replace(old) = rule.slot else {
                                        continue;
                                    };
                                    if *t != Target::Window
                                        && !panel.is_some_and(|p| p.target == *t)
                                        && !widget.is_some_and(|p| p.target == *t)
                                    {
                                        continue;
                                    }
                                    let from = color(old);
                                    let to = color(rule.color);
                                    egui::epaint::shape_transform::adjust_colors(
                                        &mut item.shape,
                                        move |c| {
                                            if *c == from {
                                                *c = to
                                            }
                                        },
                                    );
                                }
                            }
                        }
                    });
                }
                // Flat buttons / labels do not always emit a background of their own.
                for w in self
                    .controls
                    .iter()
                    .filter(|e| e.layer == layer && !backgrounds.contains_key(&e.target))
                {
                    let Some(&index) = first.get(&w.target) else {
                        continue;
                    };
                    let pal = Palette {
                        rules: &rules,
                        base: &base.visuals,
                        panel: self.panel(layer, w.clip.center()),
                        widget: Some(w),
                    };
                    if w.label && !rules.iter().any(|(t, _)| *t == w.target) {
                        continue;
                    }
                    let stroke = if rules
                        .iter()
                        .any(|(t, r)| *t == w.target && r.slot == Slot::Border)
                    {
                        pal.find(Slot::Border).map(|c| egui::Stroke::new(1_f32, c))
                    } else {
                        None
                    };
                    let fill = pal.find(Slot::Fill);
                    if fill.is_some() || stroke.is_some() {
                        inserts.push(Insert {
                            index,
                            clip: w.clip,
                            shape: egui::epaint::RectShape::new(
                                w.rect,
                                4,
                                fill.unwrap_or(Color32::TRANSPARENT),
                                stroke.unwrap_or(egui::Stroke::NONE),
                                egui::StrokeKind::Inside,
                            )
                            .into(),
                        });
                    }
                }
                for s in &skin.stickers {
                    if !s.visible {
                        continue;
                    }
                    let Some(e) = self.resolve(s.target).filter(|e| e.layer == layer) else {
                        continue;
                    };
                    let Some(p) = pictures.get(&s.image) else {
                        continue;
                    };
                    let mut attach = |anchor: &Element| {
                        let index = if s.behind {
                            backgrounds
                                .get(&anchor.target)
                                .or_else(|| first.get(&anchor.target))
                                .copied()
                                .unwrap_or_default()
                        } else {
                            usize::MAX
                        };
                        let clip = if s.behind || s.fit {
                            anchor.clip
                        } else {
                            match e.target {
                                Target::Control { .. } => self
                                    .panel(layer, e.clip.center())
                                    .map_or(self.window.clip, |p| p.clip),
                                _ => self.window.clip,
                            }
                        };
                        inserts.push(Insert {
                            index,
                            clip,
                            shape: picture(s, p, e.rect),
                        });
                    };
                    if s.target == Target::Window && s.behind {
                        for panel in self.panels.iter().filter(|e| e.layer == layer) {
                            attach(panel)
                        }
                    } else {
                        attach(e)
                    }
                }
                insert(list, inserts);
            }
        });
        let mut colors: Vec<_> = counts.into_iter().collect();
        colors.sort_by_key(|(c, count)| (std::cmp::Reverse(*count), *c));
        colors.into_iter().map(|(c, _)| c).collect()
    }
}
