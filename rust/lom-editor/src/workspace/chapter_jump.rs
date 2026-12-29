use super::*;
use crate::i18n::key;
use lom_core::native_instructions::{chapter_operations, chapter_target};

#[derive(Clone, Default)]
struct Draft {
    scope: usize,
    immediate: bool,
    target: String,
    query: String,
}

fn apply(node: &mut Value, draft: &Draft, mod_id: &str) {
    let target = draft.target.trim();
    let fields = node.as_object_mut().unwrap();
    for k in [
        "operations",
        "next_script",
        "resume_original",
        "resume_node",
    ] {
        fields.remove(k);
    }
    if let Some(meta) = fields.get_mut("_editor").and_then(Value::as_object_mut) {
        meta.remove("project_set_target");
    }
    if draft.immediate {
        fields.remove("goto");
        fields.remove("wait_after");
    }
    if draft.scope == 0 && draft.immediate {
        node["type"] = "end".into();
        node["next_script"] = target.into();
    } else {
        let script = if draft.scope == 0 {
            format!("MOD_{mod_id}_{target}")
        } else {
            target.to_owned()
        };
        if draft.scope == 0 {
            node["_editor"]["project_set_target"] = target.into();
        }
        node["type"] = "native_action".into();
        node["operations"] = chapter_operations(&script, draft.immediate);
    }
    crate::editor_log::operation!(
        "chapter.resolve",
        scope = draft.scope,
        immediate = draft.immediate,
        target = crate::editor_log::alias(target)
    );
}

pub(super) fn show(
    ui: &mut egui::Ui,
    node: &mut Value,
    project: &Project,
    current: &str,
    panel: &mut crate::vanilla_panel::Panel,
    tools: &crate::tools_panel::ToolsPanel,
) -> bool {
    if !node["_editor"].is_null() && !node["_editor"].is_object() {return false;}
    let native = chapter_target(node);
    if native.is_none() && (node["type"] != "end" || !node["event_result"].is_null()) {
        return false;
    }
    let mod_id = project.manifest["id"].as_str().unwrap_or_default();
    let prefix = format!("MOD_{mod_id}_");
    let (target, now) = native.unwrap_or((node["next_script"].as_str().unwrap_or_default(), true));
    let local = if native.is_some() {
        target.strip_prefix(&prefix)
    } else {
        Some(target)
    };
    let id = ui.make_persistent_id(("chapter-transition", mod_id, current, node["id"].as_str()));
    let mut draft = ui.data_mut(|d| d.remove_temp::<Draft>(id));
    if ui.button(key("jump.open")).clicked() {
        draft = Some(Draft {
            scope: if local.is_some() { 0 } else { 2 },
            immediate: now,
            target: local.unwrap_or(target).into(),
            query: String::new(),
        });
    }
    if local.is_some_and(|id| !id.is_empty() && !project.stories.contains_key(id)) {
        ui.colored_label(ui.visuals().error_fg_color, key("jump.missing"));
    } else if native.is_some() && project.stories.contains_key(target) {
        ui.colored_label(ui.visuals().warn_fg_color, key("jump.literal"));
    } else if now && local == Some(current) {
        ui.colored_label(ui.visuals().warn_fg_color, key("jump.loop"));
    }
    let Some(mut d) = draft else {
        return false;
    };
    let legacy = project.stories.get(current).is_some_and(|story| {
        story.get("vanilla_import").is_some() && story["vanilla_import"]["schema"] != 2
    });
    let mut commit = false;
    let response = egui::Modal::new(id.with("dialog")).show(ui.ctx(), |ui| {
        ui.set_width(
            400.0_f32
                .min(ui.ctx().content_rect().width() - 40.0)
                .max(160.0),
        );
        ui.heading(key("jump.open"));
        ui.horizontal_wrapped(|ui| {
            for (i, k) in ["jump.project", "jump.original", "jump.raw"]
                .iter()
                .enumerate()
            {
                if ui.selectable_label(d.scope == i, key(k)).clicked() && d.scope != i {
                    d.scope = i;
                    d.query.clear();
                    if i != 0 || !project.stories.contains_key(&d.target) {
                        d.target.clear();
                    }
                }
            }
        });
        let valid = match d.scope {
            0 => {
                ui.add(
                    egui::TextEdit::singleline(&mut d.query)
                        .hint_text(key("vanilla.chapter_search"))
                        .desired_width(f32::INFINITY),
                );
                let q = d.query.trim().to_lowercase();
                egui::ScrollArea::vertical()
                    .max_height(180.0)
                    .show(ui, |ui| {
                        for (id, story) in &project.stories {
                            let title = story["title"].as_str().unwrap_or_default();
                            let label = format!("{id}  {title}");
                            if q.is_empty() || label.to_lowercase().contains(&q) {
                                ui.selectable_value(&mut d.target, id.clone(), label);
                            }
                        }
                    });
                project.stories.contains_key(&d.target) && !mod_id.is_empty()
            }
            1 => panel.jump_target(ui, tools.game_directory(), &mut d.target),
            _ => {
                ui.add(egui::TextEdit::singleline(&mut d.target).desired_width(f32::INFINITY));
                ui.small(key("jump.precise"));
                let name = d.target.trim();
                !name.is_empty()
                    && name.len() <= 256
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
                    && name
                        .strip_prefix(&prefix)
                        .is_none_or(|id| project.stories.contains_key(id))
            }
        };
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.radio_value(&mut d.immediate, true, key("jump.now"));
            ui.radio_value(&mut d.immediate, false, key("jump.set"));
        });
        ui.small(key(if d.immediate {
            "jump.stop"
        } else {
            "jump.later"
        }));
        if d.immediate
            && ((d.scope == 0 && d.target == current) || d.target == format!("{prefix}{current}"))
        {
            ui.colored_label(ui.visuals().warn_fg_color, key("jump.loop"));
        }
        if !d.target.is_empty() {
            ui.strong(&d.target);
        }
        let valid = valid && (!legacy || (d.scope == 0 && d.immediate));
        if legacy && !(d.scope == 0 && d.immediate) {
            ui.small(key("native.palette.structured_required"));
        }
        ui.horizontal(|ui| {
            commit = ui
                .add_enabled(valid, egui::Button::new(key("jump.apply")))
                .clicked();
            if ui.button(tr("取消")).clicked() {
                ui.close();
            }
        });
    });
    if commit {
        apply(node, &d, mod_id);
    } else if !response.should_close() {
        ui.data_mut(|data| data.insert_temp(id, d));
    }
    commit
}

// Use the immutable playtest snapshot. Never infer a successful load from
// the setter alone: only a new enter event confirms execution.
#[derive(Default)]
pub(super) struct Trace {
    target: Option<crate::editor_log::Alias>,
    loading_from: Option<crate::editor_log::Alias>,
}

// SetNextScript uses the original resource name. F5 reports the project
// chapter that owns its replacement, just like ModRegistry's lookup.
fn traced_target<'a>(source: &'a Snapshot, target: &'a str) -> &'a str {
    let prefix = format!(
        "MOD_{}_",
        source.manifest["id"].as_str().unwrap_or_default()
    );
    if let Some(local) = target.strip_prefix(&prefix) {
        return local;
    }
    source
        .stories
        .iter()
        .find_map(|(id, story)| {
            story
                .original_target()?
                .eq_ignore_ascii_case(target)
                .then_some(id.as_str())
        })
        .unwrap_or(target)
}

impl Trace {
    pub(super) fn finish(&mut self, failed: bool) {
        if let Some(target) = self.target.take() {
            crate::editor_log::operation!(
                "chapter.finish",
                target = target,
                failed = failed,
                confirmed = false
            );
        }
        self.loading_from = None;
    }
    pub(super) fn observe(&mut self, event: &Value, source: &Snapshot) {
        if !crate::editor_log::active() {
            return;
        }
        if event["timed_out"] == true
            || matches!(event["state"].as_str(), Some("failed" | "timeout"))
        {
            self.finish(true);
            return;
        }
        if event["kind"] != "enter" {
            return;
        }
        let (Some(script), Some(id)) = (event["script"].as_str(), event["node"].as_str()) else {
            return;
        };
        self.enter(script, id, source);
    }

    fn enter(&mut self, script: &str, id: &str, source: &Snapshot) {
        use crate::editor_log::{alias, operation};
        let actual = alias(script);
        let story = source.stories.get(script);
        if let (Some(target), Some(from)) = (self.target, self.loading_from) {
            // Init is deferred until the outgoing Lua coroutine yields. Its
            // remaining nodes (including resume_original) still enter first.
            if from == actual
                && (target != actual || story.and_then(|s| s.entry_node()) != Some(id))
            {
                return;
            }
            operation!(
                "chapter.enter",
                target = target,
                actual = actual,
                matched = target == actual
            );
            self.target = None;
            self.loading_from = None;
        }
        let Some(node) = story.and_then(|s| s.observed_node(id)) else {
            return;
        };
        if let Some((target, immediate)) = chapter_target(node) {
            self.target = Some(alias(traced_target(source, target)));
            self.loading_from = immediate.then_some(actual);
        } else if node["type"] == "end" && node["next_script"].is_string() {
            self.target = node["next_script"].as_str().map(alias);
            self.loading_from = Some(actual);
        } else if lom_core::native_instructions::loads_chapter(node) {
            self.loading_from = Some(actual);
        } else {
            return;
        }
        if let Some(target) = self.target {
            operation!(
                "chapter.request",
                source = actual,
                target = target,
                load = self.loading_from.is_some()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor_log::alias;
    use serde_json::json;

    #[test]
    fn chapter_trace_waits_for_the_replacement_after_outgoing_tail_nodes() {
        let mut project = Project::new_vanilla_patch("DEMO").unwrap();
        project.manifest["id"] = json!("demo");
        let ops = chapter_operations("CH_ORIG", true);
        project.stories.insert(
            "main".into(),
            json!({"id":"main","start":"set","nodes":[
                {"id":"set","type":"native_action","operations":[ops[0]]},
                {"id":"load","type":"native_action","operations":[{"kind":"call","expression":ops[1]["value"]}]},
                {"id":"tail","type":"native_action","operations":[]},
                {"id":"end","type":"end","resume_original":true}
            ]}),
        );
        project.stories.insert(
            "replacement".into(),
            json!({"id":"replacement","start":"gate","vanilla_import":{"target":"ch_orig"},"nodes":[
                {"id":"gate","type":"custom_flag_check"},
                {"id":"repeat","type":"end","next_script":"replacement"}
            ]}),
        );
        let source = snapshot(&project);
        let mut trace = Trace::default();
        trace.enter("main", "set", &source);
        assert!(trace.target == Some(alias("replacement")) && trace.loading_from.is_none());
        for node in ["load", "tail", "end"] {
            trace.enter("main", node, &source);
            assert!(trace.target == Some(alias("replacement")));
            assert!(trace.loading_from == Some(alias("main")));
        }
        trace.enter("replacement", "gate", &source);
        assert!(trace.target.is_none() && trace.loading_from.is_none());
        trace.enter("replacement", "repeat", &source);
        assert!(trace.loading_from == Some(alias("replacement")));
        trace.enter("replacement", "gate", &source);
        assert!(trace.target.is_none() && trace.loading_from.is_none());
    }

    #[test]
    fn chapter_jump_keeps_identity_and_only_terminates_when_requested() {
        let mut n = json!({"type":"native_action","id":"set","goto":"tail","wait_after":1,"_editor":{"vanilla_origin":3}});
        let mut d = Draft {
            target: "chapter14".into(),
            ..Default::default()
        };
        apply(&mut n, &d, "demo");
        assert_eq!(chapter_target(&n), Some(("MOD_demo_chapter14", false)));
        assert_eq!(n["goto"], "tail");
        d.immediate = true;
        apply(&mut n, &d, "demo");
        assert_eq!(n["type"], "end");
        assert_eq!(n["next_script"], "chapter14");
        assert!(
            n.get("operations").is_none()
                && n.get("wait_after").is_none()
                && n.get("goto").is_none()
        );
        d.scope = 1;
        d.target = "ch1_2".into();
        apply(&mut n, &d, "demo");
        assert_eq!(chapter_target(&n), Some(("ch1_2", true)));
        assert!(!lom_core::native_instructions::needs_split(&n));
        assert_eq!(n["id"], "set");
        assert_eq!(n["_editor"]["vanilla_origin"], 3);
        assert!(n.get("next_script").is_none());
    }

    #[test]
    fn chapter_jump_preview_only_rebinds_explicit_setters() {
        let mut project = Project::new_vanilla_patch("DEMO").unwrap();
        project.manifest["id"] = json!("demo");
        let mut setter = json!({"type":"end","id":"setter"});
        apply(
            &mut setter,
            &Draft {
                target: "chapter14".into(),
                ..Default::default()
            },
            "demo",
        );
        let mut raw = setter.clone();
        raw.as_object_mut().unwrap().remove("_editor");
        raw["id"] = json!("literal");
        project.stories.insert(
            "main".into(),
            json!({"start":"setter","nodes":[setter,raw]}),
        );
        crate::playtest::preview_chapter_targets(&mut project);
        let steps = &project.stories["main"]["nodes"];
        assert_eq!(
            chapter_target(&steps[0]),
            Some(("MOD_lom_modkit_preview_chapter14", false))
        );
        assert_eq!(steps[1], raw);
    }
    #[test]
    fn chapter_jump_compiles_imported_and_standalone_exits() {
        let story = lom_core::vanilla_import::import(
            "luamanager.SetNextScript(\"ch1_2\")\nluamanager.Init()",
            "main",
            "Test",
            "ch1_1",
            &Default::default(),
        )
        .unwrap();
        let manifest = json!({"id":"demo"});
        let compile =
            |s: &Value| lom_core::codegen::compile_story(s, Some(&manifest), None, None).unwrap();
        let original = compile(&story);
        assert!(original.contains("SetNextScript(\"ch1_2\")"));
        for mut s in [
            story.clone(),
            json!({"story_schema":2,"id":"main","start":"set","nodes":[{"id":"set","type":"end"}]}),
        ] {
            let n = &mut s["nodes"][0];
            apply(
                n,
                &Draft {
                    target: "chapter14".into(),
                    immediate: true,
                    ..Default::default()
                },
                "demo",
            );
            let lua = compile(&s);
            assert!(lua.contains("SetNextScript(\"MOD_demo_chapter14\")"));
            apply(
                &mut s["nodes"][0],
                &Draft {
                    target: "ch1_3".into(),
                    scope: 1,
                    immediate: true,
                    ..Default::default()
                },
                "demo",
            );
            let lua = compile(&s);
            let text = lua.split_once("SetNextScript(\"ch1_3\")").unwrap().1;
            assert!(text.lines().nth(1).unwrap().contains("luamanager.Init()"));
        }
        assert_eq!(compile(&story), original);
    }
}
