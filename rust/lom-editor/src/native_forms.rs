//! Localized, purpose-oriented controls for imported vanilla commands.
use eframe::egui::{self, Ui};
use lom_core::native_instructions as instructions;
use serde_json::{json, Value};
use std::sync::OnceLock;

fn key(id: &str) -> String {
    crate::i18n::key(id)
}
fn message(id: &str, values: &[(&str, String)]) -> String {
    crate::i18n::message(id, values)
}
fn registry() -> &'static Value {
    static REGISTRY: OnceLock<Value> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        serde_json::from_str(include_str!("../data/native-api-labels.json")).unwrap()
    })
}
pub(crate) fn raw_name(value: &Value) -> String {
    match value["kind"].as_str().unwrap_or("") {
        "name" | "local" => value["name"].as_str().unwrap_or("").into(),
        "member" => format!(
            "{}.{}",
            raw_name(&value["object"]),
            value["field"].as_str().unwrap_or("")
        ),
        _ => String::new(),
    }
}
fn raw_expression(value: &Value) -> String {
    if matches!(value["kind"].as_str(), Some("name" | "local" | "member")) {
        let raw = raw_name(value);
        if !raw.starts_with('.') {
            return raw;
        }
    }
    lom_core::native_flow::expression(value).unwrap_or_else(|_| value.to_string())
}
pub(crate) fn call_name(value: &Value) -> String {
    raw_name(&value["function"])
}
fn argument_spec(function: &str, index: usize) -> &'static Value {
    &registry()[function]["args"][index]
}
fn argument_label(function: &str, index: usize) -> String {
    argument_spec(function, index)["label"]
        .as_str()
        .map(key)
        .unwrap_or_else(|| {
            message(
                "native.form.parameter",
                &[("number", (index + 1).to_string())],
            )
        })
}
fn call_title(function: &Value) -> String {
    command_title(&raw_name(function))
}
fn command_title(name: &str) -> String {
    registry()[name]["title"]
        .as_str()
        .map(key)
        .unwrap_or_else(|| message("native.summary.unknown", &[("name", name.into())]))
}

pub(crate) fn presets() -> impl Iterator<Item = (String, String)> {
    let inventory = instructions::inventory();
    let blocks = inventory["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .map(|name| {
            (
                format!("block:{name}"),
                key(&format!("native.block.{name}")),
            )
        });
    let calls = inventory["calls"]
        .as_object()
        .unwrap()
        .keys()
        .map(|name| (name.clone(), command_title(name)));
    let mut settings = inventory["flow_variables"]
        .as_array()
        .unwrap()
        .iter()
        .chain(inventory["global_targets"].as_array().unwrap())
        .filter_map(Value::as_str)
        .map(|name| {
            let id = format!("set:{name}");
            let preset = instructions::preset(&id).unwrap();
            let title = assignment_setting(&preset["operations"][0]["target"])
                .map(|(title, _)| key(title))
                .unwrap_or_else(|| message("native.palette.set", &[("name", name.into())]));
            (id, title)
        })
        .collect::<Vec<_>>();
    settings.push(("local".into(), key("native.form.local_binding")));
    settings.push(("return".into(), key("native.summary.return")));
    blocks.chain(calls).chain(settings)
}

fn operation_call_title(expression: &Value) -> String {
    let method = call_name(expression);
    if method == "runwait" && expression["args"][0]["kind"] == "call" {
        return operation_call_title(&expression["args"][0]);
    }
    if method == "setsaydialog" && matches!(
        raw_name(&expression["args"][0]).as_str(), "saydialogs.center" | "saydialogs.center2"
    ) {
        return format!("{} · {}", command_title(&method), expression_summary(&expression["args"][0]));
    }
    if method == "runblock" {
        if let Some(block) = expression["args"][1]["value"].as_str() {
            let id = format!("native.block.{block}");
            let translated = key(&id);
            if translated != id {
                return translated;
            }
        }
    }
    call_title(&expression["function"])
}

pub(crate) fn flow_variable(target: &Value) -> Option<&str> {
    if target["kind"] != "member"
        || target["field"] != "value"
        || target["object"]["kind"] != "call"
        || call_name(&target["object"]) != "getvar"
    {
        return None;
    }
    target["object"]["args"][1]["value"].as_str()
}
fn assignment_setting(target: &Value) -> Option<(&'static str, &'static str)> {
    Some(match raw_name(target).as_str() {
        "sayoptions.waitforinput" => ("native.assignment.wait_input", "toggle"),
        "sayoptions.fadewhendone" => ("native.assignment.hide_dialog", "toggle"),
        _ => match flow_variable(target)? {
            "ViewName" => ("native.assignment.background", "views"),
            "ShockPosition" => ("native.assignment.shock_target", "characters"),
            "ShockDuration" => ("native.assignment.shock_duration", ""),
            "ShakeDuration" => ("native.assignment.shake_duration", ""),
            "FlashName" => ("native.assignment.flash_color", "flash_color"),
            "FlashDuration" => ("native.assignment.flash_duration", ""),
            _ => return None,
        },
    })
}
fn assignment_value_label(target: &Value) -> String {
    key(match raw_name(target).as_str() {
        "sayoptions.waitforinput" => "native.field.wait_input",
        "sayoptions.fadewhendone" => "native.field.hide_dialog",
        _ => match flow_variable(target) {
            Some("ViewName") => "native.parameter.view",
            Some("ShockPosition") => "native.field.shock_target",
            Some("FlashName") => "native.field.flash_color",
            Some("ShockDuration" | "ShakeDuration" | "FlashDuration") => {
                "native.parameter.duration"
            }
            _ => "native.form.value",
        },
    })
}
fn operation_title(operation: &Value) -> String {
    match operation["kind"].as_str().unwrap_or("") {
        "call" => operation_call_title(&operation["expression"]),
        "assign" => {
            let target = &operation["target"];
            if let Some((title, _)) = assignment_setting(target) {
                return key(title);
            }
            if target["kind"] == "index" {
                return message(
                    "native.assignment.option",
                    &[("number", expression_summary(&target["index"]))],
                );
            }
            if operation["value"]["kind"] == "call" {
                return operation_call_title(&operation["value"]);
            }
            if raw_name(&operation["value"]) == "dicemenudialog.ResultSelection" {
                return key("native.assignment.dice_result");
            }
            if operation["value"]["kind"] == "table" {
                return key("native.assignment.prepare_options");
            }
            key("native.assignment.store_value")
        }
        "return" => key("native.summary.return"),
        other => message("native.summary.unknown", &[("name", other.into())]),
    }
}
pub fn summary(node: &Value) -> String {
    if let Some((target,true))=instructions::chapter_target(node){
        return format!("{} → {target}",key("jump.now"));
    }
    match node["type"].as_str().unwrap_or("") {
        "native_branch" => {
            let descriptor = &node["_editor"]["native_condition"];
            let expression = &node["condition"];
            let op = expression["op"].as_str().unwrap_or("");
            // Historic captions lacked the operator. Read it from the actual
            // predicate even when reopening a project with an older caption.
            match descriptor["kind"].as_str() {
                Some("choice")
                    if matches!(op, "==" | "~=")
                        && expression["right"]["value"].to_string()
                            == descriptor["index"].as_str().unwrap_or("") =>
                {
                    let labels = descriptor["labels"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(" / ");
                    message(
                        if op == "~=" {
                            "native.condition.choice_not"
                        } else {
                            "native.condition.choice"
                        },
                        &[
                            ("number", descriptor["index"].as_str().unwrap_or("").into()),
                            ("text", labels),
                        ],
                    )
                }
                Some("check")
                    if matches!(op, "==" | "~=" | ">" | ">=" | "<" | "<=")
                        && expression["right"]["kind"] == "literal" =>
                {
                    message(
                        "native.condition.check_compare",
                        &[
                            ("name", descriptor["key"].as_str().unwrap_or("").into()),
                            ("operator", operator_label(op)),
                            ("result", expression["right"]["value"].to_string()),
                        ],
                    )
                }
                _ => expression_summary(expression),
            }
        }
        "native_action" => {
            let Some(operations) = node["operations"].as_array() else {
                return key("native.summary.missing");
            };
            let Some(first) = operations.first() else {
                return key("native.summary.merge");
            };
            if let Some(block) = instructions::display_block(operations) {
                return key(&format!("native.block.{block}"));
            }
            if operations.len() == 1
                && first["target"]["kind"] == "name"
                && first["value"]["kind"] != "call"
            {
                if let Some(name) = first["target"]["name"].as_str() {
                    return message("native.palette.set", &[("name", name.into())]);
                }
            }
            if let Some(decision) = operations.iter().find_map(decision_call) {
                return decision_summary(decision, operations);
            }
            operation_title(first)
        }
        _ => String::new(),
    }
}

fn decision_call(operation: &Value) -> Option<&Value> {
    let expression = match operation["kind"].as_str()? {
        "call" => &operation["expression"],
        "assign" => &operation["value"],
        _ => return None,
    };
    [
        "choose",
        "checkpointmanager.Switch",
        "checkpointmanager.Condition",
        "checkpointmanager.Dice",
        "checkpointmanager.Position",
    ]
    .contains(&call_name(expression).as_str())
    .then_some(expression)
}

fn same_binding(left: &Value, right: &Value) -> bool {
    if left["kind"] == "local" && right["kind"] == "local" {
        return left["symbol"].is_string() && left["symbol"] == right["symbol"];
    }
    left["kind"] == "name" && right["kind"] == "name" && left["name"] == right["name"]
}

fn decision_summary(decision: &Value, operations: &[Value]) -> String {
    let method = call_name(decision);
    if method == "choose" {
        let binding = &decision["args"][0];
        let mut slots = std::collections::BTreeSet::new();
        for operation in operations.iter().filter(|op| op["kind"] == "assign") {
            if same_binding(&operation["target"], binding) && operation["value"]["kind"] == "table"
            {
                for (index, entry) in operation["value"]["entries"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                {
                    slots.insert(if entry["key"].is_null() {
                        (index + 1).to_string()
                    } else {
                        entry["key"].to_string()
                    });
                }
            }
            if operation["target"]["kind"] == "index"
                && same_binding(&operation["target"]["object"], binding)
            {
                slots.insert(operation["target"]["index"].to_string());
            }
        }
        if !slots.is_empty() {
            return message(
                "native.summary.choice_count",
                &[("count", slots.len().to_string())],
            );
        }
    }
    let title = operation_call_title(decision);
    decision["args"][0]["value"]
        .as_str()
        .map(|name| {
            message(
                "native.summary.decision",
                &[("title", title.clone()), ("name", name.to_owned())],
            )
        })
        .unwrap_or(title)
}

pub fn show(ui: &mut Ui, node: &mut Value) -> bool {
    if let Some((target,true))=instructions::chapter_target(node) {
        ui.label(format!("{} → {target}",key("jump.now")));
        return false;
    }
    match node["type"].as_str().unwrap_or("") {
        "native_branch" => edit_field(ui, &key("native.form.condition"), node, "condition", 0),
        "native_action" => {
            let Some(operations) = node.get_mut("operations").and_then(Value::as_array_mut) else {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    key("native.form.missing_operations"),
                );
                return false;
            };
            if operations.is_empty() {
                ui.label(key("native.form.merge"));
                return false;
            }
            let block = instructions::display_block(operations);
            if matches!(block, Some("view" | "view_white"))
                && (operations.len() == 1
                    || (operations.len() == 2
                        && operations[0]["value"]["kind"] == "literal"
                        && operations[0]["value"]["value"].is_string()))
            {
                let mut inherit = operations.len() == 1;
                if ui.checkbox(&mut inherit, key("native.form.inherit_view")).changed() {
                    if inherit {
                        operations.remove(0);
                    } else {
                        let mut preset = instructions::preset("set:ViewName").unwrap();
                        operations.insert(0, preset["operations"][0].take());
                    }
                    return true;
                }
                if !inherit && operations[0]["value"]["value"] == "black" {
                    ui.label(key("native.form.explicit_black"));
                }
            }
            if operations.len() > 1 && block.is_some() {
                let settings = operations.len() - 1;
                let mut changed = false;
                for (index, setting) in operations[..settings].iter_mut().enumerate() {
                    changed |= ui.push_id(index, |ui| edit_assignment(ui, setting)).inner;
                }
                return changed;
            }
            if let [operation] = operations.as_mut_slice() {
                return edit_operation(ui, operation);
            }
            // A legacy paste can be seen before the history pass expands it.
            // Never present a second, nested instruction editor.
            ui.label(key("native.form.splitting"));
            ui.ctx().request_repaint();
            false
        }
        _ => false,
    }
}

fn edit_operation(ui: &mut Ui, operation: &mut Value) -> bool {
    let changed = match operation["kind"].as_str().unwrap_or("") {
        "call" => edit_call(ui, &mut operation["expression"], 0),
        "assign" => edit_assignment(ui, operation),
        "return" => edit_field(ui, &key("native.form.return_value"), operation, "value", 0),
        _ => {
            ui.colored_label(
                ui.visuals().error_fg_color,
                key("native.form.unknown_operation"),
            );
            false
        }
    };
    if operation.get("target").is_some() || operation.get("expression").is_some() {
        ui.collapsing(key("native.form.technical"), |ui| {
            if let Some(target) = operation.get("target") {
                ui.small(key("native.form.original_target"));
                ui.monospace(raw_expression(target));
            }
            if let Some(expr) = operation.get("expression") {
                ui.small(key("native.form.original_call"));
                ui.monospace(raw_expression(expr));
            }
        });
    }
    changed
}
fn edit_assignment(ui: &mut Ui, operation: &mut Value) -> bool {
    let target = operation["target"].clone();
    if let Some((_, resource)) = assignment_setting(&target) {
        let label = assignment_value_label(&target);
        let Some(value) = operation.get_mut("value") else {
            return missing(ui, &label);
        };
        return edit_parameter(ui, &label, value, resource, None, 0);
    }
    let mut changed = false;
    if target["kind"] == "local" && target["symbol"] == target["name"] {
        changed |= edit_local_name(
            ui,
            &key("native.form.local_binding"),
            &mut operation["target"],
        );
    }
    if operation["value"]["kind"] == "call" {
        changed |= edit_call(ui, &mut operation["value"], 0);
        ui.small(key("native.form.stored_result"));
    } else {
        changed |= edit_field(ui, &key("native.form.value"), operation, "value", 0);
    }
    changed
}
fn missing(ui: &mut Ui, label: &str) -> bool {
    ui.colored_label(
        ui.visuals().error_fg_color,
        message("native.form.missing_field", &[("label", label.into())]),
    );
    false
}
fn edit_field(ui: &mut Ui, label: &str, parent: &mut Value, field: &str, depth: usize) -> bool {
    if let Some(value) = parent.get_mut(field) {
        edit_expression(ui, label, value, depth)
    } else {
        missing(ui, label)
    }
}
fn edit_expression(ui: &mut Ui, label: &str, value: &mut Value, depth: usize) -> bool {
    ui.push_id(label, |ui| {
        let changed = expression_type(ui, value);
        let composite = matches!(
            value["kind"].as_str(),
            Some("unary" | "binary" | "call" | "table" | "index")
        );
        let fields_changed = if composite && depth > 1 {
            egui::CollapsingHeader::new(format!("{label} · {}", expression_summary(value)))
                .default_open(false)
                .show(ui, |ui| expression_fields(ui, value, depth))
                .body_returned
                .unwrap_or(false)
        } else {
            ui.strong(label);
            expression_fields(ui, value, depth)
        };
        changed || fields_changed
    })
    .inner
}
fn expression_type(ui: &mut Ui, expr: &mut Value) -> bool {
    let mut selected = None;
    ui.menu_button(key("native.form.expression_type"), |ui| {
        for (label, value) in [
            ("native.value.text", json!({"kind":"literal","value":""})),
            ("native.value.number", json!({"kind":"literal","value":0})),
            ("native.value.boolean", json!({"kind":"literal","value":true})),
            ("native.form.nil", json!({"kind":"literal","value":null})),
            ("native.form.local_binding", instructions::local("result")),
            ("native.value.reference", instructions::reference("var1")),
            ("native.value.member", json!({"kind":"member","object":instructions::local("result"),"field":"value"})),
            ("native.value.index", json!({"kind":"index","object":instructions::local("result"),"index":{"kind":"literal","value":1}})),
            ("native.value.table", json!({"kind":"table","entries":[]})),
            ("native.value.unary", json!({"kind":"unary","op":"not","value":instructions::local("result")})),
            (
                "native.value.comparison",
                json!({"kind":"binary","op":"==","left":instructions::local("result"),"right":{"kind":"literal","value":0}}),
            ),
        ] {
            if ui.button(key(label)).clicked() {
                selected = Some(value);
                ui.close();
            }
        }
        ui.menu_button(key("native.value.query"), |ui| {
            for method in instructions::inventory()["values"].as_array().unwrap().iter().filter_map(Value::as_str) {
                if ui.button(command_title(method)).clicked() {
                    selected = instructions::call_template(method);
                    ui.close();
                }
            }
        });
    });
    if let Some(value) = selected {
        *expr = value;
        true
    } else {
        false
    }
}

fn edit_local_name(ui: &mut Ui, label: &str, expr: &mut Value) -> bool {
    let mut name = expr["name"].as_str().unwrap_or("").to_owned();
    ui.label(label);
    if ui.text_edit_singleline(&mut name).changed() {
        *expr = instructions::local(&name);
        return true;
    }
    false
}

fn expression_fields(ui: &mut Ui, expression: &mut Value, depth: usize) -> bool {
    match expression["kind"].as_str().unwrap_or("") {
        "literal" => edit_literal(ui, expression),
        "local" if expression["symbol"] == expression["name"] => {
            edit_local_name(ui, &key("native.form.local_binding"), expression)
        }
        "name" | "member"
            if !raw_name(expression).starts_with('.') && !has_local_root(expression) =>
        {
            let mut name = raw_name(expression);
            if ui.text_edit_singleline(&mut name).changed() {
                *expression = instructions::reference(&name);
                return true;
            }
            false
        }
        "local" => {
            ui.label(expression_summary(expression))
                .on_hover_text(raw_expression(expression));
            false
        }
        "member" => {
            let mut changed = edit_field(ui, &key("native.value.object"), expression, "object", depth + 1);
            let mut field = expression["field"].as_str().unwrap_or("").to_owned();
            ui.label(key("native.value.member"));
            if ui.text_edit_singleline(&mut field).changed() {
                expression["field"] = json!(field);
                changed = true;
            }
            changed
        }
        "index" => {
            let mut changed = edit_field(ui, &key("native.value.object"), expression, "object", depth + 1);
            changed |= edit_field(ui, &key("native.value.index"), expression, "index", depth + 1);
            changed
        }
        "unary" => {
            let mut changed = operator(ui, expression, &["not", "-", "#"]);
            changed |= edit_field(
                ui,
                &key("native.form.operand"),
                expression,
                "value",
                depth + 1,
            );
            changed
        }
        "binary" => {
            let mut changed = operator(
                ui,
                expression,
                &[
                    "==", "~=", ">", ">=", "<", "<=", "and", "or", "+", "-", "*", "/", "%", "^",
                    "..",
                ],
            );
            changed |= edit_field(ui, &key("native.form.left"), expression, "left", depth + 1);
            changed |= edit_field(
                ui,
                &key("native.form.right"),
                expression,
                "right",
                depth + 1,
            );
            changed
        }
        "call" => edit_call(ui, expression, depth),
        "table" => edit_table(ui, expression, depth),
        other => {
            ui.colored_label(
                ui.visuals().error_fg_color,
                message("native.form.unknown_expression", &[("kind", other.into())]),
            );
            false
        }
    }
}

fn has_local_root(mut expression: &Value) -> bool {
    while expression["kind"] == "member" {
        expression = &expression["object"];
    }
    expression["kind"] == "local"
}
fn edit_literal(ui: &mut Ui, expression: &mut Value) -> bool {
    let display = expression["display"].as_str().map(str::to_owned);
    let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
    match expression.get_mut("value") {
        Some(Value::String(value)) => {
            let mut text = display.unwrap_or_else(|| value.clone());
            let changed = if text.contains('\n') || text.chars().count() > 70 {
                ui.add(
                    egui::TextEdit::multiline(&mut text)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY),
                )
                .changed()
            } else {
                ui.add(egui::TextEdit::singleline(&mut text).desired_width(f32::INFINITY))
                    .changed()
            };
            if changed {
                *value = text;
                expression.as_object_mut().unwrap().remove("display");
            }
            changed
        }
        Some(Value::Bool(value)) => ui.checkbox(value, key("native.form.on")).changed(),
        Some(Value::Number(number)) => {
            if let Some(mut value) = number.as_i64() {
                if ui
                    .add_sized(size, egui::DragValue::new(&mut value))
                    .changed()
                {
                    *number = value.into();
                    return true;
                }
            } else if let Some(mut value) = number.as_u64() {
                if ui
                    .add_sized(size, egui::DragValue::new(&mut value))
                    .changed()
                {
                    *number = value.into();
                    return true;
                }
            } else if let Some(mut value) = number.as_f64() {
                if ui
                    .add_sized(size, egui::DragValue::new(&mut value))
                    .changed()
                {
                    if let Some(updated) = serde_json::Number::from_f64(value) {
                        *number = updated;
                        return true;
                    }
                }
            }
            false
        }
        Some(Value::Null) => {
            ui.label(key("native.form.nil"));
            false
        }
        _ => {
            ui.colored_label(
                ui.visuals().error_fg_color,
                key("native.form.invalid_literal"),
            );
            false
        }
    }
}
fn edit_call(ui: &mut Ui, expression: &mut Value, depth: usize) -> bool {
    let function = call_name(expression);
    if function == "luamanager.SetNextScript" {
        ui.label(key("native.form.next_original_hint"));
    }
    if function == "runwait" && expression["args"][0]["kind"] == "call" {
        let mut changed = false;
        let current = call_name(&expression["args"][0]);
        egui::ComboBox::from_id_salt("original-coroutine")
            .selected_text(command_title(&current))
            .show_ui(ui, |ui| {
                for method in instructions::inventory()["wait_only"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(Value::as_str)
                {
                    if ui
                        .selectable_label(method == current, command_title(method))
                        .clicked()
                        && method != current
                    {
                        expression["args"][0] = instructions::call_template(method).unwrap();
                        changed = true;
                    }
                }
            });
        changed |= edit_call(ui, &mut expression["args"][0], depth);
        ui.small(key("native.form.wait_completion"));
        return changed;
    }
    let center = function == "setsaydialog"
        && matches!(raw_name(&expression["args"][0]).as_str(),
            "saydialogs.center" | "saydialogs.center2");
    let owner = character_id(&expression["args"][0]).map(str::to_owned);
    let Some(arguments) = expression.get_mut("args").and_then(Value::as_array_mut) else {
        ui.colored_label(ui.visuals().error_fg_color, key("native.form.missing_args"));
        return false;
    };
    if arguments.is_empty() {
        ui.small(key("native.form.no_parameters"));
    }
    let mut changed = false;
    if center {
        ui.horizontal_wrapped(|ui| {
            for mode in ["center", "center2"] {
                changed |= ui.selectable_value(&mut arguments[0]["field"], json!(mode),
                    key(&format!("native.name.{mode}_dialog"))).changed();
            }
        });
    }
    for (index, argument) in arguments.iter_mut().enumerate() {
        let label = argument_label(&function, index);
        let resource = argument_spec(&function, index)["resource"]
            .as_str()
            .unwrap_or("");
        changed |= edit_parameter(ui, &label, argument, resource, owner.as_deref(), depth + 1);
    }
    changed
}
fn table_field(field: &str) -> Option<(&'static str, &'static str)> {
    Some(match field {
        "character" => ("native.parameter.character", "characters"),
        "portrait" => ("native.parameter.portrait", "portrait"),
        "fromPosition" => ("native.field.from_position", "positions"),
        "toPosition" => ("native.field.to_position", "positions"),
        "facing" => ("native.field.facing", "facing"),
        "fadeDuration" => ("native.parameter.fade", ""),
        "moveDuration" => ("native.field.move_duration", ""),
        "useDefaultSettings" => ("native.field.default_settings", "toggle"),
        _ => return None,
    })
}
fn edit_table(ui: &mut Ui, expression: &mut Value, depth: usize) -> bool {
    let owner = expression["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|entry| entry["key"]["value"] == "character")
        .and_then(|entry| character_id(&entry["value"]))
        .map(str::to_owned);
    let Some(entries) = expression.get_mut("entries").and_then(Value::as_array_mut) else {
        ui.colored_label(
            ui.visuals().error_fg_color,
            key("native.form.table_missing"),
        );
        return false;
    };
    if entries.is_empty() {
        ui.small(key("native.form.empty_table"));
    }
    let mut changed = false;
    let mut remove = None;
    for (index, entry) in entries.iter_mut().enumerate() {
        ui.push_id(index, |ui| {
            ui.separator();
            if let Some((label, resource)) = entry["key"]["value"].as_str().and_then(table_field) {
                if let Some(value) = entry.get_mut("value") {
                    changed |= edit_parameter(
                        ui,
                        &key(label),
                        value,
                        resource,
                        owner.as_deref(),
                        depth + 1,
                    );
                }
            } else {
                ui.small(message(
                    "native.form.entry",
                    &[("number", (index + 1).to_string())],
                ));
                if !entry["key"].is_null() {
                    changed |=
                        edit_field(ui, &key("native.form.entry_key"), entry, "key", depth + 1);
                }
                changed |= edit_field(
                    ui,
                    &key("native.form.entry_content"),
                    entry,
                    "value",
                    depth + 1,
                );
            }
            if ui.small_button(key("native.form.remove_entry")).clicked() {
                remove = Some(index);
            }
        });
    }
    if let Some(index) = remove {
        entries.remove(index);
        changed = true;
    }
    ui.horizontal_wrapped(|ui| {
        if ui.small_button(key("native.form.add_entry")).clicked() {
            entries.push(json!({"value":{"kind":"literal","value":""}}));
            changed = true;
        }
        if ui.small_button(key("native.form.add_field")).clicked() {
            entries.push(
                json!({"key":{"kind":"literal","value":""},"value":{"kind":"literal","value":""}}),
            );
            changed = true;
        }
    });
    changed
}
fn character_id(expression: &Value) -> Option<&str> {
    if expression["kind"] == "call" && call_name(expression) == "characters.Get" {
        return expression["args"][0]["value"].as_str();
    }
    if expression["kind"] == "member" {
        return character_id(&expression["object"]);
    }
    expression["value"].as_str()
}
fn character_value(expression: &mut Value) -> Option<&mut Value> {
    if expression["kind"] == "call" && call_name(expression) == "characters.Get" {
        return expression.get_mut("args")?.as_array_mut()?.get_mut(0);
    }
    if expression["kind"] == "member" {
        return character_value(expression.get_mut("object")?);
    }
    None
}
fn edit_parameter(
    ui: &mut Ui,
    label: &str,
    expression: &mut Value,
    resource: &str,
    owner: Option<&str>,
    depth: usize,
) -> bool {
    if resource == "characters" {
        if let Some(value) = character_value(expression) {
            return edit_parameter(ui, label, value, resource, owner, depth);
        }
    }
    if resource == "toggle" && expression["kind"] == "literal" {
        if let Some(value) = expression.get("value").and_then(Value::as_bool) {
            let mut selected = value;
            if ui.checkbox(&mut selected, label).changed() {
                expression["value"] = json!(selected);
                return true;
            }
            return false;
        }
        if let Some(value) = expression["value"].as_i64().filter(|n| [0, 1].contains(n)) {
            let mut selected = value == 1;
            if ui.checkbox(&mut selected, label).changed() {
                expression["value"] = json!(if selected { 1 } else { 0 });
                return true;
            }
            return false;
        }
    }
    if !resource.is_empty() && expression["kind"] == "literal" {
        let options = resource_options(resource, owner);
        if !options.is_empty() {
            ui.strong(label);
            return resource_picker(ui, label, expression, &options);
        }
    }
    if let Some(options) = reference_options(resource) {
        if options
            .iter()
            .any(|(expr, _)| raw_name(expr) == raw_name(expression))
        {
            ui.strong(label);
            let current = options
                .iter()
                .find(|(expr, _)| raw_name(expr) == raw_name(expression))
                .unwrap()
                .1
                .clone();
            let mut selected = None;
            crate::forms::resource_combo(ui, label, &current, |ui| {
                crate::forms::search_menu(ui, |ui, query| {
                    for (expr, caption) in &options {
                        if !crate::forms::resource_matches(&raw_name(expr), caption, query) {
                            continue;
                        }
                        if ui
                            .selectable_label(raw_name(expr) == raw_name(expression), caption)
                            .clicked()
                        {
                            selected = Some(expr.clone());
                            ui.close();
                        }
                    }
                })
            });
            if let Some(selected) = selected {
                *expression = selected;
                return true;
            }
            return false;
        }
    }
    edit_expression(ui, label, expression, depth)
}
fn resource_picker(
    ui: &mut Ui,
    label: &str,
    expression: &mut Value,
    options: &[(Value, String)],
) -> bool {
    let current = expression["value"].clone();
    let caption = options
        .iter()
        .find(|(id, _)| id == &current)
        .map(|(_, name)| name.clone())
        .unwrap_or_else(|| {
            message(
                "native.form.unlisted_resource",
                &[(
                    "id",
                    current
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| current.to_string()),
                )],
            )
        });
    let mut selected = None;
    crate::forms::resource_combo(ui, label, &caption, |ui| {
        crate::forms::search_menu(ui, |ui, query| {
            for (id, name) in options {
                if !crate::forms::resource_matches(&id.to_string(), name, query) {
                    continue;
                }
                if ui
                    .selectable_label(id == &current, name)
                    .on_hover_text(id.to_string())
                    .clicked()
                {
                    selected = Some(id.clone());
                    ui.close();
                }
            }
        })
    })
    .response
    .on_hover_text(current.to_string());
    if let Some(selected) = selected {
        expression["value"] = selected;
        expression.as_object_mut().unwrap().remove("display");
        return true;
    }
    if let Some(id) = current.as_str() {
        let mut manual = id.to_owned();
        let changed = egui::CollapsingHeader::new(key("native.form.manual_id"))
            .show(ui, |ui| {
                ui.add(egui::TextEdit::singleline(&mut manual).desired_width(f32::INFINITY))
                    .changed()
            })
            .body_returned
            .unwrap_or(false);
        if changed {
            expression["value"] = json!(manual);
            expression.as_object_mut().unwrap().remove("display");
            return true;
        }
    }
    false
}
fn catalog_label(category: &str, id: &str, fallback: &str) -> String {
    let value = crate::i18n::term(category, id, fallback);
    if crate::i18n::locale() == "chs" {
        crate::i18n::simplified_label(&value)
    } else {
        value
    }
}
fn resource_options(resource: &str, owner: Option<&str>) -> Vec<(Value, String)> {
    if resource == "block" {
        return [
            "out",
            "view",
            "out_white",
            "view_white",
            "out_2",
            "shock",
            "vshock",
            "shake",
            "flash",
        ]
        .iter()
        .map(|id| (json!(id), key(&format!("native.block.{id}"))))
        .collect();
    }
    if resource == "filter" {
        return [
            "stage-memory",
            "stage-dream",
            "stage-fire",
            "stage-blurdim",
            "stage-bloody",
            "stage-blur",
            "stage-sepia",
            "stage-gray-10",
            "stage-gray-30",
            "stage-gray-50",
            "stage-gray-70",
            "stage-gray-100",
        ]
        .iter()
        .map(|id| {
            (
                json!(id),
                key(&format!(
                    "native.filter.{}",
                    id.strip_prefix("stage-").unwrap()
                )),
            )
        })
        .collect();
    }
    if resource == "item" {
        let kind = match owner {
            Some("book") => "items_book",
            Some("misc") => "items_misc",
            Some("special") => "items_special",
            _ => return Vec::new(),
        };
        return resource_options(kind, None);
    }
    let values: &[(&str, &str)] = match resource {
        "scene" => &[
            ("Free", "free"),
            ("Title", "title"),
            ("Story", "story"),
            ("Combat", "combat"),
            ("Battle", "battle"),
            ("GameOver", "gameover"),
            ("End", "ending"),
            ("DemoEnd", "demoend"),
        ],
        "facing" => &[("left", "left"), ("right", "right")],
        "direction" => &[("lr", "lr"), ("rl", "rl"), ("tb", "tb"), ("bt", "bt")],
        "flash_color" => &[("white", "white"), ("red", "red"), ("black", "black")],
        "calculation" => &[("", "default"), ("center", "center"), ("mental", "mental")],
        "item_type" => &[("book", "book"), ("misc", "misc"), ("special", "special")],
        "item_change" => &[("add", "add"), ("remove", "remove")],
        _ => &[],
    };
    if !values.is_empty() {
        return values
            .iter()
            .map(|(id, label)| (json!(id), key(&format!("native.enum.{label}"))))
            .collect();
    }
    if resource == "picture_color" {
        return [(0, "white"), (1, "black"), (2, "transparent")]
            .iter()
            .map(|(id, label)| (json!(id), key(&format!("native.enum.{label}"))))
            .collect();
    }
    if resource == "dayenv" {
        return [(1, "day"), (2, "night")]
            .iter()
            .map(|(id, label)| (json!(id), key(&format!("native.enum.{label}"))))
            .collect();
    }
    let data = lom_core::validate::editor_data();
    if resource == "portrait" {
        let Some(character) = data["characters"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|c| c["id"].as_str() == owner)
        else {
            return Vec::new();
        };
        return character["portraits"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|id| (json!(id), catalog_label("portraits", id, id)))
            .collect();
    }
    let mut rows: Vec<(String, String)> = data[resource]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            if let Some(id) = row.as_str() {
                return Some((id.into(), catalog_label(resource, id, id)));
            }
            let id = row["id"].as_str()?;
            let name = row["name"].as_str().unwrap_or(id);
            Some((id.into(), catalog_label(resource, id, name)))
        })
        .collect();
    if resource == "views" {
        for (id, label) in [
            ("black", "native.name.black_view"),
            ("white", "native.name.white_view"),
            ("red", "native.name.red_view"),
        ] {
            if let Some((_, caption)) = rows.iter_mut().find(|(value, _)| value == id) {
                *caption = key(label);
            } else {
                rows.push((id.into(), key(label)));
            }
        }
    }
    crate::forms::number_duplicate_labels(&mut rows);
    rows.into_iter()
        .map(|(id, name)| (json!(id), name))
        .collect()
}
fn reference_options(resource: &str) -> Option<Vec<(Value, String)>> {
    let (object, rows): (&str, Vec<(&str, String)>) = match resource {
        "say_dialog" => (
            "saydialogs",
            vec![
                ("character", key("native.name.character_dialog")),
                ("think", key("native.name.think_dialog")),
                ("narrative", key("native.name.narrative_dialog")),
                ("center", key("native.name.center_dialog")),
                ("center2", key("native.name.center2_dialog")),
            ],
        ),
        "flowchart" => (
            "flowcharts",
            vec![
                ("view", key("native.name.view_flow")),
                ("common", key("native.name.common_flow")),
            ],
        ),
        "menu_dialog" => (
            "menudialogs",
            lom_core::validate::editor_data()["menu_dialogs"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|row| row.as_str().or_else(|| row["id"].as_str()))
                .map(|id| (id, menu_label(id)))
                .collect(),
        ),
        _ => return None,
    };
    Some(
        rows.into_iter()
            .map(|(field, label)| {
                (
                    json!({"kind":"member","object":{"kind":"name","name":object},"field":field}),
                    label,
                )
            })
            .collect(),
    )
}
fn menu_label(id: &str) -> String {
    let key_id = if id == "Dice" {
        "native.name.dice_menu".into()
    } else {
        format!("native.menu.{}", id.to_lowercase())
    };
    let translated = key(&key_id);
    if translated == key_id {
        message("native.name.unknown", &[("name", id.into())])
    } else {
        translated
    }
}
fn operator_key(operator: &str) -> &'static str {
    match operator {
        "==" => "eq",
        "~=" => "ne",
        ">" => "gt",
        ">=" => "ge",
        "<" => "lt",
        "<=" => "le",
        "and" => "and",
        "or" => "or",
        "+" => "add",
        "-" => "subtract",
        "*" => "multiply",
        "/" => "divide",
        "%" => "modulo",
        "^" => "power",
        ".." => "concat",
        "not" => "not",
        "#" => "length",
        _ => "eq",
    }
}
fn operator_label(operator: &str) -> String {
    key(&format!("native.operator.{}", operator_key(operator)))
}
fn operator(ui: &mut Ui, expression: &mut Value, options: &[&str]) -> bool {
    let current = expression["op"].as_str().unwrap_or("").to_owned();
    let mut selected = current.clone();
    egui::ComboBox::from_id_salt("operator")
        .selected_text(operator_label(&current))
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            for op in options {
                ui.selectable_value(&mut selected, (*op).into(), operator_label(op));
            }
        });
    if selected != current {
        expression["op"] = json!(selected);
        true
    } else {
        false
    }
}
fn variable_label(name: &str) -> String {
    let id = if name == "choice" || name.starts_with("choice_") {
        Some("native.name.choice_result")
    } else if name.starts_with("random_") {
        Some("native.name.random")
    } else if name.starts_with("switch_") && name.ends_with("_result") {
        Some("native.name.check_result")
    } else if name.ends_with("_result") {
        Some("native.name.dice_result")
    } else if name.starts_with("dice") {
        Some("native.name.dice_options")
    } else if name.starts_with("option") {
        Some("native.name.options")
    } else if name == "narrative" {
        Some("native.name.narrative")
    } else {
        None
    };
    if let Some(id) = id {
        return key(id);
    }
    if let Some(number) = name
        .strip_prefix("var")
        .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    {
        return message("native.name.variable", &[("number", number.into())]);
    }
    message("native.name.unknown", &[("name", name.into())])
}
fn expression_summary(expression: &Value) -> String {
    match expression["kind"].as_str().unwrap_or("") {
        "name" => variable_label(expression["name"].as_str().unwrap_or("")),
        "local" => {
            let name = expression["name"].as_str().unwrap_or("");
            let label = variable_label(name);
            if label == message("native.name.unknown", &[("name", name.into())]) {
                key("native.name.intermediate")
            } else {
                label
            }
        }
        "member" => {
            let raw = raw_name(expression);
            let fixed = match raw.as_str() {
                "saydialogs.character" => Some("native.name.character_dialog"),
                "saydialogs.think" => Some("native.name.think_dialog"),
                "saydialogs.narrative" => Some("native.name.narrative_dialog"),
                "saydialogs.center" => Some("native.name.center_dialog"),
                "saydialogs.center2" => Some("native.name.center2_dialog"),
                "flowcharts.view" => Some("native.name.view_flow"),
                "flowcharts.common" => Some("native.name.common_flow"),
                "dicemenudialog.ResultSelection" => Some("native.assignment.dice_result"),
                _ => None,
            };
            if let Some(id) = fixed {
                return key(id);
            }
            if let Some(menu) = raw.strip_prefix("menudialogs.") {
                return menu_label(menu);
            }
            if let Some((title, _)) = assignment_setting(expression) {
                return key(title);
            }
            match expression["field"].as_str().unwrap_or("") {
                "ResultCount" => key("native.name.result_count"),
                "Result" => key("native.name.result"),
                "Header" => key("native.name.header"),
                "Additions" => key("native.name.additions"),
                "State" | "holder" | "gameObject" => {
                    let label = key("native.name.holder");
                    character_id(expression)
                        .map(|id| format!("{label} · {}", catalog_label("characters", id, id)))
                        .unwrap_or(label)
                }
                _ => message(
                    "native.name.unknown",
                    &[("name", raw_expression(expression))],
                ),
            }
        }
        "index" => message(
            "native.assignment.option",
            &[("number", expression_summary(&expression["index"]))],
        ),
        "literal" => match &expression["value"] {
            Value::String(value) => expression["display"]
                .as_str()
                .unwrap_or(value)
                .chars()
                .take(70)
                .collect(),
            Value::Bool(value) => key(if *value {
                "native.enum.true"
            } else {
                "native.enum.false"
            }),
            Value::Null => key("native.form.nil"),
            other => other.to_string(),
        },
        "call" => {
            let method = call_name(expression);
            let title = operation_call_title(expression);
            let Some(first) = expression["args"].as_array().and_then(|args| args.first()) else {
                return title;
            };
            let resource = argument_spec(&method, 0)["resource"].as_str().unwrap_or("");
            let value = resource_options(resource, None)
                .into_iter()
                .find(|(id, _)| id == &first["value"])
                .map(|(_, name)| name)
                .unwrap_or_else(|| expression_summary(first));
            format!("{title} · {value}")
        }
        "table" => message(
            "native.name.list_count",
            &[(
                "count",
                expression["entries"]
                    .as_array()
                    .map_or(0, Vec::len)
                    .to_string(),
            )],
        ),
        "binary" => format!(
            "{} {} {}",
            expression_summary(&expression["left"]),
            operator_label(expression["op"].as_str().unwrap_or("")),
            expression_summary(&expression["right"])
        ),
        "unary" => format!(
            "{} {}",
            operator_label(expression["op"].as_str().unwrap_or("")),
            expression_summary(&expression["value"])
        ),
        other => message("native.form.unknown_expression", &[("kind", other.into())]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_book_picker_includes_registered_books_without_story_grants() {
        let options = resource_options("item", Some("book"));
        assert!(options.iter().any(|(id, name)| id == "8002" && name.contains("破金策")));
        assert!(options.iter().any(|(id, _)| id == "0000"));
        assert_eq!(options, resource_options("items_book", None));
    }

    #[test]
    fn every_corpus_command_parameter_and_assignment_has_semantic_labels() {
        let inventory = instructions::inventory();
        let translations: Value =
            serde_json::from_str(include_str!("../data/i18n/native.json")).unwrap();
        assert_eq!(inventory["scripts"], 2200);
        assert_eq!(inventory["calls"].as_object().unwrap().len(), 158);
        for (method, arity) in inventory["calls"].as_object().unwrap() {
            let metadata = &registry()[method];
            assert!(metadata.is_object(), "Missing command {method}");
            let title = metadata["title"].as_str().unwrap();
            assert!(translations[title].is_object(), "Missing title {title}");
            for index in 0..arity.as_u64().unwrap() as usize {
                let argument = &metadata["args"][index];
                let label = argument["label"]
                    .as_str()
                    .unwrap_or_else(|| panic!("Missing argument {method}/{index}"));
                assert!(translations[label].is_object(), "Missing parameter {label}");
            }
        }
        for variable in inventory["flow_variables"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
        {
            let target = json!({"kind":"member","field":"value","object":{"kind":"call","function":{"kind":"name","name":"getvar"},"args":[{"kind":"member","object":{"kind":"name","name":"flowcharts"},"field":if variable=="ViewName"{"view"}else{"common"}},{"kind":"literal","value":variable}]}});
            assert!(
                assignment_setting(&target).is_some(),
                "Missing assignment purpose {variable}"
            );
        }
        for field in inventory["table_fields"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
        {
            assert!(table_field(field).is_some(), "Missing table field {field}");
        }
        for block in inventory["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
        {
            assert!(
                translations[format!("native.block.{block}")].is_object(),
                "Missing block {block}"
            );
        }
    }

    #[test]
    fn native_messages_cover_four_locales_and_preserve_placeholders() {
        let translations: Value =
            serde_json::from_str(include_str!("../data/i18n/native.json")).unwrap();
        let parameter = regex::Regex::new(r"\{([A-Za-z_][A-Za-z_0-9]*)\}").unwrap();
        for (name, entry) in translations.as_object().unwrap() {
            let baseline = parameter
                .captures_iter(entry["chs"].as_str().unwrap())
                .map(|m| m[1].to_owned())
                .collect::<std::collections::BTreeSet<_>>();
            for locale in crate::i18n::LOCALES {
                let template = entry[locale]
                    .as_str()
                    .unwrap_or_else(|| panic!("Missing {locale}/{name}"));
                assert!(!template.trim().is_empty(), "Empty {locale}/{name}");
                let placeholders = parameter
                    .captures_iter(template)
                    .map(|m| m[1].to_owned())
                    .collect::<std::collections::BTreeSet<_>>();
                assert_eq!(
                    placeholders, baseline,
                    "Placeholder mismatch {locale}/{name}"
                );
                let arguments = baseline
                    .iter()
                    .map(|key| (key.as_str(), format!("value_{key}")))
                    .collect::<Vec<_>>();
                let output = crate::i18n::message_for_locale(name, &arguments, locale);
                assert!(!output.starts_with("native."), "Unresolved {locale}/{name}");
                assert!(
                    !parameter.is_match(&output),
                    "Unreplaced placeholder {locale}/{name}"
                );
            }
        }
    }

    #[test]
    fn imported_center_line_exposes_a_font_switch_without_rewriting_other_calls() {
        let mut node = json!({"type":"native_action","operations":[
            {"kind":"call","expression":{"kind":"call","function":{"kind":"name","name":"setsaydialog"},"args":[{"kind":"member","object":{"kind":"name","name":"saydialogs"},"field":"center"}]}},
            {"kind":"call","expression":{"kind":"call","function":{"kind":"name","name":"setcharacter"},"args":[{"kind":"name","name":"narrative"}]}},
            {"kind":"call","expression":{"kind":"call","function":{"kind":"name","name":"say"},"args":[{"kind":"literal","value":"测试"}]}}
        ]});
        node["id"] = json!("original_741");
        let mut story = json!({"nodes":[node]});
        assert_eq!(instructions::split_imported_actions(&mut story), 1);
        assert_eq!(story["nodes"].as_array().unwrap().len(), 3);
        let mut node = story["nodes"][0].clone();
        let before = node.clone();
        let context = egui::Context::default();
        context.enable_accesskit();
        let (output, changed) = frame(&context, &mut node, vec![]);
        assert!(!changed);
        assert_eq!(node, before);
        let update = output.platform_output.accesskit_update.unwrap();
        let (_, button) = update.nodes.iter().find(|(_, n)| n.label().is_some_and(|s| s.contains("行书"))).unwrap();
        let b = button.bounds().unwrap();
        let pos = egui::pos2(((b.x0+b.x1)/2.) as f32, ((b.y0+b.y1)/2.) as f32);
        let click = |pressed| egui::Event::PointerButton { pos, button:egui::PointerButton::Primary, pressed, modifiers:egui::Modifiers::NONE };
        let _ = frame(&context, &mut node, vec![egui::Event::PointerMoved(pos), click(true)]);
        let _ = frame(&context, &mut node, vec![click(false)]);
        let mut expected = before;
        expected["operations"][0]["expression"]["args"][0]["field"] = json!("center2");
        assert_eq!(node,expected);
    }

    #[test]
    fn normal_settings_show_purposes_and_preserve_resource_ids() {
        let mut node = json!({"type":"native_action","operations":[
            {"kind":"assign","target":{"kind":"member","object":{"kind":"name","name":"sayoptions"},"field":"waitforinput"},"value":{"kind":"literal","value":true}},
            {"kind":"assign","target":{"kind":"member","object":{"kind":"name","name":"sayoptions"},"field":"fadewhendone"},"value":{"kind":"literal","value":false}},
            {"kind":"assign","target":{"kind":"member","field":"value","object":{"kind":"call","function":{"kind":"name","name":"getvar"},"args":[{"kind":"member","object":{"kind":"name","name":"flowcharts"},"field":"view"},{"kind":"literal","value":"ViewName"}]}},"value":{"kind":"literal","value":"room_night"}}
        ]});
        node["id"] = json!("start");
        let mut story = json!({"nodes":[node]});
        instructions::split_imported_actions(&mut story);
        let mut text = String::new();
        for node in story["nodes"].as_array_mut().unwrap() {
            text.push_str(&summary(node));
            let before = node.clone();
            let context = egui::Context::default();
            context.enable_accesskit();
            let (output, changed) = frame(&context, node, vec![]);
            assert!(!changed);
            assert_eq!(*node, before);
            for (_, item) in output.platform_output.accesskit_update.unwrap().nodes {
                if let Some(label) = item.label() {
                    text.push_str(label);
                }
            }
        }
        for expected in ["等待玩家确认后继续", "对白结束后收起", "设置场景背景"]
        {
            assert!(text.contains(expected), "{text}");
        }
        for hidden in ["sayoptions", "ViewName", "所属对象", "字段 value"] {
            assert!(!text.contains(hidden), "{text}");
        }
        let views = resource_options("views", None);
        let mut matches = views.iter().filter(|(id, _)| id == "room_night");
        let (_, label) = matches.next().expect("original room ID");
        assert!(matches.next().is_none(), "duplicate room ID");
        assert_ne!(label, "room_night");
        assert!(label.contains("夜"));
        let menus = reference_options("menu_dialog").unwrap();
        assert!(menus
            .iter()
            .any(|(expr, _)| raw_name(expr) == "menudialogs.Options"));
        assert!(menus.iter().all(|(expr, _)| expr["kind"] == "member"));
    }

    #[test]
    fn numeric_switches_and_resource_selection_write_original_value_types() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut toggle = json!({"type":"native_action","operations":[{"kind":"call","expression":{"kind":"call","function":{"kind":"member","object":{"kind":"name","name":"luamanager"},"field":"SetEnableActions"},"args":[{"kind":"literal","value":1}]}}]});
        let (output, _) = frame(&context, &mut toggle, vec![]);
        let checkbox = output
            .platform_output
            .accesskit_update
            .unwrap()
            .nodes
            .iter()
            .find(|(_, n)| n.role() == egui::accesskit::Role::CheckBox)
            .unwrap()
            .0;
        let (_, changed) = frame(
            &context,
            &mut toggle,
            vec![egui::Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::Click,
                    target: checkbox,
                    data: None,
                },
            )],
        );
        assert!(changed);
        assert_eq!(toggle["operations"][0]["expression"]["args"][0]["value"], 0);

        let context = egui::Context::default();
        context.enable_accesskit();
        let mut background = json!({"type":"native_action","operations":[{"kind":"assign","target":{"kind":"member","field":"value","object":{"kind":"call","function":{"kind":"name","name":"getvar"},"args":[{"kind":"member","object":{"kind":"name","name":"flowcharts"},"field":"view"},{"kind":"literal","value":"ViewName"}]}},"value":{"kind":"literal","value":"room_night"}}]});
        let (output, _) = frame(&context, &mut background, vec![]);
        let combo = output
            .platform_output
            .accesskit_update
            .unwrap()
            .nodes
            .iter()
            .find(|(_, n)| n.role() == egui::accesskit::Role::ComboBox)
            .unwrap()
            .0;
        let (output, _) = frame(
            &context,
            &mut background,
            vec![egui::Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::Click,
                    target: combo,
                    data: None,
                },
            )],
        );
        let caption = key("native.name.black_view");
        let option = output
            .platform_output
            .accesskit_update
            .unwrap()
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(caption.as_str()))
            .unwrap()
            .0;
        let (_, changed) = frame(
            &context,
            &mut background,
            vec![egui::Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::Click,
                    target: option,
                    data: None,
                },
            )],
        );
        assert!(changed);
        assert_eq!(background["operations"][0]["value"]["value"], "black");
    }

    #[test]
    fn decision_groups_and_descriptors_take_precedence_over_setup() {
        let group = json!({"type":"native_action","operations":[
            {"kind":"assign","target":{"kind":"local","name":"option_001","symbol":"v0"},"value":{"kind":"table","entries":[]}},
            {"kind":"assign","target":{"kind":"index","object":{"kind":"local","name":"option_001","symbol":"v0"},"index":{"kind":"literal","value":1}},"value":{"kind":"literal","value":"O_1","display":"向左"}},
            {"kind":"assign","target":{"kind":"index","object":{"kind":"local","name":"option_001","symbol":"v0"},"index":{"kind":"literal","value":2}},"value":{"kind":"literal","value":"O_2","display":"向右"}},
            {"kind":"assign","target":{"kind":"local","name":"choice_option_001","symbol":"v1"},"value":{"kind":"call","function":{"kind":"name","name":"choose"},"args":[{"kind":"local","name":"option_001","symbol":"v0"}]}}
        ]});
        assert_eq!(summary(&group), "显示原版选项 · 已配置 2 项");
        let mut descriptor = json!({
            "type":"native_branch",
            "condition":{"kind":"binary","op":"==","left":{"kind":"local","name":"choice","symbol":"v1"},
                         "right":{"kind":"literal","value":2}},
            "_editor":{"native_condition":{"kind":"choice","index":"2","labels":["向右"]}}
        });
        assert_eq!(summary(&descriptor), "选择第 2 项 · 向右");
        descriptor["condition"]["op"] = json!("~=");
        assert_eq!(summary(&descriptor), "未选择第 2 项 · 向右");
        descriptor["_editor"]["native_condition"] =
            json!({"kind":"check","key":"flag","result":"2"});
        descriptor["condition"]["op"] = json!(">=");
        assert_eq!(
            summary(&descriptor),
            message(
                "native.condition.check_compare",
                &[
                    ("name", "flag".into()),
                    ("operator", operator_label(">=")),
                    ("result", "2".into())
                ]
            )
        );
        for locale in crate::i18n::LOCALES {
            let output = crate::i18n::message_for_locale(
                "native.condition.choice",
                &[("number", "2".into()), ("text", "向右".into())],
                locale,
            );
            assert!(output.contains('2'));
            assert!(output.contains("向右"));
            assert!(!output.contains("{number}"));
        }
    }

    fn frame(
        context: &egui::Context,
        node: &mut Value,
        events: Vec<egui::Event>,
    ) -> (egui::FullOutput, bool) {
        let mut changed = false;
        let output = context.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(700.0, 1500.0),
                )),
                events,
                ..Default::default()
            },
            |context| {
                egui::CentralPanel::default().show(context, |ui| changed = show(ui, node));
            },
        );
        (output, changed)
    }

    #[test]
    fn old_black_view_is_preserved_until_the_author_selects_inherit() {
        for preset in ["block:view_white", "block:view"] {
            let context = egui::Context::default();
            context.enable_accesskit();
            let mut node = instructions::preset(preset).unwrap();
            node["id"] = json!("reveal");
            node["goto"] = json!("end");
            let inherited = node.clone();
            let black = instructions::preset("set:ViewName").unwrap();
            node["operations"].as_array_mut().unwrap().insert(0, black["operations"][0].clone());
            let original = node.clone();
            for expected in [&inherited, &original] {
                let before = node.clone();
                let (output, changed) = frame(&context, &mut node, vec![]);
                assert!(!changed);
                assert_eq!(node, before);
                let caption = key("native.form.inherit_view");
                let checkbox = output.platform_output.accesskit_update.unwrap().nodes
                    .iter().find(|(_, n)| n.label() == Some(caption.as_str())).unwrap().0;
                let (_, changed) = frame(
                    &context,
                    &mut node,
                    vec![egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
                        action: egui::accesskit::Action::Click,
                        target: checkbox,
                        data: None,
                    })],
                );
                assert!(changed);
                assert_eq!(&node, expected);
                let story = json!({"id":"main","start":"base","nodes":[
                    {"id":"base","type":"scene","view":"center"}, node,
                    {"id":"end","type":"end"}
                ]});
                let state = crate::preview::simulate(&story, "reveal");
                assert_eq!(state["view"], if expected == &inherited { "center" } else { "black" });
            }
        }
    }

    #[test]
    fn opening_parameter_forms_preserves_expressions_and_unknown_fields() {
        let expressions = [
            json!({"kind":"literal","value":"O_KEY","display":"原版选项文字"}),
            json!({"kind":"literal","value":17}),
            json!({"kind":"literal","value":18446744073709551615u64}),
            json!({"kind":"literal","value":1.25}),
            json!({"kind":"literal","value":true}),
            json!({"kind":"literal","value":null}),
            json!({"kind":"name","name":"narrative"}),
            json!({"kind":"local","name":"choice","symbol":"v7"}),
            json!({"kind":"member","object":{"kind":"name","name":"sayoptions"},"field":"waitforinput"}),
            json!({"kind":"index","object":{"kind":"local","name":"options","symbol":"v0"},"index":{"kind":"literal","value":1}}),
            json!({"kind":"unary","op":"not","value":{"kind":"literal","value":true}}),
            json!({"kind":"binary","op":"==","left":{"kind":"local","name":"choice","symbol":"v1"},"right":{"kind":"literal","value":1}}),
            json!({"kind":"call","function":{"kind":"name","name":"choose"},"args":[{"kind":"local","name":"options","symbol":"v0"}]}),
            json!({"kind":"table","entries":[{"key":null,"value":{"kind":"literal","value":"选项甲"}}]}),
            json!({"kind":"unknown","preserve":true}),
        ];
        for expression in expressions {
            let mut node = json!({"id":"branch","type":"native_branch","condition":expression,"success":"a","failure":"b","_editor":{"vanilla_origin":4}});
            let before = node.clone();
            let (_, changed) = frame(&egui::Context::default(), &mut node, vec![]);
            assert!(!changed);
            assert_eq!(node, before);
        }
        for mut node in [
            json!({"type":"native_branch"}),
            json!({"type":"native_action"}),
            json!({"type":"native_action","operations":[]}),
            json!({"type":"native_action","operations":[{"kind":"assign"}]}),
        ] {
            let before = node.clone();
            let (_, changed) = frame(&egui::Context::default(), &mut node, vec![]);
            assert!(!changed);
            assert_eq!(node, before);
        }
    }

    #[test]
    fn editing_literal_parameters_keeps_bindings_and_flow_targets() {
        let node = json!({"id":"action","type":"native_action","goto":"next","_editor":{"vanilla_origin":3},"operations":[
            {"kind":"call","expression":{"kind":"call","function":{"kind":"member","object":{"kind":"name","name":"luamanager"},"field":"SetNextScript"},"args":[{"kind":"literal","value":"OLD","display":"原版文字"}]}},
            {"kind":"assign","target":{"kind":"local","name":"enabled","symbol":"v3"},"value":{"kind":"literal","value":true}}
        ]});
        let mut story = json!({"nodes":[node]});
        instructions::split_imported_actions(&mut story);
        let mut node = story["nodes"][0].clone();
        assert_eq!(node["_editor"]["vanilla_origin"], 3);
        assert!(node.get("goto").is_none());
        let mut expected = node.clone();
        let context = egui::Context::default();
        context.enable_accesskit();
        let (output, changed) = frame(&context, &mut node, vec![]);
        assert!(!changed);
        let nodes = &output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes;
        let input = nodes
            .iter()
            .find(|(_, node)| node.role() == egui::accesskit::Role::TextInput)
            .unwrap();
        let bounds = input.1.bounds().unwrap();
        assert!(bounds.x1 - bounds.x0 > 600.0);
        let input = input.0;
        let (_, changed) = frame(
            &context,
            &mut node,
            vec![
                egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::Focus,
                    target: input,
                    data: None,
                }),
                egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers {
                        command: true,
                        ..Default::default()
                    },
                },
                egui::Event::Key {
                    key: egui::Key::Backspace,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                },
                egui::Event::Text("NEW".into()),
            ],
        );
        assert!(changed);
        expected["operations"][0]["expression"]["args"][0]["value"] = json!("NEW");
        expected["operations"][0]["expression"]["args"][0]
            .as_object_mut()
            .unwrap()
            .remove("display");
        assert_eq!(node, expected);
        let mut node = story["nodes"][1].clone();
        assert_eq!(node["goto"], "next");
        let mut expected = node.clone();
        let context = egui::Context::default();
        context.enable_accesskit();
        let (output, _) = frame(&context, &mut node, vec![]);
        let nodes = output.platform_output.accesskit_update.unwrap().nodes;
        let checkbox = nodes
            .iter()
            .find(|(_, node)| node.role() == egui::accesskit::Role::CheckBox)
            .unwrap()
            .0;
        let (_, changed) = frame(
            &context,
            &mut node,
            vec![egui::Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::Click,
                    target: checkbox,
                    data: None,
                },
            )],
        );
        assert!(changed);
        expected["operations"][0]["value"]["value"] = json!(false);
        assert_eq!(node, expected);
        assert_eq!(
            summary(&json!({"type":"native_action","operations":[]})),
            "分支汇合"
        );
        assert_eq!(
            summary(
                &json!({"type":"native_branch","condition":{"kind":"binary","op":"==","left":{"kind":"local","name":"choice","symbol":"v1"},"right":{"kind":"literal","value":2}}})
            ),
            "所选选项 等于 2"
        );
    }
}
