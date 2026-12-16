//! Shortcuts act on the current content draft. They never write files or change its identity.
use super::*;
use lom_core::support_script;

pub(super) fn script_from_rows(draft: &Value) -> Option<String> {
    let mut lines = Vec::new();
    for raw in draft["effects"].as_array()? {
        let row = support_script::normalize_action(raw).ok()?;
        let action = row["type"].as_str()?;
        let arg = match action {
            "effect" | "support" => row["key"].to_string(),
            "stat" => format!("{}, {}", row["stat"], row["value"]),
            _ => row["value"].to_string(),
        };
        let probability = row
            .get("chance")
            .map(|n| format!(", {n}"))
            .unwrap_or_default();
        lines.push(format!("{action}({}, {arg}{probability})", row["target"]));
    }
    let source = lines.join("\n");
    support_script::compile(&source).ok()?;
    Some(source)
}

pub(super) fn plain_rows(source: &Value) -> Option<Value> {
    let rows = support_script::compile(source.as_str()?).ok()?;
    rows.as_array()?
        .iter()
        .all(|row| row.get("when").is_none() && row.get("chance_group").is_none())
        .then_some(rows)
}

fn dance(draft: &mut Value) {
    draft["trigger"] = json!("round_start");
    draft["chance"] = json!(100);
    draft["uses"] = json!(0);
    if draft["support_lua"].is_string() {
        draft["support_lua"] = json!(support_script::DANCE);
        draft.as_object_mut().unwrap().remove("script_actions");
    } else {
        draft["effects"] = json!([
            {"type":"stat","target":"self","stat":"dodge","value":30},
            {"type":"effect","target":"enemy","key":"D016","chance":20}
        ]);
    }
}

fn probability(group: u64, row: &Value) -> String {
    let hundredths = group.min(100) * row["chance"].as_u64().unwrap_or(100).min(100);
    format!("{}%", hundredths as f64 / 100.0)
}

fn selected_name(catalog: &crate::forms::Catalog, row: &Value) -> String {
    let id = row["key"].as_str().unwrap_or_default();
    let table = if row["type"] == "support" {
        "combat_supports"
    } else {
        "combat_effects"
    };
    catalog.data[table]
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| r["id"] == id)
        .and_then(|r| r["name"].as_str())
        .map(|name| crate::i18n::term(table, id, name))
        .unwrap_or_else(|| id.to_owned())
}

pub(super) fn overview(ui: &mut egui::Ui, draft: &mut Value, catalog: &crate::forms::Catalog) {
    ui.group(|ui| {
        let confirm = ui.id().with("dance");
        ui.horizontal_wrapped(|ui| {
            ui.strong(tr("组合援助"));
            ui.weak(tr("共用一个图标"));
            if ui.button(tr("套用共舞…")).clicked() {
                ui.data_mut(|d| d.insert_temp(confirm, draft.clone()));
            }
        });
        // The confirmation is scoped to an unchanged draft, including the asset id.
        if ui.data(|d| d.get_temp::<Value>(confirm)).as_ref() == Some(draft) {
            ui.label(tr("常驻迴避 +30，每回合 20% 扰乱，次数不限。替换当前模式的动作与触发设置，保留名称、说明和图标。"));
            ui.horizontal_wrapped(|ui| {
                if ui.button(tr("确认套用")).clicked() {
                    dance(draft);
                    ui.data_mut(|d| d.remove::<Value>(confirm));
                }
                if ui.button(tr("取消")).clicked() {
                    ui.data_mut(|d| d.remove::<Value>(confirm));
                }
            });
        } else {
            ui.data_mut(|d| d.remove::<Value>(confirm));
        }
        let compiled = draft["support_lua"].as_str().map(support_script::compile);
        let rows = match &compiled {
            Some(Ok(rows)) => rows,
            Some(Err(error)) => {
                ui.colored_label(ui.visuals().error_fg_color, error.to_string());
                return;
            }
            None => &draft["effects"],
        };
        let actions = rows.as_array().map(Vec::as_slice).unwrap_or_default();
        if actions.is_empty() {
            ui.label(tr("请添加效果，或套用共舞。"));
            return;
        }
        let group = draft["chance"].as_u64().unwrap_or(100);
        let mut summary = Vec::new();
        for (i, row) in actions.iter().enumerate() {
            let number = i + 1;
            let description = match row["type"].as_str() {
                Some("stat") => {
                    let label = support_script::STATS.iter().find(|(id,_)| row["stat"] == *id)
                        .map(|(_,name)| tr(name)).unwrap_or_default();
                    format!("{label} {:+}", row["value"].as_i64().unwrap_or(0))
                }
                Some("support") => format!("{} {}", tr("合并完整援助"), selected_name(catalog, row)),
                _ => {
                    let label = match row["type"].as_str() {
                        Some("heal") => tr("恢复血量"),
                        Some("damage") => tr("造成伤害"),
                        Some("stamina") => tr("恢复气力"),
                        _ => selected_name(catalog, row),
                    };
                    let value = row["value"].as_i64().map(|n| format!(" {n}")).unwrap_or_default();
                    format!("{label}{value} {}", probability(group, row))
                }
            };
            let target = if row["target"] == "enemy" { tr("对手") } else { tr("己方") };
            summary.push(format!("{number}. {target} {description}"));
        }
        ui.label(summary.join("   ·   "));
        ui.small(tr("百分比为满足条件后，整组概率 × 本项概率。"));
        if actions.iter().any(|a| a["type"] != "stat" && a["type"] != "support" && (group == 0 || a["chance"] == 0)) {
            ui.colored_label(ui.visuals().warn_fg_color, tr("概率为 0 的动作不会触发，请检查整组和本项概率。"));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preset_preserves_identity_and_roundtrips_active_rows() {
        let mut draft = json!({"name":"A","id":"demo.a","description":"desc","files":{"main":"a.png"},"uses":2,"chance":30});
        dance(&mut draft);
        assert_eq!(draft["name"], "A");
        assert_eq!(draft["files"]["main"], "a.png");
        assert_eq!(draft["description"], "desc");
        assert_eq!(draft["uses"], 0);
        assert_eq!(draft["chance"], 100);
        let src = script_from_rows(&draft).unwrap();
        assert_eq!(plain_rows(&json!(src)).unwrap(), draft["effects"]);
        draft["support_lua"] = json!("heal('self',1)");
        let saved = draft["effects"].clone();
        dance(&mut draft);
        assert_eq!(draft["effects"], saved);
        assert!(plain_rows(&draft["support_lua"]).is_none());
        assert!(support_script::compile(draft["support_lua"].as_str().unwrap()).is_ok());
    }
    #[test]
    fn applying_or_cancelling_a_preset_requires_an_explicit_second_click() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let catalog = crate::forms::Catalog::new();
        let before = json!({"id":"example.a","chance":45,"uses":1,
            "effects":[{"type":"heal","target":"self","value":10}]});
        let mut draft = before.clone();
        let click = |draft: &mut Value, label: &str| {
            let mut frame = |events| {
                ctx.run(egui::RawInput { events, ..Default::default() }, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| overview(ui, draft, &catalog));
                })
            };
            let output = frame(vec![]);
            let update = output.platform_output.accesskit_update.unwrap();
            let bounds = update.nodes.iter()
                .find(|(_, n)| n.label() == Some(label)).unwrap().1.bounds().unwrap();
            let pos = egui::pos2(((bounds.x0 + bounds.x1) / 2.) as f32,
                ((bounds.y0 + bounds.y1) / 2.) as f32);
            let event = |pressed| egui::Event::PointerButton {
                pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
            };
            let _ = frame(vec![egui::Event::PointerMoved(pos), event(true)]);
            let _ = frame(vec![event(false)]);
        };
        click(&mut draft, &tr("套用共舞…"));
        assert_eq!(draft, before);
        click(&mut draft, &tr("取消"));
        assert_eq!(draft, before);
        click(&mut draft, &tr("套用共舞…"));
        click(&mut draft, &tr("确认套用"));
        assert_eq!(draft["uses"], 0);
        assert_eq!(draft["effects"][1]["key"], "D016");
    }

    #[test]
    fn combined_probability_preserves_fractional_values() {
        assert_eq!(probability(33, &json!({"chance":25})), "8.25%");
        assert_eq!(probability(0, &json!({})), "0%");
        assert_eq!(probability(100, &json!({"chance":20})), "20%");
    }
}
