use super::{egui, json, Catalog, Ui, Value};
use crate::i18n::{key, tr};
use lom_core::validate::CHOICE_CHECKS;

fn new_rule(catalog: &Catalog, kind: &str) -> Value {
    if kind == "lover" {
        return json!({"type":"stat_check","key":"lover","op":"==","value":0});
    }
    let mut rule = catalog.schema["_NODE_DEFAULTS"][kind].clone();
    rule["type"] = json!(kind);
    if let Some(fields) = rule.as_object_mut() {
        fields.remove("success");
        fields.remove("failure");
    }
    rule
}

fn label(catalog: &Catalog, kind: &str) -> String {
    if kind == "lover" {
        key("editor.form.lover")
    } else {
        catalog.label(kind)
    }
}

fn picker(catalog: &Catalog, ui: &mut Ui, current: &str) -> Option<Value> {
    let mut result = None;
    for kind in std::iter::once("lover").chain(CHOICE_CHECKS.iter().copied()) {
        if ui
            .selectable_label(kind == current, label(catalog, kind))
            .clicked()
        {
            if kind != current {
                result = Some(new_rule(catalog, kind));
            }
            ui.close();
        }
    }
    result
}

fn edit(catalog: &Catalog, ui: &mut Ui, rule: &mut Value) -> bool {
    let kind = rule["type"].as_str().unwrap_or("").to_owned();
    if kind == "custom_flag_check" {
        return catalog.custom_flag_field(ui, rule);
    }
    if !CHOICE_CHECKS.contains(&kind.as_str()) {
        return false;
    }
    let mut changed = false;
    for field in catalog.schema["NODE_SCHEMAS"][&kind]["fields"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let name = field[0].as_str().unwrap_or("");
        let lover = kind == "stat_check" && rule["key"] == "lover";
        if matches!(name, "success" | "failure")
            || lover && matches!(name, "key" | "op")
            || kind == "flag_check"
                && (matches!(name, "op" | "value") && rule["source"] != "flag_value"
                    || name == "invert" && rule["source"] == "flag_value")
        {
            continue;
        }
        let optional = field[3] == true && !matches!(name, "op" | "value");
        let edited = ui
            .push_id(name, |ui| {
                catalog.field(
                    ui,
                    rule,
                    name,
                    field[1].as_str().unwrap_or(""),
                    field[2].as_str().unwrap_or(""),
                    optional,
                    &[],
                    &[],
                )
            })
            .inner;
        if edited && name == "source" && kind == "flag_check" {
            if let Some(obj) = rule.as_object_mut() {
                obj.remove("invert");
                obj.remove("op");
                obj.remove("value");
            }
            rule["flag"] = json!("");
            if rule["source"] == "flag_value" {
                rule["op"] = json!(">=");
                rule["value"] = json!(1);
            }
        }
        if edited && kind == "stat_check" && name == "key" && rule["key"] == "lover" {
            *rule = new_rule(catalog, "lover");
        }
        changed |= edited;
    }
    changed
}

pub(super) fn show(catalog: &Catalog, ui: &mut Ui, row: &mut Value, normal: bool) -> bool {
    let mut changed = false;
    let mut add = None;
    let mut remove = None;
    let count = row["conditions"].as_array().map_or(0, Vec::len);
    ui.horizontal_wrapped(|ui| {
        if normal && count < 16 {
            ui.menu_button(
                key(if count == 0 {
                    "unlock.add"
                } else {
                    "editor.branch.add"
                }),
                |ui| {
                    add = picker(catalog, ui, "");
                },
            )
            .response
            .on_hover_text(key("unlock.hint"));
        }
        if !normal {
            ui.colored_label(ui.visuals().warn_fg_color, key("unlock.normal"));
        }
        if count > 1 {
            let mut mode = row["match"].as_str().unwrap_or("all").to_owned();
            for (value, title) in [("all", "editor.branch.all"), ("any", "editor.branch.any")] {
                if ui
                    .selectable_value(&mut mode, value.to_owned(), key(title))
                    .changed()
                {
                    row["match"] = json!(mode);
                    changed = true;
                }
            }
        }
        if row.get("conditions").is_some() && ui.small_button(key("unlock.clear")).clicked() {
            clear(row);
            changed = true;
        }
    });
    if let Some(rule) = add {
        if let Some(rows) = row.get_mut("conditions").and_then(Value::as_array_mut) {
            rows.push(rule);
        } else {
            row["conditions"] = json!([rule]);
        }
        changed = true;
    }
    if let Some(rows) = row.get_mut("conditions").and_then(Value::as_array_mut) {
        for (i, rule) in rows.iter_mut().enumerate() {
            ui.indent(("unlock", i), |ui| {
                ui.horizontal_wrapped(|ui| {
                    let kind = if rule["type"] == "stat_check" && rule["key"] == "lover" {
                        "lover"
                    } else {
                        rule["type"].as_str().unwrap_or("")
                    };
                    let result = egui::ComboBox::from_id_salt("kind")
                        .selected_text(label(catalog, kind))
                        .show_ui(ui, |ui| picker(catalog, ui, kind));
                    if let Some(replacement) = result.inner.flatten() {
                        *rule = replacement;
                        changed = true;
                    }
                    if count > 1 && ui.small_button(tr("删除")).clicked() {
                        remove = Some(i);
                    }
                });
                changed |= edit(catalog, ui, rule);
            });
        }
        if let Some(i) = remove {
            rows.remove(i);
            if rows.len() == 1 {
                row.as_object_mut().unwrap().remove("match");
            }
            changed = true;
        }
        ui.small(key("unlock.hint"));
    }
    changed
}

fn clear(row: &mut Value) {
    if let Some(fields) = row.as_object_mut() {
        fields.remove("conditions");
        fields.remove("match");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::accesskit::{Action, ActionRequest, Role};

    #[test]
    fn choice_unlock_picker_adds_lover_and_clears_only_conditions() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let catalog = Catalog::new();
        let original = json!({"text":"送信","goto":"next","remember":"echo_letter"});
        let mut row = original.clone();
        let draw = |row: &mut Value, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(280., 950.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        show(&catalog, ui, row, true);
                    });
                },
            )
        };
        let click = |row: &mut Value, caption: &str| {
            let out = draw(row, vec![]);
            let tree = out.platform_output.accesskit_update.unwrap();
            let target = tree
                .nodes
                .iter()
                .find_map(|(id, n)| {
                    (n.role() != Role::Label
                        && (n.label() == Some(caption) || n.value() == Some(caption)))
                    .then_some(*id)
                })
                .unwrap_or_else(|| panic!("Missing {caption}"));
            draw(
                row,
                vec![egui::Event::AccessKitActionRequest(ActionRequest {
                    action: Action::Click,
                    target,
                    data: None,
                })],
            );
        };
        let _ = draw(&mut row, vec![]);
        assert_eq!(row, original);
        click(&mut row, &key("unlock.add"));
        click(&mut row, &key("editor.form.lover"));
        assert_eq!(
            row["conditions"][0],
            json!({"type":"stat_check","key":"lover","op":"==","value":0})
        );
        click(&mut row, &key("editor.branch.add"));
        click(&mut row, &catalog.label("custom_flag_check"));
        click(&mut row, &key("editor.branch.any"));
        assert_eq!(row["match"], "any");
        assert_eq!(row["conditions"][1]["type"], "custom_flag_check");
        click(&mut row, &key("unlock.clear"));
        assert_eq!(row, original);
    }
}
