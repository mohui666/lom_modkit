use super::*;
use crate::i18n::key;
use lom_core::dice::{applies, contribution, range, suggest, through, MAX_ROWS};

fn integer(
    ui: &mut Ui,
    row: &mut Value,
    field: &str,
    default: i64,
    limits: std::ops::RangeInclusive<i64>,
) -> bool {
    let mut n = row[field].as_i64().unwrap_or(default);
    if ui.add(egui::DragValue::new(&mut n).range(limits)).changed() {
        row[field] = json!(n);
        return true;
    }
    false
}

fn line(ui: &mut Ui, row: &mut Value, field: &str, label: &str) -> bool {
    let mut s = row[field].as_str().unwrap_or("").to_string();
    ui.label(key(label));
    if ui
        .add(egui::TextEdit::singleline(&mut s).desired_width(f32::INFINITY))
        .changed()
    {
        row[field] = json!(s);
        return true;
    }
    false
}

fn row_ui(c: &Catalog, ui: &mut Ui, row: &mut Value, scope: egui::Id) -> bool {
    let mut changed = false;
    let source = row["source"].as_str().unwrap_or("fixed").to_string();
    let mut next = source.clone();
    ui.horizontal_wrapped(|ui| {
        for name in ["fixed", "stat", "talent", "affinity"] {
            ui.selectable_value(&mut next, name.to_owned(), key(&format!("dice.{name}")));
        }
    });
    if source != next {
        row["source"] = json!(next);
        if let Some(object) = row.as_object_mut() {
            for field in ["key", "op", "threshold"] {
                object.remove(field);
            }
        }
        if next == "fixed" {
            if let Some(obj) = row.as_object_mut() {
                obj.remove("multiplier");
                obj.entry("value").or_insert(json!(1));
            }
        } else {
            row["key"] = json!("");
            row["op"] = json!(">=");
            row["threshold"] = json!(1);
        }
        changed = true;
    }
    if next != "fixed" {
        let kind = if next == "affinity" {
            "affinity_character"
        } else {
            &next
        };
        changed |= pick(
            ui,
            row,
            "key",
            &key("dice.subject"),
            c.options(kind, row, &[], &[]),
        );
    }
    if next == "affinity" {
        ui.small(key("dice.affinity_hint"));
    }
    ui.horizontal_wrapped(|ui| {
        if next != "fixed" {
            ui.label(key("dice.condition"));
            let op = row["op"].as_str().unwrap_or(">=").to_string();
            egui::ComboBox::from_id_salt("cmp")
                .width(52.)
                .selected_text(&op)
                .show_ui(ui, |ui| {
                    for cmp in [">=", ">", "<=", "<", "==", "~="] {
                        if ui.selectable_label(op == cmp, cmp).clicked() {
                            row["op"] = json!(cmp);
                            changed = true;
                        }
                    }
                });
            changed |= integer(ui, row, "threshold", 1, i32::MIN as i64..=i32::MAX as i64);
        }
    });
    ui.horizontal_wrapped(|ui| {
        if next != "fixed" {
            let scaled = row.get("multiplier").is_some();
            let mut mode = scaled;
            ui.label(key("dice.mode"));
            ui.selectable_value(&mut mode, false, key("dice.fixed"));
            ui.selectable_value(&mut mode, true, key("dice.scaled"));
            if mode != scaled {
                let obj = row.as_object_mut().unwrap();
                obj.remove(if mode { "value" } else { "multiplier" });
                row[if mode { "multiplier" } else { "value" }] = json!(1);
                changed = true;
            }
        }
        if let Some(multiplier) = row.get_mut("multiplier") {
            let mut factor = multiplier.as_f64().unwrap_or(1.);
            ui.label("×");
            if ui
                .add(
                    egui::DragValue::new(&mut factor)
                        .speed(0.01)
                        .max_decimals(2)
                        .range(-9999.0..=9999.0),
                )
                .changed()
            {
                *multiplier = json!((factor * 100.).round() / 100.);
                changed = true;
            }
        } else {
            ui.label(key("dice.delta"));
            changed |= integer(ui, row, "value", 0, -9999..=9999);
        }
    });
    if row.get("multiplier").is_some() {
        ui.small(key("dice.scale_hint"));
    }
    changed |= line(ui, row, "name", "dice.name");
    ui.collapsing(key("dice.status"), |ui| {
        changed |= line(ui, row, "status", "dice.status");
    });
    if next != "fixed" {
        let id = trial_key(scope, row);
        let mut trial = ui.data(|d| d.get_temp::<i64>(id)).unwrap_or(0);
        ui.horizontal_wrapped(|ui| {
            ui.label(key("dice.trial"));
            if ui
                .add(egui::DragValue::new(&mut trial).range(i32::MIN..=i32::MAX))
                .changed()
            {
                ui.data_mut(|d| d.insert_temp(id, trial));
            }
            let n = contribution(row, trial);
            if !applies(row, trial) {
                ui.strong(format!("{} → 0", key("dice.unmet")));
            } else if let Some(factor) = row["multiplier"].as_f64() {
                ui.strong(format!("{trial} × {factor} → {n:+}"));
            } else {
                ui.strong(format!("{} → {n:+}", key("dice.met")));
            }
        });
    }
    changed
}

fn trial_key(scope: egui::Id, row: &Value) -> egui::Id {
    scope.with((row["source"].as_str(), row["key"].as_str()))
}

fn details(
    c: &Catalog,
    ui: &mut Ui,
    node: &mut Value,
    scope: egui::Id,
    translated_row: &mut Option<RowEdit>,
) -> (bool, i64) {
    let mut changed = false;
    let mut rows = node["modifiers"].as_array().cloned().unwrap_or_default();
    ui.strong(key("field.dice.modifiers"));
    let count = rows.len();
    let mut edit = None;
    if count > 0 {
        ui.small(key("dice.details_hint"));
    }
    for (i, row) in rows.iter_mut().enumerate() {
        ui.push_id(("detail", i), |ui| {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("{}", i + 1));
                    if ui.add_enabled(i > 0, egui::Button::new("↑")).clicked() {
                        edit = Some((i, i.saturating_sub(1)));
                    }
                    if ui
                        .add_enabled(i + 1 < count, egui::Button::new("↓"))
                        .clicked()
                    {
                        edit = Some((i, i + 1));
                    }
                    if ui.small_button(key("dice.delete")).clicked() {
                        edit = Some((i, i));
                    }
                });
                changed |= row_ui(c, ui, row, scope);
            });
        });
    }
    if let Some((i, j)) = edit {
        if i == j {
            rows.remove(i);
            *translated_row = Some(RowEdit::Remove("modifiers", i));
        } else {
            rows.swap(i, j);
            *translated_row = Some(RowEdit::Swap("modifiers", i, j));
        }
        changed = true;
    }
    if ui
        .add_enabled(rows.len() < MAX_ROWS, egui::Button::new(key("dice.add")))
        .on_hover_text(key("dice.limit"))
        .clicked()
    {
        let old = node["bonus"].as_i64().unwrap_or(0);
        if rows.is_empty() && old != 0 {
            *translated_row = Some(RowEdit::PromoteBonus);
            let name = node["bonus_name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| key("dice.fixed"));
            rows.push(json!({"source":"fixed","value":old,"name":name,
                "status":node["bonus_status"].as_str().unwrap_or("")}));
            if let Some(obj) = node.as_object_mut() {
                for k in ["bonus", "bonus_name", "bonus_status"] {
                    obj.remove(k);
                }
            }
        }
        rows.push(json!({"source":"fixed","name":key("dice.fixed"),"value":1}));
        changed = true;
    }
    let total = if rows.is_empty() {
        node["bonus"].as_i64().unwrap_or(0).clamp(-9999, 9999)
    } else {
        rows.iter()
            .map(|row| {
                contribution(
                    row,
                    ui.data(|d| d.get_temp(trial_key(scope, row))).unwrap_or(0),
                )
            })
            .sum()
    };
    if changed {
        if rows.is_empty() {
            if let Some(obj) = node.as_object_mut() {
                obj.remove("modifiers");
            }
        } else {
            node["modifiers"] = Value::Array(rows);
        }
    }
    (changed, total)
}

pub(super) fn target(
    c: &Catalog,
    ui: &mut Ui,
    row: &mut Value,
    story: &Value,
    ids: &[String],
) -> bool {
    ui.label(key("dice.next"));
    target_field(c, ui, row, story, ids, "goto")
}

pub(super) fn target_field(
    c: &Catalog,
    ui: &mut Ui,
    row: &mut Value,
    story: &Value,
    ids: &[String],
    field: &str,
) -> bool {
    let mut result = None;
    let selected = row[field].as_str().unwrap_or("");
    let actors = c.options("character", &Value::Null, &[], &[]);
    let label = |i: usize| {
        let node = &story["nodes"][i];
        let name = actors
            .iter()
            .find(|(id, _)| node["character"] == *id)
            .map(|(_, name)| name.as_str())
            .unwrap_or("");
        let text = node["text"]
            .as_str()
            .unwrap_or("")
            .lines()
            .next()
            .unwrap_or("");
        let kind = c.node_label(node);
        format!(
            "{} · {} {} {}",
            i + 1,
            kind,
            name,
            text.chars().take(40).collect::<String>()
        )
    };
    let caption = ids
        .iter()
        .position(|id| id == selected)
        .map(label)
        .unwrap_or_else(|| {
            if selected.is_empty() {
                key("dice.pick")
            } else {
                selected.to_owned()
            }
        });
    resource_combo(ui, "target", &caption, |ui| {
        search_menu(ui, |ui, query| {
            let q = query.trim().to_lowercase();
            let chapter = format!(
                "{} {}",
                story["id"].as_str().unwrap_or(""),
                story["title"].as_str().unwrap_or("")
            );
            let indices: Vec<_> = ids
                .iter()
                .enumerate()
                .filter_map(|(i, id)| {
                    let node = &story["nodes"][i];
                    (q.is_empty()
                        || resource_matches(id, &chapter, &q)
                        || resource_matches(&label(i), node["text"].as_str().unwrap_or(""), &q))
                    .then_some(i)
                })
                .collect();
            egui::ScrollArea::vertical().max_height(300.).show_rows(
                ui,
                22.,
                indices.len(),
                |ui, range| {
                    for i in range.map(|r| indices[r]) {
                        if ui
                            .add(egui::Button::selectable(ids[i] == selected, label(i)).truncate())
                            .on_hover_text(format!(
                                "{chapter} · {}\n{}",
                                ids[i],
                                story["nodes"][i]["text"].as_str().unwrap_or("")
                            ))
                            .clicked()
                        {
                            result = Some(ids[i].clone());
                            ui.close();
                        }
                    }
                },
            );
        });
    });
    if let Some(id) = result.filter(|id| id != selected) {
        row[field] = json!(id);
        return true;
    }
    false
}

pub(super) fn show(
    c: &Catalog,
    ui: &mut Ui,
    node: &mut Value,
    story: &Value,
    ids: &[String],
    translated_row: &mut Option<RowEdit>,
) -> bool {
    let scope = ui.make_persistent_id(("dice-calc", story["id"].as_str(), node["id"].as_str()));
    let (mut changed, bonus) = details(c, ui, node, scope, translated_row);
    let max = node["max"].as_i64().unwrap_or(100).clamp(1, 9999);
    let (min_possible, max_possible) = range(node);
    let mut rows = node["bands"].as_array().cloned().unwrap_or_default();
    let count = rows.len();
    ui.separator();
    ui.strong(format!(
        "{} {bonus:+}   ·   {} … {}",
        key("dice.bonus"),
        bonus,
        bonus + max
    ));
    let mut low = bonus;
    let mut covered = 0;
    let mut remove = None;
    let mut edited = false;
    for (i, row) in rows.iter_mut().enumerate() {
        ui.push_id(("band", i), |ui| {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                let last = i + 1 == count;
                if !last {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(key("dice.band_upper"));
                        edited |= integer(ui, row, "upper", low, -99999..=99999);
                    });
                }
                let upper = if last {
                    max + bonus
                } else {
                    row["upper"].as_i64().unwrap_or(low)
                };
                let cum = through(max, bonus, upper);
                let hits = (cum - covered).max(0);
                if hits > 0 {
                    ui.strong(format!(
                        "{} … {}   ·   {}/{}   {:.2}%",
                        low.max(bonus),
                        upper.min(max + bonus),
                        hits,
                        max + 1,
                        100. * hits as f64 / (max + 1) as f64
                    ));
                } else {
                    ui.colored_label(ui.visuals().warn_fg_color, key("dice.impossible"));
                }
                covered = covered.max(cum);
                low = low.max(upper.saturating_add(1));
                edited |= line(ui, row, "text", "dice.text");
                edited |= target(c, ui, row, story, ids);
                if count > 2 && ui.small_button(key("dice.delete")).clicked() {
                    remove = Some(i);
                }
            });
        });
    }
    if let Some(i) = remove {
        rows.remove(i);
        *translated_row = Some(RowEdit::Remove("bands", i));
        if let Some(obj) = rows.last_mut().and_then(Value::as_object_mut) {
            obj.remove("upper");
        }
        edited = true;
    }
    if rows.len() < 4 && ui.small_button(key("dice.add_band")).clicked() {
        let floor = rows
            .iter()
            .rev()
            .nth(1)
            .and_then(|row| row["upper"].as_i64())
            .map_or(min_possible, |v| v.saturating_add(1));
        if let Some(last) = rows.last_mut() {
            last["upper"] = json!((floor.saturating_add(max_possible + max - 1)) / 2);
        }
        rows.push(json!({"text":"","goto":""}));
        edited = true;
    }
    if rows.iter().enumerate().any(|(i, row)| {
        row["goto"]
            .as_str()
            .is_some_and(|id| !id.is_empty() && rows[..i].iter().any(|other| other["goto"] == id))
    }) {
        ui.small(key("dice.one_target"));
    }
    if rows.len() >= 2 {
        let id = scope.with("band");
        let mut band = ui
            .data(|d| d.get_temp::<usize>(id))
            .unwrap_or(rows.len() - 1)
            .min(rows.len() - 1);
        ui.horizontal_wrapped(|ui| {
            ui.label(key("dice.reverse"));
            for (i, row) in rows.iter().enumerate() {
                let title = row["text"].as_str().unwrap_or("");
                if ui
                    .selectable_value(
                        &mut band,
                        i,
                        format!("{} {}", i + 1, title.chars().take(8).collect::<String>()),
                    )
                    .on_hover_text(title)
                    .changed()
                {
                    ui.data_mut(|d| d.insert_temp(id, band));
                }
            }
        });
        let id = scope.with(("percent", band));
        let mut percent = ui.data(|d| d.get_temp::<f64>(id)).unwrap_or(70.);
        if ui
            .add(egui::Slider::new(&mut percent, 0.0..=100.0).suffix("%"))
            .changed()
        {
            ui.data_mut(|d| d.insert_temp(id, percent));
        }
        if let Some(proposal) = suggest(
            &rows,
            band,
            max,
            bonus,
            (min_possible, max_possible),
            percent / 100.,
        ) {
            let real = 100. * proposal.hits as f64 / (max + 1) as f64;
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    key("dice.recommend")
                        .replace("{band}", &(proposal.boundary + 1).to_string())
                        .replace("{value}", &proposal.upper.to_string())
                        .replace("{actual}", &format!("{real:.2}"))
                        .replace("{diff}", &format!("{:+.2}", real - percent)),
                );
                if ui.button(key("dice.apply")).clicked() {
                    rows[proposal.boundary]["upper"] = json!(proposal.upper);
                    edited = true;
                }
            });
        } else {
            ui.colored_label(ui.visuals().warn_fg_color, key("dice.invalid_cuts"));
        }
    }
    ui.collapsing(key("dice.advanced"), |ui| {
        for (i, row) in rows.iter_mut().enumerate() {
            ui.push_id(("raw", i), |ui| edited |= value_editor(ui, "bands", row, 1));
        }
    });
    if edited {
        node["bands"] = Value::Array(rows);
        changed = true;
    }
    changed
}

#[test]
fn dice_affinity_switches_modes_and_previews_the_same_total() {
    let catalog = Catalog::new();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let scope = egui::Id::new("dice-test");
    let mut node = json!({"modifiers":[{"source":"affinity","key":"sister1","op":">=",
        "threshold":50,"name":"交情","value":7}]});
    let id = trial_key(scope, &node["modifiers"][0]);
    let frame = |node: &mut Value, trial: i64, events| {
        ctx.data_mut(|d| d.insert_temp(id, trial));
        let mut total = 0;
        let output = ctx.run(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    total = details(&catalog, ui, node, scope, &mut None).1;
                });
            },
        );
        (
            total,
            output.platform_output.accesskit_update.unwrap().nodes,
        )
    };
    assert_eq!(frame(&mut node, 49, vec![]).0, 0);
    let (total, nodes) = frame(&mut node, 50, vec![]);
    assert_eq!(total, 7);
    let target = nodes
        .iter()
        .find(|(_, n)| n.label().or(n.value()) == Some(key("dice.scaled").as_str()))
        .unwrap()
        .0;
    let event = egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
        action: egui::accesskit::Action::Click,
        target,
        data: None,
    });
    assert_eq!(frame(&mut node, 50, vec![event]).0, 50);
    assert!(node["modifiers"][0].get("value").is_none());
    node["modifiers"][0]["multiplier"] = json!(-0.5);
    let (total, nodes) = frame(&mut node, 55, vec![]);
    assert_eq!(total, -27);
    assert!(nodes
        .iter()
        .any(|(_, n)| n.value().or(n.label()) == Some("55 × -0.5 → -27")));
}
