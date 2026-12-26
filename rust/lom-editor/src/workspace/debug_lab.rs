//! The F5 debugger is local to one editor document. Plans are opt-in and
//! transient. Only user-named presets live outside the current session.
use super::*;
use crate::workspace::developer::chrome;
use controls::Action;
use model::Source;
use session::{field, source, Client};

mod controls;
mod extensions;
mod model;
mod records;
mod session;
#[cfg(test)]
mod tests;
mod transport;
pub(crate) use model::Launch;
pub(crate) use transport::stage;

fn t(k: &str) -> String {
    crate::i18n::key(&format!("devdebug.{k}"))
}

// Use a fixed hit target and a left-aligned galley. Ui::add_sized centers
// short labels in their cells and breaks alignment in the virtualized lists.
fn row_label(
    ui: &mut egui::Ui,
    size: egui::Vec2,
    text: RichText,
    selected: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            text.text(),
        )
    });
    if ui.is_rect_visible(rect) {
        let p = ui.painter_at(rect);
        if selected || response.hovered() || response.has_focus() {
            p.rect_filled(
                rect,
                4.,
                if selected {
                    ui.visuals().selection.bg_fill
                } else {
                    ui.visuals().widgets.hovered.weak_bg_fill
                },
            );
        }
        let galley = egui::WidgetText::from(text).into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            (rect.width() - 12.).max(1.),
            egui::TextStyle::Body,
        );
        p.galley(
            rect.left_center() + egui::vec2(6., -galley.size().y * 0.5),
            galley,
            ui.visuals().text_color(),
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Hash)]
enum Page {
    #[default]
    Stops,
    Watch,
    Presets,
    Changes,
    Output,
    Picks,
    Time,
    Extensions,
    Callbacks,
}

const PAGES: [(Page, &str); 9] = [
    (Page::Stops, "stops"),
    (Page::Watch, "watch"),
    (Page::Presets, "presets"),
    (Page::Changes, "changes"),
    (Page::Output, "output"),
    (Page::Picks, "picks"),
    (Page::Time, "time"),
    (Page::Extensions, "extensions"),
    (Page::Callbacks, "callbacks_log"),
];

#[derive(Default)]
pub(super) struct DebugLab {
    settings: model::Settings,
    enabled: bool,
    target: Option<Source>,
    entry: Option<Source>,
    controls: controls::Controls,
    records: records::Records,
    extensions: extensions::Extensions,
    page: Page,
    client: Client,
}

impl DebugLab {
    pub(super) fn launch_entry(&self, chapter: &str) -> Option<&str> {
        let target = self.target.as_ref()?;
        let (script, node) = self.entry.as_ref()?;
        (target.0 == chapter && script == chapter).then_some(node.as_str())
    }

    pub(super) fn capture(&mut self, name: &str) -> bool {
        let Some(suffix) = name.strip_prefix("dev-debug-") else {
            return false;
        };
        let Some(&(page, _)) = PAGES
            .iter()
            .find(|(_, k)| suffix == *k || suffix == "callbacks" && *k == "callbacks_log")
        else {
            return false;
        };
        self.page = page;
        true
    }

    fn toggle(&mut self, at: Source) {
        self.controls.notice.clear();
        if self.settings.toggle(&at.0, &at.1) {
            self.enabled = true;
            self.controls.focused = Some(at);
        } else if self.controls.focused.as_ref() == Some(&at) {
            self.controls.focused = None;
        }
    }

    fn stop_editor(&mut self, at: Source) {
        if !self.settings.active(&at.0, &at.1) {
            self.toggle(at.clone());
        }
        self.controls.focused = Some(at);
        self.page = Page::Stops;
    }
}

impl App {
    pub(super) fn debug_launch(&mut self) -> anyhow::Result<Option<Launch>> {
        let lab = &mut self.debug_lab;
        let target = lab.target.take();
        if let (Some((script, _)), Some((entry_script, entry))) = (&target, &lab.entry) {
            if script == entry_script {
                let Some(row) = model::lookup(&self.project, script, entry) else {
                    anyhow::bail!("{} · {script}/{entry}", t("gone"));
                };
                anyhow::ensure!(
                    !lom_core::authoring_lab::is_disabled(row),
                    "{} · {script}/{entry}",
                    t("disabled")
                );
            }
        }
        (lab.enabled || target.is_some())
            .then(|| lab.settings.launch(&self.project, target.as_ref()))
            .transpose()
    }

    pub(super) fn debug_dispatched(&mut self, id: Option<String>) {
        self.debug_lab.controls.notice.clear();
        self.debug_lab.client = id.map_or_else(Client::default, |id| {
            Client::new(
                id,
                self.tools_panel.game_directory(),
                self.document_revision,
            )
        });
        if !self.debug_lab.client.request.is_empty() {
            self.debug_lab.client.origins.capture(&self.last);
        }
    }

    pub(super) fn debug_gutter(&mut self, ui: &mut egui::Ui, index: usize) {
        let Some(row) = self
            .project
            .stories
            .get(&self.current)
            .and_then(|story| story["nodes"].get(index))
        else {
            return;
        };
        let Some(node) = row["id"].as_str() else {
            return;
        };
        let disabled = lom_core::authoring_lab::is_disabled(row);
        if self.debug_lab.gutter(ui, &self.current, node, disabled) {
            self.open_dev_debugger();
        }
    }
}

impl DebugLab {
    /// The sidebar has already resolved this row. Borrow the debugger separately
    /// from the project so even a large parallel step can be drawn in place.
    pub(super) fn gutter(
        &mut self,
        ui: &mut egui::Ui,
        chapter: &str,
        node: &str,
        disabled: bool,
    ) -> bool {
        let active = self.settings.active(chapter, node);
        let live = &self.client.status;
        let paused = self.client.connected
            && !self.client.finished
            && live["paused"] == true
            && live["script"] == chapter
            && live["node"] == node;
        let (rect, response) = ui.allocate_exact_size(egui::vec2(15., 18.), egui::Sense::click());
        let pos = rect.center();
        let weak = ui.visuals().weak_text_color();
        if paused {
            ui.painter().circle_stroke(
                pos,
                6.75,
                egui::Stroke::new(1.5_f32, ui.visuals().warn_fg_color),
            );
        }
        if active || response.hovered() && !disabled {
            ui.painter().circle_filled(
                pos,
                5.,
                if active && self.enabled && !disabled {
                    Color32::from_rgb(224, 71, 65)
                } else {
                    weak
                },
            );
        } else {
            ui.painter().circle_stroke(
                pos,
                2.5,
                egui::Stroke::new(1.0_f32, weak.gamma_multiply(0.6)),
            );
        }
        let open = (!disabled || active) && response.secondary_clicked();
        if open {
            self.stop_editor((chapter.to_owned(), node.to_owned()));
        } else if (!disabled || active) && response.clicked() {
            self.toggle((chapter.to_owned(), node.to_owned()));
        }
        if response.hovered() || response.is_tooltip_open() {
            response.on_hover_ui(|ui| {
                ui.label(t(if disabled { "disabled" } else { "gutter_help" }));
            });
        }
        open
    }
}

impl App {
    fn debug_jump(&mut self, ctx: &egui::Context, (script, id): Source, automatic: bool) {
        if model::lookup(&self.project, &script, &id).is_none() {
            self.debug_lab.controls.notice = format!("{} · {script}/{id}", t("gone"));
            return;
        }
        if automatic {
            self.track();
            if self.document_revision != self.debug_lab.client.revision {
                self.debug_lab.controls.notice = t("changed");
                return;
            }
        }
        self.go_to_problem(
            ctx,
            crate::error_location::Destination::Story(script, Some(id)),
        );
    }

    pub(super) fn debug_lab_frame(&mut self, ctx: &egui::Context) {
        let follow = self.debug_lab.client.poll(ctx, self.review.debug_request());
        if follow.picked || follow.at.is_some() {
            if follow.picked {
                self.debug_lab.page = Page::Picks;
            }
            self.open_dev_debugger();
            if let Some(at) = follow.at {
                if self.debug_lab.settings.active(&at.0, &at.1) {
                    self.debug_lab.controls.focused = Some(at.clone());
                }
                self.debug_jump(ctx, at, true);
            }
        }
    }

    pub(super) fn debug_lab_ui(&mut self, ui: &mut egui::Ui) {
        let max_width = match self.debug_lab.page {
            Page::Extensions | Page::Presets => 860.,
            Page::Output | Page::Changes | Page::Callbacks => 1240.,
            _ => 1080.,
        };
        ui.set_max_width(ui.available_width().min(max_width));
        let tabs = PAGES.map(|(page, key)| (page, t(key)));
        if chrome::tabs(ui, &mut self.debug_lab.page, &tabs) {
            self.debug_lab.controls.notice.clear();
        }
        let selected = &self.story()["nodes"][self.selected];
        let at = (self.current.clone(), field(selected, "id").to_owned());
        let key = model::selected_key(selected);
        let disabled = lom_core::authoring_lab::is_disabled(selected);
        let action = self.debug_lab.toolbar(ui, &at, disabled);
        ui.add_space(7.);
        let mut jump = None;
        let page = self.debug_lab.page;
        ui.push_id(page, |ui| {
            if page == Page::Stops {
                if ui.available_width() >= 650. {
                    ui.columns(2, |cols| {
                        chrome::pane(&mut cols[0], |ui| self.debug_chapter(ui, &mut jump));
                        chrome::pane(&mut cols[1], |ui| {
                            self.debug_lab.stops(ui, &at, disabled, &mut jump)
                        });
                    });
                } else {
                    chrome::pane(ui, |ui| self.debug_lab.stops(ui, &at, disabled, &mut jump));
                    ui.add_space(6.);
                    chrome::pane(ui, |ui| self.debug_chapter(ui, &mut jump));
                }
                return;
            }
            let lab = &mut self.debug_lab;
            chrome::pane(ui, |ui| match page {
                Page::Stops => {}
                Page::Watch => lab.watchers(ui, key.as_deref()),
                Page::Presets => lab.presets(ui, &self.project),
                Page::Output | Page::Changes | Page::Callbacks => {
                    lab.records.log(ui, page, &lab.client, &mut jump)
                }
                Page::Time => lab.records.timings(ui, &mut lab.client, &mut jump),
                Page::Picks => lab.records.picks(ui, &lab.client, &mut jump),
                Page::Extensions => lab.extensions.ui(
                    ui,
                    &self.project,
                    self.document_revision,
                    &self.tools_panel.game_directory(),
                    &lab.client,
                ),
            });
        });
        match action {
            Action::Play => self.play_current(),
            Action::RunTo => {
                self.debug_lab.target = Some(at);
                self.play_chapter_start();
                self.debug_lab.target = None;
            }
            Action::Jump(at) => self.debug_jump(ui.ctx(), at, false),
            Action::None => {
                if let Some(at) = jump {
                    self.debug_jump(ui.ctx(), at, false);
                }
            }
        }
    }

    // A docked debugger can take most of the available height. Keep the real
    // chapter accessible here, using the same gutter and selection as the editor.
    fn debug_chapter(&mut self, ui: &mut egui::Ui, jump: &mut Option<Source>) {
        let count = self.story()["nodes"].as_array().map_or(0, Vec::len);
        let pos = self.selected;
        ui.horizontal_wrapped(|ui| {
            chrome::title(ui, t("chapter_steps"));
            chrome::note(
                ui,
                format!(
                    "{}    {}/{}",
                    short(&self.current, 22),
                    (pos + 1).min(count),
                    count
                ),
            );
            let row = &self.story()["nodes"][pos];
            let id = field(row, "id");
            let can_start = !id.is_empty() && !lom_core::authoring_lab::is_disabled(row);
            let current = self
                .debug_lab
                .entry
                .as_ref()
                .is_some_and(|entry| entry.0 == self.current);
            if current {
                if ui.small_button(t("reset_entry")).clicked() {
                    self.debug_lab.entry = None;
                }
            } else if ui
                .add_enabled(can_start, egui::Button::new(t("set_entry")).small())
                .on_hover_text(t("entry_help"))
                .clicked()
            {
                self.debug_lab.entry = Some((self.current.clone(), id.to_owned()));
            }
        });
        if count == 0 {
            chrome::note(ui, t("empty"));
            return;
        }
        ui.add_space(4.);
        let width = ui.available_width().round() as u32;
        let last = &mut self.debug_lab.controls.last_step;
        let follow = last.as_ref().is_none_or(|(chapter, index, w)| {
            *chapter != self.current || *index != pos || *w != width
        });
        let height = ui.spacing().interact_size.y.max(25.);
        let mut list = egui::ScrollArea::vertical()
            .id_salt("f5-chapter")
            .max_height(178.)
            .auto_shrink([false, true]);
        if follow {
            *last = Some((self.current.clone(), pos, width));
            let row = height + ui.spacing().item_spacing.y;
            list = list.vertical_scroll_offset((pos.saturating_sub(1) as f32) * row);
        }
        list.show_rows(ui, height, count, |ui, range| {
            for index in range {
                ui.push_id(index, |ui| {
                    ui.horizontal(|ui| {
                        self.debug_gutter(ui, index);
                        let node = &self.story()["nodes"][index];
                        let id = field(node, "id").to_owned();
                        let inactive = lom_core::authoring_lab::is_disabled(node);
                        let live = if inactive {
                            &node["_editor"]["suspended"]["original"]
                        } else {
                            node
                        };
                        let kind = self.catalog.node_label(live);
                        let line = screenplay::line(&self.project, live);
                        let summary = if line.trim().is_empty() {
                            id.to_string()
                        } else {
                            short(line.trim(), 70)
                        };
                        let summary = summary.replace(['\r', '\n'], " ");
                        let mut text =
                            RichText::new(format!("{:03}    {kind}   ·   {summary}", index + 1));
                        if inactive {
                            text = text.weak().strikethrough();
                        }
                        if index == pos {
                            text = text.strong().color(ui.visuals().selection.stroke.color);
                        }
                        let response = row_label(
                            ui,
                            egui::vec2(ui.available_width(), height),
                            text,
                            index == pos,
                        );
                        response.context_menu(|ui| {
                            if ui
                                .add_enabled(!inactive, egui::Button::new(t("set_entry")))
                                .clicked()
                            {
                                self.debug_lab.entry = Some((self.current.clone(), id.to_owned()));
                                ui.close();
                            }
                            if self.debug_lab.entry.is_some()
                                && ui.button(t("reset_entry")).clicked()
                            {
                                self.debug_lab.entry = None;
                                ui.close();
                            }
                        });
                        if response
                            .on_hover_text(format!("{}/{id}\n{}", self.current, t("entry_help")))
                            .clicked()
                        {
                            let at = (self.current.clone(), id.to_owned());
                            if self.debug_lab.settings.active(&at.0, &at.1) {
                                self.debug_lab.controls.focused = Some(at.clone());
                            }
                            *jump = Some(at);
                        }
                    });
                });
            }
        });
    }
}
