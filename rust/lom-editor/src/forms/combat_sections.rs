//! Keep common duel settings visible and disclose the remaining parameters by task.
use super::*;

const GROUPS: [(&str, &[&str]); 7] = [
    ("editor.combat.round_settings", &["round_limit", "draw", "round_dialogues"]),
    (
        "usability.combat.opponent",
        &[
            "stamina_power",
            "strength",
            "internal",
            "dexterity",
            "talking",
            "defence",
            "sword",
            "fist",
            "martial_weapon",
            "mental",
            "weapon_poison_value",
            "weapon_paralyzed_value",
            "poison_resist",
            "paralyzed_resist",
            "disposition",
            "behaviour",
            "karma",
            "training",
        ],
    ),
    (
        "usability.combat.modifiers",
        &[
            "attack_damage_addition",
            "defence_addition",
            "ultimate_damage_rate",
            "attack_dice_addition",
            "weapon_damage_addition",
            "weapon_dice_addition",
            "weapon_hit_addition",
            "attack_parry_addition",
            "block_dodge_addition",
            "block_parry_addition",
        ],
    ),
    (
        "usability.combat.player",
        &[
            "player_max_health",
            "player_health",
            "player_max_stamina",
            "player_stamina",
            "player_stamina_power",
            "player_strength",
            "player_internal",
            "player_dexterity",
            "player_talking",
            "player_defence",
            "player_sword",
            "player_fist",
            "player_martial_weapon",
            "player_mental",
            "player_poison_resist",
            "player_paralyzed_resist",
            "player_disposition",
            "player_behaviour",
            "player_karma",
            "player_training",
        ],
    ),
    ("usability.combat.effects", &["player_effects", "enemy_effects"]),
    (
        "usability.combat.skills",
        &[
            "talents",
            "player_talents",
            "player_supports",
            "enemy_supports",
            "player_skills",
            "enemy_skills",
        ],
    ),
    (
        "usability.combat.behavior",
        &[
            "talk_rate",
            "attack_rate",
            "weapon_rate",
            "ultimate_rate",
            "block_rate",
        ],
    ),
];

pub(super) fn show(
    catalog: &Catalog,
    ui: &mut Ui,
    node: &mut Value,
    fields: &[Value],
    node_ids: &[String],
    story_ids: &[String],
    translated_row: &mut Option<RowEdit>,
) -> bool {
    let mut changed = false;
    let mut draw = |ui: &mut Ui, node: &mut Value, field: &Value| {
        match field[0].as_str() {
            Some("round_limit") => return round_limit(ui, node),
            Some("round_dialogues") => return round_dialogues(catalog, ui, node, translated_row),
            Some("draw") if node.get("round_limit").is_none() && node.get("draw").is_none() => {
                return false;
            }
            _ => {}
        }
        catalog.field(
            ui,
            node,
            field[0].as_str().unwrap(),
            field[1].as_str().unwrap(),
            field[2].as_str().unwrap(),
            field[3].as_bool().unwrap_or(false),
            node_ids,
            story_ids,
        )
    };
    ui.strong(crate::i18n::key("usability.combat.common"));
    for field in fields.iter().filter(|field| {
        !LAYOUT.contains(&field[0].as_str().unwrap_or("")) && !GROUPS
            .iter()
            .any(|(_, keys)| keys.contains(&field[0].as_str().unwrap()))
    }) {
        changed |= draw(ui, node, field);
        if field[0] == "character" {
            ui.small(crate::i18n::key("usability.combat.roles"));
        }
        if field[0] == "background" {
            changed |= layout_controls(ui, node);
            ui.small(crate::i18n::key("editor.combat.background_hint"));
        }
    }
    let problem = ui
        .ctx()
        .data(|data| data.get_temp::<String>(egui::Id::new("problem-field")));
    for (title, keys) in GROUPS {
        let count = keys.iter().filter(|key| node.get(**key).is_some()).count();
        let label = if count == 0 {
            crate::i18n::key(title)
        } else {
            crate::i18n::message(
                "usability.combat.configured",
                &[
                    ("group", crate::i18n::key(title)),
                    ("count", count.to_string()),
                ],
            )
        };
        egui::CollapsingHeader::new(label)
            .id_salt(("combat-section", node["id"].as_str().unwrap_or(""), title))
            .open(
                problem
                    .as_deref()
                    .filter(|key| keys.contains(key))
                    .map(|_| true),
            )
            .show(ui, |ui| {
                for field in fields
                    .iter()
                    .filter(|field| keys.contains(&field[0].as_str().unwrap()))
                {
                    changed |= draw(ui, node, field);
                }
            });
    }
    changed
}

const LAYOUT: [&str; 9] = [
    "enemy_width",
    "enemy_height",
    "enemy_scale",
    "enemy_x",
    "enemy_y",
    "background_width",
    "background_height",
    "background_x",
    "background_y",
];

fn layout_controls(ui: &mut Ui, node: &mut Value) -> bool {
    use crate::i18n::key;
    let custom = node["character"]
        .as_str()
        .is_some_and(|id| id.starts_with("user:"));
    let mut changed = false;
    let problem = ui
        .ctx()
        .data(|data| data.get_temp::<String>(egui::Id::new("problem-field")));
    egui::CollapsingHeader::new(key("combat.layout"))
        .id_salt(("combat-layout", node["id"].as_str().unwrap_or(""), custom))
        .default_open(custom || LAYOUT.iter().any(|field| node.get(*field).is_some()))
        .open(problem.as_deref().filter(|field| LAYOUT.contains(field)).map(|_| true))
        .show(ui, |ui| {
            for (actor, fields) in [(true, &LAYOUT[..5]), (false, &LAYOUT[5..])] {
                if actor && !custom {
                    ui.small(key("combat.official"));
                    if !fields.iter().any(|field| node.get(*field).is_some()) {
                        continue;
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    ui.strong(key(if actor {
                        "combat.actor"
                    } else {
                        "combat.scene"
                    }));
                    let fit = actor && custom && ui.small_button(key("combat.fit")).clicked();
                    let reset = ui.small_button(key("combat.reset")).clicked();
                    if fit || reset {
                        if let Some(object) = node.as_object_mut() {
                            for &field in fields {
                                if reset || !matches!(field, "enemy_width" | "enemy_height") {
                                    changed |= object.remove(field).is_some();
                                }
                            }
                        }
                    }
                });
                if actor && !custom {
                    continue;
                }
                egui::Grid::new(("combat-dimensions", actor)).show(ui, |ui| {
                    for &field in fields {
                        let offset = field.ends_with("_x") || field.ends_with("_y");
                        let mut n = node[field].as_i64().unwrap_or(if offset { 0 } else { 100 });
                        ui.label(key(&format!("field.combat.{field}")));
                        if ui
                            .add(
                                egui::DragValue::new(&mut n)
                                    .range(if offset { -200..=200 } else { 10..=400 })
                                    .suffix("%"),
                            )
                            .changed()
                        {
                            node[field] = json!(n);
                            changed = true;
                        }
                        ui.end_row();
                    }
                });
            }
            ui.small(key("combat.layer_hint"));
        });
    changed
}

fn round_limit(ui: &mut Ui, node: &mut Value) -> bool {
    use crate::i18n::key;
    let mut enabled = node.get("round_limit").is_some();
    let mut limit = node["round_limit"].as_i64().unwrap_or_else(|| {
        node["round_dialogues"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|line| line["round"].as_i64())
            .max()
            .unwrap_or(1)
    });
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        changed |= ui.checkbox(&mut enabled, key("editor.combat.round_limit")).changed();
        if enabled {
            changed |= ui
                .add(egui::DragValue::new(&mut limit).range(1..=i64::from(i32::MAX)))
                .changed();
        }
    });
    if changed {
        if enabled {
            node["round_limit"] = json!(limit);
        } else if let Some(fields) = node.as_object_mut() {
            fields.remove("round_limit");
            fields.remove("draw");
        }
    }
    if enabled {
        ui.small(key("editor.combat.round_end_hint"));
    }
    changed
}

fn round_dialogues(catalog: &Catalog, ui: &mut Ui, node: &mut Value, translated_row: &mut Option<RowEdit>) -> bool {
    use crate::i18n::key;
    const SPEAKERS: [(&str, &str); 4] = [
        ("player", "editor.combat.dialogue_player"),
        ("enemy", "editor.combat.dialogue_enemy"),
        ("player_guest", "editor.combat.dialogue_player_guest"),
        ("enemy_guest", "editor.combat.dialogue_enemy_guest"),
    ];
    ui.small(key("editor.combat.round_dialogue_hint"));
    let mut lines = node["round_dialogues"].as_array().cloned().unwrap_or_default();
    let mut removed = None;
    let mut changed = false;
    for (index, line) in lines.iter_mut().enumerate() {
        ui.push_id(("combat-round-dialogue", index), |ui| {
            let mut round = line["round"].as_i64().unwrap_or(1);
            let mut speaker = line["speaker"].as_str().unwrap_or("player");
            ui.horizontal_wrapped(|ui| {
                ui.label(key("editor.combat.dialogue_round"));
                if ui.add(egui::DragValue::new(&mut round).range(1..=i64::from(i32::MAX))).changed() {
                    changed = true;
                }
                egui::ComboBox::from_id_salt("speaker")
                    .selected_text(key(SPEAKERS.iter().find(|(value, _)| *value == speaker)
                        .unwrap_or(&SPEAKERS[0]).1))
                    .show_ui(ui, |ui| {
                        for (value, label) in SPEAKERS {
                            if ui.selectable_value(&mut speaker, value, key(label)).changed() {
                                changed = true;
                                ui.close();
                            }
                        }
                    });
                if ui.small_button(tr("删除")).clicked() {
                    removed = Some(index);
                }
            });
            let mut text = line["text"].as_str().unwrap_or_default().to_owned();
            let mut updated = json!({"round":round,"speaker":speaker});
            if matches!(speaker, "player_guest" | "enemy_guest") {
                if let Some(character) = line.get("character") {
                    updated["character"] = character.clone();
                }
                changed |= catalog.field(ui, &mut updated, "character",
                    "人物", "character", false, &[], &[]);
            }
            changed |= ui
                .add(
                    egui::TextEdit::multiline(&mut text)
                        .hint_text(key("editor.combat.dialogue_text"))
                        .desired_rows(2)
                        .desired_width(f32::INFINITY),
                )
                .changed();
            updated["text"] = json!(text);
            *line = updated;
        });
    }
    if let Some(index) = removed {
        lines.remove(index);
        *translated_row = Some(RowEdit::Remove("round_dialogues", index));
        changed = true;
    }
    if ui.button(key("editor.combat.add_round_dialogue")).clicked() {
        let round = lines.last().and_then(|line| line["round"].as_i64()).unwrap_or(1);
        lines.push(json!({"round":round,"speaker":"player","text":""}));
        changed = true;
    }
    if changed {
        if lines.is_empty() {
            node.as_object_mut().unwrap().remove("round_dialogues");
        } else {
            node["round_dialogues"] = json!(lines);
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapsed_combat_groups_keep_saved_values_and_reveal_the_problem_field() {
        let catalog = Catalog::new();
        let mut node = catalog.new_node("combat", "duel".into());
        node["player_health"] = json!(456);
        node["weapon_poison_value"] = json!(27);
        let original = node.clone();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let draw = |node: &mut Value| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(850.0, 2400.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        assert!(!catalog.node_form(ui, node, &[], &[]).changed);
                    });
                },
            )
        };
        let labels = |output: egui::FullOutput| {
            output
                .platform_output
                .accesskit_update
                .unwrap()
                .nodes
                .into_iter()
                .filter_map(|(_, node)| node.label().or(node.value()).map(str::to_owned))
                .collect::<Vec<_>>()
        };
        let output = labels(draw(&mut node));
        assert!(output.iter().any(|text| text.starts_with("我方角色")));
        assert!(output.iter().any(|text| text.starts_with("敌方角色")));
        assert!(output.iter().any(|text| text.starts_with("对手最大血量")));
        assert!(!output.iter().any(|text| text.starts_with("我方初始血量")));
        ctx.data_mut(|data| {
            data.insert_temp(egui::Id::new("problem-field"), "player_health".to_owned())
        });
        draw(&mut node);
        let output = labels(draw(&mut node));
        assert!(output.iter().any(|text| text.starts_with("我方初始血量")));
        assert_eq!(node, original);
    }

    #[test]
    fn stopping_an_old_effect_hides_playback_fields_without_losing_them() {
        let catalog = Catalog::new();
        let mut node = json!({"id":"stop","type":"effect","name":"Hit_001","d":0,"x":17.5,"y":4.0,
            "a":2.5,"b":-3,"rotation":40,"speed":0.5,"tag":"loop","clear":true,"wait_after":0.2});
        let original = node.clone();
        assert_eq!(
            field_requirement(&node, "name", false),
            Requirement::Optional
        );
        let ctx = egui::Context::default();
        for playing in [false, true, false] {
            if node.get("play").is_some() || playing {
                node["play"] = json!(playing);
            }
            let before = node.clone();
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    assert!(!catalog.node_form(ui, &mut node, &[], &[]).changed);
                });
            });
            assert_eq!(node, before);
            assert_eq!(field_visible("effect", &node, "x"), playing);
            assert!(field_visible("effect", &node, "tag"));
        }
        node.as_object_mut().unwrap().remove("play");
        assert_eq!(node, original);
    }

    #[test]
    fn defaults_entry_fits_a_narrow_form_without_repeated_field_buttons() {
        let catalog = Catalog::new();
        let mut node = json!({"id":"stop","type":"effect","play":false,"tag":"loop","clear":true,"wait_after":0.2});
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.style_mut(|style| {
            style
                .text_styles
                .insert(egui::TextStyle::Button, egui::FontId::proportional(18.0));
        });
        let draw = |node: &mut Value| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(340.0, 1500.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        catalog.node_form(ui, node, &[], &[]);
                    });
                },
            )
        };
        draw(&mut node);
        let output = draw(&mut node);
        let label = crate::i18n::key("editor.defaults.manage");
        let buttons: Vec<_> = output
            .platform_output
            .accesskit_update
            .unwrap()
            .nodes
            .into_iter()
            .filter(|(_, node)| node.label().is_some_and(|text| text.starts_with(&label)))
            .collect();
        assert_eq!(buttons.len(), 1);
        for (_, button) in buttons {
            assert!(
                button.bounds().unwrap().x1 <= 332.0,
                "default action must remain inside the field: {:?}",
                button.bounds()
            );
        }
    }
}
