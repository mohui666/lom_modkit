//! The calendar moves recognized dates only. Dates in arbitrary boolean
//! expressions are listed for review and never silently flattened.
use super::{date_name, Date, Names, SimpleWhen};
use crate::i18n::{key, tr};
use eframe::egui;
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Clone)]
struct Slot {
    campaign: String,
    id: String,
    when: Value,
}
#[derive(Clone)]
struct Change {
    origin: Slot,
    at: Date,
}
fn ordinal(d: Date) -> i64 {
    (d.year - 1) * 36 + (d.month - 1) * 3 + d.stage - 1
}
fn date(i: i64) -> Option<Date> {
    if i < 0 {
        return None;
    }
    Date::new(i / 36 + 1, (i % 36) / 3 + 1, i % 3 + 1)
}
fn active(s: &SimpleWhen, d: Date) -> bool {
    s.year.is_none_or(|n| n == d.year)
        && s.month.is_none_or(|n| n == d.month)
        && s.stage.is_none_or(|n| n == d.stage)
        && s.range
            .is_none_or(|r| r.from.is_none_or(|a| a <= d) && r.until.is_none_or(|z| d <= z))
}
fn moved(old: &Value, at: Date) -> Option<SimpleWhen> {
    let mut s = SimpleWhen::read(old)?;
    if let Some(range) = &mut s.range {
        match (range.from, range.until) {
            (Some(a), Some(b)) => {
                let len = ordinal(b) - ordinal(a);
                if len < 0 {
                    return None;
                }
                range.from = Some(at);
                range.until = Some(date(ordinal(at) + len)?);
            }
            (Some(_), None) => range.from = Some(at),
            (None, Some(_)) => range.until = Some(at),
            _ => return None,
        }
    } else {
        s.year = Some(at.year);
        s.month = Some(at.month);
        s.stage = Some(at.stage);
    }
    Some(s)
}
fn tasks(c: &Value, keys: &mut BTreeSet<String>) {
    if c["source"] == "task" {
        if let Some(id) = c["key"].as_str() {
            keys.insert(id.into());
        }
    }
    for k in ["any", "all"] {
        for child in c[k].as_array().into_iter().flatten() {
            tasks(child, keys);
        }
    }
    if let Some(child) = c.get("not") {
        tasks(child, keys);
    }
}
fn produces(e: &Value) -> BTreeSet<String> {
    e["outcomes"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .flat_map(|v| {
            v["tasks"]
                .as_object()
                .into_iter()
                .flat_map(|m| m.keys().cloned())
        })
        .collect()
}
fn same_trigger(a: &Value, b: &Value) -> bool {
    a["trigger"] == b["trigger"]
        && a["position"] == b["position"]
        && a["target"] == b["target"]
        && (a["from"] == b["from"] || a["from"].is_null() || b["from"].is_null())
}
fn overlap(a: &SimpleWhen, b: &SimpleWhen) -> bool {
    (0..324)
        .filter_map(date)
        .any(|d| active(a, d) && active(b, d))
}
fn plan(ui: &mut egui::Ui, config: &mut Value, names: &Names, change: &Change) -> bool {
    let events = config["events"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let Some((i, e)) = events
        .iter()
        .enumerate()
        .find(|(_, e)| e["id"] == change.origin.id && e["when"] == change.origin.when)
    else {
        ui.label(key("review.changed"));
        return true;
    };
    let Some(next) = moved(&e["when"], change.at) else {
        ui.label(key("calendar.invalid"));
        return ui.button(tr("取消")).clicked();
    };
    let mut confirm = false;
    let mut cancel = false;
    ui.group(|ui| {
        ui.strong(format!(
            "{}   {}  →  {}",
            names.event(e),
            super::event_summary(e),
            next.date()
        ));
        let outputs = produces(e);
        let mut inputs = BTreeSet::new();
        tasks(&e["when"], &mut inputs);
        for other in events
            .iter()
            .filter(|o| o["id"] != e["id"] && o["enabled"] != false && o["trigger"] != "start")
        {
            let window = SimpleWhen::read(&other["when"]);
            let mut needs = BTreeSet::new();
            tasks(&other["when"], &mut needs);
            let linked = !needs.is_disjoint(&outputs) || !inputs.is_disjoint(&produces(other));
            let conflict =
                same_trigger(e, other) && window.as_ref().is_none_or(|s| overlap(&next, s));
            if linked || conflict {
                let why = if window.is_none() {
                    "schedule.review"
                } else if linked {
                    "calendar.missed"
                } else {
                    "calendar.conflict"
                };
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!(
                        "{} · {} · {} · {} {}",
                        key(why),
                        names.event(other),
                        super::event_summary(other),
                        tr("优先级"),
                        other["priority"].as_i64().unwrap_or(0)
                    ),
                );
            }
        }
        ui.horizontal(|ui| {
            confirm = ui.button(key("calendar.move")).clicked();
            cancel = ui.button(tr("取消")).clicked();
        });
    });
    if confirm {
        config["events"][i]["when"] = next.write();
    }
    cancel || confirm
}
pub(crate) fn show(ui: &mut egui::Ui, config: &mut Value, names: &Names, campaign: &str) {
    let id = ui.id().with(("event-calendar", campaign));
    egui::CollapsingHeader::new(key("calendar.title"))
        .id_salt(id)
        .show(ui, |ui| {
            let mut change = ui.data(|d| d.get_temp::<Change>(id.with("draft")));
            let mut year = ui
                .data(|d| d.get_temp::<i64>(id.with("year")))
                .unwrap_or_else(|| {
                    config["events"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|e| SimpleWhen::read(&e["when"]))
                        .find_map(|s| s.year.or(s.range.and_then(|r| r.from.map(|d| d.year))))
                        .unwrap_or(1)
                });
            ui.horizontal_wrapped(|ui| {
                ui.label(key("calendar.drag"));
                ui.add(egui::DragValue::new(&mut year).range(1..=9));
                ui.label(tr("年"));
            });
            if let Some(draft) = &change {
                if plan(ui, config, names, draft) {
                    change = None;
                }
            }
            let mut events: Vec<_> = config["events"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|e| e["enabled"] != false && e["trigger"] != "start")
                .map(|e| (e, SimpleWhen::read(&e["when"])))
                .collect();
            events.sort_by_key(|(e, _)| std::cmp::Reverse(e["priority"].as_i64().unwrap_or(0)));
            let mut loose = vec![];
            for (e, w) in &events {
                if w.as_ref().is_none_or(|s| {
                    s.month.is_none() && s.stage.is_none() && s.year.is_none() && s.range.is_none()
                }) {
                    loose.push(format!("{} · {}", names.event(e), super::event_summary(e)));
                }
            }
            egui::ScrollArea::vertical()
                .id_salt(id.with("slots"))
                .max_height(390.)
                .show(ui, |ui| {
                    for month in 1..=12 {
                        ui.strong(date_name("month", month));
                        ui.columns(3, |cols| {
                            for (i, ui) in cols.iter_mut().enumerate() {
                                let stage = i as i64 + 1;
                                let at = Date { year, month, stage };
                                let (_, drop) = ui.dnd_drop_zone::<Slot, _>(
                                    egui::Frame::group(ui.style()),
                                    |ui| {
                                        ui.set_width(ui.available_width().max(25.));
                                        ui.small(date_name("stage", stage));
                                        let mut seen = vec![];
                                        for (e, w) in &events {
                                            let Some(s) = w.as_ref().filter(|s| active(s, at))
                                            else {
                                                continue;
                                            };
                                            if s.year.is_none()
                                                && s.month.is_none()
                                                && s.stage.is_none()
                                                && s.range.is_none()
                                            {
                                                continue;
                                            }
                                            let conflict = seen
                                                .iter()
                                                .any(|other: &&Value| same_trigger(other, e));
                                            seen.push(*e);
                                            let slot = Slot {
                                                campaign: campaign.into(),
                                                id: e["id"].as_str().unwrap_or("").into(),
                                                when: e["when"].clone(),
                                            };
                                            let mut needs = BTreeSet::new();
                                            tasks(&e["when"], &mut needs);
                                            let prereqs = needs
                                                .iter()
                                                .map(|t| names.task(t))
                                                .collect::<Vec<_>>()
                                                .join("、");
                                            ui.dnd_drag_source(
                                                id.with((month, i, &slot.id)),
                                                slot.clone(),
                                                |ui| {
                                                    let text = format!(
                                                        "{}{} · P{}",
                                                        if conflict { "⚠ " } else { "" },
                                                        names.event(e),
                                                        e["priority"].as_i64().unwrap_or(0)
                                                    );
                                                    ui.label(text);
                                                    ui.small(format!("{}  {prereqs}", s.date()));
                                                },
                                            )
                                            .response
                                            .on_hover_text(if conflict {
                                                key("calendar.conflict")
                                            } else {
                                                key("calendar.drag")
                                            });
                                        }
                                    },
                                );
                                if let Some(slot) = drop.filter(|s| s.campaign == campaign) {
                                    change = Some(Change {
                                        origin: (*slot).clone(),
                                        at,
                                    });
                                }
                            }
                        });
                    }
                    for label in loose {
                        ui.label(label);
                    }
                });
            ui.data_mut(|d| {
                d.insert_temp(id.with("year"), year);
                if let Some(draft) = change {
                    d.insert_temp(id.with("draft"), draft);
                } else {
                    d.remove::<Change>(id.with("draft"));
                }
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn moving_one_of_two_competitors_preserves_task_conditions() {
        let when = json!({"all":[{"source":"time","key":"year","op":"eq","value":2},{"source":"time","key":"month","op":"eq","value":7},{"source":"time","key":"stage","op":"eq","value":1},{"source":"task","key":"training","op":"eq","value":"active"}]});
        let old = SimpleWhen::read(&when).unwrap();
        let later = moved(&when, Date::new(2, 7, 3).unwrap()).unwrap();
        assert!(overlap(&old, &old));
        assert!(!overlap(&old, &later));
        assert_eq!(later.task, old.task);
        assert_eq!(old.stage, Some(1));
        assert!(moved(&json!({"any":[when]}), Date::new(2, 7, 3).unwrap()).is_none());
    }
}
