//! One entry for original-chapter events, anchored insertions and full editing.
use super::*;

impl App {
    pub(super) fn normalize_original_links(&mut self) {
        if !self.apply_pending_drafts() {
            return;
        }
        self.track();
        self.flush();
        let mut chapters = 0;
        let mut links = 0;
        for story in self.project.stories.values_mut() {
            let changed = lom_core::native_flow::normalize_linear_links(story);
            if changed != 0 {
                chapters += 1;
                links += changed;
            }
        }
        self.track();
        self.flush();
        self.status = if links == 0 {
            crate::i18n::key("vanilla.normalize_no_links")
        } else {
            crate::i18n::message(
                "vanilla.normalize_done",
                &[
                    ("chapters", chapters.to_string()),
                    ("links", links.to_string()),
                ],
            )
        };
    }

    pub(super) fn open_original_content(&mut self, ctx: &egui::Context) {
        if self.project.manifest["play_mode"] != "addon" {
            self.request(Pending::NewVanillaPatch, ctx);
            return;
        }
        if !self.apply_pending_drafts() {
            return;
        }
        self.flush();
        if self
            .project
            .stories
            .values()
            .any(|story| story["vanilla_import"]["schema"] == 2)
        {
            self.choose_original(false);
            return;
        }
        let existing = self
            .project
            .stories
            .iter()
            .filter(|(_, story)| story.get("vanilla_patch").is_some())
            .min_by_key(|(id, _)| **id != self.current)
            .and_then(|(_, story)| lom_core::vanilla_import::target(story))
            .unwrap_or("ch1_1")
            .to_owned();
        self.open_original_target(existing, false);
    }

    // An imported chapter is not a reusable patch. Keep the project open while
    // the catalog is still loading, and never infer the author's next target.
    pub(super) fn choose_original(&mut self, routes: bool) {
        crate::editor_log::operation!("original.picker", routes = routes);
        self.original_picker = Some((String::new(), routes));
    }

    pub(super) fn original_picker_ui(&mut self, ctx: &egui::Context) {
        let Some((mut search, routes)) = self.original_picker.take() else {
            return;
        };
        let mut choice = None;
        let game = self.tools_panel.game_directory();
        let imported: Vec<_> = self
            .project
            .stories
            .values()
            .filter_map(lom_core::vanilla_import::target)
            .map(str::to_owned)
            .collect();
        let response = egui::Modal::new(egui::Id::new("original-chapter-picker")).show(ctx, |ui| {
            ui.set_width(380.0_f32.min(ctx.content_rect().width() - 32.0).max(120.0));
            ui.heading(crate::i18n::key(if routes {
                "editor.workspace.routes"
            } else {
                "vanilla.content_title"
            }));
            choice = self
                .vanilla
                .pick_target(ui, game, &mut search, &imported, routes);
        });
        if let Some(target) = choice {
            self.open_original_target(target, routes);
        } else if !response.should_close() {
            self.original_picker = Some((search, routes));
        }
    }

    fn open_original_target(&mut self, target: String, routes: bool) {
        if !self.apply_pending_drafts() {
            return;
        }
        self.flush();
        let found = self
            .project
            .stories
            .iter()
            .find(|(_, s)| {
                lom_core::vanilla_import::target(s).is_some_and(|t| t.eq_ignore_ascii_case(&target))
            })
            .map(|(id, _)| id.clone());
        crate::editor_log::operation!(
            "original.select",
            target = crate::editor_log::alias(&target),
            existing = found.is_some(),
            routes = routes
        );
        if let Some(id) = found {
            self.current = id;
        } else {
            self.add_original_patch(target);
            if routes && self.is_vanilla_patch() {
                self.vanilla.open_routes();
            }
            return;
        }
        self.selected = 0;
        self.multiselect.clear();
        self.selection_anchor = None;
        self.search.clear();
        self.center = Center::Node;
        if self.is_vanilla_patch() {
            if routes {
                self.vanilla.open_routes();
            } else {
                self.vanilla.open_content();
            }
        } else {
            self.source_at(0);
        }
    }

    fn add_original_patch(&mut self, target: String) {
        let id = (1..)
            .map(|index| format!("patch{index}"))
            .find(|id| {
                !self
                    .project
                    .stories
                    .keys()
                    .any(|key| key.eq_ignore_ascii_case(id))
                    && !self.project.paths.values().any(|path| {
                        path.to_string_lossy()
                            .eq_ignore_ascii_case(&format!("{id}.json"))
                    })
            })
            .unwrap();
        match lom_core::vanilla_patch::new_story(&id, &target) {
            Ok(story) => {
                self.project.stories.insert(id.clone(), story);
                self.current = id;
                self.track();
                self.flush();
            }
            Err(error) => {
                self.error = Some(crate::error_ui::capture(error));
                return;
            }
        }
        self.selected = 0;
        self.multiselect.clear();
        self.selection_anchor = None;
        self.search.clear();
        self.center = Center::Node;
        self.vanilla.open_content();
    }

    pub(super) fn add_before_original_event(
        &mut self,
        target: &str,
        chapter: &str,
    ) -> anyhow::Result<()> {
        let source = self
            .project
            .stories
            .get(chapter)
            .context("选择的剧情章节已不存在")?;
        anyhow::ensure!(
            source.get("vanilla_patch").is_none() && source.get("vanilla_import").is_none(),
            "请选择本作品的普通剧情章节"
        );
        let mut config = self
            .project
            .scenario
            .clone()
            .context("请先创建原版附加剧情作品")?;
        let events = config["events"]
            .as_array_mut()
            .context("事件配置格式无效")?;
        let id = crate::scenario_panel::unique(events, "before_original");
        let mut event = crate::scenario_panel::new_event(&id, chapter);
        event["name"] = json!(crate::i18n::message(
            "vanilla.content_event_name",
            &[("target", target.to_owned())]
        ));
        event["trigger"] = json!("story_entry");
        event["target"] = json!(target);
        event.as_object_mut().unwrap().remove("position");
        events.push(event);
        self.flush();
        self.project.scenario = Some(config);
        self.scenario_selection.event = Some(id);
        self.current = chapter.to_owned();
        self.selected = 0;
        self.multiselect.clear();
        self.center = Center::Events;
        self.track();
        self.flush();
        self.status = crate::i18n::key("vanilla.content_event_done");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(project: Project) -> App {
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = App::new(&cc, None, None);
        app.recovery_candidates.clear();
        app.auto_save_project = false;
        app.install(project);
        app
    }

    #[test]
    fn imported_first_chapter_and_cold_cache_allow_an_explicit_second_target() {
        let mut project = Project::new_scenario("addon");
        project.stories.get_mut("main").unwrap()["vanilla_import"] =
            json!({"schema":2,"target":"ch1_1"});
        let mut app = app(project);
        let ctx = egui::Context::default();
        let before = snapshot(&app.project);
        app.open_original_content(&ctx);
        assert_eq!(app.original_picker.take(), Some((String::new(), false)));
        assert!(snapshot(&app.project) == before);
        app.open_vanilla_routes(&ctx);
        assert!(app.pending.is_none());
        assert_eq!(app.original_picker.take(), Some((String::new(), true)));
        app.open_original_target("ch1_2".into(), true);
        assert!(app.vanilla.route_open());
        assert_eq!(app.story()["vanilla_patch"]["target"], "ch1_2");
        assert_eq!(
            app.project.stories["main"]["vanilla_import"]["target"],
            "ch1_1"
        );
        app.open_original_target("CH1_2".into(), false);
        assert_eq!(app.project.stories.len(), 2);
        assert!(!app.vanilla.route_open());
        app.undo();
        assert!(snapshot(&app.project) == before);
    }

    #[test]
    fn original_content_launcher_keeps_authored_chapters_and_adds_an_undoable_patch() {
        let mut project = Project::new_scenario("addon");
        project.stories.get_mut("main").unwrap()["title"] = json!("写好的一整段");
        let mut app = app(project);
        let original = snapshot(&app.project);
        let source = app.project.stories["main"].clone();
        app.open_original_content(&egui::Context::default());
        assert_eq!(app.project.stories["main"], source);
        assert!(app.story().get("vanilla_patch").is_some());
        assert!(app.pending.is_none());
        let current = app.current.clone();
        app.open_original_content(&egui::Context::default());
        assert_eq!(app.current, current);
        assert_eq!(app.project.stories.len(), 2);
        app.undo();
        assert!(snapshot(&app.project) == original);
    }

    #[test]
    fn chapter_before_event_keeps_the_patch_and_segment_and_roundtrips() {
        let mut project = Project::new_vanilla_patch("DEMO").unwrap();
        let mut segment = Project::new().stories["main"].clone();
        segment["id"] = json!("extra");
        project.stories.insert("extra".into(), segment.clone());
        let mut app = app(project);
        let original = snapshot(&app.project);
        app.add_before_original_event("DEMO", "extra").unwrap();
        assert_eq!(app.project.stories["extra"], segment);
        assert!(app.project.stories["main"].get("vanilla_patch").is_some());
        let event = &app.project.scenario.as_ref().unwrap()["events"][0];
        assert_eq!(event["trigger"], "story_entry");
        assert_eq!(event["target"], "DEMO");
        assert_eq!(event["script"], "extra");
        assert!(event.get("position").is_none());
        let inserted = snapshot(&app.project);
        app.undo();
        assert!(snapshot(&app.project) == original);
        app.redo();
        assert!(snapshot(&app.project) == inserted);
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("project");
        app.project.save_to(&path).unwrap();
        let reopened = Project::open(&path).unwrap();
        let package = temp.path().join("chapter-before.lommod");
        reopened.export(&package).unwrap();
        assert_eq!(Project::open(&package).unwrap().scenario, reopened.scenario);
    }

    #[test]
    fn original_content_ui_creates_a_segment_and_connects_it_before_the_chosen_chapter() {
        let mut app = app(Project::new_vanilla_patch("DEMO").unwrap());
        app.vanilla = crate::vanilla_panel::Panel::with_source(
            "DEMO",
            "setsaydialog(saydialogs.narrative)\nsay(\"原文\")\n",
        );
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let draw = |app: &mut App, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1500.0, 1800.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| app.center(ctx),
            )
        };
        let click = |output: egui::FullOutput, key: &str| {
            let label = crate::i18n::key(key);
            let target = output
                .platform_output
                .accesskit_update
                .unwrap()
                .nodes
                .into_iter()
                .find(|(_, node)| node.label() == Some(label.as_str()))
                .unwrap()
                .0;
            vec![egui::Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::Click,
                    target,
                    data: None,
                },
            )]
        };
        let output = draw(&mut app, vec![]);
        draw(&mut app, click(output, "vanilla.segment_new"));
        assert!(app.chapter_dialog.is_some());
        app.chapter_dialog.as_mut().unwrap().name = "整段草稿".into();
        app.commit_chapter().unwrap();
        let segment = app.current.clone();
        let source = app.story().clone();
        assert!(source.get("vanilla_patch").is_none());
        app.open_original_content(&ctx);
        let output = draw(&mut app, vec![]);
        draw(&mut app, click(output, "vanilla.content_before"));
        let output = draw(&mut app, vec![]);
        draw(&mut app, click(output, "vanilla.content_create_event"));
        assert_eq!(app.center, Center::Events);
        let event = &app.project.scenario.as_ref().unwrap()["events"][0];
        assert_eq!(event["target"], "DEMO");
        assert_eq!(event["script"], segment);
        assert_eq!(app.project.stories[&segment], source);
    }
}
