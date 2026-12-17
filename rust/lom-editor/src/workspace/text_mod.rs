//! Pasted or dropped scripts create a separate work, never mutate the active tab.
use super::*;
use crate::i18n::{key, message};
use lom_core::text_mod::{self, Draft, Options};

const SAMPLE: &str = include_str!("../../../../samples/text-mod/借一场雨.txt");
const NOVEL: &str = include_str!("../../../../samples/text-mod/山门来信.txt");

#[derive(Default)]
pub(super) struct Dialog {
    pub(super) open: bool,
    text: String,
    options: Options,
    draft: Option<Draft>,
    problem: Option<String>,
    io_error: Option<String>,
    tab: usize,
    chapter: usize,
    search: String,
    replacement: Option<(String, String)>,
    correction: Option<(usize, String)>,
    accepted: BTreeSet<usize>,
}

#[derive(PartialEq)]
enum Action {
    None,
    Import,
    SaveText,
    Edit,
    Export,
}

impl Dialog {
    pub(super) fn example(&mut self) {
        self.offer(SAMPLE.into(), String::new());
    }
    pub(super) fn novel(&mut self) {
        self.offer(NOVEL.into(), String::new());
    }
    pub(super) fn import(&mut self, path: &Path) {
        self.open = true;
        match text_mod::read(path) {
            Ok(text) => self.offer(
                text,
                path.file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            ),
            Err(e) => self.io_error = Some(format!("{}\n{e:#}", path.display())),
        }
    }
    fn offer(&mut self, text: String, title: String) {
        if !self.text.is_empty() && self.text != SAMPLE && self.text != NOVEL && self.text != text {
            self.replacement = Some((text, title));
            return;
        }
        self.replace(text, title);
    }
    fn replace(&mut self, text: String, title: String) {
        *self = Self {
            open: true,
            text,
            options: Options {
                title,
                ..Default::default()
            },
            ..Default::default()
        };
        self.refresh();
    }
    fn refresh(&mut self) {
        self.correction = None;
        self.accepted.clear();
        self.io_error = None;
        self.problem = None;
        self.draft = None;
        if !self.text.trim().is_empty() {
            match text_mod::build(&self.text, &self.options) {
                Ok(draft) => {
                    self.chapter = self.chapter.min(draft.chapters.len() - 1);
                    self.draft = Some(draft)
                }
                Err(e) => self.problem = Some(format!("{e:#}")),
            }
        }
    }
    fn show(&mut self, ctx: &egui::Context) -> Action {
        let mut action = Action::None;
        egui::Modal::new(egui::Id::new("text-mod"))
            .frame(shell::dialog_frame_for(ctx))
            .show(ctx, |ui| {
                let size = ctx.content_rect().size();
                ui.set_width((size.x - 70.).clamp(340., 1000.));
                if shell::dialog_header(ui, &key("text_mod.title")) {
                    self.open = false;
                }
                let mut changed = false;
                ui.horizontal_wrapped(|ui| {
                    ui.label(key("text_mod.name"));
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut self.options.title)
                                .desired_width(194.)
                                .char_limit(80)
                                .hint_text(key("text_mod.auto_title")),
                        )
                        .changed();
                    ui.label(key("text_mod.author"));
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut self.options.author)
                                .desired_width(122.)
                                .char_limit(80),
                        )
                        .changed();
                    ui.separator();
                    if ui.button(key("text_mod.import")).clicked() {
                        action = Action::Import;
                    }
                    if ui.button(key("text_mod.sample")).clicked() {
                        self.example();
                    }
                    if ui.button(key("text_mod.mixed")).clicked() {
                        self.novel();
                    }
                    if ui
                        .add_enabled(
                            !self.text.is_empty(),
                            egui::Button::new(key("text_mod.save")),
                        )
                        .clicked()
                    {
                        action = Action::SaveText;
                    }
                });
                if self.replacement.is_some() {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(ui.visuals().warn_fg_color, key("text_mod.replace"));
                        if ui.button(key("text_mod.confirm")).clicked() {
                            let (text, title) = self.replacement.take().unwrap();
                            self.replace(text, title);
                        }
                        if ui.button(key("text_mod.keep")).clicked() {
                            self.replacement = None;
                        }
                    });
                }
                ui.add_space(6.);
                let h = (size.y - 310.).clamp(135., 472.);
                ui.columns(2, |columns| {
                    let ui = &mut columns[0];
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(key("text_mod.script"));
                        changed |= ui
                            .checkbox(&mut self.options.plain, key("text_mod.plain"))
                            .changed();
                    });
                    ui.add_space(4.);
                    egui::ScrollArea::vertical()
                        .id_salt("script")
                        .max_height(h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            changed |= ui
                                .add(
                                    egui::TextEdit::multiline(&mut self.text)
                                        .id_salt("text-mod-source")
                                        .desired_width(f32::INFINITY)
                                        .min_size(egui::vec2(0., h - 6.))
                                        .hint_text(key("text_mod.hint")),
                                )
                                .changed();
                        });
                    if changed {
                        self.refresh();
                    }
                    let ui = &mut columns[1];
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut self.tab, 0, key("text_mod.preview"));
                        ui.selectable_value(&mut self.tab, 1, key("text_mod.cast"));
                        if let Some(d) = &self.draft {
                            let count = d
                                .review
                                .keys()
                                .filter(|line| !self.accepted.contains(*line))
                                .count();
                            if count > 0 || self.tab == 3 {
                                ui.selectable_value(
                                    &mut self.tab,
                                    3,
                                    message("text_mod.review", &[("count", count.to_string())]),
                                );
                            }
                        }
                        ui.selectable_value(&mut self.tab, 2, key("text_mod.help"));
                    });
                    ui.add_space(4.);
                    egui::ScrollArea::vertical()
                        .id_salt(("script-preview", self.tab, self.chapter))
                        .max_height(h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if self.tab == 2 || (self.problem.is_none() && self.draft.is_none()) {
                                ui.label(key("text_mod.guide"));
                                ui.add_space(10.);
                                ui.label(key("text_mod.branch"));
                            } else if self.tab == 1 {
                                if self.mapping(ui) {
                                    self.refresh();
                                }
                            } else if let Some(error) = &self.problem {
                                ui.colored_label(ui.visuals().error_fg_color, error);
                            } else if self.tab == 3 {
                                self.review(ui);
                            } else if let Some(d) = &self.draft {
                                preview(ui, d, &mut self.chapter);
                            }
                        });
                });
                ui.add_space(6.);
                ui.separator();
                if let Some(error) = self.io_error.as_ref().or(self.problem.as_ref()) {
                    ui.add(
                        egui::Label::new(RichText::new(error).color(ui.visuals().error_fg_color))
                            .truncate(),
                    )
                    .on_hover_text(error);
                } else if let Some(d) = &self.draft {
                    ui.strong(message(
                        "text_mod.count",
                        &[
                            ("chapters", d.chapters.len().to_string()),
                            ("lines", d.lines.to_string()),
                            (
                                "cast",
                                d.cast.values().collect::<BTreeSet<_>>().len().to_string(),
                            ),
                            ("voices", d.offscreen.len().to_string()),
                            ("choices", d.choices.to_string()),
                        ],
                    ));
                } else {
                    ui.label(key("text_mod.start"));
                }
                shell::dialog_buttons(ui, |ui| {
                    let ready = self.draft.is_some()
                        && self.replacement.is_none()
                        && self.correction.is_none();
                    if ui
                        .add_enabled(
                            ready,
                            shell::studio::primary_button(ctx, key("text_mod.export")),
                        )
                        .clicked()
                    {
                        action = Action::Export;
                    }
                    if ui
                        .add_enabled(ready, egui::Button::new(key("text_mod.edit")))
                        .clicked()
                    {
                        action = Action::Edit;
                    }
                    ui.add(
                        egui::Label::new(RichText::new(key("text_mod.offline")).small()).truncate(),
                    );
                });
            });
        action
    }

    fn review(&mut self, ui: &mut egui::Ui) {
        let Some(d) = &self.draft else { return };
        if d.review.keys().all(|line| self.accepted.contains(line)) {
            ui.label(key("text_mod.done"));
            return;
        }
        ui.small(key("text_mod.check_hint"));
        let mut apply = None;
        let mut lines = self.text.split_inclusive('\n').enumerate();
        let mut offset = 0;
        for (&line, reasons) in &d.review {
            if self.accepted.contains(&line) {
                continue;
            }
            let Some((_, raw)) = lines.find(|(index, row)| {
                if *index + 1 == line {
                    return true;
                }
                offset += row.len();
                false
            }) else {
                break;
            };
            let source = raw.trim_end_matches(['\r', '\n']);
            let start = offset;
            offset += raw.len();
            ui.push_id(line, |ui| {
                ui.separator();
                ui.strong(message("text_mod.line", &[("line", line.to_string())]));
                ui.label(source);
                for reason in reasons {
                    ui.small(reason);
                }
                if let Some((_, edit)) = self.correction.as_mut().filter(|(n, _)| *n == line) {
                    ui.add(egui::TextEdit::singleline(edit).desired_width(f32::INFINITY));
                    let cancel = ui
                        .horizontal_wrapped(|ui| {
                            if ui
                                .add_enabled(
                                    !edit.trim().is_empty() && edit.as_str() != source,
                                    egui::Button::new(key("text_mod.apply")),
                                )
                                .clicked()
                            {
                                apply = Some((start..start + source.len(), edit.clone()));
                            }
                            ui.button(key("text_mod.keep")).clicked()
                        })
                        .inner;
                    if cancel {
                        self.correction = None;
                    }
                } else if self.correction.is_none() {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(key("text_mod.dismiss")).clicked() {
                            self.accepted.insert(line);
                        }
                        if ui.button(key("text_mod.correct")).clicked() {
                            self.correction = Some((line, source.into()));
                        }
                        if ui.button(key("text_mod.literal")).clicked() {
                            self.correction = Some((line, format!("旁白：{source}")));
                        }
                    });
                }
            });
        }
        if let Some((range, text)) = apply {
            self.text.replace_range(range, &text);
            self.refresh();
        }
    }

    fn mapping(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed = false;
        let data = lom_core::validate::editor_data();
        let views = data["views"].as_array().unwrap();
        let actors = data["characters"].as_array().unwrap();
        let label = |row: &Value| {
            format!(
                "{}  ·  {}",
                row["name"].as_str().unwrap(),
                row["id"].as_str().unwrap()
            )
        };
        ui.label(key("text_mod.setting"));
        let current = views
            .iter()
            .find(|r| r["id"] == self.options.view)
            .map(label)
            .unwrap_or_else(|| key("text_mod.auto_view"));
        egui::ComboBox::from_id_salt("text-mod-view")
            .selected_text(current)
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                changed |= ui
                    .selectable_value(
                        &mut self.options.view,
                        String::new(),
                        key("text_mod.auto_view"),
                    )
                    .changed();
                for row in views {
                    if text_mod::replacement_view(row["id"].as_str().unwrap()).is_some() {
                        continue;
                    }
                    changed |= ui
                        .selectable_value(
                            &mut self.options.view,
                            row["id"].as_str().unwrap().into(),
                            label(row),
                        )
                        .changed();
                }
            });
        ui.separator();
        if ui.button(key("text_mod.reset")).clicked() {
            self.options.roles.clear();
            return true;
        }
        let Some(d) = &self.draft else { return false };
        ui.add(
            egui::TextEdit::singleline(&mut self.search)
                .hint_text(key("text_mod.search"))
                .desired_width(f32::INFINITY),
        );
        for name in d.cast.keys().chain(&d.offscreen) {
            let id = d.cast.get(name);
            let current = actors
                .iter()
                .find(|r| r["id"].as_str() == id.map(String::as_str))
                .map(label)
                .unwrap_or_else(|| key("text_mod.voice"));
            ui.horizontal_wrapped(|ui| {
                ui.strong(name);
                egui::ComboBox::from_id_salt(("text-mod-cast", name))
                    .selected_text(current)
                    .width(ui.available_width().max(120.))
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(id.is_none(), key("text_mod.voice"))
                            .clicked()
                        {
                            self.options.roles.insert(name.clone(), String::new());
                            changed = true;
                        }
                        for row in actors {
                            let text = label(row);
                            if text.contains(self.search.trim())
                                && ui
                                    .selectable_label(id.is_some_and(|id| row["id"] == *id), text)
                                    .clicked()
                            {
                                self.options
                                    .roles
                                    .insert(name.clone(), row["id"].as_str().unwrap().into());
                                changed = true;
                            }
                        }
                    });
            });
        }
        changed
    }
}

fn preview(ui: &mut egui::Ui, d: &Draft, chapter: &mut usize) {
    let stories = &d.project.stories;
    let title = |id: &str| stories[id]["title"].as_str().unwrap_or(id).to_string();
    egui::ComboBox::from_id_salt("text-mod-chapter")
        .width(ui.available_width())
        .selected_text(title(&d.chapters[*chapter]))
        .show_ui(ui, |ui| {
            for (i, id) in d.chapters.iter().enumerate() {
                ui.selectable_value(chapter, i, title(id));
            }
        });
    let script = &d.chapters[*chapter];
    let nodes = stories[script]["nodes"].as_array().unwrap();
    let accent = shell::accent_for(ui.ctx());
    let mut jump = |ui: &mut egui::Ui, n: &Value, label: &str| {
        if let Some(id) = n["next_script"].as_str() {
            if ui.button(format!("{label}  →  {}", title(id))).clicked() {
                *chapter = d.chapters.iter().position(|s| s == id).unwrap();
            }
        } else {
            ui.label(format!("{label}  ·  {}", key("text_mod.end")));
        }
    };
    for (i, n) in nodes.iter().enumerate() {
        match n["type"].as_str().unwrap() {
            "scene" | "music" | "sound" => {
                let (kind, id) = match n["type"].as_str().unwrap() {
                    "scene" => ("views", &n["view"]),
                    "music" => ("music", &n["name"]),
                    _ => ("sounds", &n["name"]),
                };
                let value = lom_core::validate::editor_data()[kind]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|r| r["id"] == *id)
                    .and_then(|r| r["name"].as_str())
                    .unwrap_or_default();
                ui.small(format!("{}  ·  {}", value, id.as_str().unwrap()));
                if kind == "views" {
                    if let Some([original, _]) =
                        d.view_substitutions.get(&format!("{script}/n{}", i + 1))
                    {
                        let name = lom_core::validate::editor_data()["views"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .find(|r| r["id"] == *original)
                            .and_then(|r| r["name"].as_str())
                            .unwrap_or(original);
                        ui.small(message("text_mod.paper", &[("name", name.to_owned())]));
                    }
                }
            }
            "say" => {
                let speaker = match n["mode"].as_str().unwrap() {
                    "offscreen" => format!(
                        "{}  ·  {}",
                        n["speaker_name"].as_str().unwrap(),
                        key("text_mod.voice")
                    ),
                    "narrative" => key("text_mod.narration"),
                    mode => {
                        let person = lom_core::validate::editor_data()["characters"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .find(|r| r["id"] == n["character"])
                            .unwrap();
                        let mut name = person["name"].as_str().unwrap().to_string();
                        if mode == "think" {
                            name.push_str(&key("text_mod.think"));
                        }
                        if n["portrait"] != person["default_portrait"] {
                            name.push_str(&format!("  ·  {}", n["portrait"].as_str().unwrap()));
                        }
                        name
                    }
                };
                ui.add_space(5.);
                ui.label(RichText::new(speaker).color(accent).strong());
                if let Some(note) = n["_editor"]["note"].as_str() {
                    ui.small(format!("（{note}）"));
                }
                ui.label(n["text"].as_str().unwrap());
            }
            "choice" => {
                ui.separator();
                for (j, option) in n["options"].as_array().unwrap().iter().enumerate() {
                    jump(ui, &nodes[i + j + 1], option["text"].as_str().unwrap());
                }
                break;
            }
            "end" | "goto_scene" => {
                ui.separator();
                jump(ui, n, "");
            }
            _ => {}
        }
    }
}

impl App {
    pub(super) fn text_mod_dialog(&mut self, ctx: &egui::Context) {
        let action = self.text_mod.show(ctx);
        match action {
            Action::None => {}
            Action::Import => {
                if let Some(path) = self
                    .project_dialog()
                    .add_filter("UTF-8", &["txt", "md"])
                    .pick_file()
                {
                    self.text_mod.import(&path);
                }
            }
            Action::SaveText => {
                if let Some(path) = self
                    .project_dialog()
                    .add_filter("UTF-8", &["txt"])
                    .save_file()
                {
                    if let Err(e) =
                        lom_core::project::atomic_write(&path, self.text_mod.text.as_bytes())
                    {
                        self.text_mod.io_error = Some(format!("{e:#}"));
                    }
                }
            }
            Action::Export | Action::Edit => {
                let Some(d) = self.text_mod.draft.as_ref() else {
                    return;
                };
                let next = if action == Action::Export {
                    let name = d.project.manifest["name"]
                        .as_str()
                        .unwrap()
                        .replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_");
                    let Some(path) = self
                        .export_dialog()
                        .add_filter("LoM Modkit", &["lommod"])
                        .set_file_name(format!("{name}.lommod"))
                        .save_file()
                    else {
                        return;
                    };
                    if let Err(e) = d.export(&path) {
                        self.text_mod.io_error = Some(format!("{e:#}"));
                        return;
                    }
                    self.remember_export_directory(&path);
                    Pending::Open(path)
                } else {
                    Pending::FromText(Box::new(self.text_mod.draft.take().unwrap().project))
                };
                self.text_mod.open = false;
                self.text_mod.refresh();
                self.request(next, ctx);
            }
        }
    }
}
