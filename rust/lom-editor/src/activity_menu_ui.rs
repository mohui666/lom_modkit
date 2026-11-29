use crate::forms::{self, Catalog, SearchCombo};
use crate::i18n::{key, message};
use eframe::egui;
use lom_core::activity_menu::{
    cost, kind as row_kind, row_parts, AddedRow, Appearance, MenuEdit, MenuSite, OriginalRowEdit,
    KINDS, MAX_COST, MAX_ROWS,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn kind_label(kind: &str) -> String {
    let id = if KINDS.contains(&kind) {
        kind
    } else {
        "default"
    };
    key(&format!("activity.kind.{id}"))
}

pub(crate) fn row_fields(
    ui: &mut egui::Ui,
    text: &mut String,
    kind: &mut String,
    action: &mut i32,
    contribution: &mut i32,
) -> bool {
    let mut changed = ui
        .add(
            egui::TextEdit::singleline(text)
                .hint_text(key("activity.row_title"))
                .desired_width(f32::INFINITY),
        )
        .changed();
    egui::ComboBox::from_id_salt("activity-kind")
        .width(100.0)
        .selected_text(kind_label(kind))
        .show_ui(ui, |ui| {
            for id in KINDS {
                changed |= ui
                    .selectable_value(kind, (*id).into(), kind_label(id))
                    .changed();
            }
        });
    ui.horizontal_wrapped(|ui| {
        for (field, cost) in [
            ("activity.action", action),
            ("activity.contribution", contribution),
        ] {
            ui.horizontal(|ui| {
                ui.label(key(field));
                changed |= ui
                    .add(egui::DragValue::new(cost).range(0..=MAX_COST))
                    .changed();
            });
        }
    });
    changed
}

pub(crate) fn appearance(
    ui: &mut egui::Ui,
    catalog: &Catalog,
    appearance: &mut Appearance,
) -> bool {
    let mut changed = false;
    ui.collapsing(key("activity.appearance"), |ui| {
        let mut backgrounds = catalog.options("view", &json!({"type":"scene"}), &[], &[]);
        backgrounds.extend(catalog.options(
            "user_image",
            &json!({"type":"background","action":"show"}),
            &[],
            &[],
        ));
        changed |= appearance_resource(
            ui,
            "background",
            "activity.background",
            "activity.inherit_background",
            &mut appearance.background,
            &backgrounds,
        );

        let characters = catalog.options("character", &json!({"type":"show"}), &[], &[]);
        if appearance_resource(
            ui,
            "character",
            "activity.character",
            "activity.inherit_character",
            &mut appearance.character,
            &characters,
        ) {
            appearance.portrait.clear();
            changed = true;
        }
        if !appearance.character.is_empty() {
            let portraits = catalog.options(
                "portrait",
                &json!({"type":"show","character":appearance.character}),
                &[],
                &[],
            );
            changed |= appearance_resource(
                ui,
                "portrait",
                "activity.portrait",
                "activity.default_portrait",
                &mut appearance.portrait,
                &portraits,
            );
        }
    });
    changed
}

fn appearance_resource(
    ui: &mut egui::Ui,
    id: &'static str,
    title: &'static str,
    default: &'static str,
    selected: &mut String,
    candidates: &[(String, String)],
) -> bool {
    ui.label(key(title));
    let display = if selected.is_empty() {
        key(default)
    } else {
        candidates
            .iter()
            .find(|(id, _)| id == selected)
            .map_or_else(|| selected.clone(), |(_, title)| title.clone())
    };
    let mut changed = false;
    SearchCombo::from_id_salt(id)
        .selected_text(display)
        .width(ui.available_width())
        .show_ui(ui, |ui, query| {
            if ui
                .selectable_label(selected.is_empty(), key(default))
                .clicked()
            {
                changed = !selected.is_empty();
                selected.clear();
                ui.close();
            }
            for (id, title) in candidates {
                if forms::resource_matches(id, title, query)
                    && ui.selectable_label(id == selected, title).clicked()
                {
                    changed = id != selected;
                    selected.clone_from(id);
                    ui.close();
                }
            }
        });
    changed
}

pub(crate) fn preview(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    stage: egui::Rect,
    title: &str,
    rows: &[Value],
) -> Option<String> {
    use egui::{pos2, vec2, Align2, Color32, FontId, Rect, Stroke, StrokeKind};
    let panel = Rect::from_min_size(
        stage.min + vec2(stage.width() * 0.43, stage.height() * 0.15),
        vec2(stage.width() * 0.54, stage.height() * 0.7),
    );
    let border = Color32::from_rgb(155, 129, 92);
    let ink = Color32::from_rgb(235, 221, 197);
    painter.rect_filled(panel, 3.0, Color32::from_rgba_unmultiplied(27, 23, 19, 224));
    painter.rect_stroke(panel, 3.0, Stroke::new(1.0_f32, border), StrokeKind::Inside);
    let row_height = (stage.height() * 0.069).clamp(16.0, 26.0);
    let text_size = (row_height * 0.58).clamp(9.0, 16.0);
    let label = FontId::proportional(text_size);
    let column = |fraction: f32| panel.left() + panel.width() * fraction;
    let title = if title.trim().is_empty() {
        key("activity.skin.Talk")
    } else {
        title.into()
    };
    painter.text(
        pos2(panel.center().x, panel.top() + row_height * 0.5),
        Align2::CENTER_CENTER,
        title,
        FontId::proportional(text_size * 1.25),
        ink,
    );
    let rule = panel.top() + row_height * 2.0;
    painter.hline(
        panel.x_range().shrink(6.0),
        rule,
        Stroke::new(1.0_f32, border),
    );
    for (x, header) in [
        (0.38, "activity.issue"),
        (0.72, "activity.action_short"),
        (0.89, "activity.contribution_short"),
    ] {
        painter.text(
            pos2(column(x), rule - row_height * 0.5),
            Align2::CENTER_CENTER,
            key(header),
            label.clone(),
            ink,
        );
    }
    let mut selected = None;
    let body = Rect::from_min_max(
        pos2(panel.left() + 3.0, rule + 1.0),
        panel.max - vec2(3.0, 3.0),
    );
    let mut list = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("activity-preview")
            .max_rect(body),
    );
    list.set_clip_rect(body.intersect(ui.clip_rect()));
    egui::ScrollArea::vertical()
        .max_height(body.height())
        .auto_shrink([false, false])
        .show(&mut list, |ui| {
            for row in rows {
                let (_, bounds) = ui.allocate_space(vec2(ui.available_width(), row_height));
                let row_rect = Rect::from_min_max(
                    pos2(column(0.15), bounds.top() + 1.0),
                    pos2(column(0.64), bounds.bottom() - 1.0),
                );
                let row_title = row["text"].as_str().unwrap_or("");
                if ui
                    .put(
                        row_rect,
                        egui::Button::new(
                            egui::RichText::new(row_title).size(text_size).color(ink),
                        )
                        .fill(Color32::from_rgb(63, 50, 36))
                        .stroke(Stroke::NONE)
                        .truncate(),
                    )
                    .clicked()
                {
                    selected = row["goto"].as_str().map(str::to_owned);
                }
                for (x, value) in [
                    (0.075, kind_label(row_kind(row))),
                    (0.72, cost(row, "action").to_string()),
                    (0.89, cost(row, "contribution").to_string()),
                ] {
                    ui.painter().text(
                        pos2(column(x), bounds.center().y),
                        Align2::CENTER_CENTER,
                        value,
                        label.clone(),
                        ink,
                    );
                }
            }
        });
    selected
}

pub(crate) fn original_menus(
    ui: &mut egui::Ui,
    catalog: &Catalog,
    edits: &mut Vec<MenuEdit>,
    sites: &[MenuSite],
    translations: &BTreeMap<String, String>,
    chapters: &[(String, String)],
) -> bool {
    ui.small(key("activity.original_help"));
    if sites.is_empty() {
        ui.label(key("activity.no_menus"));
    }

    let mut changed = false;
    edits.retain(|edit| {
        if sites.iter().any(|site| site.matches(edit)) {
            return true;
        }
        let mut keep = true;
        ui.horizontal_wrapped(|ui| {
            ui.label(message(
                "activity.missing_menu",
                &[("menu", edit.find.clone())],
            ));
            if ui.small_button(key("activity.remove_edit")).clicked() {
                keep = false;
                changed = true;
            }
        });
        keep
    });

    for (index, site) in sites.iter().enumerate() {
        let position = edits.iter().position(|edit| site.matches(edit));
        let mut edit = position
            .map(|i| edits[i].clone())
            .unwrap_or_else(|| MenuEdit {
                find: site.find.clone(),
                occurrence: site.occurrence,
                skin: site.skin.clone(),
                ..Default::default()
            });
        let skin = key(&format!("activity.skin.{}", site.skin));
        egui::CollapsingHeader::new(message(
            "activity.original_menu",
            &[("skin", skin), ("number", (index + 1).to_string())],
        ))
        .id_salt(("activity-menu", index))
        .default_open(sites.len() == 1)
        .show(ui, |ui| {
            let original = edit.clone();
            show_menu(ui, catalog, &mut edit, site, translations, chapters);
            if edit != original {
                changed = true;
                match position {
                    Some(i) if edit.is_empty() => {
                        edits.remove(i);
                    }
                    Some(i) => edits[i] = edit,
                    None if !edit.is_empty() => edits.push(edit),
                    None => {}
                }
            }
        });
    }
    changed
}

fn show_menu(
    ui: &mut egui::Ui,
    catalog: &Catalog,
    edit: &mut MenuEdit,
    site: &MenuSite,
    translations: &BTreeMap<String, String>,
    chapters: &[(String, String)],
) {
    ui.label(key("activity.title"));
    ui.add(
        egui::TextEdit::singleline(&mut edit.title)
            .hint_text(key("activity.inherit_title"))
            .desired_width(f32::INFINITY),
    );
    appearance(ui, catalog, &mut edit.appearance);
    ui.strong(key("activity.original_rows"));
    for (&index, raw) in &site.rows {
        let Some((kind, id, action, contribution)) = row_parts(raw) else {
            continue;
        };
        let mut row = edit
            .rows
            .get(&index)
            .cloned()
            .unwrap_or_else(|| OriginalRowEdit {
                original: raw.clone(),
                ..Default::default()
            });
        let mut remove = false;
        ui.push_id(("original", index), |ui| {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.label(format!(
                    "{index}. {} · {}",
                    translations.get(id).map_or(id, String::as_str),
                    kind_label(kind)
                ));
                if row.original != *raw {
                    ui.label(key("activity.changed_row"));
                    remove = ui.small_button(key("activity.remove_edit")).clicked();
                    return;
                }
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut row.hidden, key("activity.hide_row"));
                    ui.weak(message(
                        "activity.cost_summary",
                        &[
                            ("action", action.to_string()),
                            ("contribution", contribution.to_string()),
                        ],
                    ));
                });
                ui.add_enabled(
                    !row.hidden,
                    egui::TextEdit::singleline(&mut row.text)
                        .hint_text(key("activity.inherit_row"))
                        .desired_width(f32::INFINITY),
                );
            });
        });
        if remove || !row.hidden && row.text.is_empty() {
            edit.rows.remove(&index);
        } else {
            edit.rows.insert(index, row);
        }
    }
    let stale: Vec<_> = edit
        .rows
        .keys()
        .filter(|index| !site.rows.contains_key(index))
        .copied()
        .collect();
    for index in stale {
        ui.horizontal_wrapped(|ui| {
            ui.label(message(
                "activity.missing_row",
                &[("number", index.to_string())],
            ));
            if ui.small_button(key("activity.remove_edit")).clicked() {
                edit.rows.remove(&index);
            }
        });
    }

    ui.strong(key("activity.added_rows"));
    let mut remove = None;
    let mut move_row = None;
    let len = edit.additions.len();
    for (i, row) in edit.additions.iter_mut().enumerate() {
        ui.push_id(("new", i), |ui| {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(message(
                        "editor.form.item",
                        &[("index", (i + 1).to_string())],
                    ));
                    if ui
                        .add_enabled(i > 0, egui::Button::new("↑").small())
                        .clicked()
                    {
                        move_row = Some((i, i - 1));
                    }
                    if ui
                        .add_enabled(i + 1 < len, egui::Button::new("↓").small())
                        .clicked()
                    {
                        move_row = Some((i, i + 1));
                    }
                    if ui.small_button(key("activity.remove_row")).clicked() {
                        remove = Some(i);
                    }
                });
                row_fields(
                    ui,
                    &mut row.text,
                    &mut row.kind,
                    &mut row.action,
                    &mut row.contribution,
                );
                ui.label(key("activity.destination"));
                let caption = chapters
                    .iter()
                    .find(|(id, _)| id == &row.script)
                    .map(|(id, name)| format!("{name}（{id}）"))
                    .unwrap_or_else(|| row.script.clone());
                SearchCombo::from_id_salt("activity-destination")
                    .selected_text(if caption.is_empty() {
                        key("activity.select_chapter")
                    } else {
                        caption
                    })
                    .width(ui.available_width())
                    .show_ui(ui, |ui, query| {
                        for (id, name) in chapters {
                            if forms::resource_matches(id, name, query)
                                && ui
                                    .selectable_label(&row.script == id, format!("{name}（{id}）"))
                                    .clicked()
                            {
                                row.script.clone_from(id);
                                ui.close();
                            }
                        }
                    });
            });
        });
    }
    if let Some(index) = remove {
        edit.additions.remove(index);
    } else if let Some((a, b)) = move_row {
        edit.additions.swap(a, b);
    }
    if ui
        .add_enabled(
            !chapters.is_empty() && len < MAX_ROWS,
            egui::Button::new(key("activity.add_row")),
        )
        .clicked()
    {
        edit.additions.push(AddedRow {
            text: String::new(),
            kind: "event".into(),
            action: 0,
            contribution: 0,
            script: chapters[0].0.clone(),
        });
    }
    if chapters.is_empty() {
        ui.small(key("activity.need_chapter"));
    }
    let visible = site
        .rows
        .keys()
        .filter(|index| edit.rows.get(index).is_none_or(|row| !row.hidden))
        .count();
    if visible + edit.additions.len() > MAX_ROWS {
        ui.small(message(
            "activity.capacity",
            &[("number", MAX_ROWS.to_string())],
        ));
    }
}
