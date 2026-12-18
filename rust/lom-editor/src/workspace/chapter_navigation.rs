//! Chapter sidebar and the step palette.
use super::*;

impl App {
    pub(super) fn step_palette(&mut self, ctx: &egui::Context) {
        let modern = shell::studio::active(ctx);
        let story = self.project.stories.get(&self.current);
        let imported = story.is_some_and(|story| story.get("vanilla_import").is_some());
        let structured = story.is_some_and(|story| story["vanilla_import"]["schema"] == 2);
        if story.is_some_and(|story| story.get("vanilla_patch").is_some()) {
            return;
        }
        if !self.steps_panel_open || !matches!(self.center, Center::Node | Center::Chapter) {
            return;
        }
        egui::SidePanel::left("step-palette")
            .frame(surface(ctx, true))
            .show_separator_line(!modern)
            .default_width(if modern {
                (ctx.content_rect().width() * 0.132).clamp(183., 230.)
            } else {
                168.
            })
            .min_width(140.0)
            .max_width(260.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if modern {
                        shell::studio::badge(ui, "grid");
                    }
                    ui.strong(crate::i18n::key("editor.workspace.add_steps"));
                    if ui
                        .small_button("×")
                        .on_hover_text(crate::i18n::key("editor.workspace.collapse_steps"))
                        .clicked()
                    {
                        self.steps_panel_open = false;
                    }
                });
                ui.add(
                    egui::TextEdit::singleline(&mut self.node_search)
                        .desired_width(f32::INFINITY)
                        .hint_text(crate::i18n::key("editor.workspace.search_steps")),
                );
                let search = self.node_search.trim().to_lowercase();
                if self.native_library_available() {
                    if ui
                        .add_sized(
                            [ui.available_width(), 30.0],
                            egui::Button::new(crate::i18n::key("native.library.open")),
                        )
                        .clicked()
                    {
                        self.open_native_library(ctx, &self.node_search);
                    }
                    if !search.is_empty() {
                        for (id, label) in native_library::matching(&search).into_iter().take(4) {
                            if ui
                                .add_sized(
                                    [ui.available_width(), 26.0],
                                    egui::Button::new(label).truncate(),
                                )
                                .on_hover_text(&id)
                                .clicked()
                                && self.apply_pending_drafts()
                            {
                                self.add_native_preset(&id);
                            }
                        }
                    }
                }
                if !modern {
                    ui.small(crate::i18n::key("editor.workspace.insert_hint"));
                }
                if ui
                    .checkbox(
                        &mut self.usability.auto_hide_palette,
                        crate::i18n::key("usability.palette.auto_hide"),
                    )
                    .changed()
                {
                    self.save_usability_preferences();
                }
                if !modern {
                    ui.small(crate::i18n::key("usability.palette.reopen_hint"));
                }
                if ui
                    .add(egui::Button::new(
                        RichText::new(crate::i18n::key("editor.workspace.parallel"))
                            .size(if modern { 13. } else { 14. }),
                    ))
                    .on_hover_text(crate::i18n::key("editor.workspace.parallel_hint"))
                    .clicked()
                {
                    self.add_node("parallel");
                }
                ui.separator();
                let groups = self.catalog.schema["NODE_GROUPS_SRC"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                egui::ScrollArea::vertical()
                    .id_salt("step-palette-list")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (group_i, group) in groups.iter().enumerate() {
                            let kinds: Vec<_> = group[1]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(Value::as_str)
                                .filter(|kind| *kind != "native_action")
                                .filter(|kind| structured || !imported || *kind != "native_branch")
                                .filter(|kind| {
                                    self.project.scenario.is_none()
                                        || imported
                                        || lom_core::scenario::performance_node(kind)
                                })
                                .filter(|kind| {
                                    search.is_empty()
                                        || format!("{} {kind}", self.catalog.label(kind))
                                            .to_lowercase()
                                            .contains(&search)
                                })
                                .collect();
                            if kinds.is_empty() {
                                continue;
                            }
                            egui::CollapsingHeader::new(crate::i18n::key(
                                [
                                    "workspace.palette.stage",
                                    "workspace.palette.stats",
                                    "workspace.palette.gameplay",
                                    "workspace.palette.flow",
                                ][group_i.min(3)],
                            ))
                            .id_salt(("palette-group", group_i))
                            .default_open(true)
                            .show(ui, |ui| {
                                for kind in kinds {
                                    if modern {
                                        if shell::studio::palette_row(
                                            ui,
                                            kind,
                                            self.catalog.label(kind).to_string(),
                                        )
                                        .on_hover_text(format!(
                                            "{}\n{}",
                                            self.catalog.label(kind),
                                            crate::i18n::key("editor.workspace.insert_hint")
                                        ))
                                        .clicked()
                                        {
                                            self.add_node(kind);
                                        }
                                        continue;
                                    }
                                    if ui
                                        .add_sized(
                                            [ui.available_width(), 26.0],
                                            egui::Button::new(self.catalog.label(kind)),
                                        )
                                        .on_hover_text(kind)
                                        .clicked()
                                    {
                                        self.add_node(kind);
                                    }
                                }
                            });
                        }
                    });
            });
    }
    pub(super) fn sidebar(&mut self, ctx: &egui::Context) {
        let modern = shell::studio::active(ctx);
        let panel = egui::SidePanel::left("chapters")
            .frame(surface(ctx, true))
            .show_separator_line(!modern)
            .default_width(self.usability.widths[0])
            .min_width(180.0)
            .max_width((ctx.available_rect().width() - 620.0).max(180.0))
            .resizable(true)
            .show(ctx, |ui| {
                if self.screenshot.is_some() && self.frame == 12 {
                    println!("Layout navigation width: {}", ui.max_rect().width());
                }
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                {
                    let name = self.project.manifest["name"]
                        .as_str()
                        .unwrap_or("未命名作品");
                    if modern {
                        ui.horizontal(|ui| {
                            shell::studio::badge(ui, "list");
                            ui.add(
                                egui::Label::new(RichText::new(name).size(17.).strong()).truncate(),
                            )
                            .on_hover_text(name);
                        });
                    } else {
                        ui.strong(name);
                    }
                    ui.horizontal(|ui| {
                        ui.small(crate::i18n::key(
                            if self.project.manifest["play_mode"] == "addon" {
                                "workspace.mode.addon"
                            } else {
                                "workspace.mode.free"
                            },
                        ));
                        if ui
                            .small_button(crate::i18n::key("editor.workspace.release_settings"))
                            .clicked()
                        {
                            self.open_center(Center::Manifest);
                        }
                    });
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .selectable_label(
                                matches!(self.center, Center::Node | Center::Chapter),
                                crate::i18n::key("editor.workspace.story_content"),
                            )
                            .clicked()
                        {
                            self.open_center(Center::Node);
                        }
                        if self.project.scenario.is_some()
                            && ui
                                .selectable_label(
                                    matches!(self.center, Center::Events | Center::Tasks),
                                    crate::i18n::key("editor.workspace.schedule"),
                                )
                                .clicked()
                        {
                            self.open_center(Center::Events);
                        }
                        if ui
                            .selectable_label(
                                self.center == Center::Initial,
                                crate::i18n::key("editor.workspace.initial"),
                            )
                            .clicked()
                        {
                            self.open_initial_setup();
                        }
                    });
                    ui.separator();
                    if matches!(self.center, Center::Events | Center::Tasks) {
                        let task_page = self.center == Center::Tasks;
                        egui::ScrollArea::vertical()
                            .id_salt("scenario_navigation")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                if let Some(tasks) = crate::scenario_panel::navigation(
                                    ui,
                                    &mut self.project,
                                    task_page,
                                    &mut self.scenario_selection,
                                ) {
                                    self.open_center(if tasks {
                                        Center::Tasks
                                    } else {
                                        Center::Events
                                    });
                                }
                            });
                        return;
                    }
                    if self.center == Center::Initial {
                        ui.strong(crate::i18n::key("editor.workspace.opening"));
                        ui.small(crate::i18n::key("editor.workspace.opening_hint"));
                        return;
                    }
                    if self.center == Center::Manifest {
                        ui.strong(tr("作品设置"));
                        ui.small(crate::i18n::key("editor.workspace.settings_hint"));
                        return;
                    }
                    if !modern {
                        ui.small(crate::i18n::key("editor.workspace.story_hint"));
                    }
                }
                egui::TopBottomPanel::bottom("add-step-bottom")
                    .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(0, 5)))
                    .show_inside(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.toggle_value(&mut self.steps_panel_open, tr("＋ 添加步骤"))
                                .on_hover_text(crate::i18n::key("usability.palette.reopen_hint"));
                            if ui
                                .button(crate::i18n::key("usability.dialogue.add_steps"))
                                .on_hover_text(crate::i18n::key(
                                    "usability.dialogue.add_steps_hint",
                                ))
                                .clicked()
                            {
                                self.open_dialogue_authoring(ui.ctx());
                            }
                        });
                        if !modern {
                            ui.small(crate::i18n::key("editor.workspace.panel_resize"));
                        }
                    });
                let old = self.current.clone();
                let mut chapter_names: Vec<_> = self
                    .project
                    .stories
                    .iter()
                    .map(|(id, story)| {
                        (id.clone(), story["title"].as_str().unwrap_or(id).to_owned())
                    })
                    .collect();
                crate::forms::number_duplicate_labels(&mut chapter_names);
                if !modern {
                    ui.label(crate::i18n::key("nav.story"));
                }
                ui.horizontal(|ui| {
                    crate::forms::SearchCombo::from_id_salt("chapters")
                        .width((ui.available_width() - if modern { 86.0 } else { 112.0 }).max(75.0))
                        .selected_text(
                            chapter_names
                                .iter()
                                .find(|(id, _)| id == &self.current)
                                .map(|(_, name)| name.as_str())
                                .unwrap_or(&self.current),
                        )
                        .show_ui(ui, |ui, query| {
                            let mut groups = BTreeMap::<&str, Vec<(&String, &String)>>::new();
                            for (id, name) in &chapter_names {
                                if !crate::forms::resource_matches(id, name, query) {
                                    continue;
                                }
                                groups
                                    .entry(chapter_group(&self.project.stories[id]))
                                    .or_default()
                                    .push((id, name));
                            }
                            let grouped = groups.keys().any(|group| !group.is_empty());
                            for (group, chapters) in groups {
                                if grouped {
                                    egui::CollapsingHeader::new(if group.is_empty() {
                                        tr("未分组")
                                    } else {
                                        group.to_owned()
                                    })
                                    .id_salt(("chapter-group", group))
                                    .open((!query.is_empty()).then_some(true))
                                    .default_open(
                                        chapters.iter().any(|(id, _)| *id == &self.current),
                                    )
                                    .show(ui, |ui| {
                                        for (id, name) in chapters {
                                            if ui
                                                .selectable_value(
                                                    &mut self.current,
                                                    id.clone(),
                                                    name,
                                                )
                                                .clicked()
                                            {
                                                ui.close_kind(egui::UiKind::Menu);
                                            }
                                        }
                                    });
                                } else {
                                    for (id, name) in chapters {
                                        if ui
                                            .selectable_value(&mut self.current, id.clone(), name)
                                            .clicked()
                                        {
                                            ui.close_kind(egui::UiKind::Menu);
                                        }
                                    }
                                }
                            }
                        });
                    ui.menu_button("＋", |ui| {
                        if ui.button(tr("新建章节…")).clicked() {
                            self.begin_chapter(false);
                            ui.close();
                        }
                        if ui.button(tr("复制当前章节…")).clicked() {
                            self.begin_chapter(true);
                            ui.close();
                        }
                        ui.separator();
                        if ui.button(tr("新建章节分组…")).clicked() {
                            self.begin_chapter_group(false);
                            ui.close();
                        }
                        let current_group = chapter_group(&self.story()).to_owned();
                        if ui
                            .add_enabled(
                                !current_group.is_empty(),
                                egui::Button::new(tr("重命名当前分组…")),
                            )
                            .clicked()
                        {
                            self.begin_chapter_group(true);
                            ui.close();
                        }
                        ui.menu_button(tr("移入分组"), |ui| {
                            let groups: BTreeSet<_> = self
                                .project
                                .stories
                                .values()
                                .map(chapter_group)
                                .filter(|group| !group.is_empty())
                                .map(str::to_owned)
                                .collect();
                            for group in std::iter::once(String::new()).chain(groups) {
                                if ui
                                    .selectable_label(
                                        current_group == group,
                                        if group.is_empty() {
                                            tr("未分组")
                                        } else {
                                            group.clone()
                                        },
                                    )
                                    .clicked()
                                {
                                    if let Err(error) = self.move_chapter_to_group(&group) {
                                        self.error = Some(crate::error_ui::capture(error));
                                    }
                                    ui.close();
                                }
                            }
                        });
                    });

                    ui.menu_button("…", |ui| {
                        let key = |modifiers, key| {
                            ctx.format_shortcut(&egui::KeyboardShortcut::new(modifiers, key))
                        };
                        if ui.button(tr("复制")).clicked() {
                            self.copy_to_system(ctx);
                            ui.close();
                        }
                        if ui.button(tr("粘贴")).clicked() {
                            self.request_system_paste(ctx);
                            ui.close();
                        }
                        if ui
                            .add(
                                egui::Button::new(tr("上移"))
                                    .shortcut_text(key(egui::Modifiers::ALT, egui::Key::ArrowUp)),
                            )
                            .clicked()
                            && self.selected > 0
                        {
                            self.move_node(self.selected - 1);
                            ui.close();
                        }
                        if ui
                            .add(
                                egui::Button::new(tr("下移"))
                                    .shortcut_text(key(egui::Modifiers::ALT, egui::Key::ArrowDown)),
                            )
                            .clicked()
                        {
                            self.move_node(self.selected + 1);
                            ui.close();
                        }
                        if ui.button(tr("移到最前")).clicked() {
                            self.move_steps(&self.selected_indices(), 0);
                            ui.close();
                        }
                        if ui.button(tr("移到最后")).clicked() {
                            let len = self.story()["nodes"].as_array().map_or(0, Vec::len);
                            self.move_steps(&self.selected_indices(), len);
                            ui.close();
                        }
                        if ui
                            .add(
                                egui::Button::new(tr("全选步骤"))
                                    .shortcut_text(key(egui::Modifiers::COMMAND, egui::Key::A)),
                            )
                            .clicked()
                        {
                            self.multiselect =
                                (0..self.story()["nodes"].as_array().map_or(0, Vec::len)).collect();
                            ui.close();
                        }
                        if ui.button(tr("删除")).clicked() {
                            self.delete();
                            ui.close();
                        }
                        if ui.button(tr("存为模板")).clicked() {
                            self.open_tool_page(ToolPage::Editing);
                            ui.close();
                        }
                        ui.separator();
                        ui.add(
                            egui::TextEdit::singleline(&mut self.search)
                                .hint_text(crate::i18n::key("flow_graph.search_steps")),
                        );
                    });
                });
                if old != self.current {
                    self.flush();
                    self.selected = 0;
                    self.multiselect.clear();
                    self.needs_compile = true;
                    self.center = Center::Node;
                }
                ui.add_space(2.0);
                if ui
                    .add_sized(
                        [ui.available_width(), 30.0],
                        egui::Button::new(tr("章节设置")).selected(self.center == Center::Chapter),
                    )
                    .on_hover_text(tr("修改章节名称、入口步骤，或删除当前章节"))
                    .clicked()
                {
                    self.open_center(Center::Chapter);
                }
                ui.separator();
                let node_count = self.story()["nodes"].as_array().map_or(0, Vec::len);
                if node_count >= 850 {
                    ui.add(
                        egui::Label::new(
                            RichText::new(crate::i18n::message(
                                "workspace.steps.long_chapter",
                                &[("count", node_count.to_string())],
                            ))
                            .small(),
                        )
                        .wrap(),
                    );
                }
                if !self.search.is_empty()
                    || ctx.data(|data| {
                        data.get_temp::<bool>(egui::Id::new("step-search-open"))
                            .unwrap_or(false)
                    })
                {
                    ui.horizontal(|ui| {
                        let close = ui.small_button("×").clicked();
                        let response = ui
                            .add(
                                egui::TextEdit::singleline(&mut self.search)
                                    .id(egui::Id::new("story-step-search"))
                                    .hint_text(crate::i18n::key("flow_graph.search_steps"))
                                    .desired_width(ui.available_width()),
                            )
                            .on_hover_text(crate::i18n::key("flow_graph.search_steps"));
                        if ctx
                            .data_mut(|data| {
                                data.remove_temp::<bool>(egui::Id::new("step-search-focus"))
                            })
                            .unwrap_or(false)
                        {
                            response.request_focus();
                        }
                        if close {
                            self.search.clear();
                            ctx.data_mut(|data| {
                                data.remove::<bool>(egui::Id::new("step-search-open"))
                            });
                            response.surrender_focus();
                        }
                    });
                }
                if let Some(patch) = self.story().get("vanilla_patch") {
                    ui.strong(crate::i18n::key("editor.patch.title"));
                    ui.label(crate::i18n::message(
                        "editor.patch.chapter",
                        &[("target", patch["target"].as_str().unwrap_or("").into())],
                    ));
                    ui.label(crate::i18n::key("editor.patch.insert_hint"));
                    let used: BTreeSet<_> = self
                        .project
                        .stories
                        .values()
                        .filter_map(|story| {
                            lom_core::vanilla_import::target(story).map(str::to_owned)
                        })
                        .collect();
                    let next = self.vanilla.next_target(&used);
                    if ui
                        .add_enabled(
                            next.is_some(),
                            egui::Button::new(crate::i18n::key("editor.patch.add_chapter")),
                        )
                        .clicked()
                    {
                        let target = next.unwrap();
                        let id = (1..)
                            .map(|i| format!("patch{i}"))
                            .find(|id| !self.project.stories.contains_key(id))
                            .unwrap();
                        match lom_core::vanilla_patch::new_story(&id, &target) {
                            Ok(story) => {
                                self.flush();
                                self.project.stories.insert(id.clone(), story);
                                self.current = id;
                                self.selected = 0;
                                self.multiselect.clear();
                            }
                            Err(error) => self.error = Some(crate::error_ui::capture(error)),
                        }
                    }
                    return;
                }
                self.task_list(ui);
                if self.reading.has_back()&&ui.small_button(crate::i18n::key("script.back")).clicked(){
                    self.read_back();
                }
                let selection_mode_id = egui::Id::new(("step-multiselect-mode", &self.current));
                let mut selection_mode = ctx
                    .data(|data| data.get_temp::<bool>(selection_mode_id).unwrap_or(false))
                    || !self.multiselect.is_empty();
                ui.horizontal_wrapped(|ui| {
                    ui.small(crate::i18n::message(
                        "workspace.steps.selected",
                        &[("count", self.selected_indices().len().to_string())],
                    ));
                    if ui
                        .small_button(crate::i18n::key(if selection_mode {
                            "usability.steps.end_multiselect"
                        } else {
                            "usability.steps.multiselect"
                        }))
                        .clicked()
                    {
                        selection_mode = !selection_mode;
                        if !selection_mode {
                            self.multiselect.clear();
                        }
                    }
                });
                ctx.data_mut(|data| data.insert_temp(selection_mode_id, selection_mode));
                if selection_mode || !modern {ui.small(crate::i18n::key(if selection_mode {
                    "usability.steps.multiselect_active_hint"
                } else {
                    "usability.steps.select_hint"
                }))
                .on_hover_text(crate::i18n::key("usability.steps.select_detail"));}
                ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
                ui.visuals_mut().widgets.inactive.bg_fill = Color32::TRANSPARENT;
                ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::NONE;
                if !self.search.is_empty() {
                    let results = self.step_search(&self.search.to_lowercase());
                    let mut target=None;
                    let mut search_scroll=egui::ScrollArea::vertical().id_salt("step-search").auto_shrink([false,false]);
                    if let Some(y)=self.reading.offset.take(){search_scroll=search_scroll.vertical_scroll_offset(y);}
                    let output=search_scroll
                        .show_rows(
                            ui,
                            ui.text_style_height(&egui::TextStyle::Body) + 6.0,
                            results.len(),
                            |ui, range| {
                                for (sid, index) in &results[range] {
                                    let s = &self.project.stories[sid];
                                    let node = &s["nodes"][*index];
                                    let detail = if node["type"] == "native_branch" {
                                        crate::native_forms::summary(node)
                                    } else {
                                        node["text"].as_str().unwrap_or("").to_owned()
                                    };
                                    let detail = if detail.is_empty() {
                                        String::new()
                                    } else {
                                        format!(" · {}", short(&detail, 22))
                                    };
                                    if ui
                                        .selectable_label(
                                            self.current == *sid && self.selected == *index,
                                            format!(
                                                "{} · {:02} {}{}",
                                                s["title"].as_str().unwrap_or(&sid),
                                                index + 1,
                                                self.catalog.node_label(node),
                                                detail
                                            ),
                                        )
                                        .on_hover_text(format!(
                                            "{sid} / {}\n{}",
                                            node["id"].as_str().unwrap_or(""),screenplay::line(&self.project,node)
                                        ))
                                        .clicked()
                                    {
                                        target=Some((sid.clone(),*index));
                                    }
                                }
                            },
                        );
                    if let Some((sid,i))=target{self.open_hit(&sid,i,output.state.offset.y);}
                    return;
                }
                self.step_search = None;
                let chapter_view = self.chapter_view();
                if let Some(error) = &chapter_view.sections_error {
                    crate::error_ui::show_with_actions(ui, error);
                }
                let extra = self.reading.rows(
                    &self.current,
                    &self.project.stories[&self.current],
                    self.document_revision,
                    &chapter_view.rows,
                );
                let rows = extra.as_deref().unwrap_or(&chapter_view.rows);
                let row_height = if modern && !self.theme.compact() { 49.0 } else { 44.0 };
                let mut scroll = egui::ScrollArea::vertical()
                    .id_salt("steps")
                    .auto_shrink([false, false]);
                if let Some(y)=self.reading.offset.take(){
                    scroll=scroll.vertical_scroll_offset(y);
                }else if !egui::DragAndDrop::has_payload_of_type::<StepDrag>(ctx)
                    && self.scroll_selection != (self.current.clone(), self.selected)
                {
                    if let Some(row) = rows.iter().position(|row| {
                        matches!(row, authoring::Row::Node { index, .. } if *index == self.selected)
                    }) {
                        let offset = row as f32 * (row_height + ui.spacing().item_spacing.y)
                            - (ui.available_height() - row_height) * 0.5;
                        scroll = scroll.vertical_scroll_offset(offset.max(0.0));
                        self.scroll_selection = (self.current.clone(), self.selected);
                    }
                }
                let mut output = scroll.show_rows(ui, row_height, rows.len(), |ui, visible| {
                    let mut drop_to = None;
                    // Row actions can reorder or delete nodes. Capture just the
                    // visible rows before handling input so the rest of this
                    // frame continues to display the same document revision.
                    let visible_rows: Vec<_> = rows
                        .iter()
                        .skip(visible.start)
                        .take(visible.len())
                        .cloned()
                        .map(|row| {
                            let node = if let authoring::Row::Node { index, .. } = &row {
                                self.story()["nodes"].get(*index).cloned()
                            } else {
                                None
                            };
                            (row, node)
                        })
                        .collect();
                    for (row, node) in visible_rows {
                        let (index, depth) = match row {
                            authoring::Row::Header {
                                section,
                                group,
                                depth,
                                title,
                                collapsed,
                            } => {
                                let response = ui
                                    .horizontal(|ui| {
                                        ui.set_min_height(row_height);
                                        ui.add_space(depth as f32 * 10.0);
                                        ui.selectable_label(
                                            false,
                                            format!(
                                                "{} {}",
                                                if collapsed { "▶" } else { "▼" },
                                                title
                                            ),
                                        )
                                    })
                                    .inner;
                                if response.clicked() {
                                    let s = self.project.stories.get_mut(&self.current).unwrap();
                                    let item = if let Some(g) = group {
                                        &mut s["_editor"]["sections"][section]["groups"][g]
                                    } else {
                                        &mut s["_editor"]["sections"][section]
                                    };
                                    item["collapsed"] = (!collapsed).into();
                                    self.reading.leave_forced();
                                }
                                continue;
                            }
                            authoring::Row::Detail{index,depth,item}=>{self.subline(ui,index,item,depth,row_height);continue;}
                            authoring::Row::Node { index, depth } => (index, depth),
                        };
                        let Some(node) = node else {
                            continue;
                        };
                        let branches=screenplay::summary(self.story(),index);
                        let scene=matches!(node["type"].as_str(),Some("scene"|"background"));
                        let summary = if matches!(node["type"].as_str(), Some("custom_flag" | "custom_flag_check")) {
                            crate::forms::flag_summary(&node)
                        }else if let Some(lines)=branches.as_ref(){
                            lines.clone()
                        }else if node["type"]=="say"{
                            screenplay::line(&self.project,&node)
                        }else if scene{
                            let image=node["view"].as_str().or_else(||node["image"].as_str()).unwrap_or("");
                            let name=self.catalog.data["views"].as_array().into_iter().flatten().find(|v|v["id"]==image)
                                .and_then(|v|v["name"].as_str()).map(|s|crate::i18n::term("views",image,s))
                                .unwrap_or_else(||preview::character_display_name(&self.project,image));
                            format!("{}  {name}",crate::i18n::key("script.scene"))
                        }else if node["type"] == "native_action" {
                            String::new()
                        } else if node["type"] == "native_branch" {
                            crate::native_forms::summary(&node)
                        } else if node["type"] == "parallel" {
                            format!(
                                "{} {}",
                                node["actions"].as_array().map_or(0, Vec::len),
                                tr("个同时动作")
                            )
                        } else if node["type"] == "end" {
                            if let Some(next) =
                                node["next_script"].as_str().filter(|s| !s.is_empty())
                            {
                                format!(
                                    "{} {}",
                                    tr("转到章节"),
                                    self.project
                                        .stories
                                        .get(next)
                                        .and_then(|s| s["title"].as_str())
                                        .unwrap_or(next)
                                )
                            } else {
                                tr("返回自由模式")
                            }
                        } else if let Some(text) = node["text"].as_str().filter(|v| !v.is_empty()) {
                            text.to_owned()
                        } else if let Some(character) =
                            node["character"].as_str().filter(|v| !v.is_empty())
                        {
                            let name = self.catalog.data["characters"]
                                .as_array()
                                .and_then(|a| a.iter().find(|v| v["id"] == character))
                                .and_then(|v| v["name"].as_str())
                                .unwrap_or(character);
                            let name = crate::i18n::term("characters", character, name);
                            let position = node["position"]
                                .as_str()
                                .or_else(|| node["to"].as_str())
                                .unwrap_or("");
                            if position.is_empty() {
                                name
                            } else {
                                format!("{name} · {position}")
                            }
                        } else {
                            node["title"]
                                .as_str()
                                .or_else(|| node["view"].as_str())
                                .or_else(|| node["next_script"].as_str())
                                .unwrap_or("")
                                .to_owned()
                        };
                        let response = ui
                            .horizontal(|ui| {
                                ui.add_space(depth as f32 * 9.0);
                                if selection_mode {
                                    let mut checked = self.selected_indices().contains(&index);
                                    let checkbox =
                                        ui.checkbox(&mut checked, "").on_hover_text(tr("选择步骤"));
                                    checkbox.widget_info(|| {
                                        egui::WidgetInfo::selected(
                                            egui::WidgetType::Checkbox,
                                            ui.is_enabled(),
                                            checked,
                                            format!("{} {}", tr("选择步骤"), index + 1),
                                        )
                                    });
                                    if checkbox.changed() {
                                        self.select_step(
                                            index,
                                            ui.input(|i| i.modifiers.shift),
                                            true,
                                        );
                                    }
                                }
                                if branches.is_some() || node["type"] == "parallel" {
                                    let open = self.reading.expanded(&self.current, &node);
                                    let expand = ui.allocate_response(Vec2::splat(17.), egui::Sense::click());
                                    let label = crate::i18n::key("script.expand");
                                    expand.widget_info(|| egui::WidgetInfo::selected(
                                        egui::WidgetType::Button, ui.is_enabled(), open, &label,
                                    ));
                                    egui::collapsing_header::paint_default_icon(ui, if open { 1. } else { 0. }, &expand);
                                    if expand.on_hover_text(label).clicked() {
                                        self.reading.toggle(&self.current, &node);
                                    }
                                }else if node["type"]=="say"{
                                    if let Some(cid)=node["character"].as_str().filter(|s|!s.is_empty()&&node["mode"]!="offscreen"){
                                        let (r,_)=ui.allocate_exact_size(Vec2::splat(30.),egui::Sense::hover());
                                        crate::forms::gallery::thumbnail(ui,r,cid,Some(node["portrait"].as_str().unwrap_or("normal")),true);
                                    }
                                } else if modern && shell::studio::character_icon(node["type"].as_str().unwrap_or("")) {
                                    let (r, _) = ui.allocate_exact_size(Vec2::splat(17.), egui::Sense::hover());
                                    shell::studio::icon(ui.painter(), r.center(), "character", ui.visuals().hyperlink_color);
                                } else if !scene && !modern {
                                    ui.add_space(10.);
                                }
                                let selected =
                                    self.selected == index || self.multiselect.contains(&index);
                                let primary = egui::TextFormat {
                                    font_id: egui::FontId::proportional(14.0),
                                    color: if selected && modern {
                                        Color32::WHITE
                                    } else {
                                        ui.visuals().text_color()
                                    },
                                    ..Default::default()
                                };
                                let secondary = egui::TextFormat {
                                    font_id: egui::FontId::proportional(12.0),
                                    color: if !selected {
                                        ui.visuals().weak_text_color()
                                    } else if modern && !self.theme.is_dark() {
                                        Color32::from_rgb(232, 237, 248)
                                    } else {
                                        ui.visuals().selection.stroke.color
                                    },
                                    ..Default::default()
                                };
                                let mut label = egui::text::LayoutJob::default();
                                // right_text adds two gaps around its stretch spacer.
                                label.wrap.max_width = (ui.available_width()
                                    - 2.0 * ui.spacing().button_padding.x
                                    - 2.0 * ui.spacing().icon_spacing)
                                    .max(40.0);
                                label.wrap.max_rows = 2;
                                label.wrap.break_anywhere = true;
                                label.append(
                                    &format!("{:02}  ", index + 1),
                                    0.0,
                                    secondary.clone(),
                                );
                                let mut title=self.catalog.node_label(&node);
                                if scene && !modern{title=format!("━ {title}");}
                                if recordings::stale(&node){title.push_str(&format!(" · {}",crate::i18n::key("record.pending")));}
                                label.append(&title, 0.0, primary);
                                let note = node["_editor"]["note"]
                                    .as_str()
                                    .filter(|s| !s.trim().is_empty());
                                let id = node["id"].as_str().unwrap_or("");
                                let preview = match (note, summary.is_empty()) {
                                    (Some(remark), false) => format!("{remark} · {summary}"),
                                    (Some(remark), true) => remark.to_owned(),
                                    (None, false) if modern => summary.clone(),
                                    (None, false) => format!("{summary} · {id}"),
                                    (None, true) => id.to_owned(),
                                };
                                let preview =
                                    preview.split_whitespace().collect::<Vec<_>>().join(" ");
                                if !preview.is_empty() {
                                    label.append("\n", 0.0, secondary.clone());
                                    label.append(&short(&preview, 26), 23.0, secondary);
                                }
                                let label = ui.fonts_mut(|fonts| fonts.layout_job(label));
                                if modern {
                                    return shell::studio::step(
                                        ui,
                                        label,
                                        row_height,
                                        selected,
                                        node["type"].as_str().unwrap_or(""),
                                    );
                                }
                                ui.add_sized(
                                    [ui.available_width(), row_height],
                                    egui::Button::new(label)
                                        .right_text("")
                                        .selected(
                                            self.selected == index
                                                || self.multiselect.contains(&index),
                                        )
                                        .sense(egui::Sense::click_and_drag()),
                                )
                            })
                            .inner
                            .on_hover_text(format!(
                                "{}\n{}",
                                node["id"].as_str().unwrap_or(""),
                                summary
                            ));
                        if node["type"]=="say" {super::file_drop::zone(ui,response.rect,index,false);}
                        if response.clicked() {
                            let modifiers = ui.input(|i| i.modifiers);
                            self.select_step(
                                index,
                                modifiers.shift,
                                modifiers.command || modifiers.ctrl,
                            );
                        }
                        response.context_menu(|ui| {
                            if !self.selected_indices().contains(&index) {
                                self.select_step(index, false, false);
                            }
                            ui.menu_button(crate::i18n::key("writing.tools"), |ui| self.writing_actions(ui));
                            if ui.button(tr("复制")).clicked() {
                                self.copy_to_system(ctx);
                                ui.close();
                            }
                            if ui.button(tr("粘贴")).clicked() {
                                self.request_system_paste(ctx);
                                ui.close();
                            }
                            if ui.button(tr("删除")).clicked() {
                                self.delete();
                                ui.close();
                            }
                        });
                        if response.drag_started() {
                            if !self.selected_indices().contains(&index) {
                                self.select_step(index, false, false);
                            }
                            response.dnd_set_drag_payload(StepDrag {
                                chapter: self.current.clone(),
                                indices: self.selected_indices(),
                            });
                        }
                        if let Some(drag) = response.dnd_hover_payload::<StepDrag>() {
                            if drag.chapter == self.current {
                                let after = ui
                                    .input(|i| i.pointer.hover_pos())
                                    .is_some_and(|p| p.y >= response.rect.center().y);
                                let y = if after {
                                    response.rect.bottom()
                                } else {
                                    response.rect.top()
                                };
                                ui.painter().hline(
                                    response.rect.x_range(),
                                    y,
                                    egui::Stroke::new(2.0_f32, crate::shell::accent_for(ctx)),
                                );
                            }
                        }
                        if let Some(drag) = response.dnd_release_payload::<StepDrag>() {
                            if drag.chapter == self.current {
                                let after = ui
                                    .input(|i| i.pointer.hover_pos())
                                    .is_some_and(|p| p.y >= response.rect.center().y);
                                drop_to = Some((drag.indices.clone(), index + usize::from(after)));
                            }
                        }
                    }
                    if let Some((indices, boundary)) = drop_to {
                        self.move_steps(&indices, boundary);
                    }
                });
                if egui::DragAndDrop::payload::<StepDrag>(ctx)
                    .is_some_and(|drag| drag.chapter == self.current)
                    && ui.input(|i| i.pointer.primary_down())
                {
                    let speed = ui
                        .input(|i| i.pointer.hover_pos())
                        .map_or(0.0, |pointer| step_edge_scroll(output.inner_rect, pointer));
                    if speed != 0.0 {
                        let dt = ui.input(|i| i.stable_dt).min(0.05);
                        let max_offset =
                            (output.content_size.y - output.inner_rect.height()).max(0.0);
                        output.state.offset.y =
                            (output.state.offset.y + speed * dt).clamp(0.0, max_offset);
                        output.state.store(ctx, output.id);
                        ctx.request_repaint();
                    }
                }
                self.reading.last_scroll = output.state.offset.y;
            });
        self.remember_panel_width(ctx, 0, panel.response.rect.width());
    }
}
