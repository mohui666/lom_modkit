//! Inspect another approach to the selected step without editing the story.
use super::*;
use egui::{pos2, vec2, FontId, Rect, Sense, Stroke};

fn caption(catalog: &Catalog, node: &Value) -> String {
    let name = || catalog.node_label(node);
    let note = node["_editor"]["note"]
        .as_str()
        .filter(|s| !s.is_empty() && !s.starts_with("original_"));
    if node["type"] == "native_branch" {
        let description = crate::native_forms::summary(node);
        return if description.is_empty() {
            name()
        } else {
            description
        };
    }
    if let Some(note) = note {
        return note.into();
    }
    if node["type"] == "scene" {
        let id = node["view"].as_str().unwrap_or("");
        return catalog.data["views"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|row| row["id"] == id)
            .and_then(|row| row["name"].as_str())
            .map(|title| crate::i18n::term("views", id, title))
            .unwrap_or_else(name);
    }
    node["text"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(name)
}

fn text_column(ui: &egui::Ui, rect: Rect, text: &str, color: Color32, size: f32) {
    let mut job =
        egui::text::LayoutJob::simple_singleline(text.into(), FontId::proportional(size), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width().max(1.));
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    ui.painter().galley(
        rect.left_center() - vec2(0., galley.size().y / 2.),
        galley,
        color,
    );
}

fn reset_icon(ui: &mut egui::Ui) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(24., 22.), Sense::click());
    let hint = tr("恢复自动");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &hint));
    let color = if response.hovered() {
        ui.visuals().hyperlink_color
    } else {
        ui.visuals().weak_text_color()
    };
    let stroke = Stroke::new(1.35_f32, color);
    let center = rect.center();
    let points = (0..=24)
        .map(|i| {
            let angle = -2.7 + 5.25 * i as f32 / 24.;
            center + vec2(angle.cos(), angle.sin()) * 5.5
        })
        .collect();
    let tip = center + vec2(-5., -2.);
    ui.painter().add(egui::Shape::line(points, stroke));
    ui.painter().add(egui::Shape::line(
        vec![tip - vec2(0., 4.), tip, tip + vec2(4., 0.)],
        stroke,
    ));
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(hint)
        .clicked()
}

fn exit_row(ui: &mut egui::Ui, label: &str, step: usize, detail: &str, active: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 33.), Sense::click());
    let title = format!("{label}  →  {}  {detail}", step + 1);
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, active, &title));
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let v = ui.visuals();
        let accent = v.hyperlink_color;
        let muted = v.weak_text_color();
        let hover =
            ui.ctx()
                .animate_bool_with_time(response.id.with("over"), response.hovered(), 0.12);
        let tint = if active { 0.13 } else { 0. };
        p.rect_filled(
            rect,
            6.,
            v.window_fill.lerp_to_gamma(accent, tint + hover * 0.07),
        );
        let center = rect.left_center() + vec2(15., 0.);
        p.circle_stroke(
            center,
            5.,
            Stroke::new(1.35_f32, if active { accent } else { muted }),
        );
        if active {
            p.circle_filled(center, 2.8, accent);
        }
        let at = |x: f32, width: f32| {
            Rect::from_min_size(rect.min + vec2(x, 0.), vec2(width, rect.height()))
        };
        let split = (rect.width() * 0.37).clamp(94., 165.);
        text_column(
            ui,
            at(30., split - 38.),
            label,
            if active { accent } else { v.text_color() },
            14.,
        );
        let arrow = rect.left_center() + vec2(split, 0.);
        let stroke = Stroke::new(1.25_f32, muted);
        p.line_segment([arrow - vec2(5., 0.), arrow + vec2(5., 0.)], stroke);
        for y in [-3., 3.] {
            p.line_segment([arrow + vec2(2., y), arrow + vec2(5., 0.)], stroke);
        }
        text_column(
            ui,
            at(split + 17., 39.),
            &format!("#{}", step + 1),
            muted,
            12.,
        );
        text_column(
            ui,
            at(split + 59., rect.width() - split - 66.),
            detail,
            v.text_color(),
            13.,
        );
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(title)
        .clicked()
}

impl App {
    pub(super) fn preview_route_window(&mut self, ctx: &egui::Context, anchor: Rect) {
        let Some(story) = self.project.stories.get(&self.current) else {
            return;
        };
        let nodes = &story["nodes"];
        let selected = self.selected;
        let target = nodes[selected]["id"].as_str().unwrap_or("");
        let routes = self.preview.sync_routes(story, self.document_revision);
        let forks = routes.forks_to(target);
        let mut action = None;
        let mut close = false;
        let screen = ctx.content_rect();
        let width = (anchor.left() - screen.left() - 48.).clamp(275., 420.);
        let origin = pos2(anchor.left() - width - 38., anchor.top() - 10.);
        let panel = egui::Area::new(egui::Id::new("preview-route-picker"))
            .fixed_pos(origin)
            .order(egui::Order::Foreground)
            .constrain_to(screen.shrink(6.))
            .show(ctx, |ui| {
                let frame = egui::Frame::popup(ui.style())
                    .inner_margin(12)
                    .corner_radius(10)
                    .fill(ui.visuals().window_fill)
                    .stroke(Stroke::new(
                        1_f32,
                        ui.visuals().widgets.noninteractive.bg_stroke.color,
                    ))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 5],
                        blur: 20,
                        spread: 0,
                        color: Color32::from_black_alpha(42),
                    });
                frame.show(ui, |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing = vec2(7., 3.);
                    ui.horizontal(|ui| {
                        let (icon, _) = ui.allocate_exact_size(vec2(22., 26.), Sense::hover());
                        shell::studio::icon(
                            ui.painter(),
                            icon.center(),
                            "graph",
                            ui.visuals().hyperlink_color,
                        );
                        ui.label(RichText::new(tr("预览路线")).size(16.).strong());
                        ui.weak(format!("·  {} {}", tr("当前步骤"), selected + 1));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(egui::Button::new(RichText::new("×").size(19.)).frame(false))
                                .clicked()
                            {
                                close = true;
                            }
                        });
                    });
                    ui.add_space(2.);
                    ui.separator();
                    let mut query = String::new();
                    if forks.len() > 5 {
                        let id = egui::Id::new(("route-search", &self.current, target));
                        query = ctx
                            .data_mut(|d| d.get_temp::<String>(id))
                            .unwrap_or_default();
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut query)
                                    .hint_text(tr("搜索步骤号或条件"))
                                    .desired_width(f32::INFINITY),
                            )
                            .changed()
                        {
                            ctx.data_mut(|d| d.insert_temp(id, query.clone()));
                        }
                    }
                    let query = query.trim().trim_start_matches('#');
                    let mut any = false;
                    egui::ScrollArea::vertical()
                        .max_height((screen.height() * 0.50).max(90.))
                        .id_salt(("preview-route-list", selected, query))
                        .show(ui, |ui| {
                            for fork in forks.iter() {
                                let (index, active, exits) = (fork.index, fork.active, &fork.exits);
                                // Imported chapters can have hundreds of forks. Reserve
                                // offscreen groups without laying out every port and title.
                                if query.is_empty() {
                                    let height = 31. + exits.len() as f32 * 36.;
                                    let group = Rect::from_min_size(
                                        ui.next_widget_position(),
                                        vec2(ui.available_width(), height),
                                    );
                                    if !ui.is_rect_visible(group.expand(40.)) {
                                        ui.add_space(height);
                                        any = true;
                                        continue;
                                    }
                                }
                                let label = caption(&self.catalog, &nodes[index]);
                                let from = nodes[index]["id"].as_str().unwrap_or("");
                                if !query.is_empty()
                                    && !(index + 1).to_string().contains(query)
                                    && !label.contains(query)
                                    && !from.contains(query)
                                {
                                    continue;
                                }
                                any = true;
                                let chosen = routes.choices().get(from);
                                ui.add_space(5.);
                                ui.horizontal(|ui| {
                                    ui.weak(format!("  #{}", index + 1));
                                    let w = ui.available_width()
                                        - if chosen.is_some() { 32. } else { 0. };
                                    ui.allocate_ui_with_layout(
                                        vec2(w.max(20.), 23.),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.add(
                                                egui::Label::new(RichText::new(&label).strong())
                                                    .truncate(),
                                            )
                                            .on_hover_text(label);
                                        },
                                    );
                                    if chosen.is_some() {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if reset_icon(ui) {
                                                    action = Some((from, None));
                                                }
                                            },
                                        );
                                    }
                                });
                                let ports = flow_edit::ports(story, index);
                                let mut shown = BTreeSet::new();
                                for port in &ports {
                                    let Some(&dest) =
                                        exits.iter().find(|&&i| nodes[i]["id"] == port.target)
                                    else {
                                        continue;
                                    };
                                    if !shown.insert(dest) {
                                        continue;
                                    }
                                    let to = nodes[dest]["id"].as_str().unwrap_or("");
                                    let selected_exit = active == Some(dest)
                                        || (index == selected && chosen.is_some_and(|c| c == to));
                                    let labels = ports
                                        .iter()
                                        .filter(|p| p.target == to)
                                        .map(|p| p.label.as_str())
                                        .collect::<Vec<_>>()
                                        .join(" / ");
                                    let detail = if routes.is_merge(dest) {
                                        tr("直接汇合")
                                    } else {
                                        caption(&self.catalog, &nodes[dest])
                                    };
                                    if exit_row(ui, &labels, dest, &detail, selected_exit) {
                                        action = Some((from, Some(to)));
                                    }
                                }
                            }
                        });
                    if !any {
                        ui.label(if query.is_empty() {
                            tr("当前步骤没有可切换的来路。可先选中条件或选项步骤。")
                        } else {
                            tr("没有匹配的分支")
                        });
                    }
                    ui.add_space(4.);
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.weak(tr("仅用于本章预览"));
                        if !routes.choices().is_empty() {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.link(tr("全部恢复自动")).clicked() {
                                        action = Some(("", None));
                                    }
                                },
                            );
                        }
                    });
                });
            });
        let outside = panel.response.clicked_elsewhere()
            && !ctx
                .pointer_latest_pos()
                .is_some_and(|pos| anchor.contains(pos));
        self.route_picker_open =
            !close && !outside && !ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if let Some((from, to)) = action {
            self.preview
                .choose_route(story, self.document_revision, from, to);
            if let Some(next) = to.filter(|_| from == target) {
                let next = next.to_owned();
                self.route_picker_open = false;
                self.follow_preview_target(&next);
            } else {
                self.stop_preview();
                self.last_step = Instant::now();
            }
            ctx.request_repaint();
        }
    }
}
