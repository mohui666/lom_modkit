//! Preview transport, game playtest and the preview panel.
use super::*;

impl App {
    pub(super) fn toggle_preview(&mut self) {
        if !self.auto {
            self.compact_preview = true;
        }
        self.sync_preview_selection();
        if self.auto {
            self.preview_elapsed = Some(self.last_step.elapsed().as_secs_f64());
            self.auto = false;
            self.preview_audio.pause();
            self.preview_buffering = None;
            self.preview_waiting_branch = false;
        } else {
            self.last_step =
                Instant::now() - Duration::from_secs_f64(self.preview_elapsed.unwrap_or(0.0));
            self.preview_elapsed = Some(0.0);
            self.auto = true;
        }
    }
    pub(super) fn test_event_id(&self) -> Option<String> {
        let events: Vec<_> = self.project.scenario.as_ref()?["events"]
            .as_array()?
            .iter()
            .filter(|event| event["trigger"] != "start")
            .collect();
        let selected = (self.center == Center::Events)
            .then_some(self.scenario_selection.event.as_deref())
            .flatten();
        events
            .iter()
            .find(|event| event["id"].as_str() == selected)
            .or_else(|| events.iter().find(|event| event["script"] == self.current))
            .or_else(|| events.first())?["id"]
            .as_str()
            .map(str::to_owned)
    }
    pub(super) fn open_event_test(&mut self, ctx: &egui::Context) {
        if let Some(event) = self.test_event_id() {
            if !self.open_center(Center::Events) {
                return;
            }
            self.scenario_selection.event = Some(event.clone());
            crate::scenario_test::reveal(ctx, &self.project, &event);
        }
    }
    pub(super) fn play_current(&mut self) {
        self.play(false);
    }
    pub(super) fn play_chapter_start(&mut self) {
        self.play(true);
    }
    pub(super) fn play(&mut self, from_start: bool) {
        self.play_mode(from_start, crate::playtest::Mode::Normal);
    }
    pub(super) fn play_mode(&mut self, from_start: bool, mode: crate::playtest::Mode) {
        crate::editor_log::operation!("F5.request", from_start = from_start);
        if !self.dev_ready_to_write() || !self.apply_pending_drafts() {
            return;
        }
        if cfg!(windows) && !self.tools_panel.ready_to_play() {
            self.tools_panel.refresh_installation();
            if !self.tools_panel.ready_to_play() {
                self.open_tool_page(ToolPage::Game);
                self.status = tr("请先完成游戏配置，再返回剧情试玩。");
                return;
            }
        }
        self.stop_preview();
        self.audio.stop();
        self.flush();
        let node = self.playtest_node(from_start);
        crate::editor_log::operation!(
            "F5.start",
            chapter = crate::editor_log::alias(&self.current),
            node = crate::editor_log::alias(&node)
        );
        let debug = match self.debug_launch() {
            Ok(debug) => debug,
            Err(error) => {
                self.error = Some(crate::error_ui::capture(error));
                self.open_dev_debugger();
                return;
            }
        };
        let request = debug.as_ref().map(|d| d.request.clone());
        let materialize = self.project_snapshot();
        if let Some(observer) = self.tools_panel.play_from_current(
            materialize,
            &self.current,
            &node,
            mode.clone(),
            debug,
        ) {
            self.debug_dispatched(request);
            self.review.begin(
                &self.project,
                &self.last,
                self.document_revision,
                mode,
                observer,
            );
        }
    }
    // Capture the same immutable revision used by the review log. Rebuilding
    // the chapter JSON belongs on the playtest worker, after control returns.
    pub(super) fn project_snapshot(&mut self) -> impl FnOnce() -> Project + Send + 'static {
        self.track();
        let snapshot = self.last.clone();
        let metadata = background_save::ProjectMetadata::capture(&self.project);
        move || background_save::project_from_snapshot(&snapshot, metadata)
    }

    pub(super) fn playtest_node(&self, from_start: bool) -> String {
        if from_start {
            if let Some(entry) = self.debug_lab.launch_entry(&self.current) {
                return entry.to_owned();
            }
        }
        let story = self.story();
        (if from_start {
            &story["start"]
        } else {
            &story["nodes"][self.selected]["id"]
        })
        .as_str()
        .unwrap_or("")
        .to_owned()
    }
    pub(super) fn check_before_run_or_export(&mut self) -> bool {
        self.refresh_full_problems();
        if self.error_issues.is_empty() {
            let game = self.tools_panel.game_directory();
            if game.join("Mortal.exe").is_file() {
                if let Err(error) =
                    lom_core::game_tools::matching_installed_mod(&game, &self.project.manifest)
                {
                    self.error = Some(crate::error_ui::capture(error));
                    self.open_center(Center::Manifest);
                    return false;
                }
            }
            return true;
        }
        self.problems_open = true;
        self.status = crate::i18n::message(
            "editor.error.issue_count",
            &[("count", self.error_issues.len().to_string())],
        );
        false
    }
    pub(super) fn open_initial_setup(&mut self) {
        if self.is_vanilla_patch() {
            return;
        }
        if !self.open_center(Center::Initial) {
            return;
        }
        if let Some(config) = &self.project.scenario {
            if let Some(script) = config["events"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|event| event["id"] == config["entry_event"])
                .and_then(|event| event["script"].as_str())
                .filter(|id| self.project.stories.contains_key(*id))
            {
                self.current = script.to_owned();
            }
        }
        self.selected = 0;
        self.multiselect.clear();
    }
    pub(super) fn sync_preview_selection(&mut self) {
        let location = (self.current.clone(), self.selected);
        if self.preview_location != location {
            if self.preview_location.0 != self.current {
                if !self.preview_location.0.is_empty() {
                    self.preview.reset_routes();
                    self.route_picker_open = false;
                }
                self.invalidate_document();
            }
            self.preview_audio.stop();
            self.preview_buffering = None;
            self.preview_location = location;
            self.auto = false;
            self.preview_waiting_branch = false;
            self.preview_elapsed = None;
            self.last_step = Instant::now();
        }
    }
    pub(super) fn advance_preview(&mut self) {
        if self.auto
            && !self.preview_waiting_branch
            && self.last_step.elapsed().as_secs_f64()
                >= self.preview_pace.duration(self.trial_line.as_ref().unwrap_or(&self.story()["nodes"][self.selected]))
            && !(self.preview_pace != preview::dialogue::Pace::Editor
                && self.preview_sound && self.preview_audio.waiting_for_voice())
        {
            let story = self
                .project
                .stories
                .get(&self.current)
                .unwrap_or(&Value::Null);
            let node = &story["nodes"][self.selected];
            let branching = [
                "choice",
                "branch",
                "dice",
                "combat",
                "battle",
                "battle_result",
                "stat_check",
                "affinity_check",
                "item_check",
                "talent_check",
                "flag_check",
                "activity",
                "quest_check",
                "persistent_check",
                "custom_flag_check",
                "native_branch",
            ];
            if branching.contains(&node["type"].as_str().unwrap_or("")) {
                let id = node["id"].as_str().unwrap_or("");
                if let Some(next) = self.preview.sync_routes(story, self.document_revision)
                    .playback_exit(id).map(str::to_owned)
                {
                    self.follow_preview_target(&next);
                    return;
                }
                if node["type"] != "choice" {
                    let targets = lom_core::analysis::successors(story, self.selected);
                    if targets.len() == 1 && story["nodes"].as_array().is_some_and(|ns| ns.iter().any(|n| n["id"] == targets[0])) {
                        self.follow_preview_target(&targets[0]);
                        return;
                    }
                    self.route_picker_open = true;
                }
                self.preview_waiting_branch = true;
                self.preview_elapsed = Some(self.preview_pace.duration(node));
                self.status = "流程在条件或选项处分叉，等待选择后继续播放".into();
            } else {
                let targets = lom_core::analysis::successors(story, self.selected);
                if targets.len() == 1 {
                    if let Some(index) = story["nodes"]
                        .as_array()
                        .and_then(|nodes| nodes.iter().position(|n| n["id"] == targets[0]))
                    {
                        self.preview.prefer_incoming(story,self.document_revision,node["id"].as_str().unwrap_or(""),&targets[0]);
                        self.selected = index;
                        self.preview_location = (self.current.clone(), index);
                        self.preview_elapsed = Some(0.0);
                    } else {
                        self.auto = false;
                        self.preview_audio.finish();
                        self.preview_elapsed = Some(self.preview_pace.duration(node));
                    }
                } else {
                    self.auto = false;
                    self.preview_audio.finish();
                    self.preview_elapsed = Some(self.preview_pace.duration(node));
                }
            }
            self.last_step = Instant::now();
        }
    }
    pub(super) fn follow_preview_target(&mut self, target: &str) {
        let story = self.story();
        if let Some(index) = story["nodes"].as_array().and_then(|nodes| {
            nodes
                .iter()
                .position(|node| node["id"].as_str() == Some(target))
        }) {
            let from=story["nodes"][self.selected]["id"].as_str().unwrap_or("").to_owned();
            self.preview.prefer_incoming(&self.project.stories[&self.current],self.document_revision,&from,target);
            // A choice is a playback transition, not manual editor navigation.
            // Preserve the user's play/pause state and start the target's clock.
            self.selected = index;
            self.preview_location = (self.current.clone(), index);
            self.preview_waiting_branch = false;
            self.preview_elapsed = self.auto.then_some(0.0);
            self.last_step = Instant::now();
            self.status.clear();
        }
    }
    pub(super) fn follow_scenario_link(&mut self, link: crate::scenario_panel::Navigate) {
        use crate::scenario_panel::Navigate;
        match link {
            Navigate::Story(id) => {
                if self.open_center(Center::Node) && self.project.stories.contains_key(&id) {
                    self.current = id;
                    self.selected = 0;
                    self.multiselect.clear();
                    self.needs_compile = true;
                }
            }
            Navigate::Event(id) => {
                if self.open_center(Center::Events) {
                    self.scenario_selection.event = Some(id);
                }
            }
            Navigate::Task(id) => {
                if self.open_center(Center::Tasks) {
                    self.scenario_selection.task = Some(id);
                }
            }
        }
    }
    pub(super) fn compact_view_switch(&mut self, ctx: &egui::Context) -> bool {
        let context = matches!(
            self.center,
            Center::Events | Center::Tasks | Center::Manifest
        );
        if self.center == Center::Node && self.is_vanilla_patch() && self.vanilla.route_open() {
            return false;
        }
        egui::TopBottomPanel::top("story-narrow-tabs")
            .frame(
                egui::Frame::NONE
                    .fill(ctx.style().visuals.window_fill)
                    .inner_margin(egui::Margin::symmetric(9, 2)),
            )
            .show(ctx, |ui| {
                if super::developer::chrome::tabs(
                    ui,
                    &mut self.compact_preview,
                    &[
                        (false, crate::i18n::key("dev.properties")),
                        (
                            true,
                            crate::i18n::key(if context {
                                "dev.context_tab"
                            } else {
                                "dev.preview_tab"
                            }),
                        ),
                    ],
                ) && !self.compact_preview
                {
                    self.preview.cancel_layout_drag();
                    if self.auto {
                        self.toggle_preview();
                    }
                }
            });
        self.compact_preview
    }
    pub(super) fn right(&mut self, ctx: &egui::Context) {
        let modern = shell::studio::active(ctx);
        // Do not let a temporary single-column view replace a saved split width.
        let single = self.compact_preview && ctx.content_rect().width() < 960.;
        let inspector = |usual: egui::SidePanel| {
            if single {
                egui::SidePanel::right("single-inspector")
                    .frame(surface(ctx, true))
                    .exact_width(ctx.available_rect().width().max(1.))
                    .resizable(false)
            } else {
                usual
            }
        };
        self.preview
            .prepare_images(&self.last.assets, self.screenshot.is_none());
        if self.center == Center::Node && self.is_vanilla_patch() {
            if self.vanilla.route_open() {
                return;
            }
            let story = self
                .project
                .stories
                .get(&self.current)
                .unwrap_or(&Value::Null);
            inspector(
                egui::SidePanel::right("vanilla-preview")
                    .frame(surface(ctx, true))
                    .default_width(340.0)
                    .resizable(true),
            )
            .show(ctx, |ui| {
                self.vanilla.preview(ui, story);
            });
            return;
        }
        if self.view != View::Stage {
            self.preview.cancel_layout_drag();
        }
        if matches!(
            self.center,
            Center::Events | Center::Tasks | Center::Manifest
        ) {
            self.preview.cancel_layout_drag();
            inspector(
                egui::SidePanel::right("scenario_context")
                    .frame(surface(ctx, true))
                    .default_width(300.0)
                    .min_width(280.0)
                    .max_width((ctx.available_rect().width() - 350.0).max(280.0))
                    .resizable(true),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if self.center == Center::Manifest {
                        ui.heading(crate::i18n::key("editor.workspace.overview"));
                        ui.label(crate::i18n::key(
                            if self.project.manifest["play_mode"] == "addon" {
                                "workspace.mode.addon_hint"
                            } else {
                                "workspace.mode.free_hint"
                            },
                        ));
                        ui.add_space(12.0);
                        ui.label(crate::i18n::message(
                            "editor.workspace.story_count",
                            &[("count", self.project.stories.len().to_string())],
                        ));
                        if let Some(c) = &self.project.scenario {
                            ui.label(crate::i18n::message(
                                "workspace.overview.counts",
                                &[
                                    (
                                        "events",
                                        c["events"].as_array().map_or(0, Vec::len).to_string(),
                                    ),
                                    (
                                        "tasks",
                                        c["tasks"].as_array().map_or(0, Vec::len).to_string(),
                                    ),
                                ],
                            ));
                        }
                    } else {
                        if let Some(link) = crate::scenario_panel::context(
                            ui,
                            &self.project,
                            self.center == Center::Tasks,
                            &self.scenario_selection,
                        ) {
                            self.follow_scenario_link(link);
                        }
                        if self.center == Center::Events {
                            self.review
                                .latest_checks(ui, self.scenario_selection.event.as_deref());
                            if let Some(spec) = crate::scenario_test::show(
                                ui,
                                &self.project,
                                self.scenario_selection.event.as_deref(),
                                &self.catalog,
                            ) {
                                if self.apply_pending_drafts() && self.check_before_run_or_export()
                                {
                                    self.tools_panel.refresh_installation();
                                    if self.tools_panel.ready_to_play() {
                                        match crate::scenario_test::prepare_request(
                                            &self.project,
                                            &spec,
                                        ) {
                                            Ok(prepared) => {
                                                let mode = if prepared.source_script.is_some() {
                                                    crate::playtest::Mode::Predecessor
                                                } else {
                                                    crate::playtest::Mode::Event
                                                };
                                                self.track();
                                                let debug = match self.debug_launch() {
                                                    Ok(debug) => debug,
                                                    Err(error) => {
                                                        self.error =
                                                            Some(crate::error_ui::capture(error));
                                                        self.open_dev_debugger();
                                                        return;
                                                    }
                                                };
                                                let request =
                                                    debug.as_ref().map(|d| d.request.clone());
                                                if let Some(observer) =
                                                    self.tools_panel.play_event(prepared, debug)
                                                {
                                                    self.debug_dispatched(request);
                                                    self.review.begin(
                                                        &self.project,
                                                        &self.last,
                                                        self.document_revision,
                                                        mode,
                                                        observer,
                                                    );
                                                }
                                            }
                                            Err(error) => {
                                                self.error = Some(crate::error_ui::capture(error))
                                            }
                                        }
                                    } else {
                                        self.open_tool_page(ToolPage::Game);
                                    }
                                }
                            }
                        }
                    }
                });
            });
            return;
        }
        self.sync_preview_selection();
        let mut toggle = false;
        let mut stop = false;
        let mut check = false;
        let mut target = None;
        let mut route_anchor = None;
        let mut lua_export = None;
        let panel = inspector(
            egui::SidePanel::right("preview")
                .frame(surface(ctx, true))
                .show_separator_line(true)
                .default_width(self.usability.widths[1])
                .min_width(320.0)
                .max_width((ctx.available_rect().width() - 300.0).max(320.0))
                .resizable(true),
        )
        .show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (view, key) in [
                    (View::Stage, "tab.preview"),
                    (View::Portraits, "portrait.preview"),
                    (View::Graph, "tab.flow"),
                    (View::Lua, "tab.compile"),
                ] {
                    let selected =
                        self.view == view || (view == View::Lua && self.view == View::Checks);
                    let response = if modern {
                        let glyph = match view {
                            View::Stage => "monitor",
                            View::Portraits => "portrait",
                            View::Graph => "graph",
                            _ => "code",
                        };
                        shell::studio::tab(
                            ui,
                            crate::i18n::key(key),
                            glyph,
                            selected,
                            ui.max_rect().width() >= 454.,
                        )
                    } else {
                        ui.add(
                            egui::Button::selectable(selected, crate::i18n::key(key))
                                .frame(selected),
                        )
                    };
                    if response.clicked() {
                        self.needs_compile |= view == View::Lua && !selected;
                        self.preview.cancel_layout_drag();
                        self.view = view;
                    }
                }
            });
            ui.separator();
            // The developer dock and a manually resized sidebar can leave a very
            // short stage. Keep transport visible and move infrequent settings
            // into a popup instead of painting the preview over those controls.
            let compact = ui.available_height() < 500. || ui.available_width() < 420.;
            let stage = self.view == View::Stage;
            let resolution =
                |ui: &mut egui::Ui, preview: &mut Preview, failure: &mut Option<String>| {
                    let mut size = preview.read_size;
                    let read_size = stage.then_some(&mut size);
                    if let Some(resolution) =
                        preview::resolution::controls(ui, preview.resolution, read_size)
                    {
                        match preview::resolution::save(
                            &user_root().join("rust/preferences.json"),
                            resolution,
                        ) {
                            Ok(()) => {
                                preview.cancel_layout_drag();
                                preview.resolution = resolution;
                            }
                            Err(error) => *failure = Some(crate::error_ui::capture(error)),
                        }
                    }
                    if stage && size != preview.read_size {
                        match preview::resolution::save_setting(
                            &user_root().join("rust/preferences.json"),
                            "preview_read_size",
                            json!(size),
                        ) {
                            Ok(()) => preview.read_size = size,
                            Err(error) => *failure = Some(crate::error_ui::capture(error)),
                        }
                    }
                };
            if self.view == View::Portraits {
                if compact {
                    egui::Popup::menu(&ui.button(crate::i18n::key("dev.display_options")))
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                        .show(|ui| {
                            ui.set_width(400.);
                            resolution(ui, &mut self.preview, &mut self.error);
                        });
                } else {
                    resolution(ui, &mut self.preview, &mut self.error);
                }
                ui.separator();
            }
            let story = self
                .project
                .stories
                .get(&self.current)
                .unwrap_or(&Value::Null);
            let preview_story = crate::forms::preview_story(ctx, story);
            let trusted = matches!(preview_story, std::borrow::Cow::Borrowed(_));
            match self.view {
                View::Stage => {
                    let routes = self.preview.sync_routes(story, self.document_revision);
                    let has_forks = routes.has_forks();
                    let count = routes.choices().len();
                    let mut reset_route = false;
                    let mut route_button = |ui: &mut egui::Ui| {
                        if has_forks {
                            let button =
                                ui.selectable_label(self.route_picker_open, tr("预览路线"));
                            route_anchor = Some(button.rect);
                            if button.clicked() {
                                self.route_picker_open = !self.route_picker_open;
                            }
                            if count == 0 {
                                ui.weak(tr("自动选线"));
                            } else {
                                ui.label(format!("{} {count}", tr("已选分支")));
                                if !self.route_picker_open
                                    && ui.small_button(tr("恢复自动")).clicked()
                                {
                                    reset_route = true;
                                }
                            }
                        }
                    };
                    let mut playback =
                        |ui: &mut egui::Ui,
                         audio: &mut crate::preview_audio::Timeline,
                         pace: &mut preview::dialogue::Pace| {
                            let mut timeline_sound_control = |ui: &mut egui::Ui| {
                                if ui
                                    .add_enabled(
                                        cfg!(windows),
                                        egui::Checkbox::new(
                                            &mut self.preview_sound,
                                            crate::i18n::key("editor.audio.timeline_sound"),
                                        ),
                                    )
                                    .on_hover_text(crate::i18n::key("editor.audio.timeline_hint"))
                                    .changed()
                                    && !self.preview_sound
                                {
                                    audio.stop();
                                    self.preview_buffering = None;
                                }
                            };
                            ui.horizontal_wrapped(|ui| {
                                if !compact && modern && *pace == preview::dialogue::Pace::Editor {
                                    ui.add_space(((ui.available_width() - 276.) / 2.).max(0.));
                                }
                                timeline_sound_control(ui);
                                ui.separator();
                                pace.controls(ui);
                                ui.label(egui::RichText::new("ⓘ").small())
                                    .on_hover_text(crate::i18n::key("timing.note"));
                            });
                        };
                    let mut inspection = None;
                    let mut settings = |ui: &mut egui::Ui| {
                        resolution(ui, &mut self.preview, &mut self.error);
                        if compact {
                            playback(ui, &mut self.preview_audio, &mut self.preview_pace);
                        }
                        ui.separator();
                        inspection = if trusted {
                            self.preview.stage_inspector_versioned(
                                ui,
                                &self.project,
                                &preview_story,
                                self.selected,
                                self.document_revision,
                            )
                        } else {
                            self.preview.stage_inspector(
                                ui,
                                &self.project,
                                &preview_story,
                                self.selected,
                            )
                        };
                    };
                    if compact {
                        ui.spacing_mut().item_spacing.y = 4.;
                        ui.horizontal_wrapped(|ui| {
                            egui::Popup::menu(&ui.button(crate::i18n::key("dev.display_options")))
                                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                                .show(|ui| {
                                    ui.set_width(405.);
                                    settings(ui);
                                });
                            route_button(ui);
                        });
                    } else {
                        if has_forks {
                            ui.horizontal_wrapped(&mut route_button);
                        }
                        settings(ui);
                    }
                    if reset_route {
                        self.preview
                            .choose_route(story, self.document_revision, "", None);
                    }
                    if let Some((index, action)) = inspection {
                        self.selected = index;
                        self.multiselect.clear();
                        self.center = Center::Node;
                        if let Some(action) = action {
                            crate::forms::reveal_parallel_action(
                                ctx,
                                story["nodes"][index]["id"].as_str().unwrap_or(""),
                                action,
                            );
                        }
                    }
                    let controls_height = (ui.available_height() * 0.4).clamp(48., 192.);
                    egui::TopBottomPanel::bottom("stage-transport")
                        .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(0, 3)))
                        .show_inside(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("stage-playback-controls")
                                .auto_shrink([false, true])
                                .max_height(controls_height)
                                .min_scrolled_height(controls_height)
                                .show(ui, |ui| {
                                    if modern {
                                        let total = story["nodes"].as_array().map_or(0, Vec::len);
                                        if let Some(i) =
                                            shell::studio::progress(ui, self.selected, total)
                                        {
                                            self.selected = i;
                                        }
                                    }
                                    ui.horizontal_wrapped(|ui| {
                                        let controls = if modern { 368. } else { 350. };
                                        ui.add_space(
                                            ((ui.available_width() - controls) / 2.0).max(0.0),
                                        );
                                        if ui.button(crate::i18n::key("stage.home")).clicked() {
                                            self.selected = story["nodes"]
                                                .as_array()
                                                .and_then(|a| {
                                                    a.iter().position(|n| n["id"] == story["start"])
                                                })
                                                .unwrap_or(0);
                                        }
                                        if ui.button(crate::i18n::key("stage.prev")).clicked() {
                                            self.selected = self.selected.saturating_sub(1);
                                        }
                                        ui.label(format!(
                                            "{} / {}",
                                            self.selected + 1,
                                            story["nodes"].as_array().map(Vec::len).unwrap_or(0)
                                        ));
                                        if ui.button(crate::i18n::key("stage.next")).clicked() {
                                            self.selected = (self.selected + 1).min(
                                                story["nodes"]
                                                    .as_array()
                                                    .map(Vec::len)
                                                    .unwrap_or(1)
                                                    .saturating_sub(1),
                                            );
                                        }
                                        if ui
                                            .add(shell::studio::play_button(
                                                ctx,
                                                crate::i18n::key(if self.auto {
                                                    "stage.pause"
                                                } else {
                                                    "stage.play"
                                                }),
                                            ))
                                            .on_hover_text(crate::i18n::key(
                                                "editor.shortcuts.preview_hint",
                                            ))
                                            .clicked()
                                        {
                                            toggle = true;
                                        }
                                        if ui
                                            .button(crate::i18n::key("editor.audio.stop_preview"))
                                            .clicked()
                                        {
                                            stop = true;
                                        }
                                    });
                                    if !compact {
                                        playback(
                                            ui,
                                            &mut self.preview_audio,
                                            &mut self.preview_pace,
                                        );
                                    }
                                    let playing_node = &story["nodes"][self.selected];
                                    if self.preview_pace != preview::dialogue::Pace::Editor
                                        && playing_node["type"] == "say"
                                        && playing_node["auto_continue"] != true
                                    {
                                        ui.small(crate::i18n::message(
                                            "timing.wait",
                                            &[(
                                                "seconds",
                                                format!(
                                                    "{:.2}",
                                                    self.preview_pace.dwell(playing_node)
                                                ),
                                            )],
                                        ));
                                    }
                                    if self.preview_audio.buffering() {
                                        ui.horizontal(|ui| {
                                            ui.spinner();
                                            ui.label(crate::i18n::key(
                                                "editor.audio.timeline_preparing",
                                            ));
                                        });
                                    }
                                    if !self.preview_audio.warnings().is_empty() {
                                        ui.collapsing(
                                            crate::i18n::message(
                                                "editor.audio.timeline_errors",
                                                &[(
                                                    "count",
                                                    self.preview_audio.warnings().len().to_string(),
                                                )],
                                            ),
                                            |ui| {
                                                for warning in self.preview_audio.warnings() {
                                                    crate::error_ui::show(ui, warning);
                                                }
                                            },
                                        );
                                    }
                                    let node = &story["nodes"][self.selected];
                                    if node["type"] == "transition" {
                                        ui.label(
                                            RichText::new(tr("黑幕转场预览（节奏示意）")).small(),
                                        );
                                    } else if self.preview.state_versioned(
                                        story,
                                        node["id"].as_str().unwrap_or(""),
                                        self.document_revision,
                                    )["blackout"]["amount"]
                                        == 1.0
                                    {
                                        ui.label(
                                            RichText::new(tr(
                                                "黑幕遮挡中；播放到揭幕步骤后显示画面",
                                            ))
                                            .small(),
                                        );
                                    } else if node["type"] == "parallel" {
                                        ui.label(
                                            RichText::new(tr("预览人物移动与淡入淡出")).small(),
                                        );
                                    }
                                });
                        });
                    if reset_route {
                        self.preview_audio.stop();
                        self.preview_buffering = None;
                    }
                    let location = (self.current.clone(), self.selected);
                    if self.preview_location != location {
                        self.preview_audio.stop();
                        self.preview_buffering = None;
                        self.preview_location = location;
                        self.auto = false;
                        self.preview_waiting_branch = false;
                        self.preview_elapsed = None;
                        self.last_step = Instant::now();
                    }
                    if self.preview.layout_mode {
                        self.auto = false;
                        self.preview_waiting_branch = false;
                        self.preview_elapsed = None;
                    }
                    let elapsed = if self.auto && !self.preview_waiting_branch {
                        Some(self.last_step.elapsed().as_secs_f64())
                    } else {
                        self.preview_elapsed
                    };
                    self.preview.drop_rect = None;
                    // Exceptional notices, effect controls and manual layout can
                    // exceed the viewport. Confine them to the canvas area.
                    let viewport = ui.available_rect_before_wrap();
                    ui.set_clip_rect(ui.clip_rect().intersect(viewport));
                    egui::ScrollArea::vertical()
                        .id_salt("stage-canvas")
                        .auto_shrink([false, false])
                        .min_scrolled_height(1.)
                        .show(ui, |ui| {
                            ui.set_max_height(viewport.height().max(1.));
                            let next = if trusted {
                                self.preview.show_versioned(
                                    ui,
                                    &self.project,
                                    &preview_story,
                                    self.selected,
                                    elapsed,
                                    self.document_revision,
                                )
                            } else {
                                self.preview.show(
                                    ui,
                                    &self.project,
                                    &preview_story,
                                    self.selected,
                                    elapsed,
                                )
                            };
                            if let Some(rect) = self.preview.drop_rect.take() {
                                super::file_drop::zone(ui, rect, self.selected, true);
                            }
                            if let Some(next) = next {
                                target = Some(next);
                            }
                        });
                }
                View::Portraits => {
                    if trusted {
                        self.preview.show_portrait_versioned(
                            ui,
                            &self.project,
                            &preview_story,
                            self.selected,
                            self.document_revision,
                        );
                    } else {
                        self.preview.show_portrait(
                            ui,
                            &self.project,
                            &preview_story,
                            self.selected,
                        );
                    }
                }
                View::Graph => {
                    let coverage = self.review.graph(
                        ui,
                        &self.project,
                        &self.last,
                        &self.current,
                        self.document_revision,
                    );
                    if let Some(i) = preview::graph(
                        ui,
                        &self.project,
                        story,
                        self.selected,
                        self.graph_layout_revision,
                        coverage,
                        self.last
                            .stories
                            .get(&self.current)
                            .filter(|_| self.screenshot.is_none()),
                    ) {
                        self.selected = i;
                        self.multiselect.clear();
                        if let Some(story) = self.project.stories.get_mut(&self.current) {
                            authoring::expand_for_node(story, i);
                        }
                        self.center = Center::Node;
                    }
                }
                View::Lua | View::Checks => {
                    ui.horizontal(|ui| {
                        if ui.button(tr("检查项目")).clicked() {
                            check = true;
                        }
                        if ui.button(tr("复制 Lua")).clicked() {
                            match compile_with_assets(&self.project, story) {
                                Ok(lua) => ctx.copy_text(lua),
                                Err(error) => self.error = Some(crate::error_ui::capture(error)),
                            }
                        }
                        if ui.button(tr("导出 Lua…")).clicked() {
                            match compile_with_assets(&self.project, story) {
                                Ok(lua) => {
                                    lua_export = Some(lua);
                                }
                                Err(error) => self.error = Some(crate::error_ui::capture(error)),
                            }
                        }
                    });
                    if ui
                        .button(crate::i18n::message(
                            "usability.problems.title",
                            &[("count", self.diagnostics.len().to_string())],
                        ))
                        .clicked()
                    {
                        self.problems_open = true;
                    }
                    egui::ScrollArea::both().show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut self.lua)
                                .code_editor()
                                .interactive(false)
                                .desired_width(f32::INFINITY),
                        );
                    });
                }
                View::Statistics => {
                    let statistics = match &mut self.statistics {
                        Some((revision, statistics)) if *revision == self.document_revision => {
                            statistics
                        }
                        cached => {
                            &mut cached
                                .insert((
                                    self.document_revision,
                                    lom_core::analysis::project_statistics(&self.project.stories),
                                ))
                                .1
                        }
                    };
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        report(ui, statistics, 0);
                    });
                }
            }
        });
        if let Some(lua) = lua_export {
            if let Some(path) = self
                .export_dialog()
                .set_file_name(format!("{}.lua", self.current))
                .save_file()
            {
                if let Err(error) = lom_core::project::atomic_write(&path, lua.as_bytes()) {
                    self.error = Some(crate::error_ui::capture(error));
                }
            }
        }
        if toggle {
            self.toggle_preview();
        }
        if stop {
            self.stop_preview();
        }
        if check {
            self.compile();
        }
        if self.view == View::Stage && self.route_picker_open {
            if let Some(anchor) = route_anchor {
                self.preview_route_window(ctx, anchor);
            }
        }
        if let Some(target) = target {
            self.follow_preview_target(&target);
        }
        if let Some(edit) = self.preview.mood_edit.take() {
            self.auto = false;
            self.preview_waiting_branch = false;
            self.preview_elapsed = None;
            if let Some(story) = self.project.stories.get_mut(&self.current) {
                let node = &mut story["nodes"][self.selected];
                let mood = if let Some(action) = edit.action {
                    &mut node["actions"][action]
                } else {
                    node
                };
                mood["offset_x"] = json!(edit.x);
                mood["offset_y"] = json!(edit.y);
            }
        }
        if let Some(change) = self.preview.layout_edit.take() {
            let mut next = self.story().clone();
            match crate::preview_layout::apply_preview(
                &mut next,
                self.selected,
                &change,
                &mut self.preview,
                self.document_revision,
            ) {
                Ok(selected) => {
                    self.track();
                    self.flush();
                    self.project.stories.insert(self.current.clone(), next);
                    self.selected = selected;
                    self.multiselect.clear();
                    self.auto = false;
                    self.preview_elapsed = None;
                    self.track();
                    self.flush();
                    self.status = "已调整画面，可撤销".into();
                }
                Err(error) => self.error = Some(crate::error_ui::capture(error)),
            }
        }
        if toggle || stop {
            ctx.request_repaint();
        }
        if !single {
            self.remember_panel_width(ctx, 1, panel.response.rect.width());
        }
    }
}
