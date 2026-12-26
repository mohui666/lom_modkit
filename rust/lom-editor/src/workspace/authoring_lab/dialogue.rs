use super::*;

#[derive(Default)]
pub(super) struct Dialogue {
    pub(super) pasted: bool,
    actors: Vec<String>,
    next: usize,
    pick: String,
    line: String,
    input: String,
    parsed: Vec<Value>,
    insert: Insert,
}
impl Dialogue {
    pub(super) fn show(
        &mut self,
        app: &mut App,
        ui: &mut egui::Ui,
        recipes: &mut Recipes,
    ) -> Result<()> {
        self.insert.picker(ui, app);
        if self.pasted {
            return self.script(app, ui);
        }
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            ui.strong(crate::i18n::key("authoring.dialogue.inherit"));
            for &(key, title) in lab::INHERIT {
                let mut enabled = recipes.inherit.contains(key);
                if ui.checkbox(&mut enabled, tr(title)).changed() {
                    if enabled {
                        recipes.inherit.insert(key.to_owned());
                    } else {
                        recipes.inherit.remove(key);
                    }
                    changed = true;
                }
            }
            if ui
                .small_button(crate::i18n::key("authoring.dialogue.off"))
                .clicked()
            {
                recipes.inherit.clear();
                changed = true;
            }
        });
        if changed {
            recipes.save()?;
        }
        ui.small(crate::i18n::key("authoring.dialogue.hint"));
        ui.separator();
        let characters = app.catalog.options("character", &Value::Null, &[], &[]);
        ui.horizontal_wrapped(|ui| {
            ui.strong(crate::i18n::key("authoring.dialogue.order"));
            choices(ui, "cast", &mut self.pick, &characters, "选择人物", 175.);
            if ui
                .add_enabled(
                    !self.pick.is_empty() && self.actors.len() < 9,
                    egui::Button::new(crate::i18n::key("authoring.dialogue.add")),
                )
                .clicked()
            {
                self.actors.push(self.pick.clone());
            }
            if ui
                .small_button(crate::i18n::key("authoring.dialogue.extract"))
                .clicked()
            {
                self.actors.clear();
                for i in app.selected_indices() {
                    let n = &app.story()["nodes"][i];
                    if n["type"] != "say" {
                        continue;
                    }
                    let actor = txt(n, "character");
                    if !actor.is_empty() && !self.actors.iter().any(|k| k == actor) {
                        self.actors.push(actor.into());
                    }
                    if self.actors.len() == 9 {
                        break;
                    }
                }
                self.next = 0;
            }
        });
        self.next = self.next.min(self.actors.len().saturating_sub(1));
        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            for (i, actor) in self.actors.iter().enumerate() {
                ui.push_id(i, |ui| {
                    let name = preview::character_display_name(&app.project, actor);
                    if ui
                        .selectable_label(i == self.next, format!("{}  {name}", i + 1))
                        .clicked()
                    {
                        self.next = i;
                    }
                    if ui
                        .small_button("×")
                        .on_hover_text(crate::i18n::key("authoring.dialogue.remove"))
                        .clicked()
                    {
                        remove = Some(i);
                    }
                });
            }
        });
        if let Some(i) = remove {
            self.actors.remove(i);
            if i < self.next {
                self.next -= 1;
            }
        }
        if self.actors.is_empty() {
            ui.weak(crate::i18n::key("authoring.dialogue.empty"));
            return Ok(());
        }
        self.next %= self.actors.len();
        let text_id = ui.make_persistent_id("alternating-dialogue");
        let focused = ui.memory(|m| m.has_focus(text_id));
        let composing = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Ime(_))));
        if !composing
            && !egui::Popup::is_any_open(ui.ctx())
            && (focused || !ui.ctx().wants_keyboard_input())
        {
            for (i, key) in [
                egui::Key::Num1,
                egui::Key::Num2,
                egui::Key::Num3,
                egui::Key::Num4,
                egui::Key::Num5,
                egui::Key::Num6,
                egui::Key::Num7,
                egui::Key::Num8,
                egui::Key::Num9,
            ]
            .into_iter()
            .take(self.actors.len())
            .enumerate()
            {
                if ui.input_mut(|input| {
                    input.consume_key(egui::Modifiers::ALT, key)
                        || (!focused && input.consume_key(egui::Modifiers::NONE, key))
                }) {
                    self.next = i;
                    ui.memory_mut(|m| m.request_focus(text_id));
                }
            }
        }
        let speaker = &self.actors[self.next];
        ui.label(crate::i18n::message(
            "authoring.dialogue.next",
            &[(
                "v0",
                (preview::character_display_name(&app.project, speaker)).to_string(),
            )],
        ));
        let enabled = !self.line.trim().is_empty();
        let (entry, go) = ui
            .horizontal_wrapped(|ui| {
                let entry = ui.add(
                    egui::TextEdit::singleline(&mut self.line)
                        .id(text_id)
                        .desired_width((ui.available_width() - 158.).max(152.))
                        .hint_text(crate::i18n::key("authoring.dialogue.input")),
                );
                let pressed = entry.lost_focus()
                    && !composing
                    && ui.input(|input| input.key_pressed(egui::Key::Enter));
                let add = ui
                    .add_enabled(
                        enabled,
                        chrome::primary(ui, crate::i18n::key("authoring.dialogue.insert")),
                    )
                    .clicked();
                (entry, add || pressed)
            })
            .inner;
        if go {
            entry.request_focus();
            ensure!(
                !self.line.trim().is_empty(),
                crate::i18n::key("authoring.dialogue.required")
            );
            let mut node = app.catalog.new_node("say", String::new());
            if let Some(prev) = app.story()["nodes"].as_array().and_then(|rows| {
                rows.iter()
                    .take(app.selected.saturating_add(1))
                    .rev()
                    .find(|n| kind(n) == "say")
            }) {
                lab::inherit(prev, &mut node, &recipes.inherit);
            }
            if let Some(fields) = node.as_object_mut() {
                if fields.get("character").and_then(Value::as_str) != Some(speaker.as_str()) {
                    fields.remove("portrait");
                }
                fields.remove("speaker_name");
                fields.remove("text_align");
                fields.remove("inherit_dialog");
            }
            node["mode"] = json!("character");
            node["character"] = json!(speaker);
            node["text"] = json!(self.line);
            self.insert.run(app, vec![node])?;
            self.line.clear();
            self.next = (self.next + 1) % self.actors.len();
        }
        Ok(())
    }
    fn script(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<()> {
        ui.small(crate::i18n::key("authoring.dialogue.script_hint"));
        let mut parse = false;
        let mut apply = false;
        let mut edited = false;
        let mut body = |ui: &mut egui::Ui| {
            let source=ui.add(egui::TextEdit::multiline(&mut self.input).desired_rows(7).desired_width(f32::INFINITY)
                .hint_text("赵活（笑）：你来了？\n[等待 0.5]\n小师妹（怒）：谁来看你了！\n[小师妹向左移动]\n[赵活震动]"));
            edited = source.changed();
            parse = ui
                .add(chrome::primary(
                    ui,
                    crate::i18n::key("authoring.dialogue.parse"),
                ))
                .clicked();
        };
        if ui.available_width() > 690. {
            ui.columns(2, |cols| {
                body(&mut cols[0]);
                if !self.parsed.is_empty() {
                    apply = cols[1]
                        .button(crate::i18n::message(
                            "authoring.dialogue.confirm",
                            &[("v0", (self.parsed.len()).to_string())],
                        ))
                        .clicked();
                    row_preview(&mut cols[1], app, &self.parsed, 195.);
                } else {
                    help(&mut cols[1]);
                }
            });
        } else {
            body(ui);
            if !self.parsed.is_empty() {
                apply = ui
                    .button(crate::i18n::message(
                        "authoring.dialogue.confirm",
                        &[("v0", (self.parsed.len()).to_string())],
                    ))
                    .clicked();
                row_preview(ui, app, &self.parsed, 170.);
            } else {
                help(ui);
            }
        }
        if edited {
            self.parsed.clear();
            apply = false;
        }
        if parse {
            self.parsed.clear();
            let parsed = lab::ScriptCatalog::new(&app.catalog.data).parse(&self.input)?;
            let (next, _) = self.insert.build(app, parsed.clone())?;
            lom_core::validate::validate_story_with_catalog(&next, &app.catalog.data)?;
            self.parsed = parsed;
        }
        if apply {
            self.insert.run(app, self.parsed.clone())?;
            self.input.clear();
            self.parsed.clear();
        }
        Ok(())
    }
}
fn help(ui: &mut egui::Ui) {
    ui.strong(crate::i18n::key("authoring.dialogue.supports"));
    for line in [
        "[等待 0.5]   [人物震动 0.3]",
        "[人物登场 左]   [人物换表情 笑]   [人物退场]",
        "[人物向左移动 100 0.5]   可换为右、上、下",
        "[背景 场景名]   [音效 编号]   [音乐 编号]   [环境音 编号]",
    ] {
        ui.small(tr(line));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_enter_rotates_speakers_and_alt_digit_switches_without_losing_text() {
        let ctx = egui::Context::default();
        let mut app = super::super::tests::app(&ctx);
        app.select_step(0, false, false);
        let original = app.story().clone();
        let mut dialogue = Dialogue {
            actors: vec!["player".into(), "sister1".into()],
            ..Default::default()
        };
        let mut recipes = Recipes {
            loaded: true,
            ..Default::default()
        };
        let mut first = true;
        let mut send = |events: Vec<egui::Event>| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000., 500.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        if first {
                            let id = ui.make_persistent_id("alternating-dialogue");
                            ui.memory_mut(|m| m.request_focus(id));
                            first = false;
                        }
                        dialogue.show(&mut app, ui, &mut recipes).unwrap();
                    });
                },
            );
        };
        let key = |key, pressed, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        send(vec![]);
        for (i, line) in ["hello", "2", "third"].into_iter().enumerate() {
            send(vec![egui::Event::Text(line.into())]);
            if i == 2 {
                for pressed in [true, false] {
                    send(vec![key(egui::Key::Num2, pressed, egui::Modifiers::ALT)]);
                }
            }
            for pressed in [true, false] {
                send(vec![key(egui::Key::Enter, pressed, egui::Modifiers::NONE)]);
            }
        }
        for (i, (speaker, line)) in [("player", "hello"), ("sister1", "2"), ("sister1", "third")]
            .into_iter()
            .enumerate()
        {
            let n = &app.story()["nodes"][i + 1];
            assert_eq!(n["character"], speaker);
            assert_eq!(n["text"], line);
        }
        for _ in 0..3 {
            app.undo();
        }
        assert_eq!(app.story(), &original);
    }
}
