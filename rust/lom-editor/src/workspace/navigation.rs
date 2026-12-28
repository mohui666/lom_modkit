//! Commands, shortcuts and navigation between editor pages.
use super::*;

// Keep the story menu below its launcher, including at high display scaling.
// Scrollbar clicks must leave the menu open. Commands close it explicitly.
fn story_tools_menu(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) {
    let button = ui.button(tr("剧情工具"));
    let margin = egui::Frame::popup(ui.style()).total_margin().sum().y;
    let height = ui.ctx().content_rect().bottom() - button.rect.bottom() - margin - 8.;
    egui::Popup::menu(&button)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .style(|style: &mut egui::Style| {
            desk::tool_scrollbars(style);
            style.wrap_mode = Some(egui::TextWrapMode::Extend);
            style.spacing.button_padding = egui::vec2(8., 3.);
            style.spacing.interact_size.y = 24.;
            style.spacing.item_spacing.y = 4.;
        })
        .show(|ui| {
            ui.set_max_height(height.max(64.));
            let mut list = egui::ScrollArea::vertical().id_salt("story-tools-menu");
            if button.clicked() {
                list = list.vertical_scroll_offset(0.);
            }
            list.show(ui, contents);
        });
}

// Read once before looking up shortcut contexts, text edit state or popup data.
// Preserve the original events for their owners, including native Copy/Paste
// without key-down and IME events accompanying a real key press.
fn shortcut_events(input: &egui::InputState, comma_down: &mut bool) -> (bool, bool) {
    let mut requested = false;
    let mut settings_release = false;
    if cfg!(windows) && !input.focused {
        *comma_down = false;
    }
    for event in &input.events {
        match event {
            egui::Event::Copy | egui::Event::Paste(_) => requested = true,
            egui::Event::Key {
                key,
                pressed,
                modifiers,
                ..
            } => {
                requested |= *pressed;
                // Windows can deliver Ctrl+, only on release. Track every
                // comma, even in a modal or after another shortcut in this batch.
                if cfg!(windows) && input.focused && *key == egui::Key::Comma {
                    let had_press = std::mem::replace(comma_down, *pressed);
                    settings_release |= !*pressed
                        && !had_press
                        && modifiers.ctrl
                        && modifiers.command
                        && !modifiers.alt
                        && !modifiers.shift
                        && !modifiers.mac_cmd;
                }
            }
            _ => {}
        }
    }
    (requested, settings_release)
}

impl App {
    pub(super) fn shortcuts(&mut self, ctx: &egui::Context) {
        let node_paste_requested = std::mem::take(&mut self.node_paste_requested);
        let (requested, windows_settings_release) =
            ctx.input(|input| shortcut_events(input, &mut self.settings_comma_down));
        if !requested && !windows_settings_release && !node_paste_requested {
            return;
        }
        if self.desk.is_some()
            || self.movie.showing()
            || self.chapter_dialog.is_some()
            || self.project_choice.is_some()
            || self.delete_chapter_dialog.is_some()
            || self.step_delete_dialog.is_some()
            || self.rename_dialog.is_some()
            || self.asset_import_dialog.is_some()
            || self.video_dialog.is_some()
            || self.font_conversion_dialog.is_some()
            || self.feedback_dialog.is_some()
            || self.text_mod.open
            || self.settings_open
            || self.updater.open
            || self.tools_panel.dialog_open()
            || self.error.is_some()
            || self.pending.is_some()
            || self.pending_template.is_some()
            || (!self.recovery_candidates.is_empty() && self.screenshot.is_none())
        {
            return;
        }
        if !ctx.wants_keyboard_input()
            && ctx.input_mut(|i| {
                i.consume_key(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::D,
                )
            })
        {
            self.toggle_developer();
            return;
        }
        if self.quick_tools_shortcuts(ctx) {
            return;
        }
        if ctx.data(|data| {
            data.get_temp::<bool>(egui::Id::new("guided-export-open"))
                .unwrap_or(false)
        }) {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Comma))
            || windows_settings_release
        {
            self.settings_open = true;
            self.settings_error = None;
            return;
        }
        if self.editor_shortcuts(ctx) {
            return;
        }
        if ctx.input_mut(|i| {
            i.consume_key(
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                egui::Key::S,
            )
        }) {
            self.save(true);
        } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S)) {
            self.save(false);
        }
        let editing_text = ctx
            .memory(|memory| memory.focused())
            .is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some());
        if !editing_text
            && ctx.input_mut(|i| {
                i.consume_key(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::Z,
                )
            })
        {
            self.redo();
        } else if !editing_text
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z))
        {
            self.undo();
        }
        if !editing_text && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Y))
        {
            self.redo();
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::N)) {
            self.request(Pending::New, ctx);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::F5)) {
            self.play_chapter_start();
        } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F5)) {
            self.play_current();
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F6)) {
            if self.open_center(Center::Node) {
                self.compile();
                self.view = View::Checks;
                self.problems_open = true;
            }
        }
        if ctx.input_mut(|i| {
            i.consume_key(
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                egui::Key::F,
            )
        }) {
            self.open_global_search(ctx);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F1)) {
            self.tools_panel.open_help();
        }
        if (!ctx.wants_keyboard_input() || node_paste_requested)
            && matches!(self.center, Center::Node | Center::Chapter)
            && !self.is_vanilla_patch()
        {
            let (copy, paste, text) = ctx.input_mut(|input| {
                let mut copy = input.consume_key(egui::Modifiers::COMMAND, egui::Key::C);
                let mut paste = input.consume_key(egui::Modifiers::COMMAND, egui::Key::V);
                let mut text = None;
                input.events.retain(|event| match event {
                    egui::Event::Copy => {
                        copy = true;
                        false
                    }
                    egui::Event::Paste(contents) => {
                        paste = true;
                        text = Some(contents.clone());
                        false
                    }
                    _ => true,
                });
                (copy, paste, text)
            });
            if copy {
                self.copy_to_system(ctx);
            }
            if paste {
                if let Some(text) = text {
                    self.paste_from_system(&text);
                } else {
                    self.request_system_paste(ctx);
                }
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Delete)) {
                self.delete();
            }
        }
        if ctx.input_mut(|i| {
            i.consume_key(
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                egui::Key::O,
            )
        }) {
            if let Some(path) = self.project_dialog().pick_folder() {
                self.request(Pending::Open(path), ctx);
            }
        } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::O)) {
            if let Some(path) = self
                .project_dialog()
                .add_filter("剧情、Lua、Mod 包或旧 MOD ZIP / 7z", &["json", "lua", "lommod", "zip", "7z"])
                .pick_file()
            {
                self.request(Pending::Open(path), ctx);
            }
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::L)) {
            self.navigate(Section::Materials);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F7)) {
            if self.open_center(Center::Node) {
                self.view = View::Graph;
            }
        }
    }
    pub(super) fn toolbar(&mut self, ctx: &egui::Context) {
        self.menu_toolbar(ctx);
        self.section_toolbar(ctx);
    }
    pub(super) fn menu_toolbar(&mut self, ctx: &egui::Context) {
        use shell::studio;
        let modern = studio::active(ctx);
        let shortcut =
            |modifiers, key| ctx.format_shortcut(&egui::KeyboardShortcut::new(modifiers, key));
        egui::TopBottomPanel::top("commands")
            .frame(studio::header_frame(ctx))
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if modern {
                        ui.spacing_mut().item_spacing.x = 5.;
                        studio::menu_style(ui);
                    }
                    #[cfg(not(target_os = "macos"))]
                    if ui
                        .add(egui::Button::new(tr("设置")).shortcut_text("Ctrl+,"))
                        .clicked()
                    {
                        self.settings_open = true;
                        self.settings_error = None;
                    }
                    ui.menu_button(tr("文件"), |ui| {
                        if modern { ui.set_style(ctx.style()); }
                        ui.menu_button(crate::i18n::key("editor.workspace.new_project"), |ui| {
                            if ui.add(egui::Button::new(crate::i18n::key("editor.workspace.new_free"))
                                .shortcut_text(shortcut(egui::Modifiers::COMMAND, egui::Key::N))).clicked() {
                                ui.close();
                                self.request(Pending::New, ctx);
                            }
                            if ui.button(crate::i18n::key("editor.workspace.new_extra")).clicked() {
                                ui.close();
                                self.request(Pending::NewAddon,ctx);
                            }
                            if ui.button(crate::i18n::key("text_mod.title")).clicked() {
                                ui.close();
                                self.text_mod.open = true;
                            }
                            ui.menu_button(tr("从模板新建"), |ui| {
                                let templates: Value = serde_json::from_str(include_str!(
                                    "../../data/project-templates.json"
                                ))
                                .expect("built-in templates");
                                for (key, item) in templates.as_object().unwrap() {
                                    if ui
                                        .button(item["name"].as_str().unwrap_or(key))
                                        .on_hover_text(item["description"].as_str().unwrap_or(""))
                                        .clicked()
                                    {
                                        ui.close();
                                        self.request(Pending::Template(key.clone()), ctx);
                                    }
                                }
                            });
                        });
                        ui.separator();
                        if ui.add(egui::Button::new(tr("打开目录…"))
                            .shortcut_text(shortcut(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::O))).clicked() {
                            ui.close();
                            if let Some(path) = self.project_dialog().pick_folder() {
                                self.request(Pending::Open(path), ctx);
                            }
                        }
                        if ui.add(egui::Button::new(tr("打开 JSON / Mod 包 / ZIP / 7z…"))
                            .shortcut_text(shortcut(egui::Modifiers::COMMAND, egui::Key::O))).clicked() {
                            ui.close();
                            if let Some(path) = self.project_dialog()
                                .add_filter("剧情、Lua、Mod 包或旧 MOD ZIP / 7z", &["json", "lua", "lommod", "zip", "7z"])
                                .pick_file()
                            {
                                self.request(Pending::Open(path), ctx);
                            }
                        }
                        ui.menu_button(crate::i18n::key("editor.merge.menu"), |ui| {
                            if ui.button(crate::i18n::key("editor.merge.folder")).clicked() {
                                ui.close();
                                if let Some(path) = self.project_dialog().pick_folder() { self.merge_project_at(&path); }
                            }
                            if ui.button(crate::i18n::key("editor.merge.package")).clicked() {
                                ui.close();
                                if let Some(path) = self.project_dialog().add_filter("LoM Modkit", &["json", "lommod"]).pick_file() { self.merge_project_at(&path); }
                            }
                        });
                        ui.menu_button(tr("最近打开"), |ui| {
                            if self.recent.is_empty() {
                                ui.label(tr("还没有最近项目"));
                            }
                            for path in self.recent.clone() {
                                if ui.button(path.display().to_string()).clicked() {
                                    ui.close();
                                    self.request(Pending::Open(path), ctx);
                                }
                            }
                        });
                        ui.separator();
                        let save_label = tr("保存全部章节  ⌘S");
                        let save_label = if cfg!(target_os = "macos") {
                            save_label
                        } else {
                            save_label.replace("⌘S", "Ctrl+S")
                        };
                        if ui.button(save_label).clicked() {
                            ui.close();
                            self.save(false);
                        }
                        if ui.add(egui::Button::new(tr("另存项目目录…"))
                            .shortcut_text(shortcut(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::S))).clicked() {
                            ui.close();
                            self.save(true);
                        }
                        ui.separator();
                        ui.menu_button(crate::i18n::key("editor.workspace.original_tools"), |ui| {
                            self.reference_menu(ui);
                            if ui.button(crate::i18n::key("editor.workspace.import_original")).clicked() {
                                ui.close();
                                self.open_original_content(ctx);
                            }
                            if ui.button(crate::i18n::key("editor.workspace.routes")).clicked() {
                                ui.close();self.open_vanilla_routes(ctx);
                            }
                            if ui.button(crate::i18n::key("vanilla.normalize_links"))
                                .on_hover_text(crate::i18n::key("vanilla.normalize_hint")).clicked()
                            {
                                ui.close();
                                self.normalize_original_links();
                            }
                            if ui.button(crate::i18n::key("editor.workspace.bookmark")).clicked() {
                                ui.close();
                                match lom_core::story_bookmarks::read(&lom_core::story_bookmarks::default_root()) {
                                    Ok(marks) => if let Some(mark)=marks.into_iter().next() {
                                        self.open_story_bookmark(mark,ctx);
                                    } else {self.error=Some("还没有游戏标记。请在原版剧情中按 Ctrl+F6 后再打开。".into());},
                                    Err(error)=>self.error=Some(crate::error_ui::capture(error)),
                                }
                            }
                        });
                        if ui.button(crate::i18n::key("usability.export.title")).clicked() {ui.close();self.request_export(ctx);}
                        ui.menu_button(crate::i18n::key("editor.workspace.export_menu"), |ui| {
                            if ui.button(crate::i18n::key("editor.workspace.release_settings")).clicked() {
                                self.open_center(Center::Manifest);
                                ui.close();
                            }
                            if ui.button(tr("导出 .lommod…")).clicked() {
                                ui.close();
                                self.export();
                            }
                            if ui.button(crate::i18n::key("compress.title")).clicked() {
                                ui.close();
                                self.request_compression();
                            }
                            if ui.button(crate::i18n::key("editor.workspace.export_player")).clicked() {
                                ui.close();
                                self.export_play_bundle();
                            }
                        });
                        ui.menu_button(crate::i18n::key("editor.workspace.preview_assets"), |ui| {
                            if ui.button(tr("从游戏提取预览素材…")).clicked() {
                                ui.close();
                                self.tools_panel.start_extraction();
                            }
                            if ui.button(tr("选择预览素材库…")).on_hover_text(tr("选择包含 preview_map.json 的已提取素材库；选择游戏目录则自动开始提取。")).clicked() {
                                ui.close();
                                self.choose_preview_library();
                            }
                        });
                    });

                    ui.menu_button(crate::i18n::key("editor.workspace.edit"), |ui| {
                        if modern { ui.set_style(ctx.style()); }
                        if ui
                            .add_enabled(
                                !self.undo.is_empty() || self.pending_history.is_some(),
                                egui::Button::new(self.history_label(false))
                                    .shortcut_text(shortcut(egui::Modifiers::COMMAND, egui::Key::Z)),
                            )
                            .clicked()
                        {
                            self.undo();
                            ui.close();
                        }
                        if ui
                            .add_enabled(!self.redo.is_empty(), egui::Button::new(self.history_label(true))
                                .shortcut_text(shortcut(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Z)))
                            .clicked()
                        {
                            self.redo();
                            ui.close();
                        }
                        if ui.add_enabled(matches!(self.center, Center::Node | Center::Chapter) && !self.is_vanilla_patch(), egui::Button::new(tr("复制"))).clicked() {
                            self.copy_to_system(ctx);
                            ui.close();
                        }
                        if ui.add_enabled(matches!(self.center, Center::Node | Center::Chapter) && !self.is_vanilla_patch(), egui::Button::new(tr("粘贴"))).clicked() {
                            self.request_system_paste(ctx);
                            ui.close();
                        }
                        let editable = matches!(self.center, Center::Node | Center::Chapter) && !self.is_vanilla_patch();
                        if editable { ui.menu_button(crate::i18n::key("writing.tools"), |ui| self.writing_actions(ui)); }
                        if ui.add_enabled(editable, egui::Button::new(crate::i18n::key("editor.shortcuts.duplicate"))
                            .shortcut_text(shortcut(egui::Modifiers::COMMAND,egui::Key::D))).clicked() {
                            self.duplicate_steps(); ui.close();
                        }
                        if ui.add_enabled(editable, egui::Button::new(crate::i18n::key("editor.shortcuts.find"))
                            .shortcut_text(shortcut(egui::Modifiers::COMMAND,egui::Key::F))).clicked() {
                            self.open_step_search(ctx); ui.close();
                        }
                        if ui.button(tr("多语言")).clicked() {
                            self.open_center(Center::Localization);
                            ui.close();
                        }
                        ui.separator();
                        ui.menu_button(tr("高级"), |ui| {
                            if ui.button(tr("修改步骤标识…")).clicked()
                                && self.apply_pending_drafts()
                            {
                                if let Some(id) =
                                    self.story()["nodes"][self.selected]["id"].as_str()
                                {
                                    self.rename_dialog = Some(RenameDialog {
                                        target: RenameTarget::Node {
                                            story: self.current.clone(),
                                            node: id.to_owned(),
                                        },
                                        value: id.to_owned(),
                                        error: None,
                                        focus_name: true,
                                    });
                                }
                                ui.close();
                            }
                            if ui.button(tr("修改章节标识…")).clicked()
                                && self.apply_pending_drafts()
                            {
                                self.rename_dialog = Some(RenameDialog {
                                    target: RenameTarget::Chapter(self.current.clone()),
                                    value: self.current.clone(),
                                    error: None,
                                    focus_name: true,
                                });
                                ui.close();
                            }
                        });
                    });
                    story_tools_menu(ui, |ui| {
                        let editable = matches!(self.center, Center::Node | Center::Chapter) && !self.is_vanilla_patch();
                        if editable {
                            self.desk_menu(ui);
                        }
                        if ui.add_enabled(editable,egui::Button::new(crate::i18n::key("editor.shortcuts.add_dialogue"))
                            .shortcut_text(shortcut(egui::Modifiers::COMMAND,egui::Key::Enter))).clicked(){self.add_node("say");ui.close();}
                        if ui.add_enabled(editable,egui::Button::new(crate::i18n::key("usability.dialogue.button"))
                            .shortcut_text(shortcut(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,egui::Key::Enter))).clicked(){ui.close();self.open_dialogue_authoring(ctx);}
                        if ui.add_enabled(editable && self.view==View::Stage,egui::Button::new(crate::i18n::key("editor.shortcuts.preview"))
                            .shortcut_text("Space")).clicked(){self.toggle_preview();ui.close();}
                        if ui.button(crate::i18n::key("usability.search.button")).clicked(){ui.close();self.open_command_palette(ctx);}
                        if ui.add_enabled(cfg!(windows), egui::Button::new(crate::i18n::key("editor.play.current"))).clicked() {
                            self.play_current();
                            ui.close();
                        }
                        if ui.add_enabled(cfg!(windows), egui::Button::new(crate::i18n::key("editor.play.chapter_start"))).clicked() {
                            self.play_chapter_start();
                            ui.close();
                        }
                        if ui.add_enabled(self.test_event_id().is_some(), egui::Button::new(crate::i18n::key("usability.testing.event")))
                            .on_hover_text(crate::i18n::key("usability.testing.event_hint")).clicked() {
                            self.open_event_test(ctx);
                            ui.close();
                        }
                        ui.separator();
                        for (page, label) in [
                            "全局查找",
                            "变量管理",
                            "条件检查",
                            "路径模拟",
                            "跨章节复制",
                            "离线测试",
                        ]
                        .iter()
                        .enumerate()
                        {
                            if ui.button(tr(label)).clicked() {
                                if page == 0 { self.open_global_search(ctx); }
                                else if self.open_center(Center::Advanced) { self.advanced.page = page; }
                                ui.close();
                            }
                        }
                        ui.separator();
                        if ui.button(tr("批量修改与模板")).clicked() {
                            self.open_tool_page(ToolPage::Editing);
                            ui.close();
                        }
                        if ui.button(tr("迁移与诊断")).clicked() {
                            self.open_tool_page(ToolPage::Maintenance);
                            ui.close();
                        }
                        if ui.button(tr("导出诊断报告…")).clicked() {
                            ui.close();
                            self.diagnostic();
                        }
                        if ui.button(tr("检查项目")).clicked() {
                            self.navigate(Section::Story);
                            self.compile();
                            self.view = View::Checks;
                            ui.close();
                        }
                        if ui.button(tr("统计")).clicked() {
                            self.navigate(Section::Story);
                            self.view = View::Statistics;
                            ui.close();
                        }
                    });
                    self.developer_menu(ui);
                    ui.menu_button(crate::i18n::key("menu.help_item"), |ui| {
                        if modern { ui.set_style(ctx.style()); }
                        if ui
                            .add(egui::Button::new(crate::i18n::key("help.guide_tab")).shortcut_text("F1"))
                            .clicked()
                        {
                            ui.close();
                            self.tools_panel.open_help();
                        }
                        self.log_panel.button(ui);
                        if ui.button(crate::i18n::key("feedback.title")).clicked() {
                            ui.close();
                            self.open_feedback(None);
                        }
                    });
                    // horizontal_wrapped reports the full next line as available_width().
                    // Only the remainder of this row can host a right-aligned group.
                    let room = ui.available_rect_before_wrap().width();
                    let dropdown = room < 585.;
                    let group_export = room < 335.;
                    let group_play = room < 225.;
                    if room < 96. { ui.end_row(); }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut more_actions = |ui: &mut egui::Ui| {
                            if dropdown && modern { ui.set_style(ctx.style()); }
                            if group_play && ui.add_enabled(cfg!(windows), egui::Button::new(crate::i18n::key("usability.testing.story"))).clicked() {
                                self.play_current();
                                ui.close();
                            }
                            if group_export && ui.button(crate::i18n::key("usability.export.title")).clicked() {
                                self.request_export(ctx);
                                ui.close();
                            }
                            if ui.add_enabled(cfg!(windows), egui::Button::new(crate::i18n::key("video.title")))
                                .on_hover_text(crate::i18n::key("video.hint")).clicked() {
                                self.open_video_export();
                                if dropdown { ui.close(); }
                            }
                            if ui.add_enabled(cfg!(windows), egui::Button::new(crate::i18n::key("movie.title")))
                                .on_hover_text(crate::i18n::key("movie.sidecar")).clicked() {
                                self.open_movie(ctx);
                                if dropdown { ui.close(); }
                            }
                            if ui.add_enabled(self.test_event_id().is_some(), egui::Button::new(crate::i18n::key("usability.testing.event")))
                                .on_hover_text(crate::i18n::key("usability.testing.event_hint")).clicked() {
                                self.open_event_test(ctx);
                                if dropdown { ui.close(); }
                            }
                        };
                        if dropdown {
                            ui.menu_button(crate::i18n::key("dev.more"), more_actions);
                        } else {
                            more_actions(ui);
                        }
                        if !group_play && ui
                            .add_enabled(
                                cfg!(windows),
                                if modern {
                                    let label = crate::i18n::key("usability.testing.story");
                                    studio::primary_button(ctx, label)
                                } else {
                                    egui::Button::new(crate::i18n::key("usability.testing.story"))
                                },
                            )
                            .on_hover_text(crate::i18n::key("editor.play.hint"))
                            .clicked()
                        {
                            self.play_current();
                        }
                        if !group_export
                            && ui
                                .add(
                                    egui::Button::new(crate::i18n::key("usability.export.title"))
                                        .fill(if modern {
                                            ui.visuals().text_color().gamma_multiply(0.12)
                                        } else {
                                            ui.visuals().selection.bg_fill
                                        }),
                                )
                                .clicked()
                        {
                            self.request_export(ctx);
                        }
                        studio::holiday_lights(ui);
                    });
                });
            });
    }
    pub(super) fn section_tabs(&mut self, ui: &mut egui::Ui) {
        for (section, label, icon) in [
            (Section::Story, "剧情编辑", "edit"),
            (Section::Materials, "素材管理", "image"),
            (Section::Game, "游戏与 MOD", "game"),
            (Section::Release, "发布", "upload"),
        ] {
            if shell::studio::tab(ui, tr(label), icon, self.section() == section, true).clicked() {
                self.navigate(section);
            }
        }
        self.search_control(ui);
    }
    pub(super) fn section_toolbar(&mut self, ctx: &egui::Context) {
        if self.managed_tab && shell::studio::combined(ctx) {
            if super::quick_tools::has_shortcuts(ctx) {
                egui::TopBottomPanel::top("workspace-sections")
                    .frame(surface(ctx, false))
                    .show(ctx, |ui| self.quick_shortcuts(ui));
            }
            return
        }
        egui::TopBottomPanel::top("workspace-sections")
            .frame(surface(ctx, false))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let tab_width =
                        ((ui.available_width() - 36. - 4. * ui.spacing().item_spacing.x) / 4.)
                            .clamp(65., 112.);
                    for (section, label) in [
                        (Section::Story, "剧情编辑"),
                        (Section::Materials, "素材管理"),
                        (Section::Game, "游戏与 MOD"),
                        (Section::Release, "发布"),
                    ] {
                        if ui
                            .add_sized(
                                [tab_width, 30.0],
                                egui::Button::selectable(self.section() == section, tr(label)),
                            )
                            .clicked()
                        {
                            self.navigate(section);
                        }
                    }
                    self.search_control(ui);
                });
                self.quick_shortcuts(ui);
            });
    }
    pub(super) fn section(&self) -> Section {
        match self.center {
            Center::Assets => Section::Materials,
            Center::Tools => match self.tools_panel.page {
                ToolPage::Previews | ToolPage::Library => Section::Materials,
                ToolPage::Game => Section::Game,
                ToolPage::Release => Section::Release,
                _ => Section::Story,
            },
            _ => Section::Story,
        }
    }
    pub(super) fn go_to_problem(
        &mut self,
        ctx: &egui::Context,
        destination: crate::error_location::Destination,
    ) {
        use crate::error_location::Destination;
        if destination == Destination::Current {
            ctx.data_mut(|data| data.remove::<String>(egui::Id::new("problem-field")));
            return;
        }
        if matches!(&destination, Destination::Asset(path) if self.center == Center::Assets && self.asset_selection == *path)
        {
            return;
        }
        if !self.apply_pending_drafts() {
            return;
        }
        self.leave_desk();
        self.flush();
        self.auto = false;
        self.audio.stop();
        match destination {
            Destination::Story(id, node) => {
                if let Some(story) = self.project.stories.get_mut(&id) {
                    if let Some(index) = node.and_then(|node| {
                        story["nodes"]
                            .as_array()?
                            .iter()
                            .position(|n| n["id"] == node)
                    }) {
                        self.selected = index;
                        self.center = Center::Node;
                        self.view = View::Stage;
                        authoring::expand_for_node(story, index);
                    } else {
                        self.center = Center::Chapter;
                    }
                    self.current = id;
                    self.multiselect.clear();
                    self.search.clear();
                    self.needs_compile = true;
                }
            }
            Destination::Manifest => {
                self.center = Center::Manifest;
                ctx.data_mut(|data| {
                    data.insert_temp(egui::Id::new("reveal-manifest-fields"), true)
                });
            }
            Destination::Asset(path) => {
                self.development_panel.open = false;
                self.center = Center::Assets;
                self.asset_selection = path;
            }
            Destination::Assets => {
                self.development_panel.open = false;
                self.center = Center::Assets;
            }
            Destination::Events => self.center = Center::Events,
            Destination::Game => {
                self.center = Center::Tools;
                self.tools_panel.page = ToolPage::Game;
            }
            Destination::PreviewLibrary => {
                self.center = Center::Tools;
                self.tools_panel.page = ToolPage::Previews;
            }
            Destination::ExistingPreviewLibrary => self.choose_preview_library(),
            Destination::Settings => self.settings_open = true,
            Destination::Open => {
                if let Some(path) = self
                    .project_dialog()
                    .add_filter("作品、剧情或脚本", &["json", "lua", "lommod"])
                    .pick_file()
                {
                    self.request(Pending::Open(path), ctx);
                }
            }
            Destination::Current => {}
        }
    }
    pub(super) fn open_tool_page(&mut self, page: ToolPage) {
        if self.open_center(Center::Tools) {
            self.tools_panel.page = page;
        }
    }
    pub(super) fn open_center(&mut self, center: Center) -> bool {
        if !self.apply_pending_drafts() {
            return false;
        }
        self.leave_desk();
        self.flush();
        self.center = center;
        if matches!(
            center,
            Center::Events | Center::Tasks | Center::Manifest | Center::Initial
        ) {
            self.auto = false;
            self.audio.stop();
        }
        true
    }
    pub(super) fn navigate(&mut self, section: Section) {
        if self.section() == section && section != Section::Story {
            return;
        }
        if !self.apply_pending_drafts() {
            return;
        }
        self.leave_desk();
        self.flush();
        self.preview.cancel_layout_drag();
        crate::editor_log::operation!("navigate",section=match section {
            Section::Story=>"story",Section::Materials=>"materials",Section::Game=>"game",Section::Release=>"release"
        });
        match section {
            Section::Story => self.center = Center::Node,
            Section::Materials => self.center = Center::Assets,
            Section::Game => self.open_tool_page(ToolPage::Game),
            Section::Release => self.open_tool_page(ToolPage::Release),
        }
    }
    pub(super) fn story_panels_visible(&self) -> bool {
        self.section() == Section::Story
            && !(self.center == Center::Tools && self.tools_panel.page == ToolPage::Maintenance)
    }
    pub(super) fn material_navigation(&mut self, ui: &mut egui::Ui) {
        let mut target = if self.center == Center::Assets {
            usize::from(self.development_panel.open)
        } else if self.tools_panel.page == ToolPage::Previews {
            2
        } else {
            3
        };
        if super::developer::chrome::tabs(
            ui,
            &mut target,
            &[
                (0, tr("作品素材")),
                (1, crate::i18n::key("development.title")),
                (2, tr("游戏预览素材")),
                (3, tr("共享内容库")),
            ],
        ) {
            match target {
                0 | 1 if self.apply_pending_drafts() => {
                    self.development_panel.open = target == 1;
                    self.center = Center::Assets;
                }
                2 => self.open_tool_page(ToolPage::Previews),
                3 => self.open_tool_page(ToolPage::Library),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod shortcut_tests {
    use super::shortcut_events;
    use eframe::egui::{self, Event, InputState, Key, Modifiers};

    fn comma(pressed: bool, modifiers: Modifiers) -> Event {
        Event::Key {
            key: Key::Comma,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn idle_frames_ignore_text_and_pointer_but_keep_native_clipboard_and_command_keys() {
        let mut input = InputState::default();
        let mut down = false;
        assert_eq!(shortcut_events(&input, &mut down), (false, false));
        input.focused = true;
        input.events = vec![
            Event::PointerMoved(egui::Pos2::ZERO),
            Event::Text("，".into()),
            Event::Ime(egui::ImeEvent::Preedit("拼".into())),
            comma(false, Modifiers::NONE),
        ];
        assert_eq!(shortcut_events(&input, &mut down), (false, false));
        for event in [
            Event::Copy,
            Event::Paste("正文".into()),
            comma(true, Modifiers::COMMAND | Modifiers::MAC_CMD),
        ] {
            input.events.push(event);
            assert_eq!(shortcut_events(&input, &mut down), (true, false));
            assert_eq!(input.events.len(), 5);
            input.events.truncate(4);
        }
    }

    #[test]
    fn settings_tracks_the_whole_event_batch_and_resets_on_idle_focus_loss() {
        let mut input = InputState::default();
        let mut down = false;
        let command = Modifiers::CTRL | Modifiers::COMMAND;
        input.focused = true;
        input.events = vec![Event::Copy, comma(true, command)];
        assert_eq!(shortcut_events(&input, &mut down), (true, false));
        assert_eq!(down, cfg!(windows));
        input.events = vec![comma(false, command)];
        assert_eq!(shortcut_events(&input, &mut down), (false, false));
        assert!(!down);
        input.events = vec![comma(true, command)];
        assert_eq!(shortcut_events(&input, &mut down), (true, false));
        input.events.clear();
        input.focused = false;
        assert_eq!(shortcut_events(&input, &mut down), (false, false));
        assert!(!down);
        input.focused = true;
        input.events = vec![comma(false, command)];
        assert_eq!(shortcut_events(&input, &mut down), (false, cfg!(windows)));
    }
}
