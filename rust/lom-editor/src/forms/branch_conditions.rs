use super::{Catalog, Ui, Value, json, tr};
use crate::i18n::{key, message};
use eframe::egui;

pub(super) fn show(
    catalog: &Catalog,
    ui: &mut Ui,
    node: &mut Value,
    node_ids: &[String],
    story_ids: &[String],
) -> bool {
    let previous_source = node["source"].as_str().unwrap_or("mod").to_owned();
    let mut changed = catalog.field(
        ui,
        node,
        "source",
        "分支来源",
        "branch_source",
        true,
        node_ids,
        story_ids,
    );
    let add_to_single =
        node["source"] != "multiple" && ui.button(key("editor.branch.add")).clicked();
    if add_to_single {
        node["source"] = json!("multiple");
        changed = true;
    }
    if node["source"] != "multiple" {
        return changed;
    }
    if changed && node.get("conditions").is_none() {
        initialize(node, &previous_source);
    }
    if add_to_single {
        add_condition(node);
    }
    let mut mode = node["match"].as_str().unwrap_or("all").to_owned();
    ui.horizontal_wrapped(|ui| {
        for (value, label) in [("all", "editor.branch.all"), ("any", "editor.branch.any")] {
            if ui
                .selectable_value(&mut mode, value.to_owned(), key(label))
                .changed()
            {
                node["match"] = json!(mode);
                changed = true;
            }
        }
    });
    if let Some(rows) = node["conditions"].as_array_mut() {
        let mut remove = None;
        for (index, row) in rows.iter_mut().enumerate() {
            ui.push_id(("branch-condition", index), |ui| {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong(message(
                            "editor.branch.row",
                            &[("index", (index + 1).to_string())],
                        ));
                        if ui.small_button(tr("删除")).clicked() {
                            remove = Some(index);
                        }
                    });
                    changed |= edit_condition(catalog, ui, row);
                });
            });
        }
        if let Some(index) = remove {
            rows.remove(index);
            changed = true;
        }
    }
    if ui.button(key("editor.branch.add")).clicked() {
        add_condition(node);
        changed = true;
    }
    ui.separator();
    for (field, label) in [("success", "条件成立"), ("failure", "条件不成立")] {
        changed |= catalog.field(
            ui, node, field, label, "node_ref", false, node_ids, story_ids,
        );
    }
    changed
}

fn initialize(node: &mut Value, source: &str) {
    let mut condition = json!({"source":source});
    let cases = node["cases"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let first = if matches!(source, "mod" | "condition") {
        cases.iter().find(|case| case["value"] == 1)
    } else {
        cases.first()
    };
    let field = if source == "stat" { "stat" } else { "flag" };
    condition[field] = json!(node[field].as_str().unwrap_or_default());
    if !matches!(source, "mod" | "condition") {
        condition["value"] = first
            .and_then(|case| case["value"].as_i64())
            .unwrap_or(0)
            .into();
        condition["op"] = first
            .and_then(|case| case["op"].as_str())
            .unwrap_or(if source == "game" { "==" } else { ">=" })
            .into();
    }
    let success = first
        .and_then(|case| case["goto"].as_str())
        .map(str::to_owned);
    if matches!(source, "mod" | "condition") {
        if let Some(failure) = cases
            .iter()
            .find(|case| case["value"] == 2)
            .and_then(|case| case["goto"].as_str())
        {
            node["failure"] = json!(failure);
        }
    }
    if let Some(success) = success {
        node["success"] = json!(success);
    }
    node["conditions"] = json!([condition]);
}

fn add_condition(node: &mut Value) {
    let condition = json!({"source":"mod","flag":""});
    if let Some(rows) = node["conditions"].as_array_mut() {
        rows.push(condition);
    } else {
        node["conditions"] = json!([condition]);
    }
}

fn edit_condition(catalog: &Catalog, ui: &mut Ui, row: &mut Value) -> bool {
    let mut changed = catalog.field(
        ui,
        row,
        "source",
        "分支来源",
        "branch_source",
        false,
        &[],
        &[],
    );
    let source = row["source"].as_str().unwrap_or("mod").to_owned();
    if changed {
        let flag = row["flag"].as_str().unwrap_or("").to_owned();
        *row = match source.as_str() {
            "stat" => {
                json!({"source":source,"stat":super::DEFAULT_BRANCH_STAT,"op":">=","value":0})
            }
            "game" => json!({"source":source,"flag":flag,"op":"==","value":0}),
            "flag_value" => json!({"source":source,"flag":flag,"op":">=","value":0}),
            _ => json!({"source":source,"flag":flag}),
        };
    }
    if source == "stat" {
        changed |= catalog.field(ui, row, "stat", "属性", "stat", false, &[], &[]);
    } else {
        changed |= catalog.field(ui, row, "flag", "标记或条件", "line", false, &[], &[]);
    }
    if matches!(source.as_str(), "mod" | "condition") {
        let mut invert = row["invert"] == true;
        if ui
            .checkbox(&mut invert, key("editor.branch.invert"))
            .changed()
        {
            row["invert"] = json!(invert);
            changed = true;
        }
    } else {
        changed |= catalog.field(ui, row, "op", "比较", "enum:check_op", false, &[], &[]);
        changed |= catalog.field(ui, row, "value", "数值", "int", false, &[], &[]);
    }
    changed
}
