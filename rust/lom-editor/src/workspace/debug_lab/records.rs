use super::*;
use session::{number, Metrics};
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Records {
    filter: String,
    errors: bool,
    peak: bool,
    assets: bool,
    key: Option<String>,
    step_threshold: Option<u32>,
    asset_threshold: Option<u32>,
}

fn label(row: &Value) -> String {
    match field(row, "kind") {
        "change" => {
            let origin = t(field(row, "origin"));
            let old = row["before"].as_str().unwrap_or("—");
            let (key, after) = (field(row, "key"), field(row, "after"));
            format!(
                "{} · {}   {} → {}{}",
                origin,
                key,
                session::display(key, old),
                session::display(key, after),
                session::delta(old, after)
            )
        }
        "edit" => format!(
            "{} · {}   {} → {}",
            t("applied"),
            field(row, "key"),
            row["input"].as_str().unwrap_or("↺"),
            field(row, "after")
        ),
        "extension" => format!(
            "{} · {} · {}({}) → {}   {:.3} ms   {}",
            field(row, "extension"),
            field(row, "project"),
            field(row, "callback"),
            field(row, "input"),
            field(row, "output"),
            number(row, "us") as f64 / 1_000.,
            field(row, "message")
        ),
        "pause" => format!(
            "{} · {} #{}",
            t("paused"),
            t(field(row, "reason")),
            number(row, "occurrence")
        ),
        "end" => format!("{} · {}", t("closed"), field(row, "message")),
        kind => format!("{} · {}", t(kind), field(row, "message")),
    }
}

fn single(ui: &mut egui::Ui, text: &str, at: Option<Source>, jump: &mut Option<Source>) {
    let mut style = RichText::new(text);
    if at.is_some() {
        style = style.color(ui.visuals().hyperlink_color);
    }
    let width = (ui.available_width() - 65.).max(54.);
    ui.horizontal(|ui| {
        let response = row_label(
            ui,
            egui::vec2(width, ui.spacing().interact_size.y.max(22.)),
            style,
            false,
        );
        if response.on_hover_text(text).clicked() && at.is_some() {
            *jump = at;
        }
        if ui.small_button(t("copy")).on_hover_text(text).clicked() {
            ui.ctx().copy_text(text.into());
        }
    });
}

impl Records {
    pub fn history(&mut self, key: &str) {
        self.key = Some(key.into());
        self.filter.clear();
    }
    pub fn log(
        &mut self,
        ui: &mut egui::Ui,
        page: Page,
        client: &Client,
        jump: &mut Option<Source>,
    ) {
        let log = &client.journal;
        let (rows, total): (&VecDeque<_>, _) = match page {
            Page::Changes => (&log.changes, log.total_changes),
            Page::Output => (&log.output, log.total_logs),
            _ => (&log.callbacks, log.total_callbacks),
        };
        let help = match page {
            Page::Changes => "change_help",
            Page::Output => "output_help",
            _ => "callback_help",
        };
        if rows.is_empty() {
            chrome::title(
                ui,
                t(match page {
                    Page::Changes => "no_changes",
                    Page::Output => "no_logs",
                    _ => "no_calls",
                }),
            );
            chrome::note(ui, t(help));
            return;
        }
        ui.horizontal_wrapped(|ui| {
            chrome::title(ui, format!("{} {}/{}", t("retained"), rows.len(), total));
            if page == Page::Changes {
                if let Some(key) = &self.key {
                    if ui.small_button(format!("{key} ×")).clicked() {
                        self.key = None;
                    }
                }
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text(t("filter"))
                    .desired_width(160.),
            );
            if !self.filter.is_empty() && ui.small_button("×").clicked() {
                self.filter.clear();
            }
            if page != Page::Changes {
                ui.checkbox(&mut self.errors, t("problems"));
            }
            if !client.request.is_empty() && ui.small_button(t("copy_path")).clicked() {
                let path = lom_core::game_tools::plugin_dir(&client.game)
                    .join("playtest-status")
                    .join(format!("{}.debug.trace", client.request));
                ui.ctx().copy_text(path.display().to_string());
            }
        });
        chrome::note(ui, t(help));
        let filter = self.filter.trim();
        let errors = page != Page::Changes && self.errors;
        let watch = self.key.as_deref().filter(|_| page == Page::Changes);
        let indices = (!filter.is_empty() || errors || watch.is_some()).then(|| {
            rows.iter()
                .rev()
                .filter(|row| {
                    watch.is_none_or(|key| row["key"] == key)
                        && (!errors
                            || matches!(field(row, "kind"), "warning" | "error" | "limit")
                            || row["kind"] == "extension" && !field(row, "message").is_empty())
                        && (filter.is_empty()
                            || row.as_object().is_some_and(|map| {
                                map.values()
                                    .any(|v| v.as_str().is_some_and(|s| s.contains(filter)))
                            }))
                })
                .collect::<Vec<_>>()
        });
        let count = indices.as_ref().map_or(rows.len(), Vec::len);
        if count == 0 {
            chrome::note(ui, t("no_matches"));
            return;
        }
        ui.spacing_mut().item_spacing.y = 3.;
        egui::ScrollArea::vertical()
            .id_salt(("f5-log", page))
            .max_height(300.)
            .show_rows(
                ui,
                ui.spacing().interact_size.y.max(22.),
                count,
                |ui, range| {
                    for index in range {
                        let row = indices
                            .as_ref()
                            .map_or_else(|| &rows[rows.len() - 1 - index], |v| v[index]);
                        let offset = number(row, "time_ms").saturating_sub(log.start);
                        let at = (row["origin"] != "unassigned")
                            .then(|| source(row))
                            .flatten();
                        let location = at
                            .as_ref()
                            .map_or_else(String::new, |(s, n)| format!("  ·  {s}/{n}"));
                        let stamp = format!(
                            "{:02}:{:02}.{:03}",
                            offset / 60000,
                            offset / 1000 % 60,
                            offset % 1000
                        );
                        single(
                            ui,
                            &format!(
                                "{stamp}  #{}  {}{location}",
                                number(row, "visit"),
                                label(row)
                            ),
                            at,
                            jump,
                        );
                    }
                },
            );
    }

    pub fn picks(&self, ui: &mut egui::Ui, client: &Client, jump: &mut Option<Source>) {
        chrome::title(ui, t("pick_action"));
        chrome::note(ui, t("pick_help"));
        let Some(latest) = client.journal.picks.back() else {
            return;
        };
        if let Some(hits) = latest["hits"].as_array().filter(|v| !v.is_empty()) {
            for hit in hits {
                let target = field(hit, "target");
                let name = match target {
                    "background" => "background",
                    "character" => "character",
                    "effect" => "effect",
                    "say" => "say",
                    "mood" => "mood",
                    "picture" => "picture",
                    "overlay" => "overlay",
                    "custom_cg" => "custom_cg",
                    _ => "other",
                };
                let key = field(hit, "key");
                let extra = if key.is_empty() {
                    String::new()
                } else {
                    format!(" · {key}")
                };
                let text = format!(
                    "{}{extra} · {}/{}   #{}",
                    t(name),
                    field(hit, "script"),
                    field(hit, "node"),
                    number(hit, "visit")
                );
                single(ui, &text, source(hit), jump);
            }
        } else {
            ui.weak(t("miss"));
        }
    }

    pub fn timings(&mut self, ui: &mut egui::Ui, client: &mut Client, jump: &mut Option<Source>) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.assets, false, t("step_time"));
            ui.selectable_value(&mut self.assets, true, t("resource_time"));
            ui.separator();
            ui.selectable_value(&mut self.peak, false, t("total"));
            ui.selectable_value(&mut self.peak, true, t("peak"));
        });
        let threshold = if self.assets {
            self.asset_threshold.get_or_insert(17)
        } else {
            self.step_threshold.get_or_insert(5000)
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(t("threshold"));
            ui.add(
                egui::DragValue::new(threshold)
                    .suffix(" ms")
                    .speed(1.)
                    .range(1..=600_000),
            );
            if !self.assets && client.fresh() && client.status["state"] == "running" {
                let elapsed = number(&client.status, "elapsed_us") / 1000;
                let text = format!("{} {elapsed} ms", t("current_time"));
                if elapsed >= u64::from(*threshold) {
                    ui.colored_label(ui.visuals().warn_fg_color, text);
                } else {
                    ui.weak(text);
                }
            }
        });
        let threshold = u64::from(*threshold) * 1000;
        chrome::note(
            ui,
            t(if self.assets {
                "asset_help"
            } else {
                "time_help"
            }),
        );
        let data: &mut Metrics = if self.assets {
            &mut client.journal.assets
        } else {
            &mut client.journal.steps
        };
        if data.count == 0 {
            chrome::title(ui, t(if self.assets { "no_assets" } else { "no_times" }));
            return;
        }
        ui.label(format!(
            "{} {}  ·  {} {:.3} ms  ·  {} {:.3} ms",
            t("calls"),
            data.count,
            t("total"),
            data.micros as f64 / 1000.,
            t("pause_time"),
            data.paused as f64 / 1000.
        ));
        if data.limited {
            ui.weak(t("metric_limit"));
        }
        let ranks = data.ranked(self.peak);
        if ranks.is_empty() {
            ui.weak(t("empty"));
            return;
        }
        let (total, avg, peak, fast, errors) =
            (t("total"), t("avg"), t("peak"), t("fast"), t("failures"));
        ui.spacing_mut().item_spacing.y = 3.;
        egui::ScrollArea::vertical().id_salt(("f5-time",self.assets)).max_height(300.)
            .show_rows(ui,ui.spacing().interact_size.y.max(22.),ranks.len(),|ui,range|{
                for index in range{
                    let row=&ranks[index];
                    let at=row.at.as_ref().map_or_else(String::new,|(s,n)|format!("{s}/{n}"));
                    let extra=if self.assets{
                        format!("{} B · {errors} {}",row.bytes,row.failed)
                    }else{format!("{fast} {} · {} {:.2} ms",row.fast,t("pause_time"),row.paused as f64/1000.)};
                    let text=format!("{}  {} · {at}  ×{}   {total} {:.3}   {avg} {:.3}   {peak} {:.3} ms  ·  {extra}",
                        index+1,row.name,row.calls,row.total as f64/1000.,
                        row.total as f64/1000./row.calls.max(1) as f64,row.peak as f64/1000.);
                    let text=if row.peak>=threshold || row.failed>0{format!("⚠ {text}")}else{text};
                    single(ui,&text,row.at.clone(),jump);
                }
            });
    }
}
