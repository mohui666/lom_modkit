use super::{egui, json, Catalog, Ui, Value};
use crate::i18n::key;

fn label(id: &str) -> String {
    key(&format!("editor.custom_flag.{id}"))
}

pub(crate) fn flag_summary(node: &Value) -> String {
    let name = node["key"].as_str().unwrap_or_default();
    let op = match node["op"].as_str().unwrap_or_default() {
        "set" | "==" => "=",
        "add" if node["value"].as_i64().is_some_and(|v| v < 0) => "",
        "add" => "+",
        ">=" => "≥",
        "<=" => "≤",
        op => op,
    };
    format!("{name} {op} {}", node["value"])
}

impl Catalog {
    // Build the cross-chapter picker only when a flag form is visible.
    pub(crate) fn prepare_custom_flags(
        &mut self,
        node: &Value,
        stories: &std::collections::BTreeMap<String, Value>,
    ) {
        if !matches!(
            node["type"].as_str(),
            Some("custom_flag" | "custom_flag_check" | "choice")
        ) {
            return;
        }
        self.custom_flags.get_or_insert_with(|| {
            let mut flags = std::collections::BTreeMap::new();
            for story in stories.values() {
                for n in story["nodes"].as_array().into_iter().flatten() {
                    for rule in lom_core::analysis::choice_conditions(n) {
                        if rule["type"] == "custom_flag_check" {
                            if let Some(key) = rule["key"].as_str().filter(|k| !k.is_empty()) {
                                flags.entry(key.to_owned()).or_insert((0, 0)).1 += 1;
                            }
                        }
                    }
                    let write = n["type"] == "custom_flag";
                    if write || n["type"] == "custom_flag_check" {
                        if let Some(key) = n["key"].as_str().filter(|key| !key.is_empty()) {
                            let count = flags.entry(key.to_owned()).or_insert((0, 0));
                            if write {
                                count.0 += 1;
                            } else {
                                count.1 += 1;
                            }
                        }
                    }
                }
            }
            flags
        });
    }

    pub(super) fn custom_flag_field(&self, ui: &mut Ui, node: &mut Value) -> bool {
        let check = node["type"] == "custom_flag_check";
        let mut name = node["key"].as_str().unwrap_or_default().to_owned();
        let mut changed = false;
        let name_id = ui.id().with(("custom-name", node["id"].as_str()));
        ui.horizontal_wrapped(|ui| {
            ui.strong(key("field.custom_flag.key"));
            if let Some(flags) = self.custom_flags.as_ref().filter(|flags| !flags.is_empty()) {
                egui::ComboBox::from_id_salt("custom_flag_names")
                    .selected_text(format!("{} ({})", label("select"), flags.len()))
                    .width(145.0)
                    .show_ui(ui, |ui| {
                        let id = ui.id().with("search");
                        let mut query = ui
                            .data_mut(|d| d.get_temp::<String>(id))
                            .unwrap_or_default();
                        if flags.len() > 6 {
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut query)
                                        .hint_text(label("search")),
                                )
                                .changed()
                            {
                                ui.data_mut(|d| d.insert_temp(id, query.clone()));
                            }
                        } else {
                            query.clear();
                        }
                        let query = query.to_lowercase();
                        for (flag, (writes, reads)) in flags {
                            if !flag.to_lowercase().contains(&query) {
                                continue;
                            }
                            let caption = format!(
                                "{flag}   ·   {} {writes}   {} {reads}",
                                label("write"),
                                label("read")
                            );
                            if ui.selectable_label(*flag == name, caption).clicked() {
                                changed |= name != *flag;
                                name.clone_from(flag);
                                ui.data_mut(|d| d.remove::<String>(id));
                            }
                        }
                    });
            }
            if !name.is_empty()
                && ui
                    .small_button(label("new"))
                    .on_hover_text(label("hint"))
                    .clicked()
            {
                name.clear();
                changed = true;
                ui.memory_mut(|m| m.request_focus(name_id));
            }
        });
        changed |= ui
            .add(
                egui::TextEdit::singleline(&mut name)
                    .id(name_id)
                    .desired_width(f32::INFINITY)
                    .hint_text(label("example")),
            )
            .changed();
        if check
            && !name.is_empty()
            && self
                .custom_flags
                .as_ref()
                .is_some_and(|flags| flags.get(&name).is_none_or(|c| c.0 == 0))
        {
            ui.colored_label(ui.visuals().warn_fg_color, label("unset"));
        }
        if changed {
            node["key"] = json!(name);
        }
        ui.small(label("scope"));
        ui.add_space(5.0);
        let presets: &[(&str, &str, i32)] = if check {
            &[("yes", ">=", 1), ("no", "<=", 0)]
        } else {
            &[
                ("on", "set", 1),
                ("off", "set", 0),
                ("+ 1", "add", 1),
                ("− 1", "add", -1),
            ]
        };
        ui.horizontal_wrapped(|ui| {
            for &(caption, op, value) in presets {
                let text = if op == "add" {
                    caption.to_owned()
                } else {
                    label(caption)
                };
                if ui
                    .selectable_label(node["op"] == op && node["value"] == value, text)
                    .clicked()
                {
                    changed |= node["op"] != op || node["value"] != value;
                    node["op"] = json!(op);
                    node["value"] = json!(value);
                }
            }
        });
        let ops: &[(&str, &str)] = if check {
            &[
                (">=", "ge"),
                ("<=", "le"),
                ("==", "eq"),
                (">", "gt"),
                ("<", "lt"),
            ]
        } else {
            &[("set", "set"), ("add", "add")]
        };
        ui.horizontal_wrapped(|ui| {
            let op = node["op"].as_str().unwrap_or_default();
            let current = ops
                .iter()
                .find(|(k, _)| *k == op)
                .map(|(_, v)| label(v))
                .unwrap_or_else(|| op.to_owned());
            egui::ComboBox::from_id_salt("custom_flag_op")
                .selected_text(current)
                .show_ui(ui, |ui| {
                    for &(k, caption) in ops {
                        changed |= ui
                            .selectable_value(&mut node["op"], json!(k), label(caption))
                            .changed();
                    }
                });
            let mut value = node["value"].as_i64().unwrap_or_default();
            if ui
                .add(egui::DragValue::new(&mut value).range(i32::MIN as i64..=i32::MAX as i64))
                .changed()
            {
                node["value"] = json!(value);
                changed = true;
            }
        });
        if check {
            if ["success", "failure"]
                .iter()
                .any(|k| node[*k].as_str().is_none_or(str::is_empty))
            {
                ui.small(label("prompt"));
            } else if node["success"] == node["failure"] {
                ui.colored_label(ui.visuals().warn_fg_color, label("same"));
            } else if ui.small_button(label("swap")).clicked() {
                let success = node["success"].take();
                node["success"] = node["failure"].take();
                node["failure"] = success;
                changed = true;
            }
        }
        ui.add_space(5.0);
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::accesskit::{Action, ActionRequest, Role};

    #[test]
    fn custom_flag_buttons_set_values_and_swap_readable_targets_in_a_narrow_panel() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut c = Catalog::new();
        let story = json!({"id":"main","start":"ask","nodes":[
            {"id":"ask","type":"custom_flag_check","key":"钥匙","op":"==","value":3,"success":"open","failure":"closed"},
            {"id":"open","type":"say","text":"门开了。"},
            {"id":"closed","type":"say","text":"门锁着。"},
            {"id":"found","type":"custom_flag","key":"钥匙","op":"set","value":1}
        ]});
        c.prepare_custom_flags(
            &story["nodes"][0],
            &std::collections::BTreeMap::from([("main".into(), story.clone())]),
        );
        let ids = ["ask", "open", "closed", "found"].map(str::to_owned);
        let draw = |node: &mut Value, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(280.0, 1300.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        c.node_form_in(ui, node, &ids, &[], &story);
                    });
                },
            )
        };
        let click = |node: &mut Value, caption: &str| {
            let output = draw(node, vec![]);
            let widgets = &output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes;
            let target = widgets
                .iter()
                .find_map(|(id, n)| {
                    (n.role() != Role::Label
                        && (n.label() == Some(caption) || n.value() == Some(caption)))
                    .then_some(*id)
                })
                .unwrap_or_else(|| panic!("Missing {caption}"));
            draw(
                node,
                vec![egui::Event::AccessKitActionRequest(ActionRequest {
                    action: Action::Click,
                    target,
                    data: None,
                })],
            );
        };
        let mut check = story["nodes"][0].clone();
        let output = draw(&mut check, vec![]);
        assert_eq!(check, story["nodes"][0]);
        let widgets = &output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes;
        for target in ["门开了", "门锁着"] {
            assert!(widgets.iter().any(|(_, n)| n.role() == Role::ComboBox
                && n.value()
                    .or_else(|| n.label())
                    .is_some_and(|s| s.contains(target))
                && n.bounds().unwrap().x1 <= 273.0));
        }
        click(&mut check, &label("swap"));
        assert_eq!(check["success"], "closed");
        assert_eq!(check["failure"], "open");
        click(&mut check, &label("yes"));
        assert_eq!(check["op"], ">=");
        assert_eq!(check["value"], 1);
        let mut write = story["nodes"][3].clone();
        click(&mut write, "− 1");
        assert_eq!(write["op"], "add");
        assert_eq!(write["value"], -1);
        click(&mut write, &label("off"));
        assert_eq!(write["op"], "set");
        assert_eq!(write["value"], 0);
        assert_eq!(write["key"], "钥匙");
    }
}
