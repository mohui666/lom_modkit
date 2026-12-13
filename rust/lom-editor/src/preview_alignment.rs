use super::*;

#[derive(Clone, Copy)]
pub(in crate::preview) enum Align {
    Left,
    CenterX,
    Right,
    Top,
    CenterY,
    Bottom,
}
pub(in crate::preview) enum Command {
    Align(Align),
    Copy,
    Paste,
}
pub(in crate::preview) struct Clipboard {
    value: LayoutChange,
    screen: Option<bool>,
}

fn screen_space(state: &Value, target: &LayoutTarget) -> Option<bool> {
    effects::item(state, target).map(|item| item["space"] == "screen")
}

impl LayoutObject {
    fn visible_bounds(&self) -> Rect {
        self.corners()
            .into_iter()
            .fold(Rect::NOTHING, |mut bounds, point| {
                bounds.extend_with(point);
                bounds
            })
    }
    fn translated(&self, value: &LayoutChange, delta: Vec2) -> LayoutChange {
        let delta = if matches!(self.target, LayoutTarget::Mood(_)) {
            egui::emath::Rot2::from_angle(-self.angle.to_radians()) * delta
        } else {
            delta
        };
        let mut next = value.clone();
        next.x += (delta.x / self.units.x) as f64;
        next.y -= (delta.y / self.units.y) as f64;
        next
    }
    fn displacement(&self, value: &LayoutChange) -> Vec2 {
        let delta = Vec2::new(
            (value.x - self.value.x) as f32 * self.units.x,
            -(value.y - self.value.y) as f32 * self.units.y,
        );
        if matches!(self.target, LayoutTarget::Mood(_)) {
            egui::emath::Rot2::from_angle(self.angle.to_radians()) * delta
        } else {
            delta
        }
    }
    fn aligned(&self, stage: Rect, alignment: Align) -> LayoutChange {
        let stage = if self.target == LayoutTarget::EventPicture {
            event_book_rects(stage).1
        } else {
            stage
        };
        let bounds = self.visible_bounds();
        let delta = match alignment {
            Align::Left => Vec2::new(stage.left() - bounds.left(), 0.0),
            Align::CenterX => Vec2::new(stage.center().x - bounds.center().x, 0.0),
            Align::Right => Vec2::new(stage.right() - bounds.right(), 0.0),
            Align::Top => Vec2::new(0.0, stage.top() - bounds.top()),
            Align::CenterY => Vec2::new(0.0, stage.center().y - bounds.center().y),
            Align::Bottom => Vec2::new(0.0, stage.bottom() - bounds.bottom()),
        };
        let mut aligned = self.translated(&self.value, delta);
        if aligned.target == LayoutTarget::EventPicture {
            aligned.x = aligned.x.clamp(-100.0, 100.0);
            aligned.y = aligned.y.clamp(-100.0, 100.0);
        }
        aligned
    }
}

fn snap_delta(bounds: Rect, stage: Rect) -> (Vec2, [Option<f32>; 2]) {
    let mut delta = Vec2::ZERO;
    let mut guides = [None, None];
    for axis in 0..2 {
        let mut nearest = 6.0;
        let points = if axis == 0 {
            [bounds.left(), bounds.center().x, bounds.right()]
        } else {
            [bounds.top(), bounds.center().y, bounds.bottom()]
        };
        let targets = if axis == 0 {
            [stage.left(), stage.center().x, stage.right()]
        } else {
            [stage.top(), stage.center().y, stage.bottom()]
        };
        for (point, target) in points.into_iter().zip(targets) {
            let distance = target - point;
            if distance.abs() <= nearest {
                nearest = distance.abs();
                delta[axis] = distance;
                guides[axis] = Some(target);
            }
        }
    }
    (delta, guides)
}

type AxisGuides = [Option<f32>; 2];
type GapGuides = [Option<(f32, f32)>; 2];

// All rectangles are measured from visible pixels, after mirroring and rotation.
fn peer_guides(bounds: Rect, stage: Rect, peers: &[Rect]) -> (Vec2, AxisGuides, GapGuides) {
    let (mut delta, mut guides) = snap_delta(bounds, stage);
    let mut gaps = [None, None];
    for axis in 0..2 {
        let other = 1 - axis;
        let mut near = if guides[axis].is_some() {
            delta[axis].abs()
        } else {
            6.
        };
        let mut first = f32::NEG_INFINITY;
        let mut last = f32::INFINITY;
        for r in peers.iter().filter(|r| r.is_finite() && r.is_positive()) {
            for a in [bounds.min[axis], bounds.center()[axis], bounds.max[axis]] {
                for b in [r.min[axis], r.center()[axis], r.max[axis]] {
                    if (a - b).abs() <= near {
                        near = (a - b).abs();
                        delta[axis] = b - a;
                        guides[axis] = Some(b);
                    }
                }
            }
            if r.min[other] >= bounds.max[other] || r.max[other] <= bounds.min[other] {
                continue;
            }
            if r.max[axis] <= bounds.min[axis] {
                first = first.max(r.max[axis]);
            }
            if r.min[axis] >= bounds.max[axis] {
                last = last.min(r.min[axis]);
            }
        }
        let offset = (first + last) * 0.5 - bounds.center()[axis];
        if offset.abs() <= 6. && last - first > bounds.size()[axis] {
            gaps[axis] = Some((first, last));
            delta[axis] = offset;
            guides[axis] = None;
        }
    }
    (delta, guides, gaps)
}

pub(super) fn snap(
    drag: &mut LayoutDrag,
    stage: Rect,
    objects: &[LayoutObject],
    painter: &egui::Painter,
) {
    let stage = if drag.object.target == LayoutTarget::EventPicture {
        event_book_rects(stage).1
    } else {
        stage
    };
    let bounds = drag
        .object
        .visible_bounds()
        .translate(drag.object.displacement(&drag.next));
    let peers = objects
        .iter()
        .filter(|o| o.target != drag.object.target)
        .map(LayoutObject::visible_bounds)
        .collect::<Vec<_>>();
    let (delta, guides, gaps) = peer_guides(bounds, stage, &peers);
    drag.next = drag.object.translated(&drag.next, delta);
    if drag.next.target.position_in_percent() {
        drag.next.x = drag.next.x.clamp(-100.0, 100.0);
        drag.next.y = drag.next.y.clamp(-100.0, 100.0);
    }
    let actual = drag
        .object
        .visible_bounds()
        .translate(drag.object.displacement(&drag.next));
    let expected = bounds.translate(delta);
    for (axis, gap) in gaps.into_iter().enumerate() {
        if let Some((left, right)) =
            gap.filter(|_| (actual.min[axis] - expected.min[axis]).abs() < 0.1)
        {
            let color = Color32::from_rgb(252, 160, 58);
            let point = |a: f32, b: f32| {
                if axis == 0 {
                    Pos2::new(a, b)
                } else {
                    Pos2::new(b, a)
                }
            };
            let at = actual.center()[1 - axis];
            for (a, b) in [(left, actual.min[axis]), (actual.max[axis], right)] {
                painter.line_segment([point(a, at), point(b, at)], Stroke::new(1.5_f32, color));
                for pos in [a, b] {
                    painter.line_segment(
                        [point(pos, at - 4.), point(pos, at + 4.)],
                        Stroke::new(1.5_f32, color),
                    );
                }
                let text = if b - a > 52. {
                    format!("{:.1}%", 100. * (b - a) / stage.size()[axis])
                } else {
                    "=".into()
                };
                painter.text(
                    point((a + b) * 0.5, at - 10.),
                    egui::Align2::CENTER_CENTER,
                    text,
                    FontId::proportional(12.),
                    color,
                );
            }
        }
    }
    for (axis, guide) in guides.into_iter().enumerate() {
        if let Some(guide) = guide.filter(|_| (actual.min[axis] - expected.min[axis]).abs() < 0.1) {
            let line = if axis == 0 {
                [
                    Pos2::new(guide, stage.top()),
                    Pos2::new(guide, stage.bottom()),
                ]
            } else {
                [
                    Pos2::new(stage.left(), guide),
                    Pos2::new(stage.right(), guide),
                ]
            };
            painter.line_segment(line, Stroke::new(1.0_f32, Color32::from_rgb(220, 105, 25)));
        }
    }
}

impl Preview {
    pub(in crate::preview) fn alignment_toolbar(&mut self, ui: &mut egui::Ui, state: &Value) {
        use crate::i18n::tr;
        ui.add_enabled_ui(
            self.layout_selected
                .as_ref()
                .is_some_and(|t| !self.layer_locked(t)),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (alignment, label) in [
                        (Align::Left, "靠左"),
                        (Align::CenterX, "水平居中"),
                        (Align::Right, "靠右"),
                        (Align::Top, "靠上"),
                        (Align::CenterY, "垂直居中"),
                        (Align::Bottom, "贴底"),
                    ] {
                        if ui
                            .small_button(tr(label))
                            .on_hover_text(crate::i18n::key("common.layout.visible_edges"))
                            .clicked()
                        {
                            self.layout_command = Some(Command::Align(alignment));
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .small_button(crate::i18n::key("common.layout.copy"))
                        .clicked()
                    {
                        self.layout_command = Some(Command::Copy);
                    }
                    let compatible = self
                        .layout_selected
                        .as_ref()
                        .zip(self.layout_clipboard.as_ref())
                        .is_some_and(|(target, clipboard)| {
                            std::mem::discriminant(target)
                                == std::mem::discriminant(&clipboard.value.target)
                                && screen_space(state, target) == clipboard.screen
                        });
                    if ui
                        .add_enabled(
                            compatible,
                            egui::Button::new(crate::i18n::key("common.layout.paste")).small(),
                        )
                        .on_hover_text(crate::i18n::key("common.layout.paste_hint"))
                        .clicked()
                    {
                        self.layout_command = Some(Command::Paste);
                    }
                    ui.checkbox(
                        &mut self.layout_snap,
                        crate::i18n::key("common.layout.snap"),
                    );
                });
            },
        );
        ui.small(crate::i18n::key("common.layout.controls"));
    }

    pub(in crate::preview) fn alignment_actions(
        &mut self,
        ui: &mut egui::Ui,
        stage: Rect,
        objects: &[LayoutObject],
        state: &Value,
        response: &egui::Response,
    ) {
        let Some(object) = objects.iter().find(|o| {
            Some(&o.target) == self.layout_selected.as_ref() && !self.layer_locked(&o.target)
        }) else {
            self.layout_command = None;
            return;
        };
        if let Some(command) = self.layout_command.take() {
            match command {
                Command::Align(alignment) => {
                    self.layout_edit = Some(object.aligned(stage, alignment))
                }
                Command::Copy => {
                    let mut value = object.value.clone();
                    value.effect_scale = effects::item(state, &object.target)
                        .map(|item| [number(item, "a", 1.0), number(item, "b", 1.0)]);
                    self.layout_clipboard = Some(Clipboard {
                        value,
                        screen: screen_space(state, &object.target),
                    });
                }
                Command::Paste => {
                    if let Some(clipboard) = &self.layout_clipboard {
                        if std::mem::discriminant(&object.target)
                            == std::mem::discriminant(&clipboard.value.target)
                            && screen_space(state, &object.target) == clipboard.screen
                        {
                            let mut change = clipboard.value.clone();
                            change.target = object.target.clone();
                            self.layout_edit = Some(change);
                        }
                    }
                }
            }
            response.request_focus();
        }
        if response.has_focus() && self.layout_edit.is_none() {
            let delta = ui.input_mut(|input| {
                if input.modifiers.alt || input.modifiers.ctrl || input.modifiers.command {
                    return Vec2::ZERO;
                }
                let modifiers = if input.modifiers.shift {
                    egui::Modifiers::SHIFT
                } else {
                    egui::Modifiers::NONE
                };
                let step = if input.modifiers.shift { 10.0 } else { 1.0 };
                let mut delta = Vec2::ZERO;
                for (key, direction) in [
                    (egui::Key::ArrowLeft, Vec2::new(-1.0, 0.0)),
                    (egui::Key::ArrowRight, Vec2::new(1.0, 0.0)),
                    (egui::Key::ArrowUp, Vec2::new(0.0, -1.0)),
                    (egui::Key::ArrowDown, Vec2::new(0.0, 1.0)),
                ] {
                    if input.consume_key(modifiers, key) {
                        delta += direction * step;
                    }
                }
                delta
            });
            if delta != Vec2::ZERO {
                let mut change = object.translated(
                    &object.value,
                    Vec2::new(
                        delta.x * stage.width() / 1920.0,
                        delta.y * stage.height() / 1080.0,
                    ),
                );
                if change.target.position_in_percent() {
                    change.x = change.x.clamp(-100.0, 100.0);
                    change.y = change.y.clamp(-100.0, 100.0);
                }
                self.layout_edit = Some(change);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn calibrated_expressions_keep_their_visible_center_and_baseline_when_facing_either_way() {
        let mut project = Project::new();
        let root = "assets/user/character/test.poses";
        let mut files = std::collections::BTreeMap::new();
        for (name, width, height, body) in [
            ("normal.png", 100, 160, [30, 10, 80, 125]),
            ("happy.png", 200, 80, [60, 5, 170, 65]),
        ] {
            let mut image = image::RgbaImage::new(width, height);
            for y in body[1]..body[3] {
                for x in body[0]..body[2] {
                    image.put_pixel(x, y, image::Rgba([150, 20, 220, 255]));
                }
            }
            let mut png = std::io::Cursor::new(Vec::new());
            image.write_to(&mut png, image::ImageFormat::Png).unwrap();
            files.insert(name.to_owned(), png.into_inner());
        }
        let mut metadata = json!({"id":"test.poses","type":"character","scale":82,"portrait_reference":"normal","portraits":{"normal":"normal.png","happy":"happy.png"}});
        lom_core::portrait_alignment::auto_align(&mut metadata, &files).unwrap();
        project.assets.insert(
            format!("{root}/content.json"),
            serde_json::to_vec(&metadata).unwrap(),
        );
        for (name, bytes) in files {
            project.assets.insert(format!("{root}/{name}"), bytes);
        }
        for facing in ["left", "right"] {
            let story = json!({"id":"main","start":"show","nodes":[{"id":"show","type":"show","character":"user:test.poses","position":"M","portrait":"normal","facing":facing},{"id":"expression","type":"portrait","character":"user:test.poses","portrait":"happy"}]});
            let ctx = egui::Context::default();
            let mut preview = Preview::new(Path::new("/unused"));
            let mut positions = Vec::new();
            for index in 0..2 {
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            Vec2::new(1000.0, 700.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            preview.show(ui, &project, &story, index, None);
                        });
                    },
                );
                let (stage, bounds) = output
                    .shapes
                    .iter()
                    .find_map(|shape| {
                        let egui::Shape::Mesh(mesh) = &shape.shape else {
                            return None;
                        };
                        let texture = preview
                            .cache
                            .values()
                            .find(|cached| cached.texture.id() == mesh.texture_id)?;
                        Some((
                            shape.clip_rect,
                            preview.opaque_rect(
                                &texture.texture,
                                mesh.calc_bounds(),
                                facing == "right",
                            ),
                        ))
                    })
                    .unwrap();
                positions.push((
                    (bounds.center().x - stage.left()) / stage.width(),
                    (bounds.bottom() - stage.top()) / stage.height(),
                ));
            }
            assert!(
                (positions[0].0 - positions[1].0).abs() < 0.001,
                "{facing}: {positions:?}"
            );
            assert!(
                (positions[0].1 - positions[1].1).abs() < 0.001,
                "{facing}: {positions:?}"
            );
        }
    }
    #[test]
    fn half_body_with_transparent_padding_can_be_bottom_aligned_and_nudged_in_the_real_preview() {
        let mut project = Project::new();
        let root = "assets/user/character/test.half";
        project.assets.insert(
            format!("{root}/content.json"),
            serde_json::to_vec(
                &json!({"id":"test.half","type":"character","portraits":{"normal":"normal.png"}}),
            )
            .unwrap(),
        );
        let mut image = image::RgbaImage::new(200, 80);
        for y in 5..60 {
            for x in 60..150 {
                image.put_pixel(x, y, image::Rgba([150, 20, 220, 255]));
            }
        }
        let mut png = std::io::Cursor::new(Vec::new());
        image.write_to(&mut png, image::ImageFormat::Png).unwrap();
        project
            .assets
            .insert(format!("{root}/normal.png"), png.into_inner());
        let mut story = json!({"id":"main","start":"show","nodes":[{"id":"show","type":"show","character":"user:test.half","position":"M","facing":"left"}]});
        let mut preview = Preview::new(Path::new("/unused"));
        preview.layout_mode = true;
        let ctx = egui::Context::default();
        let frame = |preview: &mut Preview, story: &Value, index, events, modifiers, focus| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 700.0))),
                    events,
                    modifiers,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        if focus {
                            ui.memory_mut(|memory| {
                                memory.request_focus(ui.id().with("layout-stage"))
                            });
                        }
                        preview.show(ui, &project, story, index, None);
                    });
                },
            )
        };
        let initial = frame(
            &mut preview,
            &story,
            0,
            vec![],
            egui::Modifiers::NONE,
            false,
        );
        let bounds = |preview: &Preview, output: &egui::FullOutput| {
            output
                .shapes
                .iter()
                .find_map(|shape| {
                    if let egui::Shape::Mesh(mesh) = &shape.shape {
                        let texture = preview
                            .cache
                            .values()
                            .find(|cached| cached.texture.id() == mesh.texture_id)?;
                        Some((
                            shape.clip_rect,
                            preview.opaque_rect(&texture.texture, mesh.calc_bounds(), false),
                        ))
                    } else {
                        None
                    }
                })
                .unwrap()
        };
        let (stage, body) = bounds(&preview, &initial);
        assert!(body.bottom() < stage.bottom() - 10.0);
        preview.layout_selected = Some(LayoutTarget::Character("user:test.half".into()));
        preview.layout_command = Some(Command::Align(Align::Bottom));
        frame(
            &mut preview,
            &story,
            0,
            vec![],
            egui::Modifiers::NONE,
            false,
        );
        let change = preview
            .layout_edit
            .take()
            .expect("bottom alignment must produce a saved edit");
        let index = crate::preview_layout::apply(&mut story, 0, &change).unwrap();
        let aligned = frame(
            &mut preview,
            &story,
            index,
            vec![],
            egui::Modifiers::NONE,
            true,
        );
        let (stage, body) = bounds(&preview, &aligned);
        assert!((body.bottom() - stage.bottom()).abs() < 0.01);
        for (key, modifiers, dx, dy) in [
            (egui::Key::ArrowRight, egui::Modifiers::NONE, 1.0, 0.0),
            (egui::Key::ArrowDown, egui::Modifiers::SHIFT, 0.0, -10.0),
        ] {
            frame(
                &mut preview,
                &story,
                index,
                vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                modifiers,
                true,
            );
            let changed = preview
                .layout_edit
                .take()
                .expect("arrow keys must nudge the selected object");
            assert!((changed.x - change.x - dx).abs() < 0.001);
            assert!((changed.y - change.y - dy).abs() < 0.001);
        }
    }
    fn object(target: LayoutTarget) -> LayoutObject {
        LayoutObject {
            target: target.clone(),
            bounds: Rect::from_min_max(Pos2::new(30.0, 45.0), Pos2::new(130.0, 125.0)),
            pivot: Pos2::new(90.0, 100.0),
            angle: 0.0,
            value: LayoutChange {
                target,
                x: 0.0,
                y: 0.0,
                scale: 100.0,
                effect_scale: None,
            },
            units: Vec2::splat(0.5),
        }
    }
    #[test]
    fn alignment_uses_rotated_visible_bounds_and_the_correct_mirrored_bubble_axes() {
        let stage = Rect::from_min_size(Pos2::ZERO, Vec2::new(240.0, 135.0));
        for target in [
            LayoutTarget::Character("actor".into()),
            LayoutTarget::Mood("actor".into()),
            LayoutTarget::Cg,
        ] {
            let mut object = object(target);
            object.angle = 32.0;
            if matches!(object.target, LayoutTarget::Mood(_)) {
                object.units.x = -0.5;
            }
            let bottom = object.aligned(stage, Align::Bottom);
            let bounds = object
                .visible_bounds()
                .translate(object.displacement(&bottom));
            assert!((bounds.bottom() - stage.bottom()).abs() < 0.001);
            assert!((bounds.left() - object.visible_bounds().left()).abs() < 0.001);
            let centered = object.aligned(stage, Align::CenterX);
            let bounds = object
                .visible_bounds()
                .translate(object.displacement(&centered));
            assert!((bounds.center().x - stage.center().x).abs() < 0.001);
        }
    }
    #[test]
    fn equal_spacing_uses_two_neighbor_edges_even_when_neighbors_are_locked() {
        let mut p = Preview::new(Path::new("."));
        let left = LayoutTarget::Overlay("left".into());
        let right = LayoutTarget::Overlay("right".into());
        let center = LayoutTarget::Overlay("middle".into());
        p.set_layer_locked(left.clone(), true);
        p.set_layer_locked(right.clone(), true);
        assert!(p.layer_locked(&left) && p.layer_locked(&right) && !p.layer_locked(&center));
        for scale in [1.0, 0.5] {
            let rect =
                |x, w| Rect::from_min_size(Pos2::new(x * scale, 35.), Vec2::new(w * scale, 50.));
            let (delta, guides, gaps) = peer_guides(
                rect(125., 30.),
                Rect::from_min_size(Pos2::ZERO, Vec2::new(340. * scale, 140.)),
                &[rect(20., 40.), rect(210., 90.)],
            );
            assert_eq!(delta.x, -5. * scale);
            assert_eq!(guides[1], Some(85.));
            assert_eq!(gaps[0], Some((60. * scale, 210. * scale)));
        }
        p.layout_context.0 = "another".into();
        assert!(!p.layer_locked(&left));
    }
    #[test]
    fn snapping_only_applies_near_the_corresponding_edge_or_center() {
        let stage = Rect::from_min_size(Pos2::ZERO, Vec2::new(240.0, 135.0));
        let (delta, guides) = snap_delta(
            Rect::from_min_max(Pos2::new(3.0, 30.0), Pos2::new(80.0, 132.0)),
            stage,
        );
        assert_eq!(delta, Vec2::new(-3.0, 3.0));
        assert_eq!(guides, [Some(0.0), Some(135.0)]);
        assert_eq!(
            snap_delta(
                Rect::from_min_max(Pos2::new(20.0, 20.0), Pos2::new(85.0, 95.0)),
                stage
            )
            .0,
            Vec2::ZERO
        );
    }
}
