use super::*;
use crate::i18n::key;
use lom_core::cues::{prefix, MAX};
use unicode_segmentation::UnicodeSegmentation;

pub(super) fn anchor(n: &Value, range: std::ops::Range<usize>) -> Option<Value> {
    let body = n["text"].as_str()?;
    let word = body.get(range.clone())?;
    if word.chars().count() > 80
        || ![range.start, range.end]
            .iter()
            .all(|&b| b == body.len() || body.grapheme_indices(true).any(|(i, _)| i == b))
    {
        return None;
    }
    let r = json!({"at":body.get(..range.start)?.chars().count(),"word":word});
    prefix(n, &r).map(|_| r)
}
pub(super) fn add(n: &mut Value, where_: &Value, kind: &str) -> bool {
    if prefix(n, where_).is_none() {
        return false;
    }
    let actor = n["character"].as_str().unwrap_or("player");
    let mut cue = match kind {
        "pause" => json!({"type":"pause","duration":0.3}),
        "portrait" => {
            json!({"type":"portrait","character":actor,"portrait":n["portrait"].as_str().unwrap_or("normal")})
        }
        "shock" => json!({"type":"shock","character":actor,"duration":0.5}),
        "sound" => json!({"type":"sound","name":"IdeaPop_001"}),
        _ => return false,
    };
    cue["at"] = where_["at"].clone();
    cue["word"] = where_["word"].clone();
    if n.get("cues").is_none() {
        n["cues"] = json!([]);
    }
    let Some(rows) = n["cues"].as_array_mut() else {
        return false;
    };
    if rows.len() >= MAX {
        return false;
    }
    rows.push(cue);
    true
}
pub(super) fn details(ui: &mut egui::Ui, c: &crate::forms::Catalog, r: &mut Value) -> bool {
    let mut changed = false;
    if matches!(r["type"].as_str(), Some("portrait" | "shock")) {
        let options = c.options("character", r, &[], &[]);
        changed |= crate::forms::pick(ui, r, "character", &key("cue.character"), options);
    }
    if r["type"] == "portrait" {
        let options = c.options("portrait", r, &[], &[]);
        changed |= crate::forms::pick(ui, r, "portrait", &key("cue.face"), options);
    }
    if r["type"] == "sound" {
        let options = c.options("sound_name", r, &[], &[]);
        changed |= crate::forms::pick(ui, r, "name", &key("cue.audio"), options);
    }
    if r["type"] == "pause" || r["type"] == "shock" {
        let mut value = r["duration"].as_f64().unwrap_or(0.3);
        ui.horizontal_wrapped(|ui| {
            ui.label(key("cue.seconds"));
            if ui
                .add(
                    egui::DragValue::new(&mut value)
                        .range(0.01..=60.)
                        .speed(0.02),
                )
                .changed()
            {
                r["duration"] = json!(value);
                changed = true;
            }
        });
    }
    changed
}
pub(super) fn controls(
    ui: &mut egui::Ui,
    c: &crate::forms::Catalog,
    p: &Project,
    chapter: &str,
    n: &mut Value,
    translated_row: &mut Option<crate::forms::RowEdit>,
) -> bool {
    if n["type"] != "say" {
        return false;
    }
    let id = n["id"].as_str().unwrap_or("").to_owned();
    let selection = crate::forms::body_range(ui.ctx(), n).filter(|r| !r.is_empty());
    let selected = selection.clone().and_then(|range| anchor(n, range));
    let invalid = n["cues"]
        .as_array()
        .is_some_and(|v| v.iter().any(|r| prefix(n, r).is_none()));
    if invalid {
        ui.colored_label(ui.visuals().warn_fg_color, key("cue.review"));
    }
    let mut changed = false;
    egui::CollapsingHeader::new(key("cue.panel"))
        .id_salt(("line-cues", chapter, &id))
        .default_open(n.get("cues").is_some())
        .show(ui, |ui| {
            ui.weak(key("cue.select"));
            if let Some(a) = selected.as_ref() {
                ui.strong(format!("「{}」", a["word"].as_str().unwrap_or("")));
            } else if selection.is_some() {
                ui.colored_label(ui.visuals().warn_fg_color, key("cue.bad"));
            }
            ui.horizontal_wrapped(|ui| {
                for kind in ["portrait", "pause", "sound", "shock"] {
                    let enabled =
                        selected.is_some() && n["cues"].as_array().is_none_or(|v| v.len() < MAX);
                    if ui
                        .add_enabled(enabled, egui::Button::new(key(&format!("cue.{kind}"))))
                        .clicked()
                    {
                        if let Some(a) = &selected {
                            changed |= add(n, a, kind);
                        }
                    }
                }
            });
            if n.get("cues").is_none() {
                return;
            }
            if ui.button(key("cue.preview")).clicked() {
                crate::forms::seek_preview(ui.ctx(), &id, 0., true);
            }
            let resolved = address::resolve(ui.ctx(), p, chapter, n);
            let shown = resolved.as_ref().unwrap_or(n);
            let times = preview::dialogue::timeline(shown);
            let mut remove = None;
            let mut update = vec![];
            for (i, row) in n["cues"].as_array().into_iter().flatten().enumerate() {
                let mut r = row.clone();
                let valid = prefix(n, row).is_some();
                let at = times
                    .iter()
                    .find(|(_, v)| std::ptr::eq(*v, &shown["cues"][i]))
                    .map(|(t, _)| *t);
                ui.push_id(("cue", i), |ui| {
                    ui.group(|ui| {
                        let kind = r["type"].as_str().unwrap_or_default();
                        let title = key(&format!("cue.{kind}"));
                        let phrase = r["word"].as_str().unwrap_or("");
                        let position = r["at"].as_u64().unwrap_or(0).saturating_add(1);
                        let label = format!("{title} · #{position}  「{phrase}」");
                        if valid {
                            ui.strong(label);
                        } else {
                            ui.colored_label(ui.visuals().warn_fg_color, label);
                        }
                        ui.horizontal_wrapped(|ui| {
                            if let Some(t) = at {
                                if ui
                                    .small_button(format!("{} {t:.2}s", key("cue.seek")))
                                    .clicked()
                                {
                                    crate::forms::seek_preview(ui.ctx(), &id, t + 0.05, false);
                                }
                            }
                            if ui
                                .add_enabled(
                                    selected.is_some(),
                                    egui::Button::new(key("cue.replace")).small(),
                                )
                                .clicked()
                            {
                                if let Some(a) = &selected {
                                    r["word"] = a["word"].clone();
                                    r["at"] = a["at"].clone();
                                }
                            }
                            if ui.small_button(tr("删除")).clicked() {
                                remove = Some(i);
                            }
                        });
                        details(ui, c, &mut r);
                    })
                });
                if &r != row {
                    update.push((i, r));
                }
            }
            for (i, row) in update {
                n["cues"][i] = row;
                changed = true;
            }
            if let Some(i) = remove {
                if let Some(rows) = n["cues"].as_array_mut() {
                    rows.remove(i);
                    *translated_row = Some(crate::forms::RowEdit::Remove("cues", i));
                    if rows.is_empty() {
                        if let Some(o) = n.as_object_mut() {
                            o.remove("cues");
                        }
                    }
                    changed = true;
                }
            }
        });
    changed
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_words_different_addresses_and_pauses_share_one_clock() {
        let ctx = egui::Context::default();
        let p = Project::new();
        let mut n = json!({"id":"s","type":"say","text":"【当前称呼】雨雨","text_speed":10,"address":{"fallback":"师兄","rules":[]}});
        let end = n["text"].as_str().unwrap().len();
        let a = anchor(&n, end - 3..end).unwrap();
        assert!(anchor(&n, 0..3).is_none());
        for k in ["sound", "pause", "portrait"] {
            assert!(add(&mut n, &a, k));
        }
        for (word, t) in [("师兄", 0.3), ("赵师兄", 0.4)] {
            n["address"]["fallback"] = json!(word);
            let resolved = address::resolve(&ctx, &p, "m", &n).unwrap();
            let events = preview::dialogue::timeline(&resolved);
            assert_eq!(events.len(), 3);
            assert_eq!(events[0].1["type"], "pause");
            assert!((events[0].0 - t).abs() < 1e-6);
            assert!((events[1].0 - t - 0.3).abs() < 1e-6);
            assert_eq!(events[1].0, events[2].0);
            assert!((preview::dialogue::typing_time(&resolved, t + 0.15) - t).abs() < 1e-6);
        }
    }
    #[test]
    fn do_not_split_combining_marks_or_map_deleted_words_to_the_first_match() {
        let mut n = json!({"type":"say","text":"a\u{301}雨雨"});
        assert!(anchor(&n, 0..1).is_none());
        let pos = anchor(&n, 6..9).unwrap();
        assert!(add(&mut n, &pos, "pause"));
        n["text"] = json!("a\u{301}雨雪");
        assert!(prefix(&n, &n["cues"][0]).is_none());
    }
}
