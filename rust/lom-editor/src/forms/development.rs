use super::*;
use lom_core::development_tools::export_plugin;

fn extension(ui: &mut Ui, node: &mut Value) -> bool {
    let mut changed = false;
    let mut id = node["extension"].as_str().unwrap_or_default().to_owned();
    ui.label("扩展编号");
    if ui
        .add(
            egui::TextEdit::singleline(&mut id)
                .desired_width(ui.available_width().min(640.))
                .hint_text("例如 example.rain"),
        )
        .changed()
    {
        node["extension"] = json!(id);
        changed = true;
    }
    let mut args = node["args"].as_str().unwrap_or_default().to_owned();
    ui.label("传给插件的参数");
    if ui
        .add(
            egui::TextEdit::multiline(&mut args)
                .desired_width(ui.available_width().min(640.))
                .desired_rows(3)
                .hint_text("示例填 double 可让开发点数翻倍"),
        )
        .changed()
    {
        node["args"] = json!(args);
        changed = true;
    }
    ui.small("插件可定义开发条件、修改投入点数、处理解锁、升级和读档。导出的工程含编译说明，DLL 需单独安装。");
    let valid = lom_core::development::extension_id(&id);
    if !valid && !id.is_empty() {
        ui.colored_label(
            ui.visuals().error_fg_color,
            "请用字母、数字或下划线，分段用点隔开",
        );
    }
    let key = ui.make_persistent_id(("plugin-export", &id));
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(valid, egui::Button::new("导出 C# 工程…"))
            .clicked()
        {
            if let Some(folder) = rfd::FileDialog::new()
                .set_title("选择工程保存位置")
                .pick_folder()
            {
                let message = match export_plugin(&folder, &id) {
                    Ok(path) => format!("已导出到 {}", path.display()),
                    Err(err) => err.to_string(),
                };
                ui.ctx().data_mut(|d| d.insert_temp(key, message));
            }
        }
        if (!id.is_empty() || !args.is_empty()) && ui.small_button("解除绑定").clicked() {
            node.as_object_mut().unwrap().remove("extension");
            node.as_object_mut().unwrap().remove("args");
            changed = true;
        }
    });
    if let Some(message) = ui.ctx().data(|d| d.get_temp::<String>(key)) {
        ui.small(message);
    }
    changed
}

fn levels(c: &Catalog, ui: &mut Ui, node: &mut Value) -> bool {
    let mut changed = false;
    let mut remove = None;
    let mut swap = None;
    if let Some(rows) = node.get_mut("levels").and_then(Value::as_array_mut) {
        let count = rows.len();
        for (i, row) in rows.iter_mut().enumerate() {
            ui.push_id(("level", i), |ui| {
                ui.group(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(format!("第 {} 级", i + 1));
                        if i > 0 && ui.small_button("上移").clicked() {
                            swap = Some((i, i - 1));
                        }
                        if i + 1 < count && ui.small_button("下移").clicked() {
                            swap = Some((i, i + 1));
                        }
                        if ui.small_button("删除等级").clicked() {
                            remove = Some(i);
                        }
                    });
                    changed |= c.field(ui, row, "points", "所需点数", "int", false, &[], &[]);
                    let mut del = None;
                    if let Some(stats) = row.get_mut("stats").and_then(Value::as_array_mut) {
                        for (j, stat) in stats.iter_mut().enumerate() {
                            ui.push_id(j, |ui| {
                                changed |=
                                    c.field(ui, stat, "key", "升级属性", "stat", false, &[], &[]);
                                changed |=
                                    c.field(ui, stat, "delta", "增减值", "int", false, &[], &[]);
                                if ui.small_button("移除此属性").clicked() {
                                    del = Some(j);
                                }
                            });
                        }
                        if let Some(j) = del {
                            stats.remove(j);
                            changed = true;
                        }
                    }
                    if ui.small_button("＋ 属性增减").clicked() {
                        if row["stats"].is_null() {
                            row["stats"] = json!([]);
                        }
                        if let Some(stats) = row["stats"].as_array_mut() {
                            stats.push(json!({"key":"life","delta":1}));
                            changed = true;
                        }
                    }
                });
            });
        }
        if let Some(i) = remove {
            rows.remove(i);
            changed = true;
        } else if let Some((a, b)) = swap {
            rows.swap(a, b);
            changed = true;
        }
    }
    if ui.button("＋ 添加等级").clicked() {
        let points = node["points"].as_i64().unwrap_or(10);
        if node["levels"].is_null() {
            node["levels"] = json!([]);
        }
        if let Some(rows) = node["levels"].as_array_mut() {
            rows.push(json!({"points":points,"stats":[]}));
            changed = true;
        }
    }
    changed
}

pub(crate) fn bind(node: &mut Value, key: &str) {
    node.as_object_mut()
        .unwrap()
        .retain(|field, _| matches!(field.as_str(), "id" | "type" | "goto" | "_editor"));
    node["library"] = json!(true);
    node["key"] = json!(key);
}

pub(super) fn show(c: &Catalog, ui: &mut Ui, node: &mut Value) -> bool {
    let mut changed = false;
    let linked = node["library"] == true;
    if linked
        || c.development_library
            .as_object()
            .is_some_and(|rows| !rows.is_empty())
    {
        let key = node["key"].as_str().unwrap_or_default().to_owned();
        let label = |id: &str, row: &Value| {
            format!(
                "{}{} · {id}",
                if row["enabled"] == false {
                    "游戏隐藏 · "
                } else {
                    ""
                },
                row["name"].as_str().unwrap_or("未找到项目")
            )
        };
        let select = if linked {
            label(&key, &c.development_library[&key])
        } else {
            "改用用户内容中的项目…".to_owned()
        };
        egui::ComboBox::from_id_salt("development-reference")
            .selected_text(select)
            .width(ui.available_width().min(330.))
            .show_ui(ui, |ui| {
                for (id, row) in c.development_library.as_object().into_iter().flatten() {
                    if ui
                        .selectable_label(linked && id == &key, label(id, row))
                        .clicked()
                    {
                        bind(node, id);
                        changed = true;
                    }
                }
            });
        if node["library"] == true {
            let selected = node["key"].as_str().unwrap_or_default();
            let row = &c.development_library[selected];
            if !row.is_object() {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    "项目不存在，请重新选择或在用户内容中新建同编号项目。",
                );
            } else if row["enabled"] == false {
                ui.weak("仍会照常解锁，游戏的锻造或炼丹列表中不会显示该项目。");
            } else {
                ui.label(row["description"].as_str().unwrap_or_default());
                ui.weak("此步骤引用用户内容。修改项目后，所有引用它的步骤会一起生效。");
            }
            if ui.button("改为独立副本").clicked() {
                let id = node["id"].as_str().unwrap_or("project").to_owned();
                let mut copy = c.new_node("develop", id);
                if let Some(fields) = row.as_object() {
                    copy.as_object_mut().unwrap().extend(fields.clone());
                }
                let mut i = 1;
                while c
                    .development_library
                    .get(copy["key"].as_str().unwrap_or(""))
                    .is_some()
                {
                    copy["key"] = json!(format!("copy{i}"));
                    i += 1;
                }
                for field in ["goto", "_editor"] {
                    if let Some(v) = node.get(field) {
                        copy[field] = v.clone();
                    }
                }
                *node = copy;
                changed = true;
            }
            return changed;
        }
        ui.weak("选择项目会替换当前步骤的独立配置。需要保留配置时，先在管理页收录它。");
    }
    let tab = ui.make_persistent_id("development-section");
    let mut page = ui.data(|d| d.get_temp::<usize>(tab)).unwrap_or(0);
    changed |= settings(c, ui, node, true, &mut page);
    ui.data_mut(|d| d.insert_temp(tab, page));
    changed
}

/// Keep the property boundaries visible over custom workspace backgrounds.
pub(crate) fn outline(ui: &Ui) -> egui::Frame {
    let (border, fill) = if ui.visuals().dark_mode {
        (Color32::from_rgb(130, 146, 167), ui.visuals().panel_fill)
    } else {
        (Color32::from_rgb(126, 139, 158), ui.visuals().panel_fill)
    };
    egui::Frame::new()
        .fill(fill)
        .inner_margin(12)
        .corner_radius(7.)
        .stroke(egui::Stroke::new(1.25_f32, border))
}
pub(crate) fn visibility(ui: &mut Ui, node: &mut Value) -> bool {
    let mut changed = false;
    let mut enabled = node["enabled"] != false;
    if ui
        .checkbox(&mut enabled, "在游戏开发列表中显示")
        .on_hover_text("仅控制游戏中的锻造和炼丹候选列表。剧情解锁、进度和 C# 扩展均保留。")
        .changed()
    {
        node["enabled"] = json!(enabled);
        changed = true;
    }
    if !enabled {
        ui.weak("仅在锻造和炼丹列表隐藏。解锁、进度和 C# 扩展照常生效。");
    }
    changed
}

pub(crate) fn settings(
    c: &Catalog,
    ui: &mut Ui,
    node: &mut Value,
    inline: bool,
    page: &mut usize,
) -> bool {
    let mut changed = false;
    if inline {
        changed |= visibility(ui, node);
    }
    ui.horizontal_wrapped(|ui| {
        for (i, label) in ["基础属性", "等级与奖励", "前置与返还", "C# 扩展"]
            .into_iter()
            .enumerate()
        {
            ui.selectable_value(page, i, label);
        }
    });
    ui.add_space(3.);
    outline(ui).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 8.;
        let field = |ui: &mut Ui, node: &mut Value, key, label, kind, optional| {
            c.field(ui, node, key, label, kind, optional, &[], &[])
        };
        match *page {
            0 => {
                changed |= field(
                    ui,
                    node,
                    "template",
                    "开发类别或原型",
                    "enum:develop_template",
                    false,
                );
                let fresh = node["template"]
                    .as_str()
                    .is_some_and(|t| t.starts_with("new_"));
                ui.small(if fresh {
                    "全新项目独立升级。未指定图标时使用同类基础图标。"
                } else {
                    "沿用原型。添加自定义等级后，原型的升级效果将被替换。"
                });
                changed |= field(ui, node, "name", "项目名称", "str", false);
                if inline {
                    changed |= field(ui, node, "key", "项目编号", "str", false);
                }
                changed |= field(ui, node, "icon", "作品图标", "user_image", true);
                changed |= field(ui, node, "description", "项目说明", "str", true);
                changed |= field(ui, node, "money", "每点花费", "int", false);
                changed |= field(ui, node, "sect", "门派规模", "int", false);
                ui.separator();
                ui.strong("解锁提示");
                let mut notify = node["notify"] == true;
                if ui.checkbox(&mut notify, "首次解锁时显示提示").changed() {
                    node["notify"] = json!(notify);
                    changed = true;
                }
                if notify {
                    let mut text = node["unlock_text"].as_str().unwrap_or_default().to_owned();
                    if ui
                        .add(egui::TextEdit::singleline(&mut text).hint_text(format!(
                            "解锁开发项目：{}",
                            node["name"].as_str().unwrap_or("")
                        )))
                        .changed()
                    {
                        node["unlock_text"] = json!(text);
                        changed = true;
                    }
                }
            }
            1 => {
                let fresh = node["template"]
                    .as_str()
                    .is_some_and(|v| v.starts_with("new_"));
                ui.strong("等级与升级效果");
                changed |= field(ui, node, "points", "默认每级点数", "int", false);
                if fresh && node["levels"].as_array().is_none_or(Vec::is_empty) {
                    ui.small("未添加等级时默认只有一级。");
                }
                ui.small("每次升到该级都会直接增减玩家属性，切换项目不会撤销。");
                changed |= field(
                    ui,
                    node,
                    "reset_max",
                    "满级后重置，可反复升级",
                    "bool",
                    true,
                );
                changed |= levels(c, ui, node);
            }
            2 => {
                ui.strong("开发条件");
                ui.small("填写同类原版编号或本作品的项目编号，留空可从同类任意项目开发。");
                changed |= field(ui, node, "from_project", "前置项目编号", "str", true);
                changed |= field(ui, node, "required_level", "当前项目最低等级", "int", true);
                changed |= field(ui, node, "refund_percent", "切换返还（%）", "int", true);
            }
            _ => {
                ui.strong("C# 扩展");
                changed |= extension(ui, node);
            }
        }
    });
    changed
}

#[test]
fn generated_extension_uses_only_valid_ids_and_never_overwrites() {
    let temp = tempfile::tempdir().unwrap();
    assert!(export_plugin(temp.path(), "../bad").is_err());
    let project = export_plugin(temp.path(), "author.blade").unwrap();
    assert!(std::fs::read_to_string(project.join("Project.cs"))
        .unwrap()
        .contains("author.blade"));
    assert!(export_plugin(temp.path(), "author.blade").is_err());
}
