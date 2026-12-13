//! Everyday event authoring. Edits only the conditions the controls represent.
use crate::{forms::Catalog, i18n::tr};
use eframe::egui;
use serde_json::{json, Value};
use std::collections::BTreeMap;
#[path = "scenario_calendar.rs"]
mod calendar;
#[path = "scenario_dates.rs"]
mod date_conditions;
pub(crate) use calendar::show as calendar;
use date_conditions::{Date, DateRange};
#[path = "scenario_story_entry.rs"]
mod original_entry;

pub fn set_game_directory(ctx: &egui::Context, game: &std::path::Path) {
    original_entry::set_game_directory(ctx, game);
}
pub fn story_entry_fields(ui: &mut egui::Ui, event: &mut Value, names: Option<&Names>) {
    original_entry::fields(ui, event, names);
}
pub fn trigger_changed(event: &mut Value) {
    if event["trigger"] == "position" {
        event["position"] = json!("Center");
    } else {
        event.as_object_mut().unwrap().remove("position");
    }
    if event["trigger"] == "story_entry" {
        if event.get("target").is_none() {
            event["target"] = json!("");
        }
    } else {
        event.as_object_mut().unwrap().remove("target");
        event.as_object_mut().unwrap().remove("from");
    }
}

pub struct Names {
    pub stories: Vec<(String, String)>,
    pub tasks: Vec<(String, String)>,
    pub states: BTreeMap<String, Vec<String>>,
    results: BTreeMap<String, BTreeMap<String, String>>,
    originals: BTreeMap<String, String>,
}
impl Names {
    pub fn new(stories: &BTreeMap<String, Value>, config: Option<&Value>) -> Self {
        let mut result = Self {
            stories: vec![],
            tasks: vec![],
            states: BTreeMap::new(),
            results: BTreeMap::new(),
            originals: BTreeMap::new(),
        };
        for (id, story) in stories {
            let name = story["title"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(id);
            result.stories.push((id.clone(), name.to_owned()));
            if let Some(target) = lom_core::vanilla_import::target(story)
                .or_else(|| story["vanilla_patch"]["target"].as_str())
            {
                result.originals.insert(target.to_owned(), name.to_owned());
            }
            let mut labels = BTreeMap::new();
            for node in story["nodes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|n| n["type"] == "choice")
            {
                for option in node["options"].as_array().into_iter().flatten() {
                    if let Some(end) = story["nodes"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find(|n| n["id"] == option["goto"] && n["type"] == "end")
                    {
                        let code = end["event_result"].as_str().unwrap_or("completed");
                        if let Some(text) = option["text"].as_str() {
                            labels.insert(
                                code.to_owned(),
                                crate::i18n::message(
                                    "common.quick.selected_result",
                                    &[("text", text.to_owned())],
                                ),
                            );
                        }
                    }
                }
            }
            result.results.insert(id.clone(), labels);
        }
        for task in config
            .into_iter()
            .flat_map(|c| c["tasks"].as_array().into_iter().flatten())
        {
            let id = task["id"].as_str().unwrap_or("").to_owned();
            let name = task["name"]
                .as_str()
                .filter(|name| !name.is_empty() && *name != id)
                .unwrap_or(&crate::i18n::key("common.scenario.unnamed_task"))
                .to_owned();
            result.tasks.push((id.clone(), name));
            result.states.insert(
                id,
                task["states"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect(),
            );
        }
        result
    }
    fn story(&self, id: &str) -> String {
        label(&self.stories, id, "尚未选择剧情")
    }
    pub(crate) fn task(&self, id: &str) -> String {
        label(&self.tasks, id, "找不到这个任务")
    }
    pub fn event(&self, e: &Value) -> String {
        e["name"]
            .as_str()
            .filter(|s| !s.trim().is_empty() && Some(*s) != e["id"].as_str())
            .map(str::to_owned)
            .unwrap_or_else(|| self.story(e["script"].as_str().unwrap_or("")))
    }
    fn result(&self, script: &str, code: &str) -> String {
        if code == "completed" {
            return crate::i18n::key("common.quick.normal_end");
        }
        self.results
            .get(script)
            .and_then(|r| r.get(code))
            .cloned()
            .unwrap_or_else(|| state_name(code))
    }
}
fn label(items: &[(String, String)], id: &str, missing: &str) -> String {
    items
        .iter()
        .find(|(key, _)| key == id)
        .map(|(_, name)| name.clone())
        .unwrap_or_else(|| tr(missing))
}
pub fn state_name(id: &str) -> String {
    match id {
        "locked" | "inactive" => tr("未开始"),
        "available" => crate::i18n::key("common.quick.available"),
        "active" => tr("进行中"),
        "accepted" => crate::i18n::key("common.quick.accepted"),
        "done" | "completed" => tr("已完成"),
        "failed" => tr("已失败"),
        "declined" => crate::i18n::key("common.quick.declined"),
        "cancelled" => crate::i18n::key("common.quick.cancelled"),
        _ => format!("{}（{id}）", crate::i18n::key("common.quick.custom_state")),
    }
}
fn field_row<R>(ui: &mut egui::Ui, title: &str, edit: impl FnOnce(&mut egui::Ui) -> R) -> R {
    if ui.available_width() < 112.0 + ui.spacing().item_spacing.x + 190.0 {
        return ui
            .vertical(|ui| {
                ui.label(tr(title));
                edit(ui)
            })
            .inner;
    }
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(112.0, ui.spacing().interact_size.y),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(112.0);
                ui.add(egui::Label::new(tr(title)).truncate());
            },
        );
        edit(ui)
    })
    .inner
}
fn named_choice(
    ui: &mut egui::Ui,
    v: &mut Value,
    key: &str,
    title: &str,
    items: &[(String, String)],
    missing: &str,
) -> bool {
    let mut selected = v[key].as_str().unwrap_or("").to_owned();
    let before = selected.clone();
    field_row(ui, title, |ui| {
        crate::forms::SearchCombo::from_id_salt(key)
            .width(190.0_f32.min(ui.available_width()))
            .selected_text(label(items, &selected, missing))
            .show_ui(ui, |ui, query| {
                for (id, name) in items {
                    if !crate::forms::resource_matches(id, &tr(name), query) {
                        continue;
                    }
                    if ui
                        .selectable_value(&mut selected, id.clone(), tr(name))
                        .on_hover_text(id)
                        .clicked()
                    {
                        ui.close();
                    }
                }
            });
    });
    if selected != before {
        v[key] = json!(selected);
        true
    } else {
        false
    }
}
pub fn task_state(
    ui: &mut egui::Ui,
    v: &mut Value,
    key: &str,
    title: &str,
    states: &[String],
) -> bool {
    let current = v[key].as_str().unwrap_or("");
    let missing = if !current.is_empty() && !states.iter().any(|state| state == current) {
        crate::i18n::message(
            "common.task_states.missing",
            &[("state", current.to_owned())],
        )
    } else {
        tr("请选择状态")
    };
    named_choice(
        ui,
        v,
        key,
        title,
        &states
            .iter()
            .map(|s| (s.clone(), state_name(s)))
            .collect::<Vec<_>>(),
        &missing,
    )
}

#[derive(Clone, Debug, Default, PartialEq)]
struct SimpleWhen {
    year: Option<i64>,
    month: Option<i64>,
    stage: Option<i64>,
    range: Option<DateRange>,
    task: Option<(String, String)>,
    other: Vec<Value>,
}
impl SimpleWhen {
    fn read(v: &Value) -> Option<Self> {
        if v.get("not").is_some()
            || v.get("any").is_some() && date_conditions::read_bound(v).is_none()
        {
            return None;
        }
        let mut parts = vec![];
        fn flatten(v: &Value, out: &mut Vec<Value>) {
            if date_conditions::read_bound(v).is_some() {
                out.push(v.clone());
            } else if let Some(all) = v["all"]
                .as_array()
                .filter(|_| v.as_object().is_some_and(|o| o.len() == 1))
            {
                for c in all {
                    flatten(c, out);
                }
            } else {
                out.push(v.clone());
            }
        }
        flatten(v, &mut parts);
        let mut s = Self::default();
        for c in parts {
            if let Some((date, from)) = date_conditions::read_bound(&c) {
                let range = s.range.get_or_insert_with(DateRange::default);
                let target = if from {
                    &mut range.from
                } else {
                    &mut range.until
                };
                if target.is_some() {
                    return None;
                }
                *target = Some(date);
                continue;
            }
            let exact_fields = c.as_object().is_some_and(|o| o.len() == 4);
            if exact_fields && c["source"] == "time" && c["op"] == "eq" {
                let (target, max) = match c["key"].as_str() {
                    Some("year") => (&mut s.year, 9),
                    Some("month") => (&mut s.month, 12),
                    Some("stage") => (&mut s.stage, 3),
                    _ => {
                        s.other.push(c);
                        continue;
                    }
                };
                if let Some(n) = c["value"].as_i64().filter(|n| (1..=max).contains(n)) {
                    if target.is_some() {
                        return None;
                    }
                    *target = Some(n);
                    continue;
                }
            }
            if exact_fields && c["source"] == "task" && c["op"] == "eq" {
                if let (Some(id), Some(state)) = (c["key"].as_str(), c["value"].as_str()) {
                    if s.task.is_some() {
                        return None;
                    }
                    s.task = Some((id.to_owned(), state.to_owned()));
                    continue;
                }
            }
            s.other.push(c);
        }
        // Mixed range and recurring exact-date predicates stay in the advanced editor.
        if s.range.is_some() && (s.year.is_some() || s.month.is_some() || s.stage.is_some()) {
            return None;
        }
        Some(s)
    }
    fn write(&self) -> Value {
        let mut all = self.other.clone();
        for (key, n) in [
            ("year", self.year),
            ("month", self.month),
            ("stage", self.stage),
        ] {
            if let Some(n) = n {
                all.push(json!({"source":"time","key":key,"op":"eq","value":n}));
            }
        }
        if let Some(range) = self.range {
            all.push(range.write());
        }
        if let Some((id, state)) = &self.task {
            all.push(json!({"source":"task","key":id,"op":"eq","value":state}));
        }
        json!({"all":all})
    }
    fn date(&self) -> String {
        if let Some(range) = self.range {
            let label = |date: Date| {
                format!(
                    "{}{}{}",
                    date_name("year", date.year),
                    date_name("month", date.month),
                    date_name("stage", date.stage)
                )
            };
            return match (range.from, range.until) {
                (Some(from), Some(until)) => crate::i18n::message(
                    "common.quick.date_range_summary",
                    &[("from", label(from)), ("until", label(until))],
                ),
                (Some(from), None) => crate::i18n::message(
                    "common.quick.date_since_summary",
                    &[("date", label(from))],
                ),
                (None, Some(until)) => crate::i18n::message(
                    "common.quick.date_until_summary",
                    &[("date", label(until))],
                ),
                (None, None) => crate::i18n::key("common.quick.no_time"),
            };
        }
        let mut s = String::new();
        if let Some(n) = self.year {
            s += &crate::i18n::message("common.quick.year", &[("year", n.to_string())]);
        }
        if let Some(n) = self.month {
            s += &crate::i18n::message("common.quick.month", &[("month", n.to_string())]);
        }
        if let Some(n) = self.stage {
            s += &tr(match n {
                1 => "上旬",
                2 => "中旬",
                _ => "下旬",
            });
        }
        if s.is_empty() {
            crate::i18n::key("common.quick.no_time")
        } else {
            s
        }
    }

    fn date_mode(&self) -> u8 {
        match self.range {
            Some(DateRange {
                from: Some(_),
                until: Some(_),
            }) => 3,
            Some(DateRange {
                from: Some(_),
                until: None,
            }) => 1,
            Some(DateRange {
                from: None,
                until: Some(_),
            }) => 2,
            _ => 0,
        }
    }

    fn set_date_mode(&mut self, mode: u8) {
        if mode == self.date_mode() {
            return;
        }
        let start = Date {
            year: self.year.unwrap_or(1),
            month: self.month.unwrap_or(1),
            stage: self.stage.unwrap_or(1),
        };
        let end = Date {
            year: self.year.unwrap_or(9),
            month: self.month.unwrap_or(12),
            stage: self.stage.unwrap_or(3),
        };
        let previous = self.range.unwrap_or_default();
        if mode == 0 {
            let date = previous.from.or(previous.until).unwrap_or(start);
            self.year = Some(date.year);
            self.month = Some(date.month);
            self.stage = Some(date.stage);
            self.range = None;
        } else {
            self.range = Some(DateRange {
                from: (mode != 2).then_some(previous.from.or(previous.until).unwrap_or(start)),
                until: (mode != 1).then_some(previous.until.or(previous.from).unwrap_or(end)),
            });
            self.year = None;
            self.month = None;
            self.stage = None;
        }
    }
}
fn date_name(key: &str, n: i64) -> String {
    match key {
        "year" => crate::i18n::message("common.quick.year", &[("year", n.to_string())]),
        "month" => crate::i18n::message("common.quick.month", &[("month", n.to_string())]),
        _ => tr(match n {
            1 => "上旬",
            2 => "中旬",
            _ => "下旬",
        }),
    }
}
fn date_part(ui: &mut egui::Ui, key: &str, value: &mut Option<i64>, none: &str, max: i64) -> bool {
    let before = *value;
    egui::ComboBox::from_id_salt(key)
        .width(112.0_f32.min(ui.available_width()))
        .truncate()
        .selected_text(value.map(|n| date_name(key, n)).unwrap_or_else(|| tr(none)))
        .show_ui(ui, |ui| {
            ui.selectable_value(value, None, tr(none));
            for n in 1..=max {
                ui.selectable_value(value, Some(n), date_name(key, n));
            }
        });
    before != *value
}
fn boundary_date(ui: &mut egui::Ui, id: &str, date: &mut Date) {
    ui.push_id(id, |ui| {
        ui.label(crate::i18n::key(if id == "from" {
            "common.quick.date_start"
        } else {
            "common.quick.date_end"
        }));
        ui.horizontal_wrapped(|ui| {
            for (key, value, max) in [
                ("year", &mut date.year, 9),
                ("month", &mut date.month, 12),
                ("stage", &mut date.stage, 3),
            ] {
                ui.allocate_ui_with_layout(
                    egui::vec2(112.0, ui.spacing().interact_size.y),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        egui::ComboBox::from_id_salt(key)
                            .width(112.0_f32.min(ui.available_width()))
                            .truncate()
                            .selected_text(date_name(key, *value))
                            .show_ui(ui, |ui| {
                                for n in 1..=max {
                                    ui.selectable_value(value, n, date_name(key, n));
                                }
                            });
                    },
                );
            }
        });
    });
}
pub fn dates(ui: &mut egui::Ui, when: &mut Value, show_task: bool, names: &Names) -> bool {
    let Some(mut simple) = SimpleWhen::read(when) else {
        ui.label(crate::i18n::key("common.quick.complex_existing"));
        return false;
    };
    let before = simple.clone();
    ui.label(crate::i18n::key("common.quick.time"));
    let mut mode = simple.date_mode();
    let modes = [
        "common.quick.date_exact",
        "common.quick.date_since",
        "common.quick.date_until",
        "common.quick.date_range",
    ];
    egui::ComboBox::from_id_salt("date_mode")
        .width(240.0_f32.min(ui.available_width()))
        .truncate()
        .selected_text(crate::i18n::key(modes[mode as usize]))
        .show_ui(ui, |ui| {
            for (i, label) in modes.iter().enumerate() {
                ui.selectable_value(&mut mode, i as u8, crate::i18n::key(label));
            }
        });
    simple.set_date_mode(mode);
    if let Some(range) = &mut simple.range {
        if let Some(from) = &mut range.from {
            boundary_date(ui, "from", from);
        }
        if let Some(until) = &mut range.until {
            boundary_date(ui, "until", until);
        }
        ui.small(crate::i18n::key("common.quick.date_range_hint"));
        if range.is_reversed() {
            ui.colored_label(
                ui.visuals().error_fg_color,
                crate::i18n::key("common.quick.date_reversed"),
            );
        }
    } else {
        ui.horizontal_wrapped(|ui| {
            for (key, value, none, max) in [
                ("year", &mut simple.year, "不限年份", 9),
                ("month", &mut simple.month, "不限月份", 12),
                ("stage", &mut simple.stage, "不限旬", 3),
            ] {
                // Reserve each date control before drawing it so the parent can wrap.
                ui.allocate_ui_with_layout(
                    egui::vec2(112.0, ui.spacing().interact_size.y),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| date_part(ui, key, value, none, max),
                );
            }
        });
    }
    ui.small(crate::i18n::key("common.quick.stage_hint"));
    if show_task && !names.tasks.is_empty() {
        let title = match &simple.task {
            Some((id, state)) => crate::i18n::message(
                "common.quick.required_task",
                &[("task", names.task(id)), ("state", state_name(state))],
            ),
            None => crate::i18n::key("common.quick.prerequisite_optional"),
        };
        let mut title_job = egui::text::LayoutJob::simple(
            title.clone(),
            egui::TextStyle::Button.resolve(ui.style()),
            ui.visuals().text_color(),
            (ui.available_width() - ui.spacing().indent - ui.spacing().button_padding.x).max(0.0),
        );
        title_job.wrap.max_rows = 1;
        title_job.wrap.overflow_character = Some('…');
        let title_galley = ui.fonts_mut(|fonts| fonts.layout_job(title_job));
        let response = egui::CollapsingHeader::new(title_galley).id_salt("require_task").show(ui,|ui| {
            let mut id=simple.task.as_ref().map(|(id,_)|id.clone()).unwrap_or_default();
            crate::forms::SearchCombo::from_id_salt("required_task").width(190.0_f32.min(ui.available_width())).selected_text(if id.is_empty(){crate::i18n::key("common.quick.no_task")}else{names.task(&id)}).show_ui(ui,|ui, query| {
                if ui.selectable_value(&mut id,String::new(),crate::i18n::key("common.quick.no_task")).clicked() {ui.close();}
                for (key,name) in &names.tasks {if crate::forms::resource_matches(key, name, query) {if ui.selectable_value(&mut id,key.clone(),name).clicked() {ui.close();}}}
            });
            if id.is_empty(){simple.task=None;}
            else {
                let states=names.states.get(&id).cloned().unwrap_or_default();
                let mut value=json!({"state":simple.task.as_ref().filter(|(key,_)|key==&id).map(|(_,s)|s.clone()).unwrap_or_else(||states.first().cloned().unwrap_or_default())});
                task_state(ui,&mut value,"state","需要处于",&states);
                simple.task=Some((id,value["state"].as_str().unwrap_or("").into()));
            }
        });
        response.header_response.on_hover_text(title);
    }
    if !simple.other.is_empty() {
        ui.small(crate::i18n::message(
            "common.quick.other_conditions",
            &[("count", simple.other.len().to_string())],
        ));
    }
    if simple != before {
        *when = simple.write();
        true
    } else {
        false
    }
}
pub fn event(
    ui: &mut egui::Ui,
    e: &mut Value,
    names: &Names,
    catalog: &Catalog,
    story_ids: &[String],
    addon_mode: bool,
) {
    ui.push_id("easy", |ui| {
        let mut name = names.event(e);
        field_row(ui, "事件名称", |ui| {
            if ui
                .add(
                    egui::TextEdit::singleline(&mut name)
                        .desired_width(190.0_f32.min(ui.available_width())),
                )
                .changed()
            {
                e["name"] = json!(name);
            }
        });
        let start = e["trigger"] == "start";
        if start {
            ui.label(crate::i18n::key("common.quick.start_intro"));
        } else {
            dates(ui, &mut e["when"], true, names);
            let mut trigger = e["trigger"].as_str().unwrap_or("auto").to_owned();
            let before = trigger.clone();
            field_row(ui, "怎样遇到", |ui| {
                egui::ComboBox::from_id_salt("trigger")
                    .width(190.0_f32.min(ui.available_width()))
                    .truncate()
                    .selected_text(match trigger.as_str() {
                        "position" => crate::i18n::key("common.quick.visit"),
                        "story_entry" => crate::i18n::key("common.quick.original_trigger"),
                        "auto" => crate::i18n::key("common.quick.time_trigger"),
                        _ => trigger.clone(),
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut trigger,
                            "auto".into(),
                            crate::i18n::key("common.quick.time_trigger"),
                        );
                        ui.selectable_value(
                            &mut trigger,
                            "position".into(),
                            crate::i18n::key("common.quick.visit"),
                        );
                        ui.selectable_value(
                            &mut trigger,
                            "story_entry".into(),
                            crate::i18n::key("common.quick.original_trigger"),
                        );
                    });
            });
            if trigger != before {
                e["trigger"] = json!(trigger);
                trigger_changed(e);
            }
            if addon_mode && matches!(e["trigger"].as_str(), Some("auto" | "position")) {
                ui.small(crate::i18n::key("common.quick.original_flow_hint"));
            }
            if e["trigger"] == "position" {
                let places = catalog.options("free_position", e, &[], story_ids);
                named_choice(ui, e, "position", "地点", &places, "请选择地点");
            }
            if e["trigger"] == "story_entry" {
                story_entry_fields(ui, e, Some(names));
            }
        }
        named_choice(
            ui,
            e,
            "script",
            "播放哪段剧情",
            &names.stories,
            "请选择剧情",
        );
        if !start {
            field_row(ui, "发生概率", |ui| {
                let mut chance = e["chance"].as_f64().unwrap_or(100.0);
                if ui
                    .add(
                        egui::DragValue::new(&mut chance)
                            .range(0.0..=100.0)
                            .suffix("%"),
                    )
                    .changed()
                {
                    e["chance"] = json!(chance);
                }
            });
            let mut repeat = !e["once"].as_bool().unwrap_or(true);
            if ui
                .checkbox(&mut repeat, crate::i18n::key("common.quick.repeatable"))
                .changed()
            {
                e["once"] = json!(!repeat);
            }
            let choices = vec![
                (
                    "action".into(),
                    crate::i18n::key("common.quick.every_action"),
                ),
                ("stage".into(), crate::i18n::key("common.quick.every_stage")),
                ("month".into(), crate::i18n::key("common.quick.every_month")),
            ];
            let mut cadence = json!({"check":e.get("check").cloned().unwrap_or(json!("stage"))});
            if named_choice(
                ui,
                &mut cadence,
                "check",
                if repeat {
                    "重复发生间隔"
                } else {
                    "再次尝试间隔"
                },
                &choices,
                "每旬",
            ) {
                e["check"] = cadence["check"].clone();
            }
            if e.get("pool").is_some() {
                ui.small(crate::i18n::key("common.quick.pool_hint"));
            }
        }
        let date = SimpleWhen::read(&e["when"])
            .map(|s| s.date())
            .unwrap_or_else(|| crate::i18n::key("common.quick.advanced"));
        let mode = if start {
            crate::i18n::key("common.quick.on_start")
        } else if e["trigger"] == "position" {
            crate::i18n::key("common.quick.on_visit")
        } else if e["trigger"] == "story_entry" {
            crate::i18n::key("common.quick.original_trigger")
        } else {
            crate::i18n::key("common.quick.on_time")
        };
        ui.add_space(5.0);
        let story = names.story(e["script"].as_str().unwrap_or(""));
        if start {
            ui.label(crate::i18n::message(
                "common.quick.start_summary",
                &[("story", story)],
            ));
        } else {
            let chance = e["chance"].as_f64().unwrap_or(100.0);
            let repeat = if e["once"] == false {
                "可以重复发生"
            } else {
                "成功播放后不再发生"
            };
            ui.label(crate::i18n::message(
                "common.quick.event_summary",
                &[
                    ("date", date),
                    ("mode", mode),
                    ("chance", chance.to_string()),
                    ("story", story),
                    ("repeat", tr(repeat)),
                ],
            ));
        }
    });
}
pub fn task(ui: &mut egui::Ui, t: &mut Value, names: &Names) {
    ui.push_id("easy", |ui| {
        let mut name = t["name"].as_str().unwrap_or("新的任务").to_owned();
        field_row(ui, "任务名称", |ui| {
            if ui
                .add(
                    egui::TextEdit::singleline(&mut name)
                        .desired_width(190.0_f32.min(ui.available_width())),
                )
                .changed()
            {
                t["name"] = json!(name);
            }
        });
        crate::scenario_task_states::definitions(ui, t);
        let states = crate::scenario_task_states::states(t);
        task_state(ui, t, "initial", "开始时的状态", &states);
        let count = t["transitions"].as_array().map_or(0, Vec::len);
        if count == 0 {
            ui.small(crate::i18n::key("common.quick.task_outcome"));
        }
        let transition = crate::scenario_task_states::transition(t);
        if ui
            .add_enabled(
                transition.is_some(),
                egui::Button::new(crate::i18n::key("common.quick.add_auto")),
            )
            .clicked()
        {
            if !t["transitions"].is_array() {
                t["transitions"] = json!([]);
            }
            t["transitions"]
                .as_array_mut()
                .unwrap()
                .push(transition.unwrap());
        }
        let mut remove = None;
        for (i, r) in t
            .get_mut("transitions")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
            .enumerate()
        {
            ui.push_id(i, |ui| {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    task_state(ui, r, "from", "当前是", &states);
                    task_state(ui, r, "to", "自动变成", &states);
                    dates(ui, &mut r["when"], false, names);
                    if ui
                        .small_button(crate::i18n::key("common.quick.delete_change"))
                        .clicked()
                    {
                        remove = Some(i);
                    }
                });
            });
        }
        if let Some(i) = remove {
            t["transitions"].as_array_mut().unwrap().remove(i);
        }
    });
}
pub fn results(ui: &mut egui::Ui, e: &mut Value, names: &Names) {
    let script = e["script"].as_str().unwrap_or("").to_owned();
    let Some(outcomes) = e["outcomes"].as_object_mut() else {
        return;
    };
    ui.collapsing(crate::i18n::key("common.quick.after_story"), |ui| {
        for (code, effects) in outcomes {
            ui.push_id(code, |ui| {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.label(names.result(&script, code));
                    if names.tasks.is_empty() {
                        ui.small(crate::i18n::key("common.quick.unlinked_story"));
                    } else {
                        let mut add = String::new();
                        crate::forms::SearchCombo::from_id_salt("add_progress")
                            .width(190.0_f32.min(ui.available_width()))
                            .selected_text(crate::i18n::key("common.quick.update_task"))
                            .show_ui(ui, |ui, query| {
                                for (id, name) in &names.tasks {
                                    if !crate::forms::resource_matches(id, name, query) {
                                        continue;
                                    }
                                    if ui.selectable_value(&mut add, id.clone(), name).clicked() {
                                        ui.close();
                                    }
                                }
                            });
                        if !add.is_empty() && effects["tasks"].get(&add).is_none() {
                            if !effects["tasks"].is_object() {
                                effects["tasks"] = json!({});
                            }
                            let states = names.states.get(&add).cloned().unwrap_or_default();
                            let state = states
                                .iter()
                                .find(|s| s.as_str() == "completed" || s.as_str() == "done")
                                .cloned()
                                .or_else(|| states.last().cloned())
                                .unwrap_or_default();
                            effects["tasks"][&add] = json!(state);
                        }
                    }
                    let keys = effects["tasks"]
                        .as_object()
                        .map(|v| v.keys().cloned().collect::<Vec<_>>())
                        .unwrap_or_default();
                    for id in keys {
                        ui.push_id(&id, |ui| {
                            let states = names.states.get(&id).cloned().unwrap_or_default();
                            task_state(
                                ui,
                                &mut effects["tasks"],
                                &id,
                                &crate::i18n::message(
                                    "common.quick.task_becomes",
                                    &[("task", names.task(&id))],
                                ),
                                &states,
                            );
                            if ui
                                .small_button(crate::i18n::key("common.quick.no_update"))
                                .clicked()
                            {
                                effects["tasks"].as_object_mut().unwrap().remove(&id);
                            }
                        });
                    }
                    let actions = effects["actions"].as_array().map_or(0, Vec::len);
                    if actions > 0 {
                        ui.small(crate::i18n::message(
                            "common.quick.other_effects",
                            &[("count", actions.to_string())],
                        ));
                    }
                });
            });
        }
    });
}

/// Names in navigation are derived from the config; no new ownership is implied.
pub fn related_tasks(event: &Value) -> Vec<String> {
    fn conditions(v: &Value, out: &mut std::collections::BTreeSet<String>) {
        if v["source"] == "task" {
            if let Some(id) = v["key"].as_str() {
                out.insert(id.into());
            }
        }
        if let Some(map) = v.as_object() {
            for value in map.values() {
                conditions(value, out);
            }
        }
        if let Some(values) = v.as_array() {
            for value in values {
                conditions(value, out);
            }
        }
    }
    let mut ids = std::collections::BTreeSet::new();
    conditions(&event["when"], &mut ids);
    for modifier in event["weight_modifiers"].as_array().into_iter().flatten() {
        conditions(&modifier["when"], &mut ids);
    }
    for effects in event["outcomes"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
    {
        if let Some(tasks) = effects["tasks"].as_object() {
            ids.extend(tasks.keys().cloned());
        }
    }
    ids.into_iter().collect()
}
pub fn event_summary(e: &Value) -> String {
    if e["trigger"] == "start" {
        return crate::i18n::key("common.quick.free_start");
    }
    let date = SimpleWhen::read(&e["when"])
        .map(|s| s.date())
        .unwrap_or_else(|| crate::i18n::key("common.quick.advanced_condition"));
    let repeat = if e["once"] == false {
        crate::i18n::key("common.quick.repeat_label")
    } else {
        crate::i18n::key("common.quick.once_label")
    };
    format!("{date} · {repeat}")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn date_edits_preserve_other_conditions_and_task_requirements() {
        let raw = json!({"all":[{"source":"time","key":"month","op":"eq","value":7},{"source":"task","key":"letter","op":"eq","value":"active"},{"source":"stat","key":"money","op":"ge","value":10}]});
        let mut simple = SimpleWhen::read(&raw).unwrap();
        simple.year = Some(2);
        simple.stage = Some(1);
        let result = simple.write();
        assert!(result["all"].as_array().unwrap().contains(&raw["all"][2]));
        let read = SimpleWhen::read(&result).unwrap();
        assert_eq!(read.task, Some(("letter".into(), "active".into())));
        assert_eq!(read.date(), "第2年7月上旬");
        assert!(SimpleWhen::read(&json!({"any":[raw]})).is_none());
    }
    #[test]
    fn inclusive_date_modes_preserve_prerequisites_and_unknown_conditions() {
        let extra = json!({"any":[{"source":"stat","key":"money","op":"ge","value":10},{"source":"flag","key":"letter","op":"eq","value":1}]});
        let future =
            json!({"source":"time","key":"month","op":"eq","value":8,"future_note":"preserve me"});
        let raw = json!({"all":[{"source":"time","key":"month","op":"eq","value":7},{"source":"task","key":"letter","op":"eq","value":"active"},extra,future]});
        let mut simple = SimpleWhen::read(&raw).unwrap();
        assert_eq!(simple.date_mode(), 0);
        assert_eq!(simple.year, None); // The released recurring July rule stays recurring.
        assert_eq!(SimpleWhen::read(&simple.write()).unwrap(), simple);
        simple.set_date_mode(1);
        simple.range.as_mut().unwrap().from = Date::new(2, 3, 1);
        assert_eq!(simple.date(), "从第2年3月上旬起");
        simple.set_date_mode(3);
        simple.range.as_mut().unwrap().until = Date::new(3, 2, 3);
        let written = simple.write();
        assert!(written["all"].as_array().unwrap().contains(&extra));
        assert!(written["all"].as_array().unwrap().contains(&future));
        assert_eq!(SimpleWhen::read(&written).unwrap(), simple);
        assert_eq!(simple.task, Some(("letter".into(), "active".into())));
        assert_eq!(simple.date(), "第2年3月上旬至第3年2月下旬");
        simple.set_date_mode(2);
        assert_eq!(simple.date(), "截至第3年2月下旬");
        assert_eq!(SimpleWhen::read(&simple.write()).unwrap(), simple);
    }
    #[test]
    fn mixed_or_ambiguous_advanced_dates_are_not_reinterpreted() {
        let range = DateRange {
            from: Date::new(2, 3, 1),
            until: Date::new(3, 2, 3),
        };
        let mixed =
            json!({"all":[range.write(),{"source":"time","key":"month","op":"eq","value":7}]});
        assert!(SimpleWhen::read(&mixed).is_none());
        let lower = DateRange {
            from: Date::new(2, 3, 1),
            until: None,
        }
        .write();
        assert!(SimpleWhen::read(&json!({"all":[lower,lower]})).is_none());
        let reversed = DateRange {
            from: Date::new(3, 2, 3),
            until: Date::new(2, 3, 1),
        };
        let mut editable = SimpleWhen::read(&reversed.write()).unwrap();
        assert!(editable.range.unwrap().is_reversed());
        editable.range.as_mut().unwrap().until = Date::new(3, 3, 1);
        assert!(!SimpleWhen::read(&editable.write())
            .unwrap()
            .range
            .unwrap()
            .is_reversed());
    }
    #[test]
    fn released_150_exact_date_package_edits_to_original_entry_range_and_rejects_lua_swap() {
        use lom_core::{package, project::Project};
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../lom-core/tests/fixtures/released-1.5.0-scenario-dates.lommod");
        let original = std::fs::read(&fixture).unwrap();
        let mut project = Project::open(&fixture).unwrap();
        let scenario = project.scenario.as_mut().unwrap();
        assert_eq!(scenario["events"][0]["position"], "Center");
        let mut simple = SimpleWhen::read(&scenario["events"][0]["when"]).unwrap();
        assert_eq!(
            (simple.year, simple.month, simple.stage),
            (Some(2), Some(3), Some(1))
        );
        simple.set_date_mode(3);
        simple.range.as_mut().unwrap().until = Date::new(3, 2, 3);
        scenario["events"][0]["when"] = simple.write();
        scenario["events"][0]["trigger"] = json!("story_entry");
        trigger_changed(&mut scenario["events"][0]);
        scenario["events"][0]["target"] = json!("section_01_free_03");
        scenario["events"][0]["from"] = json!("section_01_free_start_02");
        assert_eq!(scenario["events"][0]["script"], "main");
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("edited");
        project.save_to(&folder).unwrap();
        let edited = Project::open(&folder).unwrap();
        let output = directory.path().join("updated.lommod");
        edited.export(&output).unwrap();
        let reopened = Project::open(&output).unwrap();
        assert_eq!(reopened.manifest["min_host_version"], "1.5.10");
        assert_eq!(reopened.scenario, edited.scenario);
        assert_eq!(reopened.stories, project.stories);
        let reopened_when = &reopened.scenario.as_ref().unwrap()["events"][0]["when"];
        assert_eq!(SimpleWhen::read(reopened_when).unwrap(), simple);
        assert!(simple
            .other
            .contains(&json!({"source":"stat","key":"money","op":"ge","value":10})));
        assert_eq!(std::fs::read(&fixture).unwrap(), original);
        let mut entries = package::read_package(&output).unwrap();
        entries.remove("package-content.sha256");
        entries
            .get_mut("lua/main.lua")
            .unwrap()
            .extend_from_slice(b"\nerror('unrelated Lua')\n");
        let tampered = directory.path().join("tampered.lommod");
        package::write_package(entries, &tampered).unwrap();
        assert!(Project::open(&tampered).is_err());
    }
    #[test]
    fn changing_entry_kind_preserves_dates_and_events_and_keeps_position_distinct() {
        let mut event = json!({"id":"visit","trigger":"position","position":"Door","script":"main","chance":35,
            "once":false,"when":DateRange {from:Date::new(2,3,1),until:None}.write(),"outcomes":{"completed":{}}});
        let original = event.clone();
        event["trigger"] = json!("story_entry");
        trigger_changed(&mut event);
        assert!(event.get("position").is_none());
        assert_eq!(event["target"], "");
        event["target"] = json!("chapter_target");
        event["from"] = json!("chapter_source");
        for key in ["id", "script", "chance", "once", "when", "outcomes"] {
            assert_eq!(event[key], original[key]);
        }
        event["trigger"] = json!("auto");
        trigger_changed(&mut event);
        assert!(
            event.get("target").is_none()
                && event.get("from").is_none()
                && event.get("position").is_none()
        );
        event["trigger"] = json!("position");
        trigger_changed(&mut event);
        assert_eq!(event["position"], "Center");
    }
    #[test]
    fn names_and_choice_results_are_readable_without_changing_identifiers() {
        let project = ProjectFixture::project();
        let names = Names::new(&project.stories, project.scenario.as_ref());
        assert_eq!(names.story("meeting"), "七月来信");
        assert_eq!(names.result("meeting", "accepted"), "选择「接下信件」后");
        assert_eq!(state_name("completed"), "已完成");
    }
    struct ProjectFixture;
    impl ProjectFixture {
        fn project() -> lom_core::project::Project {
            lom_core::project::Project::open(
                &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/event-addon"),
            )
            .unwrap()
        }
    }
}
