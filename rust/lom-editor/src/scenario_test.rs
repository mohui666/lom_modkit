//! Temporary event test state; never stored in the authored project.
use crate::{forms::Catalog, i18n};
use anyhow::{ensure, Context, Result};
use eframe::egui;
use lom_core::project::Project;
use serde_json::{json, Value};
use std::collections::BTreeSet;

fn collect(when: &Value, values: &mut Vec<Value>, seen: &mut BTreeSet<(String, String)>) {
    if let Some(source) = when["source"].as_str() {
        let key = when["key"].as_str().unwrap_or("");
        if source != "time" && seen.insert((source.to_owned(), key.to_owned())) {
            values.push(json!({"source":source,"key":key,"value":when["value"]}));
        }
    }
    for field in ["all", "any"] {
        for child in when[field].as_array().into_iter().flatten() {
            collect(child, values, seen);
        }
    }
    if let Some(child) = when.get("not") {
        collect(child, values, seen);
    }
}

fn reference_date(when: &Value, draft: &mut Value) {
    if when["source"] == "time" && matches!(when["op"].as_str(), Some("eq" | "ge")) {
        if let Some(key @ ("year" | "month" | "stage")) = when["key"].as_str() {
            draft[key] = when["value"].clone();
        }
    }
    for field in ["all", "any"] {
        for child in when[field].as_array().into_iter().flatten() {
            reference_date(child, draft);
        }
    }
}

pub fn show(
    ui: &mut egui::Ui,
    project: &Project,
    event_id: Option<&str>,
    catalog: &Catalog,
) -> Option<Value> {
    let config = project.scenario.as_ref()?;
    let event = config["events"]
        .as_array()?
        .iter()
        .find(|e| e["id"].as_str() == event_id)
        .or_else(|| config["events"].as_array()?.first())?;
    if event["trigger"] == "start" {
        return None;
    }
    let id = egui::Id::new((
        "event-test-state",
        project.manifest["id"].as_str(),
        event["id"].as_str(),
    ));
    let mut draft = ui
        .ctx()
        .data(|d| d.get_temp::<Value>(id))
        .unwrap_or_else(|| {
            let mut values = Vec::new();
            collect(&event["when"], &mut values, &mut BTreeSet::new());
            let mut draft =
                json!({"event_id":event["id"],"year":1,"month":5,"stage":1,"values":values});
            reference_date(&event["when"], &mut draft);
            draft
        });
    let mut current = Vec::new();
    collect(&event["when"], &mut current, &mut BTreeSet::new());
    for row in &mut current {
        if let Some(previous) = draft["values"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|old| old["source"] == row["source"] && old["key"] == row["key"])
        {
            row["value"] = previous["value"].clone();
        }
    }
    draft["values"] = json!(current);
    let mut run = false;
    let reveal = ui
        .ctx()
        .data_mut(|data| data.remove_temp::<bool>(id.with("reveal")))
        .unwrap_or(false);
    let panel = egui::CollapsingHeader::new(i18n::key("editor.event_test.title"))
        .id_salt(id.with("panel"))
        .open(reveal.then_some(true));
    panel.show(ui, |ui| {
        ui.small(i18n::key("editor.event_test.hint"));
        if event["trigger"] == "story_entry" {
            let mut predecessor = draft["entry_mode"] == "predecessor";
            ui.radio_value(&mut predecessor,false,i18n::key("review.event"));
            ui.radio_value(&mut predecessor,true,i18n::key("review.predecessor"));
            draft["entry_mode"]=json!(if predecessor {"predecessor"}else{"boundary"});
            if predecessor {
                let mut source = draft["source_script"].as_str().or_else(||event["from"].as_str()).unwrap_or("").to_owned();
                ui.label(i18n::key("schedule.before"));
                ui.text_edit_singleline(&mut source);
                draft["source_script"]=json!(source);
            } else if let Some(map) = draft.as_object_mut() {
                map.remove("source_script");
            }
        } else if let Some(map) = draft.as_object_mut() {
            map.remove("source_script");
            map.remove("entry_mode");
        }
        if ui.button(i18n::key("schedule.suggest")).clicked() {
            if let Some(trial)=crate::scenario_advice::suggestion(&event["when"],&draft,config) {
                draft=trial;
            } else { ui.ctx().data_mut(|d| d.insert_temp(id.with("unsolved"),true)); }
        }
        match crate::scenario_advice::evaluate(&event["when"],&draft) {
            Some(true)=>{ui.label(i18n::key("schedule.possible"));ui.ctx().data_mut(|d|d.remove::<bool>(id.with("unsolved")));},
            Some(false)=>{ui.label(i18n::key("schedule.blocked"));},
            None=>{ui.label(i18n::key("schedule.review"));},
        }
        if ui.ctx().data(|d|d.get_temp::<bool>(id.with("unsolved")))==Some(true){
            ui.small(i18n::key("schedule.manual"));
        }
        let mut original = draft["include_official_events"].as_bool().unwrap_or(false);
        ui.checkbox(
            &mut original,
            i18n::key("editor.event_test.original_events"),
        );
        // UI choices are explicit, including an untouched unchecked box. The
        // CLI's predecessor default must not override what this panel displays.
        draft["include_official_events"] = json!(original);
        let mut developer = original && draft["developer_mode"].as_bool().unwrap_or(false);
        ui.add_enabled(
            original,
            egui::Checkbox::new(&mut developer, i18n::key("event_test.developer_mode")),
        )
        .on_hover_text(i18n::key("event_test.developer_requires_original"));
        draft["developer_mode"] = json!(developer);
        if developer {
            ui.small(i18n::key("event_test.developer_hint"));
        }
        for (key, label, high) in [("year", "年", 9), ("month", "月", 12), ("stage", "旬", 3)] {
            ui.horizontal(|ui| {
                ui.label(i18n::tr(label));
                let mut n = draft[key].as_i64().unwrap_or(1);
                if ui
                    .add(egui::DragValue::new(&mut n).range(1..=high))
                    .changed()
                {
                    draft[key] = json!(n);
                }
            });
        }
        for (index, row) in draft["values"]
            .as_array_mut()
            .into_iter()
            .flatten()
            .enumerate()
        {
            ui.push_id(index, |ui| {
                let source = row["source"].as_str().unwrap_or("");
                let key = row["key"].as_str().unwrap_or("");
                let kind = match source {
                    "stat" => "stat",
                    "affinity" => "affinity_character",
                    "game_flag" => "game_flag",
                    _ => "",
                };
                let name = if source == "task" {
                    config["tasks"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find(|t| t["id"] == key)
                        .and_then(|t| t["name"].as_str())
                        .unwrap_or(key)
                        .to_owned()
                } else {
                    catalog
                        .options(kind, &Value::Null, &[], &[])
                        .into_iter()
                        .find(|(id, _)| id == key)
                        .map(|(_, name)| name)
                        .unwrap_or_else(|| key.to_owned())
                };
                ui.label(name).on_hover_text(key);
                if source == "task" {
                    let task = config["tasks"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find(|t| t["id"] == key);
                    let mut state = row["value"].as_str().unwrap_or("").to_owned();
                    crate::forms::SearchCombo::from_id_salt("task-state")
                        .selected_text(crate::scenario_quick::state_name(&state))
                        .show_ui(ui, |ui, query| {
                            for option in task
                                .into_iter()
                                .flat_map(|t| t["states"].as_array())
                                .flatten()
                                .filter_map(Value::as_str)
                            {
                                if !crate::forms::resource_matches(
                                    option,
                                    &crate::scenario_quick::state_name(option),
                                    query,
                                ) {
                                    continue;
                                }
                                if ui
                                    .selectable_value(
                                        &mut state,
                                        option.into(),
                                        crate::scenario_quick::state_name(option),
                                    )
                                    .clicked()
                                {
                                    ui.close();
                                }
                            }
                        });
                    row["value"] = json!(state);
                } else {
                    let mut n = row["value"].as_i64().unwrap_or(0);
                    let range = match source {
                        "flag" => 0..=1,
                        "affinity" => 0..=100,
                        _ => i32::MIN as i64..=i32::MAX as i64,
                    };
                    if ui.add(egui::DragValue::new(&mut n).range(range)).changed() {
                        row["value"] = json!(n);
                    }
                }
            });
        }
        ui.small(i18n::key("editor.event_test.values_hint"));
        run = ui.button(i18n::key("editor.event_test.run")).clicked();
    });
    ui.ctx().data_mut(|d| d.insert_temp(id, draft.clone()));
    run.then_some(draft)
}

pub fn reveal(ctx: &egui::Context, project: &Project, event: &str) {
    let id = egui::Id::new((
        "event-test-state",
        project.manifest["id"].as_str(),
        Some(event),
    ));
    ctx.data_mut(|data| data.insert_temp(id.with("reveal"), true));
}

pub fn prepare(project: &Project, spec: &Value) -> Result<Project> {
    let developer = spec
        .get("developer_mode")
        .map(|value| value.as_bool().context("developer_mode 必须是布尔值"))
        .transpose()?
        .unwrap_or(false);
    ensure!(
        !developer || spec["include_official_events"] == true,
        "开发者跳转需要同时运行原版事件"
    );
    let mut preview = project.clone();
    crate::playtest::preview_chapter_targets(&mut preview);
    let config = preview.scenario.as_mut().context("项目没有事件配置")?;
    let event_id = spec["event_id"].as_str().context("缺少测试事件")?;
    ensure!(
        config["events"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|e| e["id"] == event_id && e["trigger"] != "start"),
        "测试事件不存在或为开场事件"
    );
    let setup = (1..)
        .map(|i| format!("event_test_setup_{i}"))
        .find(|id| !preview.stories.contains_key(id))
        .unwrap();
    let entry = (1..)
        .map(|i| format!("event_test_entry_{i}"))
        .find(|id| {
            !config["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["id"] == *id)
        })
        .unwrap();
    let mut actions = vec![
        json!({"type":"time","year":spec["year"],"month":spec["month"],"stage":spec["stage"]}),
    ];
    let mut variables = json!({});
    let mut tasks = json!({});
    for row in spec["values"].as_array().context("测试状态必须是列表")? {
        let key = row["key"].as_str().context("测试状态缺少名称")?;
        match row["source"].as_str().unwrap_or("") {
            "stat" | "affinity" | "game_flag" => actions
                .push(json!({"type":row["source"],"key":key,"op":"set","value":row["value"]})),
            "flag" => {
                if row["value"] == 1 {
                    actions.push(json!({"type":"flag","key":key}));
                }
            }
            "variable" => variables[key] = json!({"op":"set","value":row["value"]}),
            "task" => tasks[key] = row["value"].clone(),
            _ => anyhow::bail!("不支持的测试状态来源：{}", row["source"]),
        }
    }
    config["events"]
        .as_array_mut()
        .unwrap()
        .retain(|e| e["trigger"] != "start");
    config["events"].as_array_mut().unwrap().push(json!({"id":entry,"name":"事件测试准备","trigger":"start","script":setup,"when":{"all":[]},"outcomes":{"completed":{"actions":actions,"variables":variables,"tasks":tasks}}}));
    config["entry_event"] = json!(entry);
    let notice = if developer {
        format!(
            "{}\n{}",
            i18n::key("editor.event_test.game_notice"),
            i18n::key("event_test.developer_hint")
        )
    } else {
        i18n::key("editor.event_test.game_notice")
    };
    preview.stories.insert(
        setup.clone(),
        json!({"id":setup,"story_schema":2,"start":"notice","nodes":[
        {"id":"notice","type":"message","text":notice},
        {"id":"ready","type":"end"}]}),
    );
    let manifest = json!({"format":3,"package_format":3,"story_schema":2,"content_schema":1,"id":lom_core::game_tools::PREVIEW_ID,"campaign_id":lom_core::game_tools::PREVIEW_ID,"name":"编辑器事件测试","version":"0.0.0-preview","author":"lom_modkit","description":"临时测试状态","entry":setup,"play_mode":"sandbox","min_host_version":"1.5.11","campaign":{"new_game":true,"disable_official_events":!spec["include_official_events"].as_bool().unwrap_or(false)}});
    crate::playtest::replace_manifest(&mut preview.manifest, manifest);
    lom_core::scenario::validate(config, &preview.manifest, &preview.stories)?;
    Ok(preview)
}

#[derive(Debug)]
pub(crate) struct EventPreview {
    pub project: Project,
    pub event: Value,
    pub event_node: String,
    pub source_script: Option<String>,
    pub developer_mode: bool,
}

impl EventPreview {
    pub fn context(&self) -> Value {
        json!({"event_id":self.event["id"],"event_script":self.event["script"],"event_node":self.event_node,
            "entry_mode":if self.source_script.is_some(){"predecessor"}else{"boundary"},
            "source_script":self.source_script,"target":self.event["target"],"from":self.event["from"],
            "include_official_events":self.project.manifest["campaign"]["disable_official_events"]==false,
            "developer_mode":self.developer_mode})
    }
}

/// CLI state is explicit. Never solve event conditions by inventing flags or
/// replacing chance/priority merely to make a requested event fire.
pub(crate) fn prepare_request(project: &Project, request: &Value) -> Result<EventPreview> {
    let event_id = request["event_id"]
        .as_str()
        .context("event_id 必须是字符串")?;
    let event = project.scenario.as_ref().context("项目没有事件配置")?["events"]
        .as_array()
        .context("事件配置缺少 events")?
        .iter()
        .find(|event| event["id"] == event_id && event["trigger"] != "start")
        .context("测试事件不存在或为开场事件")?
        .clone();
    let mode = request
        .get("entry_mode")
        .map(|value| value.as_str().context("entry_mode 必须是字符串"))
        .transpose()?
        .unwrap_or(if event["trigger"] == "story_entry" {
            "predecessor"
        } else {
            "boundary"
        });
    ensure!(
        ["predecessor", "boundary"].contains(&mode),
        "entry_mode 必须是 predecessor 或 boundary"
    );
    let source_script = if mode == "predecessor" {
        ensure!(
            event["trigger"] == "story_entry",
            "只有 story_entry 事件支持原版前置章节试玩"
        );
        let source = request.get("source_script").or_else(|| event.get("from"))
            .and_then(Value::as_str).context("完整衔接试玩需要 source_script，或在 story_entry 中指定 from；入口直达请显式选择 entry_mode=boundary")?;
        ensure!(
            lom_core::vanilla_patch::valid_target(source) && event["target"] != source,
            "source_script 必须是目标入口之前的有效原版章节"
        );
        Some(source.to_owned())
    } else {
        ensure!(
            request.get("source_script").is_none(),
            "boundary 模式不播放前置章节，不能指定 source_script"
        );
        None
    };
    let include_official = request
        .get("include_official_events")
        .map(|value| {
            value
                .as_bool()
                .context("include_official_events 必须是布尔值")
        })
        .transpose()?
        .unwrap_or(mode == "predecessor");
    let developer_mode = request
        .get("developer_mode")
        .map(|value| value.as_bool().context("developer_mode 必须是布尔值"))
        .transpose()?
        .unwrap_or(false);
    let spec = json!({"event_id":event_id,"year":request.get("year").unwrap_or(&json!(1)),
        "month":request.get("month").unwrap_or(&json!(5)),"stage":request.get("stage").unwrap_or(&json!(1)),
        "values":request.get("values").unwrap_or(&json!([])),"include_official_events":include_official,
        "developer_mode":developer_mode});
    let preview = prepare(project, &spec)?;
    let script = event["script"].as_str().context("事件缺少 script")?;
    let event_node = preview.stories.get(script).context("事件剧情章节不存在")?["start"]
        .as_str()
        .context("事件剧情缺少入口")?
        .to_owned();
    Ok(EventPreview {
        project: preview,
        event,
        event_node,
        source_script,
        developer_mode,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn entry_project() -> Project {
        let mut project = Project::new_scenario("addon");
        let event = &mut project.scenario.as_mut().unwrap()["events"][0];
        event["trigger"] = json!("story_entry");
        event.as_object_mut().unwrap().remove("position");
        event["target"] = json!("section_01_free_03");
        event["from"] = json!("section_01_free_start_02");
        event["chance"] = json!(37);
        event["priority"] = json!(4);
        event["when"] = json!({"all":[{"source":"stat","key":"action","op":"ge","value":2}]});
        project
    }

    #[test]
    fn development_library_survives_story_and_event_preparation() {
        let mut project = entry_project();
        project.manifest["development_library"] = json!({
            "blade":{"name":"听雨剑","template":"new_Melee","points":5,"money":2,"sect":1,
                     "enabled":false,"extension":"example.rain","args":"double"}
        });
        let script = project.manifest["entry"].as_str().unwrap().to_owned();
        let story = project.stories.get_mut(&script).unwrap();
        story["nodes"].as_array_mut().unwrap().insert(0,
            json!({"id":"diagram","type":"develop","library":true,"key":"blade"}));
        story["start"] = json!("diagram");
        let original = project.clone();
        let event = prepare_request(&project, &json!({"event_id":"opening","entry_mode":"boundary"})).unwrap();
        let ordinary = crate::tools_panel::prepare_preview_with_mode(
            project.clone(), &script, "diagram", &crate::playtest::Mode::Normal,
        ).unwrap();
        for preview in [ordinary, event.project] {
            assert_eq!(preview.manifest["development_library"], project.manifest["development_library"]);
            let temp = tempfile::tempdir().unwrap();
            let path = temp.path().join("preview.lommod");
            preview.export(&path).unwrap();
            let pkg = Project::open(&path).unwrap();
            assert_eq!(pkg.manifest["id"], lom_core::game_tools::PREVIEW_ID);
            assert_eq!(pkg.manifest["development_projects"]["blade"]["enabled"], false);
            assert_eq!(pkg.manifest["development_projects"]["blade"]["extension"], "example.rain");
        }
        assert_eq!(project, original);
    }

    #[test]
    fn cli_predecessor_defaults_preserve_real_conditions_without_solving_them() {
        let project = entry_project();
        let original = project.clone();
        let prepared = prepare_request(&project, &json!({"event_id":"opening"})).unwrap();
        assert_eq!(
            prepared.source_script.as_deref(),
            Some("section_01_free_start_02")
        );
        assert_eq!(prepared.context()["entry_mode"], "predecessor");
        assert_eq!(prepared.context()["include_official_events"], true);
        assert_eq!(
            prepared.project.scenario.as_ref().unwrap()["events"][0],
            original.scenario.as_ref().unwrap()["events"][0]
        );
        let actions = &prepared.project.scenario.as_ref().unwrap()["events"][1]["outcomes"]
            ["completed"]["actions"];
        assert_eq!(
            actions.as_array().unwrap().len(),
            1,
            "must not invent player stat setters to satisfy the condition"
        );
        assert_eq!(
            prepared.project.manifest["id"],
            lom_core::game_tools::PREVIEW_ID
        );
        assert_eq!(project, original);
    }

    #[test]
    fn cli_requires_a_real_predecessor_instead_of_silently_testing_a_clean_boundary() {
        let mut project = entry_project();
        project.scenario.as_mut().unwrap()["events"][0]
            .as_object_mut()
            .unwrap()
            .remove("from");
        let request = json!({"event_id":"opening"});
        assert!(prepare_request(&project, &request)
            .unwrap_err()
            .to_string()
            .contains("source_script"));
        let prepared = prepare_request(
            &project,
            &json!({"event_id":"opening","entry_mode":"boundary"}),
        )
        .unwrap();
        assert!(prepared.source_script.is_none());
        assert_eq!(prepared.context()["include_official_events"], false);
        assert!(prepare_request(&project, &json!({"event_id":"opening","entry_mode":"boundary","source_script":"section_01_free_start_02"})).is_err());
        assert!(prepare_request(
            &project,
            &json!({"event_id":"opening","source_script":"../outside"})
        )
        .is_err());
        let prepared = prepare_request(&project, &json!({"event_id":"opening","source_script":"section_01_free_start_02","values":[{"source":"stat","key":"action","value":3}]})).unwrap();
        assert_eq!(
            prepared.source_script.as_deref(),
            Some("section_01_free_start_02")
        );
    }

    #[test]
    fn event_test_preserves_conditions_and_author_source_in_an_isolated_campaign() {
        let mut project = Project::new_scenario("addon");
        let event = &mut project.scenario.as_mut().unwrap()["events"][0];
        event["trigger"] = json!("story_entry");
        event.as_object_mut().unwrap().remove("position");
        event["target"] = json!("section_01_free_03");
        event["from"] = json!("section_01_free_start_02");
        event["chance"] = json!(37);
        event["when"] = json!({"all":[{"source":"time","key":"year","op":"ge","value":3},{"source":"game_flag","key":"original_flag","op":"eq","value":2}]});
        let original = project.clone();
        let spec = json!({"event_id":"opening","year":3,"month":11,"stage":2,"values":[{"source":"game_flag","key":"original_flag","value":2}]});
        let preview = prepare(&project, &spec).unwrap();
        assert_eq!(
            preview.scenario.as_ref().unwrap()["events"][0],
            original.scenario.as_ref().unwrap()["events"][0]
        );
        assert_eq!(preview.manifest["id"], lom_core::game_tools::PREVIEW_ID);
        assert_eq!(
            preview.manifest["campaign_id"],
            lom_core::game_tools::PREVIEW_ID
        );
        assert_eq!(preview.manifest["play_mode"], "sandbox");
        assert_eq!(
            preview.manifest["campaign"]["disable_official_events"],
            true
        );
        let mut alongside_original = spec.clone();
        alongside_original["include_official_events"] = json!(true);
        assert_eq!(
            prepare(&project, &alongside_original).unwrap().manifest["campaign"]
                ["disable_official_events"],
            false
        );
        let actions =
            &preview.scenario.as_ref().unwrap()["events"][1]["outcomes"]["completed"]["actions"];
        assert_eq!(actions[0]["year"], 3);
        assert_eq!(
            actions[1],
            json!({"type":"game_flag","key":"original_flag","op":"set","value":2})
        );
        let dir = tempfile::tempdir().unwrap();
        preview.export(&dir.path().join("test.lommod")).unwrap();
        assert_eq!(
            Project::open(&dir.path().join("test.lommod"))
                .unwrap()
                .scenario,
            preview.scenario
        );
        assert_eq!(project, original);
    }

    #[test]
    fn developer_navigation_requires_explicit_original_events_and_preserves_conditions() {
        let project = entry_project();
        let original = project.clone();
        let mut spec = json!({"event_id":"opening","entry_mode":"boundary",
            "include_official_events":true,"developer_mode":true,
            "year":2,"month":10,"stage":1});
        let prepared = prepare_request(&project, &spec).unwrap();
        assert!(prepared.developer_mode);
        assert_eq!(prepared.context()["developer_mode"], true);
        assert_eq!(prepared.context()["include_official_events"], true);
        assert_eq!(
            prepared.project.scenario.as_ref().unwrap()["events"][0],
            original.scenario.as_ref().unwrap()["events"][0]
        );
        assert_eq!(project, original);

        spec["include_official_events"] = json!(false);
        assert!(prepare_request(&project, &spec)
            .unwrap_err()
            .to_string()
            .contains("原版事件"));
        spec["include_official_events"] = json!(true);
        spec["developer_mode"] = json!("true");
        assert!(prepare_request(&project, &spec)
            .unwrap_err()
            .to_string()
            .contains("布尔值"));
        spec.as_object_mut().unwrap().remove("developer_mode");
        assert!(!prepare_request(&project, &spec).unwrap().developer_mode);
    }

    #[test]
    fn event_panel_sends_its_visible_original_and_developer_choices_without_changing_the_project() {
        i18n::set_locale("chs");
        let project = entry_project();
        let before = project.clone();
        let catalog = Catalog::new();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        reveal(&ctx, &project, "opening");
        let mut frame = 0;
        let mut render = |events| {
            frame += 1;
            let mut sent = None;
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(600.0, 1100.0),
                    )),
                    time: Some(frame as f64 * 0.25),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        sent = show(ui, &project, Some("opening"), &catalog);
                    });
                },
            );
            (output, sent)
        };
        let click = |output: &egui::FullOutput, label: &str| {
            let target = output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .find_map(|(id, node)| (node.label() == Some(label)).then_some(*id))
                .unwrap_or_else(|| panic!("missing control {label}"));
            vec![egui::Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::Click,
                    target,
                    data: None,
                },
            )]
        };
        let (output, _) = render(vec![]);
        let run = i18n::key("editor.event_test.run");
        let original = i18n::key("editor.event_test.original_events");
        let developer = i18n::key("event_test.developer_mode");
        let (output, sent) = render(click(&output, &run));
        let sent = sent.unwrap();
        assert_eq!(sent["include_official_events"], false);
        assert!(!prepare_request(&project, &sent).unwrap().developer_mode);
        assert_eq!(
            prepare_request(&project, &sent).unwrap().context()["include_official_events"],
            false
        );
        let (output, _) = render(click(&output, &original));
        let (output, _) = render(click(&output, &developer));
        let (output, sent) = render(click(&output, &run));
        let sent = sent.unwrap();
        let prepared = prepare_request(&project, &sent).unwrap();
        assert!(prepared.developer_mode);
        assert_eq!(prepared.context()["include_official_events"], true);
        let (output, _) = render(click(&output, &original));
        let (_, sent) = render(click(&output, &run));
        let sent = sent.unwrap();
        assert_eq!(sent["developer_mode"], false);
        assert_eq!(sent["include_official_events"], false);
        assert_eq!(project, before);
    }

    #[test]
    fn released_project_can_prepare_developer_test_save_export_and_reopen_without_editing_source() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../lom-core/tests/fixtures/released-1.5.9-scenario-modes.lommod");
        let original_bytes = std::fs::read(&path).unwrap();
        let mut project = Project::open(&path).unwrap();
        project.stories.get_mut("side").unwrap()["title"] = json!("测试前的正常编辑");
        let authored = project.clone();
        let prepared = prepare_request(
            &project,
            &json!({"event_id":"visit",
            "include_official_events":true,"developer_mode":true,
            "year":2,"month":10,"stage":1}),
        )
        .unwrap();
        assert!(prepared.developer_mode);
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("edited");
        let mut saved = project.clone();
        saved.save_to(&source).unwrap();
        let exported = temp.path().join("edited.lommod");
        Project::open(&source).unwrap().export(&exported).unwrap();
        let reopened = Project::open(&exported).unwrap();
        assert_eq!(reopened.stories, authored.stories);
        assert_eq!(reopened.scenario, authored.scenario);
        assert_eq!(std::fs::read(path).unwrap(), original_bytes);
        assert_eq!(project, authored);
        let package = temp.path().join("developer.lommod");
        prepared.project.export(&package).unwrap();
        let test_project = Project::open(&package).unwrap();
        assert_eq!(
            test_project.scenario.as_ref().unwrap()["events"][0],
            authored.scenario.as_ref().unwrap()["events"][1]
        );
        let mut entries = lom_core::package::read_package(&package).unwrap();
        entries.remove("package-content.sha256");
        entries
            .get_mut("lua/side.lua")
            .unwrap()
            .extend_from_slice(b"\nerror('unrelated Lua')\n");
        let tampered = temp.path().join("tampered.lommod");
        lom_core::package::write_package(entries, &tampered).unwrap();
        assert!(Project::open(&tampered).is_err());
    }
}
