//! Chapter sidebar and the step palette.
use super::*;
use std::sync::Arc;

#[cfg(test)]
mod tests;

/// Numbering duplicate chapter names needs the whole list. Reuse it across
/// text edits, checking actual titles even for writes not yet in history.
struct ChapterLabels {
    titles: Vec<String>,
    options: Vec<(String, String)>,
}

fn chapter_labels(ui: &egui::Ui, stories: &lom_core::project::Stories) -> Arc<ChapterLabels> {
    let key = ui.id().with("chapter-labels");
    if let Some(saved) = ui.data(|data| data.get_temp::<Arc<ChapterLabels>>(key)) {
        if saved.options.len() == stories.len()
            && stories.iter().zip(&saved.options).zip(&saved.titles).all(
                |(((id, story), (old_id, _)), old_title)| {
                    id == old_id && story["title"].as_str().unwrap_or(id) == old_title
                },
            )
        {
            return saved;
        }
    }
    let mut options: Vec<_> = stories
        .iter()
        .map(|(id, story)| (id.clone(), story["title"].as_str().unwrap_or(id).to_owned()))
        .collect();
    let titles = options.iter().map(|(_, title)| title.clone()).collect();
    crate::forms::number_duplicate_labels(&mut options);
    let saved = Arc::new(ChapterLabels { titles, options });
    ui.data_mut(|data| data.insert_temp(key, saved.clone()));
    saved
}

/// Match split_whitespace().join(" ") and short(..., 26) while reading
/// only as much of a long line or annotation as the sidebar can display.
fn step_preview(note: Option<&str>, summary: &str, id: &str, modern: bool) -> String {
    let pieces = match (note, summary.is_empty()) {
        (Some(note), false) => [note, " · ", summary],
        (Some(note), true) => [note, "", ""],
        (None, false) if modern => [summary, "", ""],
        (None, false) => [summary, " · ", id],
        (None, true) => [id, "", ""],
    };
    let mut text = String::with_capacity(80);
    let mut remaining = 26;
    let mut space = false;
    for c in pieces.into_iter().flat_map(str::chars) {
        if c.is_whitespace() {
            space = !text.is_empty();
            continue;
        }
        for visible in space.then_some(' ').into_iter().chain([c]) {
            if remaining == 0 {
                text.push('…');
                return text;
            }
            text.push(visible);
            remaining -= 1;
        }
        space = false;
    }
    text
}

fn narrow_columns(ctx: &egui::Context) -> bool {
    ctx.content_rect().width() < 1160.
}
fn floating_palette_id() -> egui::Id {
    egui::Id::new("floating-step-palette-open")
}

struct RangeDrag {
    chapter: String,
    anchor: usize,
    revision: u64,
}

impl App {
    pub(super) fn step_palette(&mut self, ctx: &egui::Context) {
        let modern = shell::studio::active(ctx);
        let story = self.project.stories.get(&self.current);
        let imported = story.is_some_and(|story| story.get("vanilla_import").is_some());
        let structured = story.is_some_and(|story| story["vanilla_import"]["schema"] == 2);
        if story.is_some_and(|story| story.get("vanilla_patch").is_some()) {
            return;
        }
        let floating = narrow_columns(ctx);
        if !floating {
            ctx.data_mut(|d| d.remove::<bool>(floating_palette_id()));
        }
        if !self.palette_visible(ctx) || !matches!(self.center, Center::Node | Center::Chapter) {
            return;
        }
        let wide_open = self.steps_panel_open;
        let mut picked = false;
        let contents =
            |ui: &mut egui::Ui| {
                if !floating {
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
                }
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
                        picked = true;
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
                                picked = true;
                            }
                        }
                    }
                }
                if !modern {
                    ui.small(crate::i18n::key("editor.workspace.insert_hint"));
                }
                if !floating
                    && ui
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
                    picked = true;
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
                                            picked = true;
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
                                        picked = true;
                                    }
                                }
                            });
                        }
                    });
            };
        if floating {
            let mut open = true;
            let viewport = ctx.content_rect().shrink(6.);
            egui::Window::new(crate::i18n::key("editor.workspace.add_steps"))
                .id(egui::Id::new("floating-step-palette"))
                .open(&mut open)
                .collapsible(false)
                .constrain_to(viewport)
                .default_pos(egui::pos2(
                    viewport.left() + 12.,
                    ctx.available_rect().top(),
                ))
                .default_size(egui::vec2(
                    262.,
                    (viewport.height() - 178.).clamp(200., 540.),
                ))
                .min_width(206.)
                .max_width(386.)
                .max_height((viewport.height() - 64.).max(120.))
                .show(ctx, contents);
            // Hiding the transient picker must not collapse the wide dock.
            self.steps_panel_open = wide_open;
            let escape = !egui::Popup::is_any_open(ctx)
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            if !open || picked || escape {
                self.set_palette_visible(ctx, false);
            }
        } else {
            egui::SidePanel::left("step-palette")
                .frame(surface(ctx, true))
                .show_separator_line(true)
                .default_width(if modern {
                    (ctx.content_rect().width() * 0.132).clamp(183., 230.)
                } else {
                    168.
                })
                .min_width(140.0)
                .max_width(260.0)
                .resizable(true)
                .show(ctx, contents);
        }
    }
    fn palette_visible(&self, ctx: &egui::Context) -> bool {
        if narrow_columns(ctx) {
            ctx.data(|d| d.get_temp(floating_palette_id()).unwrap_or(false))
        } else {
            self.steps_panel_open
        }
    }
    fn set_palette_visible(&mut self, ctx: &egui::Context, open: bool) {
        if narrow_columns(ctx) {
            ctx.data_mut(|d| d.insert_temp(floating_palette_id(), open));
        } else {
            self.steps_panel_open = open;
        }
    }
    pub(super) fn sidebar(&mut self, ctx: &egui::Context) {
        let modern = shell::studio::active(ctx);
        let width = ctx.content_rect().width();
        let narrow = narrow_columns(ctx);
        // Separate egui panel IDs keep a temporary narrow resize from
        // overwriting the user's saved desktop sidebar width.
        let (panel_id, initial, max) = if width < 960. {
            (
                "chapters-single",
                (width * 0.30).clamp(208., 254.),
                (width * 0.305).clamp(220., 270.),
            )
        } else if narrow {
            (
                "chapters-narrow",
                self.usability.widths[0].clamp(212., 258.),
                (width - 668.).clamp(218., 296.),
            )
        } else {
            (
                "chapters",
                self.usability.widths[0],
                (ctx.available_rect().width() - 620.0).max(180.0),
            )
        };
        let panel = egui::SidePanel::left(panel_id)
            .frame(surface(ctx, true))
            .show_separator_line(true)
            .default_width(initial)
            .min_width(180.0)
            .max_width(max)
            .resizable(true)
            .show(ctx, |ui| {
                if self.screenshot.is_some() && self.frame == 12 {
                    println!("Layout navigation width: {}", ui.max_rect().width());
                }
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                // Docking the developer tools can leave less than 300 px for
                // this entire column. Keep the chapter picker and actions in
                // place and move the less frequent controls into its menu.
                let compact = ui.available_height() < 450.0
                    && matches!(self.center, Center::Node | Center::Chapter);
                let compact_tasks = ui.available_height() < 630.0;
                if !compact {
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
                let mut palette_open = self.palette_visible(ctx);
                egui::TopBottomPanel::bottom("add-step-bottom")
                    .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(0, 5)))
                    .show_inside(ui, |ui| {
                        if compact {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().button_padding.x = 4.0;
                                let w = ui.available_width() - ui.spacing().item_spacing.x;
                                let left = if w < 210. { w * 0.5 } else { w * 0.43 };
                                if ui
                                    .add_sized(
                                        [left, 30.],
                                        egui::Button::new(tr("＋ 添加步骤"))
                                            .selected(palette_open)
                                            .truncate(),
                                    )
                                    .on_hover_text(crate::i18n::key(
                                        "usability.palette.reopen_hint",
                                    ))
                                    .clicked()
                                {
                                    palette_open = !palette_open;
                                }
                                if ui
                                    .add_sized(
                                        [w - left, 30.],
                                        egui::Button::new(crate::i18n::key(if w < 210. {
                                            "usability.dialogue.button"
                                        } else {
                                            "usability.dialogue.add_steps"
                                        }))
                                        .truncate(),
                                    )
                                    .on_hover_text(crate::i18n::key(
                                        "usability.dialogue.add_steps_hint",
                                    ))
                                    .clicked()
                                {
                                    self.open_dialogue_authoring(ui.ctx());
                                }
                            });
                            return;
                        }
                        ui.horizontal_wrapped(|ui| {
                            ui.toggle_value(&mut palette_open, tr("＋ 添加步骤"))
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
                if palette_open != self.palette_visible(ctx) {
                    self.set_palette_visible(ctx, palette_open);
                }
                // show_inside reduces the remaining layout rect, not the
                // painter's clip rect. Never let step rows cover the footer.
                ui.shrink_clip_rect(ui.available_rect_before_wrap());
                let old = self.current.clone();
                let labels = chapter_labels(ui, &self.project.stories);
                let chapter_names = &labels.options;
                if !modern && !compact {
                    ui.label(crate::i18n::key("nav.story"));
                }
                ui.horizontal(|ui| {
                    crate::forms::SearchCombo::from_id_salt("chapters")
                        .width(
                            (ui.available_width() - if modern || compact { 86.0 } else { 112.0 })
                                .max(60.0),
                        )
                        .selected_text(
                            chapter_names
                                .iter()
                                .find(|(id, _)| id == &self.current)
                                .map(|(_, name)| name.as_str())
                                .unwrap_or(&self.current),
                        )
                        .show_ui(ui, |ui, query| {
                            let mut groups = BTreeMap::<&str, Vec<(&String, &String)>>::new();
                            for (id, name) in chapter_names {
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
                        if compact {
                            ui.set_min_width(184.0);
                            if ui.button(tr("章节设置")).clicked() {
                                self.open_center(Center::Chapter);
                                ui.close();
                            }
                            if ui
                                .button(crate::i18n::key("editor.workspace.release_settings"))
                                .clicked()
                            {
                                self.open_center(Center::Manifest);
                                ui.close();
                            }
                            if self.project.scenario.is_some()
                                && ui
                                    .button(crate::i18n::key("editor.workspace.schedule"))
                                    .clicked()
                            {
                                self.open_center(Center::Events);
                                ui.close();
                            }
                            if ui
                                .button(crate::i18n::key("editor.workspace.initial"))
                                .clicked()
                            {
                                self.open_initial_setup();
                                ui.close();
                            }
                            if self.reading.has_back()
                                && ui.button(crate::i18n::key("script.back")).clicked()
                            {
                                self.read_back();
                                ui.close();
                            }
                            let count = self.story()["nodes"].as_array().map_or(0, Vec::len);
                            if count >= 850 {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(crate::i18n::message(
                                            "workspace.steps.long_chapter",
                                            &[("count", count.to_string())],
                                        ))
                                        .small(),
                                    )
                                    .wrap(),
                                );
                            }
                            ui.separator();
                        }
                        if compact_tasks {
                            self.task_list(ui);
                        }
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
                if !compact {
                    ui.add_space(2.0);
                }
                if !compact
                    && ui
                        .add_sized(
                            [ui.available_width(), 30.0],
                            egui::Button::new(tr("章节设置"))
                                .selected(self.center == Center::Chapter),
                        )
                        .on_hover_text(tr("修改章节名称、入口步骤，或删除当前章节"))
                        .clicked()
                {
                    self.open_center(Center::Chapter);
                }
                if !compact {
                    ui.separator();
                }
                let node_count = self.story()["nodes"].as_array().map_or(0, Vec::len);
                if !compact && node_count >= 850 {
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
                if !compact_tasks {
                    self.task_list(ui);
                }
                if !compact
                    && self.reading.has_back()
                    && ui.small_button(crate::i18n::key("script.back")).clicked()
                {
                    self.read_back();
                }
                let selection_mode_id = egui::Id::new(("step-multiselect-mode", &self.current));
                let mut selection_mode = ctx
                    .data(|data| data.get_temp::<bool>(selection_mode_id).unwrap_or(false))
                    || !self.multiselect.is_empty();
                ui.horizontal_wrapped(|ui| {
                    if compact
                        && ui.available_width() >= 215.0
                        && ui.small_button(tr("章节设置")).clicked()
                    {
                        self.open_center(Center::Chapter);
                    }
                    ui.small(crate::i18n::message(
                        "workspace.steps.selected",
                        &[(
                            "count",
                            self.multiselect
                                .len()
                                .max(usize::from(node_count > 0))
                                .to_string(),
                        )],
                    ))
                    .on_hover_text(crate::i18n::key("usability.steps.select_detail"));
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
                if !compact && (selection_mode || !modern) {
                    ui.small(crate::i18n::key(if selection_mode {
                        "usability.steps.multiselect_active_hint"
                    } else {
                        "usability.steps.select_hint"
                    }))
                    .on_hover_text(crate::i18n::key("usability.steps.select_detail"));
                }
                ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
                ui.visuals_mut().widgets.inactive.bg_fill = Color32::TRANSPARENT;
                ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::NONE;
                if !self.search.is_empty() {
                    let results = self.step_search(&self.search.to_lowercase());
                    let mut target = None;
                    let mut search_scroll = egui::ScrollArea::vertical()
                        .id_salt("step-search")
                        .min_scrolled_height(0.0)
                        .auto_shrink([false, false]);
                    if let Some(y) = self.reading.offset.take() {
                        search_scroll = search_scroll.vertical_scroll_offset(y);
                    }
                    let output = search_scroll.show_rows(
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
                                            s["title"].as_str().unwrap_or(sid),
                                            index + 1,
                                            self.catalog.node_label(node),
                                            detail
                                        ),
                                    )
                                    .on_hover_text(format!(
                                        "{sid} / {}\n{}",
                                        node["id"].as_str().unwrap_or(""),
                                        screenplay::line(&self.project, node)
                                    ))
                                    .clicked()
                                {
                                    target = Some((sid.clone(), *index));
                                }
                            }
                        },
                    );
                    if let Some((sid, i)) = target {
                        self.open_hit(&sid, i, output.state.offset.y);
                    }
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
                let row_height = if modern && !self.theme.compact() {
                    49.0
                } else {
                    44.0
                };
                let mut scroll = egui::ScrollArea::vertical()
                    .id_salt("steps")
                    .min_scrolled_height(0.0)
                    .auto_shrink([false, false]);
                let viewport = ui.available_height().max(0.);
                let resized = ctx.data_mut(|data| {
                    let id = ui.id().with("step-list-height");
                    let old = data.get_temp::<f32>(id);
                    if old != Some(viewport) {
                        data.insert_temp(id, viewport);
                    }
                    old.is_some_and(|prev| (prev - viewport).abs() >= 1.)
                });
                if let Some(y) = self.reading.offset.take() {
                    scroll = scroll.vertical_scroll_offset(y);
                } else if (resized
                    || self.scroll_selection.1 != self.selected
                    || self.scroll_selection.0 != self.current)
                    && !egui::DragAndDrop::has_payload_of_type::<StepDrag>(ctx)
                    && !egui::DragAndDrop::has_payload_of_type::<RangeDrag>(ctx)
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
                    // Context menus can remove or reorder steps. Process them
                    // after the last row so painting can borrow the live nodes,
                    // including large nested actions, without copying any JSON.
                    let menus_open = egui::Popup::is_any_open(ctx);
                    let mut menus = Vec::new();
                    let file_drag = ui.input(|i| {
                        !i.raw.hovered_files.is_empty() || !i.raw.dropped_files.is_empty()
                    });
                    for row in &rows[visible] {
                        let (index, depth) = match *row {
                            authoring::Row::Header {
                                section,
                                group,
                                depth,
                                ref title,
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
                                if menus_open || response.secondary_clicked() {
                                    menus.push((response, row));
                                }
                                continue;
                            }
                            authoring::Row::Detail { index, depth, item } => {
                                self.subline(ui, index, item, depth, row_height);
                                continue;
                            }
                            authoring::Row::Node { index, depth } => (index, depth),
                        };
                        if index >= node_count {
                            continue;
                        }
                        let mut open_debugger = false;
                        let (response, is_say) = ui
                            .allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), row_height),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    if ui.available_width() < 210.0 {
                                        ui.spacing_mut().item_spacing.x = 3.0;
                                    }
                                    ui.add_space(depth as f32 * 9.0);
                                    let mut node =
                                        &self.project.stories[&self.current]["nodes"][index];
                                    let disabled = lom_core::authoring_lab::is_disabled(node);
                                    if let Some(id) = node["id"].as_str() {
                                        open_debugger =
                                            self.debug_lab.gutter(ui, &self.current, id, disabled);
                                    }
                                    self.developer_issue_mark(ui, node);
                                    if selection_mode {
                                        let mut checked = if self.multiselect.is_empty() {
                                            self.selected == index
                                        } else {
                                            self.multiselect.contains(&index)
                                        };
                                        let checkbox = ui
                                            .checkbox(&mut checked, "")
                                            .on_hover_text(tr("选择步骤"));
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
                                            node = &self.project.stories[&self.current]["nodes"]
                                                [index];
                                        }
                                    }
                                    let branches = screenplay::summary(self.story(), index);
                                    let expandable =
                                        branches.is_some() || node["type"] == "parallel";
                                    let scene = matches!(
                                        node["type"].as_str(),
                                        Some("scene" | "background")
                                    );
                                    let summary = if disabled {
                                        screenplay::line(
                                            &self.project,
                                            &node["_editor"]["suspended"]["original"],
                                        )
                                    } else if matches!(
                                        node["type"].as_str(),
                                        Some("custom_flag" | "custom_flag_check")
                                    ) {
                                        crate::forms::flag_summary(node)
                                    } else if let Some(lines) = branches {
                                        lines
                                    } else if node["type"] == "say" {
                                        screenplay::line(&self.project, node)
                                    } else if scene {
                                        let image = node["view"]
                                            .as_str()
                                            .or_else(|| node["image"].as_str())
                                            .unwrap_or("");
                                        let name = self.catalog.data["views"]
                                            .as_array()
                                            .into_iter()
                                            .flatten()
                                            .find(|v| v["id"] == image)
                                            .and_then(|v| v["name"].as_str())
                                            .map(|s| crate::i18n::term("views", image, s))
                                            .unwrap_or_else(|| {
                                                preview::character_display_name(
                                                    &self.project,
                                                    image,
                                                )
                                            });
                                        format!("{}  {name}", crate::i18n::key("script.scene"))
                                    } else if node["type"] == "native_action" {
                                        String::new()
                                    } else if node["type"] == "native_branch" {
                                        crate::native_forms::summary(node)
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
                                    } else if let Some(text) =
                                        node["text"].as_str().filter(|v| !v.is_empty())
                                    {
                                        text.to_owned()
                                    } else if let Some(character) =
                                        node["character"].as_str().filter(|v| !v.is_empty())
                                    {
                                        let name = preview::character_display_name(
                                            &self.project,
                                            character,
                                        );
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
                                    if expandable {
                                        let open = self.reading.expanded(&self.current, node);
                                        let expand = ui.allocate_response(
                                            Vec2::splat(17.),
                                            egui::Sense::click(),
                                        );
                                        let label = crate::i18n::key("script.expand");
                                        expand.widget_info(|| {
                                            egui::WidgetInfo::selected(
                                                egui::WidgetType::Button,
                                                ui.is_enabled(),
                                                open,
                                                &label,
                                            )
                                        });
                                        egui::collapsing_header::paint_default_icon(
                                            ui,
                                            if open { 1. } else { 0. },
                                            &expand,
                                        );
                                        if expand.on_hover_text(label).clicked() {
                                            self.reading.toggle(&self.current, node);
                                        }
                                    }
                                    let avatar = crate::forms::gallery::step_avatar(
                                        ui,
                                        node,
                                        egui::vec2(30., row_height),
                                        egui::Sense::click_and_drag(),
                                    );
                                    if avatar.is_none() && !scene && !modern && !expandable {
                                        ui.add_space(10.);
                                    }
                                    let selected =
                                        self.selected == index || self.multiselect.contains(&index);
                                    let primary = egui::TextFormat {
                                        font_id: egui::FontId::proportional(14.0),
                                        color: if selected && modern {
                                            Color32::WHITE
                                        } else if disabled {
                                            ui.visuals().weak_text_color()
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
                                    // Studio draws a 13 px left inset plus a narrow
                                    // trailing margin. Legacy buttons have two
                                    // extra gaps around their right-text spacer.
                                    let insets = if modern {
                                        18.0
                                    } else {
                                        2.0 * (ui.spacing().button_padding.x
                                            + ui.spacing().icon_spacing)
                                    };
                                    label.wrap.max_width =
                                        (ui.available_width() - insets).max(40.0);
                                    label.wrap.max_rows = 2;
                                    label.wrap.break_anywhere = true;
                                    label.append(
                                        &format!("{:02}  ", index + 1),
                                        0.0,
                                        secondary.clone(),
                                    );
                                    let mut title = if disabled {
                                        crate::i18n::message(
                                            "authoring.extra.disabled",
                                            &[(
                                                "v0",
                                                self.catalog.node_label(
                                                    &node["_editor"]["suspended"]["original"],
                                                ),
                                            )],
                                        )
                                    } else {
                                        self.catalog.node_label(node)
                                    };
                                    if scene && !modern {
                                        title = format!("━ {title}");
                                    }
                                    if recordings::stale(node) {
                                        title.push_str(&format!(
                                            " · {}",
                                            crate::i18n::key("record.pending")
                                        ));
                                    }
                                    label.append(&title, 0.0, primary);
                                    let note = node["_editor"]["note"]
                                        .as_str()
                                        .filter(|s| !s.trim().is_empty());
                                    let id = node["id"].as_str().unwrap_or("");
                                    let preview = step_preview(note, &summary, id, modern);
                                    if !preview.is_empty() {
                                        label.append("\n", 0.0, secondary.clone());
                                        label.append(&preview, 23.0, secondary);
                                    }
                                    let label = ui.fonts_mut(|fonts| fonts.layout_job(label));
                                    let mut response = if modern {
                                        shell::studio::step(
                                            ui,
                                            label,
                                            row_height,
                                            selected,
                                            node["type"].as_str().unwrap_or(""),
                                        )
                                    } else {
                                        ui.add_sized(
                                            [ui.available_width(), row_height],
                                            egui::Button::new(label)
                                                .right_text("")
                                                .selected(selected)
                                                .sense(egui::Sense::click_and_drag()),
                                        )
                                    };
                                    if let Some(avatar) = avatar {
                                        response |= avatar;
                                    }
                                    if response.hovered() || response.is_tooltip_open() {
                                        response = response.on_hover_ui(|ui| {
                                            ui.set_max_width(ui.spacing().tooltip_width);
                                            ui.label(format!(
                                                "{id}\n{summary}\n{}",
                                                crate::i18n::key("authoring.selection.drag")
                                            ));
                                        });
                                    }
                                    (response, node["type"] == "say")
                                },
                            )
                            .inner;
                        if open_debugger {
                            self.open_dev_debugger();
                        }
                        if file_drag && is_say {
                            super::file_drop::zone(ui, response.rect, index, false);
                        }
                        if response.clicked() {
                            let modifiers = ui.input(|i| i.modifiers);
                            self.select_step(
                                index,
                                modifiers.shift,
                                modifiers.command || modifiers.ctrl,
                            );
                        }
                        if response.drag_started() {
                            if ui.input(|i| i.modifiers.shift) {
                                self.select_step(index, false, false);
                                response.dnd_set_drag_payload(RangeDrag {
                                    chapter: self.current.clone(),
                                    anchor: index,
                                    revision: self.document_revision,
                                });
                            } else {
                                if !self.selected_indices().contains(&index) {
                                    self.select_step(index, false, false);
                                }
                                response.dnd_set_drag_payload(StepDrag {
                                    chapter: self.current.clone(),
                                    indices: self.selected_indices(),
                                });
                            }
                        }
                        if let Some(drag) = response.dnd_hover_payload::<RangeDrag>() {
                            if drag.chapter == self.current
                                && drag.revision == self.document_revision
                                && self.selected != index
                            {
                                self.selection_anchor = Some((self.current.clone(), drag.anchor));
                                self.select_step(index, true, false);
                            }
                            continue;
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
                        if menus_open || response.secondary_clicked() {
                            menus.push((response, row));
                        }
                    }
                    for (response, row) in menus {
                        match *row {
                            authoring::Row::Header { section, group, .. } => {
                                response.context_menu(|ui| {
                                    self.authoring_group_context(ui, section, group)
                                });
                            }
                            authoring::Row::Node { index, .. } => {
                                response.context_menu(|ui| {
                                    if !self.selected_indices().contains(&index) {
                                        self.select_step(index, false, false);
                                    }
                                    ui.menu_button(crate::i18n::key("writing.tools"), |ui| {
                                        self.writing_actions(ui)
                                    });
                                    self.authoring_context(ui, index);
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
                            }
                            authoring::Row::Detail { .. } => {}
                        }
                    }
                    if let Some((indices, boundary)) = drop_to {
                        self.move_steps(&indices, boundary);
                    }
                });
                let dragging = ui.input(|i| i.pointer.primary_down())
                    && (egui::DragAndDrop::payload::<RangeDrag>(ctx).is_some_and(|drag| {
                        drag.chapter == self.current && drag.revision == self.document_revision
                    }) || egui::DragAndDrop::payload::<StepDrag>(ctx)
                        .is_some_and(|drag| drag.chapter == self.current));
                if dragging {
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
        if !narrow {
            self.remember_panel_width(ctx, 0, panel.response.rect.width());
        }
    }
}
