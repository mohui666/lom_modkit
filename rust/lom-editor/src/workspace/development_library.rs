//! Project-wide development definitions. Editing participates in manifest undo and recovery.
use super::*;
use crate::forms::development;
use crate::i18n;
use lom_core::development::{definition, valid_key};

#[derive(Default)]
pub(super) struct Panel {
    pub(super) open: bool,
    pub(super) section: usize,
    pub(super) key: String,
    pub(super) search: String,
    new_key: String,
}

fn steps(project: &Project) -> impl Iterator<Item = (&String, &Value)> {
    project.stories.iter().flat_map(|(chapter, story)| {
        story["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|node| node["type"] == "develop")
            .map(move |node| (chapter, node))
    })
}

fn add(project: &mut Project, key: &str, row: Value, migrate: bool) -> anyhow::Result<()> {
    anyhow::ensure!(
        valid_key(key),
        "项目编号请使用 1～48 位英文字母、数字或下划线"
    );
    let library = &project.manifest["development_library"];
    anyhow::ensure!(
        library.is_null() || library.is_object(),
        "manifest.json 的 development_library 格式无效"
    );
    anyhow::ensure!(library.get(key).is_none(), "项目编号 {key} 已存在");
    for (chapter, node) in steps(project).filter(|(_, n)| n["key"] == key && n["library"] != true) {
        anyhow::ensure!(
            migrate,
            "编号 {key} 已在剧情中使用，请收录现有配置或换一个编号"
        );
        anyhow::ensure!(
            definition(node) == row,
            "{chapter} 步骤 {} 的 {key} 与其他同名配置不同，请先分配独立编号",
            node["id"]
        );
    }
    project.manifest["development_library"][key] = row;
    if migrate {
        for story in project.stories.values_mut() {
            for node in story["nodes"].as_array_mut().into_iter().flatten() {
                if node["type"] == "develop" && node["key"] == key && node["library"] != true {
                    development::bind(node, key);
                }
            }
        }
    }
    Ok(())
}

fn uses(project: &Project, key: &str) -> (Vec<String>, Vec<String>) {
    let mut refs = vec![];
    let mut dependencies = vec![];
    for (chapter, node) in steps(project) {
        if node["library"] == true && node["key"] == key {
            refs.push(format!(
                "{} / {}",
                chapter,
                node["id"].as_str().unwrap_or("?")
            ));
        } else if node["from_project"] == key {
            dependencies.push(format!(
                "{} / {}",
                chapter,
                node["key"].as_str().unwrap_or("?")
            ));
        }
    }
    for (id, row) in project.manifest["development_library"]
        .as_object()
        .into_iter()
        .flatten()
    {
        if id != key && row["from_project"] == key {
            dependencies.push(id.clone());
        }
    }
    (refs, dependencies)
}

impl App {
    pub(super) fn store_development(&mut self, key: &str, row: Value, migrate: bool) {
        self.flush();
        match add(&mut self.project, key, row, migrate) {
            Err(e) => self.error = Some(e.to_string()),
            Ok(()) => {
                self.development_panel.key = key.to_owned();
                self.development_panel.search.clear();
                self.development_panel.new_key.clear();
                self.track();
                self.flush();
            }
        }
    }

    pub(super) fn show_development_library(&mut self, ui: &mut egui::Ui) {
        let wide = ui.available_width() >= 820.;
        if wide {
            ui.horizontal_top(|ui| {
                let left = (ui.available_width() * 0.30).clamp(304., 372.);
                ui.allocate_ui_with_layout(
                    Vec2::new(left, 0.),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(left);
                        self.development_index(ui, true);
                    },
                );
                ui.add_space(6.);
                ui.vertical(|ui| self.development_detail(ui));
            });
        } else {
            self.development_index(ui, false);
            ui.add_space(6.);
            self.development_detail(ui);
        }
    }

    fn development_index(&mut self, ui: &mut egui::Ui, wide: bool) {
        development::outline(ui).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            if wide {
                ui.set_min_height(428.);
            }
            ui.spacing_mut().item_spacing.y = 8.;
            let count = self.project.manifest["development_library"]
                .as_object()
                .map_or(0, |rows| rows.len());
            ui.heading(i18n::message(
                "development.count",
                &[("count", count.to_string())],
            ));
            ui.weak(i18n::key("development.intro"));
            ui.separator();
            let mut inline = BTreeMap::new();
            for (_, node) in steps(&self.project).filter(|(_, n)| n["library"] != true) {
                if let Some(id) = node["key"].as_str() {
                    inline
                        .entry(id.to_owned())
                        .or_insert_with(|| definition(node));
                }
            }
            let panel = &mut self.development_panel;
            let rows = &self.project.manifest["development_library"];
            if !rows.is_null() && !rows.is_object() {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    i18n::key("development.invalid_library"),
                );
                return;
            }
            if rows.get(&panel.key).is_none() {
                panel.key = rows
                    .as_object()
                    .and_then(|rows| rows.keys().next())
                    .cloned()
                    .unwrap_or_default();
            }
            let mut action = None;
            let mut serial = 1;
            while rows.get(format!("project{serial}")).is_some()
                || inline.contains_key(&format!("project{serial}"))
            {
                serial += 1;
            }
            let default_key = format!("project{serial}");
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut panel.new_key)
                        .desired_width(ui.available_width())
                        .hint_text(i18n::message(
                            "development.default_id",
                            &[("id", default_key.to_string())],
                        )),
                );
                let key = if panel.new_key.trim().is_empty() {
                    default_key
                } else {
                    panel.new_key.trim().to_owned()
                };
                if ui.button(i18n::key("development.new")).clicked() {
                    let template = self.catalog.new_node("develop", key.clone());
                    action = Some((key.clone(), definition(&template), false));
                }
                if ui
                    .add_enabled(
                        rows.get(&panel.key).is_some(),
                        egui::Button::new(i18n::key("development.duplicate")),
                    )
                    .clicked()
                {
                    action = Some((key, rows[&panel.key].clone(), false));
                }
            });
            if !inline.is_empty() {
                ui.menu_button(
                    i18n::message(
                        "development.collect",
                        &[("count", inline.len().to_string())],
                    ),
                    |ui| {
                        ui.weak(i18n::key("development.collect_hint"));
                        for (key, row) in inline {
                            if ui
                                .button(format!("{} · {key}", row["name"].as_str().unwrap_or("")))
                                .clicked()
                            {
                                action = Some((key, row, true));
                                ui.close();
                            }
                        }
                    },
                );
            }
            if let Some((key, row, migrate)) = action {
                self.store_development(&key, row, migrate);
                return;
            }
            let Some(rows) = rows.as_object().filter(|v| !v.is_empty()) else {
                ui.weak(i18n::key("development.start"));
                return;
            };
            ui.separator();
            ui.add(
                egui::TextEdit::singleline(&mut panel.search)
                    .hint_text(i18n::key("development.search"))
                    .desired_width(f32::INFINITY),
            );
            let needle = panel.search.trim().to_lowercase();
            egui::ScrollArea::vertical()
                .id_salt("development-rows")
                .max_height(if wide { 312. } else { 130. })
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let unnamed = i18n::key("development.unnamed");
                    let mut found = false;
                    for (key, row) in rows {
                        let name = row["name"].as_str().unwrap_or(&unnamed);
                        let ext = row["extension"].as_str().unwrap_or("");
                        if !needle.is_empty()
                            && !format!("{name} {key} {ext}")
                                .to_lowercase()
                                .contains(&needle)
                        {
                            continue;
                        }
                        found = true;
                        let state = if row["enabled"] == false {
                            i18n::key("development.hidden")
                        } else {
                            i18n::key("development.shown")
                        };
                        let selected = panel.key == *key;
                        let accent = if ui.visuals().dark_mode {
                            Color32::from_rgb(145, 192, 255)
                        } else {
                            Color32::from_rgb(48, 91, 153)
                        };
                        let fill = if selected {
                            accent.gamma_multiply(0.13)
                        } else {
                            ui.visuals().faint_bg_color
                        };
                        let frame = egui::Frame::new()
                            .stroke(egui::Stroke::new(
                                1.0_f32,
                                if selected {
                                    accent
                                } else {
                                    ui.visuals().widgets.noninteractive.bg_stroke.color
                                },
                            ))
                            .corner_radius(5.)
                            .fill(fill)
                            .inner_margin(egui::Margin::symmetric(12, 7));
                        let r = frame
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.spacing_mut().item_spacing.y = 3.;
                                ui.horizontal(|ui| {
                                    ui.strong(name);
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(RichText::new(state).color(
                                                if row["enabled"] == false {
                                                    ui.visuals().weak_text_color()
                                                } else {
                                                    accent
                                                },
                                            ));
                                        },
                                    );
                                });
                                let suffix = if ext.is_empty() { "" } else { "  ·  C#" };
                                ui.weak(format!("{key}{suffix}"));
                            })
                            .response;
                        if selected {
                            let mut stripe = r.rect.shrink2(Vec2::new(1., 6.));
                            stripe.max.x = stripe.min.x + 3.;
                            ui.painter().rect_filled(stripe, 2., accent);
                        }
                        if ui
                            .interact(
                                r.rect,
                                ui.id().with(("choose-project", key)),
                                egui::Sense::click(),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            panel.key = key.clone();
                        }
                    }
                    if !found {
                        ui.weak(i18n::key("development.no_match"));
                    }
                });
        });
    }

    fn development_detail(&mut self, ui: &mut egui::Ui) {
        let key = self.development_panel.key.clone();
        if self.project.manifest["development_library"]
            .get(&key)
            .is_none()
        {
            development::outline(ui).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.heading(i18n::key("development.settings"));
                ui.label(i18n::key("development.empty"));
            });
            return;
        }
        development::outline(ui).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 7.;
            let (refs, deps) = uses(&self.project, &key);
            let can_remove = refs.is_empty() && deps.is_empty();
            let row = &mut self.project.manifest["development_library"][&key];
            if !row.is_object() {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    i18n::key("development.invalid"),
                );
                return;
            }
            ui.horizontal_wrapped(|ui| {
                ui.heading(
                    row["name"]
                        .as_str()
                        .unwrap_or(&i18n::key("development.unnamed")),
                );
                ui.weak(&key);
                development::visibility(ui, row);
            });
            ui.horizontal_wrapped(|ui| {
                ui.weak(i18n::message(
                    "development.uses",
                    &[
                        ("refs", refs.len().to_string()),
                        ("deps", deps.len().to_string()),
                    ],
                ));
                if !can_remove {
                    ui.collapsing(i18n::key("development.refs"), |ui| {
                        for s in &refs {
                            ui.label(i18n::message("development.ref", &[("step", s.to_string())]));
                        }
                        for s in &deps {
                            ui.label(i18n::message("development.dep", &[("step", s.to_string())]));
                        }
                    });
                }
            });
            let mut insert = false;
            let mut delete = false;
            ui.horizontal_wrapped(|ui| {
                insert = ui
                    .button(i18n::key("development.insert"))
                    .on_hover_text(i18n::key("development.insert_hint"))
                    .clicked();
                delete = ui
                    .add_enabled(
                        can_remove,
                        egui::Button::new(i18n::key("development.delete")),
                    )
                    .on_disabled_hover_text(i18n::key("development.in_use"))
                    .clicked();
            });
            if insert {
                self.add_authored_node("develop", Some(json!({"library":true,"key":key})));
                return;
            }
            if delete {
                self.flush();
                self.project.manifest["development_library"]
                    .as_object_mut()
                    .unwrap()
                    .remove(&key);
                self.track();
                self.flush();
                return;
            }
            let row = &mut self.project.manifest["development_library"][&key];
            ui.add_space(3.);
            ui.separator();
            ui.add_space(2.);
            ui.push_id(("development", key), |ui| {
                development::settings(
                    &self.catalog,
                    ui,
                    row,
                    false,
                    &mut self.development_panel.section,
                );
            });
        });
    }
}
