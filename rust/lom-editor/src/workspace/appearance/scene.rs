//! Resolve anchors against this frame. No project data or screen rectangles are persisted.
use super::*;
use egui::{
    accesskit::{Role, Toggled},
    Id, LayerId, Order, Pos2,
};
use std::collections::{HashMap, HashSet};

pub(super) const PANELS: &[(&str, &str)] = &[
    ("commands", "菜单栏"),
    ("project-tabs", "工程标签栏"),
    ("workspace-sections", "功能导航"),
    ("chapters", "章节与步骤"),
    ("step-palette", "步骤面板"),
    ("preview", "舞台预览"),
    ("vanilla-preview", "原版预览"),
    ("scenario_context", "情境面板"),
    ("project-problems", "问题列表"),
    ("status", "状态栏"),
];

pub(super) struct Element {
    pub target: Target,
    pub name: String,
    pub rect: Rect,
    pub clip: Rect,
    pub layer: LayerId,
    pub state: State,
    pub label: bool,
}

impl Element {
    fn matches(&self, target: Target) -> bool {
        match (self.target, target) {
            (
                Target::Control {
                    panel,
                    id,
                    signature,
                    ordinal,
                },
                Target::Control {
                    panel: p,
                    id: i,
                    signature: s,
                    ordinal: n,
                },
            ) => p == panel && signature == s && (id == i || (signature != 0 && ordinal == n)),
            _ => self.target == target,
        }
    }
}

pub(super) struct Scene {
    pub window: Element,
    pub panels: Vec<Element>,
    pub controls: Vec<Element>,
    pub layers: Vec<LayerId>,
}

impl Scene {
    pub fn read(ctx: &egui::Context, controls: bool) -> Self {
        let screen = ctx.content_rect();
        let bg = LayerId::background();
        let mut layers = vec![bg];
        let mut panels = vec![];
        let panel = |key, name: &str, rect: Rect, layer| Element {
            target: Target::Panel(key),
            name: name.into(),
            rect,
            clip: screen.intersect(rect),
            layer,
            state: State::Normal,
            label: false,
        };
        for &(key, name) in PANELS {
            let id = Id::new(key);
            if let Some(r) = egui::containers::panel::PanelState::load(ctx, id)
                .filter(|r| r.rect.is_positive() && r.rect.is_finite())
            {
                panels.push(panel(id.value(), name, r.rect, bg));
            }
        }
        // CentralPanel consumes the remaining area without allocating a response on the root Ui.
        panels.push(panel(
            Id::new("central_panel").value(),
            "主工作区",
            ctx.available_rect(),
            bg,
        ));
        ctx.memory(|m| {
            for layer in m.layer_ids() {
                if layer.order == Order::Background
                    || layer.order == Order::Debug
                    || !m.areas().is_visible(&layer)
                {
                    continue;
                }
                if let Some(rect) = m.area_rect(layer.id) {
                    layers.push(layer);
                    panels.push(panel(layer.id.value(), "浮动窗口", rect, layer));
                }
            }
        });
        layers.sort_by_key(|l| l.order);
        let window = Element {
            target: Target::Window,
            name: "全局".into(),
            rect: screen,
            clip: screen,
            layer: bg,
            state: State::Normal,
            label: false,
        };
        let mut scene = Self {
            window,
            panels,
            controls: Vec::new(),
            layers,
        };
        // PanelState retains the previous bounds after a panel closes. Require a live frame.
        ctx.graphics(|g| {
            scene.panels.retain(|p| {
                g.get(p.layer).is_some_and(|list| {
                    list.all_entries().any(|item| match &item.shape {
                        egui::Shape::Rect(r) => {
                            r.blur_width == 0.
                                && (r.rect.min - p.rect.min).abs().max_elem() < 9.
                                && (r.rect.max - p.rect.max).abs().max_elem() < 9.
                        }
                        _ => false,
                    })
                })
            })
        });
        if controls {
            scene.widgets(ctx);
            // egui 0.33 Button::selectable reports a plain button to AccessKit.
            // Read its actual selection fill before applying any user colors.
            let selected = ctx.style().visuals.selection.bg_fill;
            ctx.graphics(|g| {
                for layer in &scene.layers {
                    let Some(list) = g.get(*layer) else { continue };
                    for item in list.all_entries() {
                        let egui::Shape::Rect(r) = &item.shape else {
                            continue;
                        };
                        if r.fill != selected || r.fill.a() == 0 {
                            continue;
                        }
                        if let Some(e) = scene.controls.iter_mut().find(|e| {
                            e.layer == *layer
                                && e.state == State::Normal
                                && (r.rect.min - e.rect.min).abs().max_elem() < 3.
                                && (r.rect.max - e.rect.max).abs().max_elem() < 3.
                        }) {
                            e.state = State::Selected;
                        }
                    }
                }
            });
        }
        scene
    }

    fn widgets(&mut self, ctx: &egui::Context) {
        let mut pending = vec![egui::accesskit_root_id()];
        let mut seen = HashSet::new();
        let mut ordinals = HashMap::<(u64, u64), usize>::new();
        while let Some(id) = pending.pop() {
            if !seen.insert(id) {
                continue;
            }
            let Some((role, selected, disabled, title)) = ctx.accesskit_node_builder(id, |n| {
                for child in n.children().iter().rev() {
                    // SAFETY: only round-trip IDs created by egui in this pass. Never
                    // reconstruct an Id from a user-supplied theme or other external data.
                    pending.push(unsafe { Id::from_high_entropy_bits(child.0) });
                }
                let text = n.label().or_else(|| {
                    if n.role() == Role::Label {
                        n.value()
                    } else {
                        None
                    }
                });
                (
                    n.role(),
                    n.toggled() == Some(Toggled::True) || n.is_selected() == Some(true),
                    n.is_disabled(),
                    text.unwrap_or_default()
                        .chars()
                        .take(48)
                        .collect::<String>(),
                )
            }) else {
                break;
            };
            if matches!(
                role,
                Role::Pane | Role::Window | Role::GenericContainer | Role::ScrollView
            ) {
                continue;
            }
            let Some(r) = ctx.read_response(id) else {
                continue;
            };
            let clip = r
                .rect
                .intersect(r.interact_rect)
                .intersect(self.window.rect);
            if !clip.is_positive() || !r.rect.is_finite() || !self.layers.contains(&r.layer_id) {
                continue;
            }
            let panel = self
                .panel(r.layer_id, clip.center())
                .map_or(0, |e| match e.target {
                    Target::Panel(k) => k,
                    _ => 0,
                });
            let signature = if title.is_empty() {
                0
            } else {
                Id::new((role, &title)).value()
            };
            let ordinal = ordinals.entry((panel, signature)).or_default();
            let target = Target::Control {
                panel,
                id: id.value(),
                signature,
                ordinal: *ordinal,
            };
            *ordinal += 1;
            let state = if disabled || !r.enabled() {
                State::Disabled
            } else if r.is_pointer_button_down_on() {
                State::Pressed
            } else if r.hovered() {
                State::Hover
            } else if selected {
                State::Selected
            } else {
                State::Normal
            };
            let name = if title.is_empty() {
                match role {
                    Role::TextInput => "输入框",
                    Role::Button => "按钮",
                    Role::SpinButton => "数值框",
                    Role::Slider => "滑块",
                    Role::Image => "图片",
                    _ => "控件",
                }
                .to_owned()
            } else {
                title
            };
            self.controls.push(Element {
                target,
                name,
                rect: r.rect,
                clip,
                layer: r.layer_id,
                state,
                label: role == Role::Label,
            });
        }
        // The graph, custom header badges and a few legacy controls paint text
        // directly. Offer those labels as anchors even without a widget response.
        let pointer = ctx.pointer_hover_pos();
        let mut painted = Vec::new();
        ctx.graphics(|g| {
            for &layer in &self.layers {
                let Some(list) = g.get(layer) else { continue };
                for item in list.all_entries() {
                    let egui::Shape::Text(t) = &item.shape else {
                        continue;
                    };
                    let rect = Rect::from_min_size(t.pos, t.galley.size());
                    let clip = rect.intersect(item.clip_rect).intersect(self.window.clip);
                    if !clip.is_positive()
                        || t.galley.text().trim().is_empty()
                        || self.control(layer, rect).is_some()
                    {
                        continue;
                    }
                    let panel = self
                        .panel(layer, clip.center())
                        .map_or(0, |e| match e.target {
                            Target::Panel(k) => k,
                            _ => 0,
                        });
                    let signature = Id::new(("painted", t.galley.text())).value();
                    let ordinal = ordinals.entry((panel, signature)).or_default();
                    let id = Id::new((panel, signature, *ordinal)).value();
                    let target = Target::Control {
                        panel,
                        id,
                        signature,
                        ordinal: *ordinal,
                    };
                    *ordinal += 1;
                    let state = if pointer.is_some_and(|p| clip.contains(p)) {
                        State::Hover
                    } else {
                        State::Normal
                    };
                    painted.push(Element {
                        target,
                        name: t.galley.text().chars().take(48).collect(),
                        rect,
                        clip,
                        layer,
                        state,
                        label: true,
                    });
                }
            }
        });
        self.controls.extend(painted);
        self.controls
            .sort_by(|a, b| a.rect.area().total_cmp(&b.rect.area()));
    }

    pub fn resolve(&self, target: Target) -> Option<&Element> {
        match target {
            Target::Window => Some(&self.window),
            Target::Panel(_) => self.panels.iter().find(|e| e.target == target),
            Target::Control { .. } => self
                .controls
                .iter()
                .find(|e| e.target == target)
                .or_else(|| self.controls.iter().find(|e| e.matches(target))),
        }
    }

    pub fn title(&self, target: Target) -> String {
        if let Some(e) = self.resolve(target) {
            return e.name.chars().take(22).collect();
        }
        match target {
            Target::Panel(k) => {
                PANELS
                    .iter()
                    .find(|(s, _)| Id::new(*s).value() == k)
                    .map_or("浮窗".to_string(), |(_, n)| n.to_string())
                    + "（未显示）"
            }
            Target::Control { id, .. } => format!("控件 {:04X}（未显示）", id & 65535),
            _ => "全局".to_owned(),
        }
    }

    pub fn panel(&self, layer: LayerId, pos: Pos2) -> Option<&Element> {
        self.panels
            .iter()
            .filter(|p| p.layer == layer && p.clip.contains(pos))
            .min_by(|a, b| a.rect.area().total_cmp(&b.rect.area()))
    }

    pub fn control(&self, layer: LayerId, rect: Rect) -> Option<&Element> {
        self.controls.iter().find(|e| {
            e.layer == layer
                && e.clip.expand(1.).contains(rect.center())
                && rect.width() <= e.rect.width() + 10.
                && rect.height() <= e.rect.height() + 10.
        })
    }

    pub fn pick(&self, pos: Pos2, widget: bool) -> Option<&Element> {
        for layer in self
            .layers
            .iter()
            .rev()
            .filter(|l| l.order <= Order::Foreground)
        {
            if widget {
                if let Some(c) = self.control(*layer, Rect::from_pos(pos)) {
                    return Some(c);
                }
            }
            if let Some(panel) = self.panel(*layer, pos) {
                return (!widget).then_some(panel);
            }
        }
        None
    }
}
