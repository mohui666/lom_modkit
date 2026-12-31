use crate::i18n::tr;
use crate::workspace::developer::chrome;
use anyhow::Context;
use eframe::egui;
use lom_core::{
    content_edit,
    project::{Asset, Assets, Project},
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
#[path = "content_alignment.rs"]
mod alignment;
#[path = "support_editor.rs"]
mod support_editor;
mod thumbnail;

/// The content input needed by recovery, without UI state or texture caches.
pub(crate) struct PendingContentSnapshot {
    key: String,
    source: Asset,
    draft: Value,
    files: Assets,
}

impl PendingContentSnapshot {
    pub(crate) fn apply_to_snapshot(&self, project: &mut Project) -> anyhow::Result<bool> {
        apply_content_input(project, &self.key, &self.source, &self.draft, &self.files)
    }
}

fn apply_content_input(
    project: &mut Project,
    key: &str,
    source: &Asset,
    draft: &Value,
    files: &Assets,
) -> anyhow::Result<bool> {
    anyhow::ensure!(
        project.assets.get(key) == Some(source),
        "素材已被其他操作修改；请撤销未完成的输入后重试"
    );
    content_edit::update(project, key, draft, files)?;
    Ok(true)
}

#[derive(Default)]
pub struct ContentPanel {
    references: Option<(u64, String, Value, Value, Vec<lom_core::editing::SearchHit>)>,
    key: String,
    source: Option<Asset>,
    draft: Value,
    baseline: Value,
    files: Assets,
    slot: usize,
    portrait: String,
    portrait_prefix: String,
    message: String,
    message_is_error: bool,
    preview: thumbnail::Cache,
    replace_shared: bool,
    animation_frame: Option<usize>,
    animation_playing: bool,
    animation_started: f64,
    alignment_mood: bool,
    alignment_dragging: bool,
    alignment_textures: alignment::Cache,
    aligning: Option<alignment::Batch>,
}
impl ContentPanel {
    pub(crate) fn thumbnail_pending(&mut self, ctx: &egui::Context) -> bool {
        self.preview.pending(ctx) || self.alignment_textures.pending(ctx) || self.aligning.is_some()
    }
    pub(crate) fn suspend_images(&mut self) {
        self.preview.clear();
        self.alignment_textures.clear();
        self.alignment_dragging = false;
    }

    fn is_extension(&self) -> bool {
        self.draft["type"] == "character"
            && self.draft["extends"]
                .as_str()
                .is_some_and(|id| !id.trim().is_empty())
    }

    fn replace_file(&mut self, path: &std::path::Path) -> anyhow::Result<()> {
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let name = format!("{}.{ext}", uuid_name());
        let audio = self.draft["type"] == "audio";
        anyhow::ensure!(
            if audio { matches!(ext.as_str(), "wav" | "ogg") }
            else { lom_core::content::IMAGE_EXTENSIONS.contains(&ext.as_str()) },
            "素材类型与文件格式不符"
        );
        let bytes = std::fs::read(path)?;
        anyhow::ensure!(!bytes.is_empty(), "素材文件为空");
        if ext == "gif" && !audio {
            lom_core::gif_image::first_frame(&bytes)?;
        } else if !audio {
            image::load_from_memory(&bytes)?;
        }
        let asset = Asset::stage(&name, bytes)?;
        if self.draft["type"] == "character" {
            match self.slot {
                0 => {
                    self.draft["files"]["main"] = json!(name);
                    if !self.is_extension() {
                        self.draft["portraits"]["normal"] = json!(name);
                    }
                }
                1 => {
                    lom_core::content::validate_portrait_id(&self.portrait)?;
                    self.draft["portraits"][&self.portrait] = json!(name);
                }
                2 => {
                    anyhow::ensure!(self.draft["intro"].is_object(), "请先添加介绍卡");
                    self.draft["intro"]["image"] = json!(name);
                }
                7 => self.draft["avatar"] = json!(name),
                8 => self.draft["social_thumbnail"] = json!(name),
                i => {
                    self.draft[[
                        "combat_idle",
                        "combat_attack",
                        "combat_hurt",
                        "combat_defence",
                    ][i - 3]] = json!(name)
                }
            }
        } else {
            self.draft["files"]["main"] = json!(name);
        }
        self.files.insert(name, asset);
        self.preview.clear();
        Ok(())
    }

    fn add_portraits(&mut self, paths: &[std::path::PathBuf]) -> anyhow::Result<usize> {
        anyhow::ensure!(self.draft["type"] == "character", "仅人物素材支持新增表情");
        let mut draft = self.draft.clone();
        let mut files = self.files.clone();
        let mut last = None;
        for path in paths {
            let ext = path
                .extension()
                .and_then(|v| v.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            anyhow::ensure!(
                lom_core::content::IMAGE_EXTENSIONS.contains(&ext.as_str()),
                "立绘需要 PNG/JPEG/GIF 图片"
            );
            let bytes = std::fs::read(path)?;
            if ext == "gif" {
                lom_core::gif_image::first_frame(&bytes)?;
            } else {
                image::load_from_memory(&bytes)?;
            }
            let stem = path
                .file_stem()
                .and_then(|v| v.to_str())
                .unwrap_or("portrait");
            let stem = if lom_core::content::validate_portrait_id(stem).is_ok() {
                stem
            } else {
                "portrait"
            };
            let portrait = if draft["portraits"].get(stem).is_none() {
                stem.to_owned()
            } else {
                (2..)
                    .map(|n| format!("{}_{n}", &stem[..stem.len().min(24)]))
                    .find(|name| draft["portraits"].get(name).is_none())
                    .unwrap()
            };
            let name = format!("{}.{ext}", uuid_name());
            draft["portraits"][&portrait] = json!(name);
            files.insert(name.clone(), Asset::stage(&name, bytes)?);
            last = Some(portrait);
        }
        self.draft = draft;
        self.files = files;
        if let Some(portrait) = last {
            self.portrait = portrait;
            self.slot = 1;
        }
        self.preview.clear();
        Ok(paths.len())
    }
    fn set_message(&mut self, result: anyhow::Result<String>) {
        self.message_is_error = result.is_err();
        self.message = result.unwrap_or_else(crate::error_ui::capture);
    }
    fn show_message(&self, ui: &mut egui::Ui) {
        if !self.message.is_empty() {
            if self.message_is_error {
                crate::error_ui::show_with_actions(ui, &self.message);
            } else {
                ui.label(&self.message);
            }
        }
    }
    #[cfg(test)]
    pub(crate) fn pending_fixture(project: &Project, key: &str, draft: Value) -> Self {
        let source = project.assets[key].clone();
        Self {
            key: key.into(),
            baseline: draft_from_source(&source.read().unwrap()),
            source: Some(source),
            draft,
            ..Default::default()
        }
    }
    pub fn has_pending(&self) -> bool {
        !self.key.is_empty() && (self.draft != self.baseline || !self.files.is_empty())
    }
    pub fn reset(&mut self) {
        self.suspend_images();
        self.aligning = None;
        self.alignment_mood = false;
        self.key.clear();
        self.source = None;
        self.files.clear();
        self.animation_frame = None;
        self.animation_playing = false;
        self.message.clear();
    }
    pub fn apply_pending(&mut self, project: &mut Project) -> anyhow::Result<bool> {
        if !self.apply_pending_to_snapshot(project)? {
            return Ok(false);
        }
        let source = project.assets[&self.key].clone();
        self.draft = draft_from_source(&source.read()?);
        self.source = Some(source);
        self.baseline = self.draft.clone();
        self.files.clear();
        self.message.clear();
        Ok(true)
    }
    /// Include valid in-progress input in recovery without changing the editing buffer.
    pub(crate) fn apply_pending_to_snapshot(&self, project: &mut Project) -> anyhow::Result<bool> {
        if !self.has_pending() {
            return Ok(false);
        }
        apply_content_input(project, &self.key, self.source.as_ref().context("缺少素材编辑快照")?, &self.draft, &self.files)
    }
    pub(crate) fn pending_snapshot(&self) -> Option<PendingContentSnapshot> {
        if !self.has_pending() { return None; }
        Some(PendingContentSnapshot {
            key: self.key.clone(),
            source: self.source.clone()?,
            draft: self.draft.clone(),
            files: self.files.clone(),
        })
    }
    fn select(&mut self, project: &mut Project, selection: &mut String) -> bool {
        let mut changed = false;
        if self.key != *selection && self.has_pending() {
            match self.apply_pending(project) {
                Ok(applied) => changed = applied,
                Err(error) => {
                    *selection = self.key.clone();
                    self.set_message(Err(error.context("修改尚未完成")));
                    return false;
                }
            }
        }
        let Some(bytes) = project.assets.get(selection) else {
            return changed;
        };
        let key = selection.as_str();
        if self.key != key || self.source.as_ref() != Some(bytes) {
            // External project changes must not silently replace unfinished input.
            if self.has_pending() {
                self.set_message(Err(anyhow::anyhow!(
                    "素材已被其他操作修改；请撤销未完成的输入后重试"
                )));
                return changed;
            }
            let source = match bytes.read() {
                Ok(source) => source,
                Err(error) => {
                    self.set_message(Err(error));
                    return changed;
                }
            };
            self.key = key.into();
            self.source = Some(bytes.clone());
            self.draft = draft_from_source(&source);
            self.portrait = self.draft["portraits"]
                .as_object()
                .and_then(|p| {
                    if p.contains_key("normal") {
                        Some("normal".to_owned())
                    } else {
                        p.keys().next().cloned()
                    }
                })
                .unwrap_or_default();
            self.baseline = self.draft.clone();
            self.files.clear();
            self.suspend_images();
            self.aligning = None;
            self.animation_frame = None;
            self.animation_playing = false;
            self.message.clear();
        }
        changed
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        project: &mut Project,
        selection: &mut String,
        catalog: &crate::forms::Catalog,
        revision: u64,
    ) -> bool {
        let mut changed = self.select(project, selection);
        self.poll_alignment(ui.ctx(), project);
        self.alignment_dragging = false;
        let key = self.key.clone();
        let key = key.as_str();
        if key.is_empty() || !project.assets.contains_key(key) {
            return changed;
        }
        if !self.draft.is_object() {
            ui.label(tr("内容元数据无效"));
            return changed;
        }
        let kind = self.draft["type"].as_str().unwrap_or_default().to_owned();
        let width = ui.available_width();
        let right = (width * 0.34).clamp(285., 378.);
        ui.spacing_mut().item_spacing.x = 16.;
        if width >= 842. {
            ui.horizontal_top(|ui| {
                chrome::column(ui, width - right - 16., |ui| {
                    chrome::pane(ui, |ui| self.asset_fields(ui, project, catalog, &kind));
                });
                chrome::column(ui, right, |ui| {
                    changed |= chrome::pane(ui, |ui| {
                        self.asset_sidebar(ui, project, key, &kind, revision)
                    });
                });
            });
        } else {
            chrome::limit(ui, 740., |ui| {
                chrome::pane(ui, |ui| self.asset_fields(ui, project, catalog, &kind));
                changed |= chrome::pane(ui, |ui| {
                    self.asset_sidebar(ui, project, key, &kind, revision)
                });
            });
        }
        changed
    }
    fn asset_fields(
        &mut self,
        ui: &mut egui::Ui,
        project: &Project,
        catalog: &crate::forms::Catalog,
        kind: &str,
    ) {
        chrome::title(
            ui,
            crate::i18n::key(if kind == "item" {
                "dev.item_details"
            } else {
                "dev.properties"
            }),
        );
        ui.add_space(2.);
        if kind == "character" {
            if self.draft["intro"].is_null() && ui.button(tr("添加介绍卡")).clicked() {
                self.draft["intro"] = json!({"name":self.draft["name"],"title":"","text":"","image_scale":100,"image_x":0,"image_y":0});
            }
            if self.draft["intro"].is_object() && ui.button(tr("移除介绍卡")).clicked() {
                self.draft.as_object_mut().unwrap().remove("intro");
            }
        }
        let caption = ui.label(tr("名称"));
        let mut name = self.draft["name"].as_str().unwrap_or("").to_owned();
        let id = self.draft["id"].as_str().unwrap_or_default();
        if ui
            .add(
                egui::TextEdit::singleline(&mut name)
                    .id_salt(("content-name", id))
                    .margin(egui::Margin::symmetric(9, 7))
                    .desired_width((ui.available_width() - 20.).clamp(80., 380.)),
            )
            .labelled_by(caption.id)
            .changed()
        {
            self.draft["name"] = json!(name);
        }
        if kind == "audio" {
            catalog.field(
                ui,
                &mut self.draft,
                "character",
                "绑定人物",
                "character",
                true,
                &[],
                &[],
            );
        }
        if kind == "character" {
            catalog.field(
                ui,
                &mut self.draft,
                "extends",
                "扩展原版人物",
                "official_character",
                true,
                &[],
                &[],
            );
            ui.small(crate::i18n::key("workspace.content.extension_hint"));
            crate::character_profile_panel::content(ui, &mut self.draft, catalog);
            for (key, label, field_kind) in [
                ("title", "称号", "str"),
                ("scale", "立绘缩放（%）", "float"),
                ("art_facing", "原图朝向", "facing"),
                ("mood_x", "气泡横向位置（%）", "int"),
                ("mood_y", "气泡高度（%）", "int"),
                ("initial_affinity", "初始好感度（0～100）", "int"),
            ] {
                if matches!(key, "mood_x" | "mood_y" | "initial_affinity")
                    && !self.draft["extends"].as_str().unwrap_or("").is_empty()
                {
                    continue;
                }
                catalog.field(ui, &mut self.draft, key, label, field_kind, false, &[], &[]);
            }
            if self.draft["intro"].is_object() {
                ui.collapsing(tr("人物介绍卡"), |ui| {
                    for (key, label, field_kind) in [
                        ("name", "名称", "str"),
                        ("title", "称号", "str"),
                        ("text", "介绍文字", "multiline"),
                        ("image_scale", "图片缩放（%）", "float"),
                        ("image_x", "横向偏移", "int"),
                        ("image_y", "纵向偏移", "int"),
                    ] {
                        catalog.field(
                            ui,
                            &mut self.draft["intro"],
                            key,
                            label,
                            field_kind,
                            !matches!(key, "name" | "text"),
                            &[],
                            &[],
                        );
                    }
                });
            }
        }
        if lom_core::content::GAMEPLAY_TYPES.contains(&kind) {
            gameplay_fields(ui, &mut self.draft, catalog);
        }
        if kind == "skill" {
            self.animation_controls(ui, project);
        }
        // Preserve the complete metadata editor, including future fields.
        ui.collapsing(tr("高级属性"), |ui| {
            let mut values = self.draft.clone();
            values.as_object_mut().map(|o| {
                o.remove("id");
                o.remove("type");
            });
            if crate::forms::value_editor(ui, "内容属性", &mut values, 0) {
                values["id"] = self.draft["id"].clone();
                values["type"] = self.draft["type"].clone();
                self.draft = values;
            }
        });
    }
    fn asset_sidebar(
        &mut self,
        ui: &mut egui::Ui,
        project: &mut Project,
        key: &str,
        kind: &str,
        revision: u64,
    ) -> bool {
        let mut changed = false;
        let symbol = format!("user:{}", self.draft["id"].as_str().unwrap_or_default());
        chrome::title(
            ui,
            crate::i18n::key(match kind {
                "item" => "dev.item_preview",
                "talent" | "audio" => "dev.asset_info",
                _ => "dev.asset_preview",
            }),
        );
        if !matches!(kind, "talent" | "audio") {
            let fill = chrome::canvas(ui);
            egui::Frame::NONE
                .fill(fill)
                .inner_margin(egui::Margin::same(12))
                .corner_radius(6)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    self.preview_file(ui, project, key, kind);
                    if kind == "item" {
                        ui.vertical_centered(|ui| {
                            chrome::title(ui, self.draft["name"].as_str().unwrap_or_default());
                        });
                        ui.add_space(3.);
                        let desc = self.draft["description"].as_str().unwrap_or_default();
                        if !desc.is_empty() {
                            ui.add(egui::Label::new(desc).wrap());
                        }
                    }
                });
        }
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 95.).max(70.);
            ui.add_sized(
                [w, 22.],
                egui::Label::new(egui::RichText::new(&symbol).monospace().small()).truncate(),
            )
            .on_hover_text(&symbol);
            if ui.small_button(tr("复制引用")).clicked() {
                ui.ctx().copy_text(symbol.clone());
            }
        });
        ui.separator();
        if kind != "talent" {
            ui.horizontal_wrapped(|ui| {
                ui.strong(crate::i18n::key("dev.asset_file"));
                if let Some(name) = self.draft["files"]["main"].as_str() {
                    ui.add(egui::Label::new(egui::RichText::new(name).weak()).truncate())
                        .on_hover_text(name);
                }
            });
        }
        let extension = self.is_extension();
        let mut remove_portrait = false;
        if kind != "talent" {
            ui.add_space(4.0);
            let slots = if kind == "character" {
                vec![
                    "默认立绘",
                    "指定表情",
                    "介绍卡图片",
                    "战斗待机",
                    "战斗攻击",
                    "战斗受伤",
                    "战斗防御",
                    "好感度头像",
                    "人际页缩略图",
                ]
            } else {
                vec!["主文件"]
            };
            let slot_label = |index: usize, label: &str| match (extension, index) {
                (true, 0) => crate::i18n::key("workspace.content.extension_main"),
                (_, 1) => crate::i18n::key("workspace.content.portrait_slot"),
                _ => tr(label),
            };
            self.slot = self.slot.min(slots.len() - 1);
            if slots.len() > 1 {
                egui::ComboBox::from_id_salt("content-file-slot")
                    .selected_text(format!(
                        "{}{}",
                        slot_label(self.slot, slots[self.slot]),
                        if self.slot == 0 { " *" } else { "" }
                    ))
                    .show_ui(ui, |ui| {
                        for (i, label) in slots.iter().enumerate() {
                            ui.selectable_value(
                                &mut self.slot,
                                i,
                                format!(
                                    "{}{}",
                                    slot_label(i, label),
                                    if i == 0 { " *" } else { "" }
                                ),
                            );
                        }
                    });
            }
            if extension && self.slot == 0 {
                ui.small(crate::i18n::key("workspace.content.extension_main_hint"));
            }
            if kind == "character" && self.slot == 7 {
                ui.small(tr("好感提示使用此头像；未指定时使用默认立绘。人物好感保存在当前作品的独立存档中。"));
                if self.draft["avatar"].is_string()
                    && ui.button(tr("恢复使用默认立绘头像")).clicked()
                {
                    self.draft.as_object_mut().unwrap().remove("avatar");
                    self.preview.clear();
                }
            }
            if kind == "character" && self.slot == 8 {
                ui.small(tr(
                    "用于游戏「状态 → 人际」的角色列表。留空时使用默认缩略图。",
                ));
                if self.draft["social_thumbnail"].is_string()
                    && ui.button(tr("移除自定义缩略图")).clicked()
                {
                    self.draft
                        .as_object_mut()
                        .unwrap()
                        .remove("social_thumbnail");
                    self.preview.clear();
                }
            }
            if self.slot == 1 {
                crate::forms::SearchCombo::from_id_salt("content-portrait")
                    .selected_text(if self.portrait.is_empty() {
                        crate::i18n::key("editor.content.choose_portrait")
                    } else {
                        self.portrait.clone()
                    })
                    .show_ui(ui, |ui, query| {
                        for portrait in self.draft["portraits"]
                            .as_object()
                            .into_iter()
                            .flat_map(|p| p.keys())
                        {
                            if !crate::forms::resource_matches(portrait, "", query) {
                                continue;
                            }
                            if ui
                                .selectable_value(&mut self.portrait, portrait.clone(), portrait)
                                .clicked()
                            {
                                ui.close();
                            }
                        }
                    });
                ui.horizontal(|ui| {
                    ui.label(format!("{} *", tr("表情 ID")));
                    ui.text_edit_singleline(&mut self.portrait);
                });
                ui.small(crate::i18n::key("workspace.content.portrait_hint"));
                if extension && self.draft["portraits"].get(&self.portrait).is_some() {
                    remove_portrait = ui
                        .button(crate::i18n::key("workspace.content.remove_portrait"))
                        .on_hover_text(crate::i18n::key("workspace.content.remove_portrait_hint"))
                        .clicked();
                }
            }
            if kind == "character" && ui.button(tr("新增表情立绘…")).clicked() {
                let paths = match crate::file_dialog::asset_files(
                    "立绘图片",
                    lom_core::content::IMAGE_EXTENSIONS,
                    true,
                ) {
                    Ok(paths) => paths,
                    Err(error) => {
                        self.set_message(Err(error));
                        None
                    }
                };
                if let Some(paths) = paths {
                    let result = self
                        .add_portraits(&paths)
                        .map(|count| format!("已新增 {count} 张表情立绘"));
                    self.set_message(result);
                }
            }
            if kind == "character" {
                ui.small(tr(
                    "按住 Ctrl 多选图片，Ctrl+A 全选；新增不会覆盖已有表情。",
                ));
                ui.add(
                    egui::TextEdit::singleline(&mut self.portrait_prefix)
                        .hint_text(tr("文件名前缀（可选，用于文件夹导入）")),
                );
                if ui.button(tr("从文件夹批量新增表情…")).clicked() {
                    let folder = match crate::file_dialog::asset_folder() {
                        Ok(folder) => folder,
                        Err(error) => {
                            self.set_message(Err(error));
                            None
                        }
                    };
                    if let Some(folder) = folder {
                        let result = portrait_files(&folder, &self.portrait_prefix)
                            .and_then(|paths| self.add_portraits(&paths))
                            .map(|count| format!("已新增 {count} 张表情立绘"));
                        self.set_message(result);
                    }
                }
            }
            if ui.button(tr("替换当前素材文件…")).clicked() {
                let extensions = if kind == "audio" {
                    vec!["wav", "ogg"]
                } else {
                    lom_core::content::IMAGE_EXTENSIONS.to_vec()
                };
                let path = match crate::file_dialog::asset_files("素材", &extensions, false) {
                    Ok(paths) => paths.and_then(|paths| paths.into_iter().next()),
                    Err(error) => {
                        self.set_message(Err(error));
                        None
                    }
                };
                if let Some(path) = path {
                    let result = self.replace_file(&path).map(|_| String::new());
                    self.set_message(result);
                }
            }
        }
        if kind == "character" && (!extension || self.slot == 1) {
            self.alignment_controls(ui, project, key);
        }

        // Keep in-progress typing intact (including spaces). Leaving the input,
        // choosing a file, switching resources, or saving commits the draft.
        if !self.alignment_dragging
            && (remove_portrait || !ui.ctx().wants_keyboard_input() || !self.files.is_empty())
        {
            match self.apply_pending(project) {
                Ok(applied) => changed |= applied,
                Err(error) => self.set_message(Err(error.context("修改尚未完成"))),
            }
        }
        if remove_portrait && !self.has_pending() {
            match content_edit::remove_extension_portrait(project, key, &self.portrait) {
                Ok(()) => {
                    self.reset();
                    return true;
                }
                Err(error) => self.set_message(Err(error)),
            }
        }
        ui.horizontal_wrapped(|ui| {
            if self.has_pending() && ui.button(tr("撤销未完成的输入")).clicked() {
                self.reset();
            }
            if ui.button(tr("删除项目内容（可撤销）")).clicked() {
                match content_edit::remove(project, key) {
                    Ok(()) => {
                        changed = true;
                        self.reset();
                    }
                    Err(e) => self.set_message(Err(e)),
                }
            }
        });
        // References depend on the project revision and the extension's current portrait
        // slots, not on every keystroke in a name, description, or usage field.
        if self
            .references
            .as_ref()
            .is_none_or(|(v, id, ext, portraits, _)| {
                *v != revision
                    || *id != symbol
                    || *ext != self.draft["extends"]
                    || *portraits != self.draft["portraits"]
            })
        {
            self.references = Some((
                revision,
                symbol.clone(),
                self.draft["extends"].clone(),
                self.draft["portraits"].clone(),
                content_edit::story_references(project, &self.draft),
            ));
        }
        let refs = self
            .references
            .as_ref()
            .map(|row| row.4.as_slice())
            .unwrap_or_default();
        ui.collapsing(
            crate::i18n::message(
                "workspace.content.references",
                &[("count", refs.len().to_string())],
            ),
            |ui| {
                for r in refs {
                    ui.label(format!(
                        "{}/{} · {} · {}",
                        r.story_id,
                        r.node_id.as_deref().unwrap_or_default(),
                        r.field,
                        r.value
                    ));
                }
            },
        );

        ui.collapsing(tr("共享库与导出"), |ui| {
            let root = lom_core::content::default_repository_root();
            ui.checkbox(
                &mut self.replace_shared,
                tr("允许替换共享库同 ID 内容（旧内容移入 .trash）"),
            );
            if ui
                .add_enabled(!self.has_pending(), egui::Button::new(tr("保存到共享库")))
                .clicked()
            {
                let result = content_edit::store_shared(&root, project, key, self.replace_shared)
                    .map(|b| {
                        format!(
                            "已保存到共享库；备份：{}",
                            b.map(|p| p.display().to_string())
                                .unwrap_or_else(|| "首次创建".into())
                        )
                    });
                self.set_message(result);
            }
            if ui.button(tr("从共享库移入回收目录")).clicked() {
                let result =
                    content_edit::remove_shared(&root, self.draft["id"].as_str().unwrap_or(""))
                        .map(|p| format!("已保留于 {}", p.display()));
                self.set_message(result);
            }
        });
        self.show_message(ui);
        changed
    }

    fn preview_file(&mut self, ui: &mut egui::Ui, project: &Project, key: &str, kind: &str) {
        if kind != "audio" {
            let file = if kind == "skill" && self.animation_frame.is_some() {
                self.draft["animation"]["frames"]
                    .get(self.animation_frame.unwrap())
                    .and_then(Value::as_str)
            } else if kind == "character" {
                match self.slot {
                    1 => self.draft["portraits"][&self.portrait].as_str(),
                    2 => self.draft["intro"]["image"].as_str(),
                    7 => self.draft["avatar"]
                        .as_str()
                        .or_else(|| self.draft["files"]["main"].as_str()),
                    8 => self.draft["social_thumbnail"].as_str().or_else(|| {
                        let native = self.draft["extends"]
                            .as_str()
                            .is_some_and(lom_core::character_profile::uses_native_affinity);
                        if native {
                            None
                        } else {
                            self.draft["files"]["main"].as_str()
                        }
                    }),
                    i if i >= 3 => self.draft[[
                        "combat_idle",
                        "combat_attack",
                        "combat_hurt",
                        "combat_defence",
                    ][i - 3]]
                        .as_str(),
                    _ => self.draft["files"]["main"].as_str(),
                }
            } else {
                self.draft["files"]["main"].as_str()
            };
            if let Some(name) = file {
                let asset = format!("{}{name}", key.strip_suffix("content.json").unwrap_or(""));
                if let Some(bytes) = self.files.get(name).or_else(|| project.assets.get(&asset)) {
                    self.preview.show(
                        ui,
                        bytes,
                        name,
                        kind,
                        self.animation_playing && self.animation_frame.is_some(),
                    );
                }
            }
        }
    }
    fn append_animation_frames(
        &mut self,
        project: &Project,
        paths: &[std::path::PathBuf],
    ) -> anyhow::Result<()> {
        let mut frames = self.draft["animation"]["frames"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        anyhow::ensure!(
            !paths.is_empty() && frames.len() + paths.len() <= 120,
            "招式动画最多120帧"
        );
        let prefix = self
            .key
            .strip_suffix("content.json")
            .ok_or_else(|| anyhow::anyhow!("内容路径无效"))?;
        let mut files = Assets::new();
        for (index, path) in paths.iter().enumerate() {
            anyhow::ensure!(
                path.extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("png")),
                "动画帧必须是PNG"
            );
            let bytes = std::fs::read(path)?;
            anyhow::ensure!(!bytes.is_empty(), "动画帧文件为空");
            anyhow::ensure!(
                image::guess_format(&bytes)? == image::ImageFormat::Png,
                "动画帧必须是PNG编码"
            );
            image::load_from_memory(&bytes)?;
            let original = path
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or_else(|| anyhow::anyhow!("文件名无效"))?;
            let name = if self.files.contains_key(original)
                || files.contains_key(original)
                || project.assets.contains_key(&format!("{prefix}{original}"))
            {
                format!("{}_{index}.png", uuid_name())
            } else {
                original.into()
            };
            frames.push(json!(name));
            files.insert(name.clone(), Asset::stage(&name, bytes)?);
        }
        let mut next = self.draft.clone();
        if !next["animation"].is_object() {
            next["animation"] = json!({"fps":12,"hit_frame":0,"scale":100});
        }
        next["animation"]["frames"] = json!(frames);
        lom_core::content::normalize_content_metadata(&next)?;
        self.draft = next;
        self.files.extend(files);
        self.preview.clear();
        self.animation_frame = Some(0);
        self.animation_playing = false;
        Ok(())
    }
    fn animation_controls(&mut self, ui: &mut egui::Ui, project: &Project) {
        ui.separator();
        ui.strong(tr("招式帧动画"));
        if ui.button(tr("导入／追加 PNG 动画帧…")).clicked() {
            let paths = match crate::file_dialog::asset_files("PNG动画帧", &["png"], true) {
                Ok(paths) => paths,
                Err(error) => {
                    self.set_message(Err(error));
                    None
                }
            };
            if let Some(paths) = paths {
                let result = self
                    .append_animation_frames(project, &paths)
                    .map(|_| String::new());
                self.set_message(result);
            }
        }
        if !self.draft["animation"].is_object() {
            ui.weak(tr("未添加帧动画，使用原版动作演出。"));
            return;
        }
        let mut clear = false;
        ui.horizontal(|ui| {
            if ui
                .button(tr(if self.animation_playing {
                    "暂停动画"
                } else {
                    "播放动画"
                }))
                .clicked()
            {
                self.animation_playing = !self.animation_playing;
                self.animation_started = ui.input(|i| i.time);
            }
            if ui.button(tr("预览图标")).clicked() {
                self.animation_frame = None;
                self.animation_playing = false;
            }
            clear = ui.button(tr("移除动画，使用原版动作")).clicked();
        });
        if clear {
            self.draft.as_object_mut().unwrap().remove("animation");
            self.animation_frame = None;
            self.animation_playing = false;
            return;
        }
        integer(ui, &mut self.draft["animation"], "fps", "每秒帧数", 1, 60);
        integer(
            ui,
            &mut self.draft["animation"],
            "scale",
            "动画缩放（%）",
            50,
            200,
        );
        let animation = &mut self.draft["animation"];
        let mut hit = animation["hit_frame"].as_u64().unwrap_or(0) as usize;
        let Some(frames) = animation["frames"].as_array_mut() else {
            return;
        };
        let count = frames.len();
        let mut remove = None;
        let mut swap = None;
        egui::ScrollArea::vertical()
            .id_salt("skill-animation-frames")
            .max_height(220.0)
            .show(ui, |ui| {
                for (index, file) in frames.iter().enumerate() {
                    let name = file.as_str().unwrap_or("");
                    let short = if name.chars().count() > 20 {
                        format!("{}…", name.chars().take(19).collect::<String>())
                    } else {
                        name.to_owned()
                    };
                    ui.push_id(index, |ui| {
                        ui.horizontal(|ui| {
                            if ui
                                .selectable_label(
                                    self.animation_frame == Some(index),
                                    format!("{:03} · {}", index + 1, short),
                                )
                                .on_hover_text(name)
                                .clicked()
                            {
                                self.animation_frame = Some(index);
                                self.animation_playing = false;
                            }
                            ui.radio_value(&mut hit, index, tr("命中帧"));
                            if ui.add_enabled(index > 0, egui::Button::new("↑")).clicked() {
                                swap = Some((index, index - 1));
                            }
                            if ui
                                .add_enabled(index + 1 < count, egui::Button::new("↓"))
                                .clicked()
                            {
                                swap = Some((index, index + 1));
                            }
                            if ui
                                .add_enabled(count > 1, egui::Button::new(tr("移除")).small())
                                .clicked()
                            {
                                remove = Some(index);
                            }
                        });
                    });
                }
            });
        if let Some((a, b)) = swap {
            frames.swap(a, b);
            if hit == a {
                hit = b;
            } else if hit == b {
                hit = a;
            }
            self.animation_frame = Some(b);
        }
        if let Some(index) = remove {
            frames.remove(index);
            if hit > index {
                hit -= 1;
            }
            hit = hit.min(frames.len().saturating_sub(1));
            self.animation_frame = Some(hit);
        }
        let count = frames.len();
        animation["hit_frame"] = json!(hit);
        if self.animation_playing && count > 0 {
            let fps = animation["fps"].as_f64().unwrap_or(12.0);
            self.animation_frame = Some(
                ((ui.input(|i| i.time) - self.animation_started).max(0.0) * fps).floor() as usize
                    % count,
            );
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(1.0 / fps));
        }
    }
}
fn choice(ui: &mut egui::Ui, row: &mut Value, field: &str, label: &str, options: &[(&str, &str)]) {
    let mut selected = row[field].as_str().unwrap_or("").to_owned();
    ui.horizontal(|ui| {
        ui.label(tr(label));
        egui::ComboBox::from_id_salt(field)
            .selected_text(tr(options
                .iter()
                .find(|(id, _)| *id == selected)
                .map(|(_, label)| *label)
                .unwrap_or(&selected)))
            .show_ui(ui, |ui| {
                for (id, label) in options {
                    ui.selectable_value(&mut selected, (*id).into(), tr(label));
                }
            });
    });
    row[field] = json!(selected);
}
fn integer(ui: &mut egui::Ui, row: &mut Value, field: &str, label: &str, min: i64, max: i64) {
    let mut number = row[field].as_i64().unwrap_or(min);
    ui.horizontal(|ui| {
        ui.label(tr(label));
        if ui
            .add(egui::DragValue::new(&mut number).range(min..=max))
            .changed()
        {
            row[field] = json!(number);
        }
    });
}
fn stat_rows(
    ui: &mut egui::Ui,
    level: &mut Value,
    field: &str,
    value_field: &str,
    label: &str,
    catalog: &crate::forms::Catalog,
) {
    ui.push_id(field, |ui| {
        ui.label(tr(label));
        let Some(rows) = level[field].as_array_mut() else {
            return;
        };
        let mut remove = None;
        for (index, row) in rows.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!("{}", index + 1));
                    if ui.small_button(tr("移除")).clicked() {
                        remove = Some(index);
                    }
                });
                catalog.field(ui, row, "stat", "属性", "stat", false, &[], &[]);
                integer(
                    ui,
                    row,
                    value_field,
                    if value_field == "min" {
                        "至少达到"
                    } else {
                        "增加数值"
                    },
                    -999999,
                    999999,
                );
            });
        }
        if let Some(index) = remove {
            rows.remove(index);
        }
        if rows.len() < 32 && ui.small_button(tr("添加属性")).clicked() {
            rows.push(json!({"stat":"internal",value_field:if value_field=="min" {0} else {1}}));
        }
    });
}
fn skill_effect_fields(ui: &mut egui::Ui, draft: &mut Value) {
    ui.strong(tr("命中后附加效果（可选）"));
    let Some(effects) = draft["effects"].as_array_mut() else {
        return;
    };
    let mut remove = None;
    for (index, effect) in effects.iter_mut().enumerate() {
        ui.push_id(("skill-effect", index), |ui| {
            ui.horizontal(|ui| {
                ui.label(format!(
                    "{} {}",
                    crate::i18n::key("editor.content.effect"),
                    index + 1
                ));
                if ui.small_button(tr("移除")).clicked() {
                    remove = Some(index);
                }
            });
            choice(
                ui,
                effect,
                "type",
                "效果类型",
                &[
                    ("damage", "造成伤害"),
                    ("heal", "恢复血量"),
                    ("stamina", "恢复气力"),
                ],
            );
            choice(
                ui,
                effect,
                "target",
                "效果目标",
                &[("self", "自身"), ("enemy", "对手")],
            );
            integer(ui, effect, "value", "数值", 1, 999999);
        });
    }
    if let Some(index) = remove {
        effects.remove(index);
    }
    if effects.len() < 16 && ui.button(tr("添加效果")).clicked() {
        effects.push(json!({"type":"damage","target":"enemy","value":10}));
    }
}
fn consumable_effect_fields(ui: &mut egui::Ui, draft: &mut Value, catalog: &crate::forms::Catalog) {
    let previous = draft["use_in"].clone();
    choice(
        ui,
        draft,
        "use_in",
        "使用场景",
        &[("field", "野外／剧情"), ("combat", "决斗中")],
    );
    ui.weak(tr("切换使用场景会重建效果列表。决斗道具占用一次行动。"));
    let field = draft["use_in"] == "field";
    if previous != draft["use_in"] {
        draft["effects"] = if field {
            json!([{"type":"stat","stat":"life","value":10}])
        } else {
            json!([{"type":"heal","value":10}])
        };
    }
    let Some(effects) = draft["effects"].as_array_mut() else {
        return;
    };
    let can_remove = effects.len() > 1;
    let mut remove = None;
    for (index, effect) in effects.iter_mut().enumerate() {
        ui.push_id(("consumable-effect", index), |ui| {
            ui.horizontal(|ui| {
                ui.label(format!("{} {}", tr("使用效果"), index + 1));
                if ui
                    .add_enabled(can_remove, egui::Button::new(tr("移除")).small())
                    .clicked()
                {
                    remove = Some(index);
                }
            });
            if field {
                catalog.field(ui, effect, "stat", "玩家属性", "stat", false, &[], &[]);
                integer(ui, effect, "value", "增加数值（不能为0）", -999999, 999999);
            } else {
                choice(
                    ui,
                    effect,
                    "type",
                    "效果类型",
                    &[("heal", "恢复血量"), ("stamina", "恢复气力")],
                );
                integer(ui, effect, "value", "数值", 1, 999999);
            }
        });
    }
    if let Some(index) = remove {
        effects.remove(index);
    }
    if effects.len() < 16 && ui.button(tr("添加使用效果")).clicked() {
        effects.push(if field {
            json!({"type":"stat","stat":"life","value":10})
        } else {
            json!({"type":"heal","value":10})
        });
    }
}
// ItemStatPanel.OnItemSelected reads the single localized GetDescKey() string.
// Preserve the v3 representation, including manual old lines. Never rewrite on view.
fn split_item_description(s: &str) -> (&str, &str, &str) {
    let mut at = 0;
    for line in s.split_inclusive('\n') {
        for prefix in ["用途：", "用途:", "Usage: ", "용도：", "용도: "] {
            if line.starts_with(prefix) {
                let before = &s[..at];
                let body = before
                    .strip_suffix("\r\n\r\n")
                    .or_else(|| before.strip_suffix("\n\n"))
                    .or_else(|| before.strip_suffix("\r\n"))
                    .or_else(|| before.strip_suffix('\n'))
                    .unwrap_or(before);
                return (body, &s[at + prefix.len()..], prefix);
            }
        }
        at += line.len();
    }
    (
        s,
        "",
        if crate::i18n::locale() == "ko" {
            "용도: "
        } else {
            "用途："
        },
    )
}
fn item_description(body: &str, purpose: &str, prefix: &str) -> String {
    if purpose.is_empty() {
        return body.into();
    }
    let gap = if body.is_empty() { "" } else { "\n\n" };
    format!("{body}{gap}{prefix}{purpose}")
}
fn item_text_fields(ui: &mut egui::Ui, draft: &mut Value) {
    let raw = draft["description"].as_str().unwrap_or("");
    let (text, usage, prefix) = split_item_description(raw);
    let (mut text, mut usage) = (text.to_owned(), usage.to_owned());
    let id = draft["id"].as_str().unwrap_or_default();
    let body = ui.label(tr("说明"));
    let changed = ui
        .add(
            egui::TextEdit::multiline(&mut text)
                .id_salt(("item-description", id))
                .margin(egui::Margin::symmetric(9, 7))
                .desired_rows(if ui.ctx().content_rect().width() < 820. {
                    2
                } else {
                    3
                })
                .desired_width(f32::INFINITY),
        )
        .labelled_by(body.id)
        .changed();
    let label = ui.label(crate::i18n::key("dev.item_usage"));
    let usage_changed = ui
        .add(
            egui::TextEdit::multiline(&mut usage)
                .id_salt(("item-usage", id))
                .hint_text(crate::i18n::key("dev.purpose_empty"))
                .margin(egui::Margin::symmetric(9, 7))
                .desired_rows(2)
                .desired_width(f32::INFINITY),
        )
        .labelled_by(label.id)
        .changed();
    if changed || usage_changed {
        draft["description"] = json!(item_description(&text, &usage, prefix));
    }
    ui.weak(crate::i18n::key("dev.usage_hint"));
}
fn gameplay_fields(ui: &mut egui::Ui, draft: &mut Value, catalog: &crate::forms::Catalog) {
    ui.add_space(8.0);
    if draft["type"] != "item" {
        catalog.field(
            ui,
            draft,
            "description",
            "说明",
            "multiline",
            false,
            &[],
            &[],
        );
    }
    match draft["type"].as_str().unwrap_or("") {
        "talent" => {
            ui.small(crate::i18n::key("editor.content.talent_no_effect"));
        }
        "item" => {
            let old_category = draft["category"].clone();
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 12.;
                let mut selected = draft["category"].as_str().unwrap_or("misc").to_owned();
                let labels = [
                    ("misc", "杂物"),
                    ("special", "贵重品"),
                    ("consumable", "消耗品"),
                ];
                ui.label(tr("物品类别"));
                egui::ComboBox::from_id_salt("item-category")
                    .selected_text(tr(labels
                        .iter()
                        .find(|(id, _)| *id == selected)
                        .map_or(&*selected, |v| v.1)))
                    .show_ui(ui, |ui| {
                        for (id, label) in labels {
                            ui.selectable_value(&mut selected, id.to_owned(), tr(label));
                        }
                    });
                if draft["category"] != selected {
                    draft["category"] = json!(selected);
                }
                ui.label(tr("基础价格"));
                let mut cost = draft["cost"].as_i64().unwrap_or_default();
                if ui
                    .add(egui::DragValue::new(&mut cost).range(0..=999999))
                    .changed()
                {
                    draft["cost"] = json!(cost);
                }
            });
            ui.separator();
            chrome::title(ui, crate::i18n::key("dev.fields_item"));
            item_text_fields(ui, draft);
            if draft["category"] == "consumable" {
                if old_category != "consumable" {
                    draft["use_in"] = json!("field");
                    draft["effects"] = json!([{"type":"stat","stat":"life","value":10}]);
                }
                consumable_effect_fields(ui, draft, catalog);
            }
            ui.separator();
        }
        "martial" => {
            integer(ui, draft, "cost", "秘籍价格", 0, 999999);
            ui.weak(tr(
                "按等级配置修炼点数、属性条件和升级加成；通过书籍类别的物品节点发放。",
            ));
            let Some(levels) = draft["levels"].as_array_mut() else {
                return;
            };
            let can_remove = levels.len() > 1;
            let mut remove = None;
            for (index, level) in levels.iter_mut().enumerate() {
                egui::CollapsingHeader::new(format!(
                    "{} {}",
                    crate::i18n::key("table.level"),
                    index + 1
                ))
                .id_salt(("martial-level", index))
                .default_open(index == 0)
                .show(ui, |ui| {
                    integer(ui, level, "points", "修炼所需点数", 1, 999999);
                    stat_rows(ui, level, "requirements", "min", "修炼条件", catalog);
                    ui.add_space(6.0);
                    stat_rows(ui, level, "bonuses", "delta", "升级加成", catalog);
                    ui.add_space(6.0);
                    ui.label(tr("升级天赋"));
                    let mut remove_talent = None;
                    for (i, grant) in level
                        .get_mut("talents")
                        .and_then(Value::as_array_mut)
                        .into_iter()
                        .flatten()
                        .enumerate()
                    {
                        ui.push_id(("level-talent", i), |ui| {
                            catalog.field(ui, grant, "talent", "天赋", "talent", false, &[], &[]);
                            let mut delta = grant["level"].as_i64().unwrap_or(1);
                            let before = delta;
                            egui::ComboBox::from_id_salt("talent-delta")
                                .selected_text(tr(if delta == 1 {
                                    "获得／提升一级"
                                } else {
                                    "降低一级"
                                }))
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut delta, 1, tr("获得／提升一级"));
                                    ui.selectable_value(&mut delta, -1, tr("降低一级"));
                                });
                            if delta != before {
                                grant["level"] = json!(delta);
                            }
                            if ui.small_button(tr("移除")).clicked() {
                                remove_talent = Some(i);
                            }
                        });
                    }
                    if let Some(i) = remove_talent {
                        level["talents"].as_array_mut().unwrap().remove(i);
                    }
                    if level["talents"].as_array().map_or(0, Vec::len) < 32
                        && ui.small_button(tr("添加天赋")).clicked()
                    {
                        if level.get("talents").is_none() {
                            level["talents"] = json!([]);
                        }
                        let id = catalog
                            .options("talent", &Value::Null, &[], &[])
                            .first()
                            .map(|(id, _)| id.clone())
                            .unwrap_or_default();
                        level["talents"]
                            .as_array_mut()
                            .unwrap()
                            .push(json!({"talent":id,"level":1}));
                    }
                    if ui
                        .add_enabled(can_remove, egui::Button::new(tr("移除此等级")).small())
                        .clicked()
                    {
                        remove = Some(index);
                    }
                });
            }
            if let Some(index) = remove {
                if levels.len() > 1 {
                    levels.remove(index);
                }
            }
            if levels.len() < 20 && ui.button(tr("添加等级")).clicked() {
                levels.push(json!({"points":10,"requirements":[],"bonuses":[]}));
            }
        }
        "support" => {
            support_editor::overview(ui, draft, catalog);
            choice(
                ui,
                draft,
                "trigger",
                "触发时机",
                &[
                    ("round_start", "回合开始"),
                    ("after_action", "行动之后"),
                    ("after_hit", "受击之后"),
                ],
            );
            integer(ui, draft, "chance", "整组触发概率（%）", 0, 100);
            integer(ui, draft, "uses", "可用次数（0 为不限）", 0, 99);
            ui.weak(tr("常驻属性入场即生效，不消耗次数。其余动作先判整组，再判各项概率，至少一项命中才扣一次。"));
            ui.weak(tr("在决斗 → 技能、援助与招式 → 我方援助或对手援助中选择。"));
            let mut scripted = draft["support_lua"].is_string();
            if ui.checkbox(&mut scripted, tr("使用受限 Lua 脚本")).changed() {
                if scripted {
                    let source = draft.get("_script_draft").and_then(Value::as_str).map(str::to_owned)
                        .or_else(|| support_editor::script_from_rows(draft))
                        .unwrap_or_default();
                    draft["support_lua"] = json!(source);
                } else if let Some(fields) = draft.as_object_mut() {
                    if let Some(source) = fields.remove("support_lua") {
                        if fields.get("effects").and_then(Value::as_array).is_none_or(Vec::is_empty) {
                            if let Some(rows) = support_editor::plain_rows(&source) {
                                fields.insert("effects".into(), rows);
                            }
                        }
                        fields.insert("_script_draft".into(), source);
                    }
                    fields.remove("script_actions");
                    fields.entry("effects").or_insert_with(|| json!([]));
                }
            }
            if scripted {
                ui.weak(tr("仅执行脚本。round 为回合，self_hp / enemy_hp 为气血百分比。没有符合条件的动作时不消耗次数。"));
                ui.weak("heal / stamina / damage / effect  ·  self / enemy");
                ui.weak(tr("合并完整援助可写 support('self','C567')，沿用自身条件，共用一个图标。"));
                ui.weak(tr("动作末尾可加概率。if chance(20) then 到 end 内共享一次判定。"));
                ui.collapsing(tr("共舞示例 · 常驻迴避 +30，每回合 20% 扰乱"), |ui| {
                    ui.label(tr("选择回合开始、整组 100%、次数 0。复制下方代码到脚本框。"));
                    ui.monospace(lom_core::support_script::DANCE);
                    for (id, name) in lom_core::support_script::STATS {
                        ui.label(format!("{id} · {name}"));
                    }
                });
                let error_id = ui.make_persistent_id(("support-import", draft["id"].as_str()));
                if ui.button(tr("导入援助脚本（.lua）")).clicked() {
                    let result = (|| -> anyhow::Result<()> {
                        if let Some(path) = crate::file_dialog::asset_files("Lua", &["lua"], false)?
                            .and_then(|paths| paths.into_iter().next()) {
                            anyhow::ensure!(std::fs::metadata(&path)?.len() <= 16384, "援助脚本最多 16 KiB");
                            let source = std::fs::read_to_string(&path)?;
                            let source = source.trim_start_matches('\u{feff}');
                            lom_core::support_script::compile(source)
                                .map_err(|e| anyhow::anyhow!("{}：{e}", path.display()))?;
                            draft["support_lua"] = json!(source);
                        }
                        Ok(())
                    })();
                    ui.data_mut(|data| {
                        data.remove::<String>(error_id);
                        if let Err(error) = result { data.insert_temp(error_id, error.to_string()); }
                    });
                }
                if let Some(error) = ui.data(|data| data.get_temp::<String>(error_id)) {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                let mut source = draft["support_lua"].as_str().unwrap_or_default().to_owned();
                if ui.add(egui::TextEdit::multiline(&mut source).code_editor()
                    .desired_rows(8).desired_width(f32::INFINITY)).changed() {
                    draft["support_lua"] = json!(source);
                }
                if let Err(error) = lom_core::support_script::compile(&source) {
                    ui.colored_label(ui.visuals().error_fg_color, error.to_string());
                }
                return;
            }
            if draft["_script_draft"].is_string() {
                ui.colored_label(ui.visuals().warn_fg_color, tr("当前只保存表单效果。保存前可重新勾选脚本找回原文。"));
            }
            let Some(effects) = draft["effects"].as_array_mut() else {
                return;
            };
            let count = effects.len();
            let can_remove = count > 1;
            let mut remove = None;
            let mut reorder = None;
            let mut duplicate = None;
            for (index, effect) in effects.iter_mut().enumerate() {
                ui.push_id(("support-effect", index), |ui| {
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(format!(
                            "{} {}",
                            crate::i18n::key("editor.content.effect"),
                            index + 1
                        ));
                        if ui.add_enabled(index > 0, egui::Button::new("↑").small()).on_hover_text(tr("上移")).clicked() {
                            reorder = Some((index, index - 1));
                        }
                        if ui.add_enabled(index + 1 < count, egui::Button::new("↓").small()).on_hover_text(tr("下移")).clicked() {
                            reorder = Some((index, index + 1));
                        }
                        if ui.add_enabled(count < 16, egui::Button::new(tr("复制一项")).small()).clicked() {
                            duplicate = Some(index);
                        }
                        if ui
                            .add_enabled(can_remove, egui::Button::new(tr("移除")).small())
                            .clicked()
                        {
                            remove = Some(index);
                        }
                    });
                    let prior_type = effect["type"].clone();
                    choice(
                        ui,
                        effect,
                        "type",
                        "效果类型",
                        &[
                            ("damage", "造成伤害"),
                            ("heal", "恢复血量"),
                            ("stamina", "恢复气力"),
                            ("stat", "常驻属性"),
                            ("effect", "施加决斗效果"),
                            ("support", "合并完整援助"),
                        ],
                    );
                    if effect["type"] != prior_type {
                        let fields = effect.as_object_mut().unwrap();
                        fields.remove("key");
                        fields.remove("stat");
                        match fields["type"].as_str() {
                            Some("support" | "effect") => { fields.remove("value"); }
                            _ => {
                                if fields.get("value").and_then(Value::as_i64).unwrap_or(0) <= 0 {
                                    fields.insert("value".into(), json!(10));
                                }
                            }
                        }
                    }
                    if effect["type"] == "support" {
                        let fields = effect.as_object_mut().unwrap();
                        fields.remove("chance");
                        fields.insert("target".into(), json!("self"));
                        fields.entry("key").or_insert(json!("C567"));
                        catalog.field(ui, effect, "key", "合并完整援助", "support_template", false, &[], &[]);
                        ui.weak(tr("沿用原版常驻援助的触发逻辑，与本援助共用一个图标。"));
                        return;
                    }
                    choice(
                        ui,
                        effect,
                        "target",
                        "效果目标",
                        &[("self", "持有援助的一方"), ("enemy", "对手")],
                    );
                    if effect["type"] == "stat" {
                        let fields = effect.as_object_mut().unwrap();
                        fields.remove("chance");
                        fields.entry("stat").or_insert(json!("dodge"));
                        choice(ui, effect, "stat", "属性", lom_core::support_script::STATS);
                        integer(ui, effect, "value", "增减值", -999999, 999999);
                    } else {
                        if effect["type"] == "effect" {
                            effect.as_object_mut().unwrap().entry("key").or_insert(json!("D016"));
                            catalog.field(ui, effect, "key", "决斗效果", "combat_effect", false, &[], &[]);
                            ui.horizontal(|ui| {
                                ui.label(tr("效果编号（含本作品 DataTable）"));
                                let mut key = effect["key"].as_str().unwrap_or_default().to_owned();
                                if ui.text_edit_singleline(&mut key).changed() {
                                    effect["key"] = json!(key);
                                }
                            });
                        } else {
                            integer(ui, effect, "value", "数值", 1, 999999);
                        }
                        let mut chance = effect["chance"].as_i64().unwrap_or(100);
                        ui.horizontal(|ui| {
                            ui.label(tr("本项概率（%）"));
                            if ui.add(egui::DragValue::new(&mut chance).range(0..=100)).changed() {
                                effect["chance"] = json!(chance);
                            }
                        });
                    }
                });
            }
            if let Some(index) = remove {
                effects.remove(index);
            } else if let Some((a, b)) = reorder {
                effects.swap(a, b);
            } else if let Some(index) = duplicate {
                effects.insert(index + 1, effects[index].clone());
            }
            if effects.len() < 16 && ui.button(tr("添加效果")).clicked() {
                effects.push(json!({"type":"heal","target":"self","value":10}));
            }
        }
        "skill" => {
            choice(
                ui,
                draft,
                "action",
                "动作类型",
                &[("attack", "攻击"), ("weapon", "暗器"), ("ultimate", "绝招")],
            );
            for (key, label, min, max) in [
                ("power", "招式威力（基础值）", 0, 999999),
                ("stamina_cost", "气力消耗", 0, 9999),
                ("accuracy", "命中率（%）", 0, 100),
                ("cooldown", "冷却回合", 0, 99),
                ("ai_chance", "敌方选用概率（%）", 0, 100),
            ] {
                integer(ui, draft, key, label, min, max);
            }
            skill_effect_fields(ui, draft);
        }
        _ => {}
    }
}
fn draft_from_source(bytes: &[u8]) -> Value {
    let mut draft: Value = serde_json::from_slice(bytes).unwrap_or(Value::Null);
    if let Some(kind) = draft["type"]
        .as_str()
        .filter(|kind| lom_core::content::GAMEPLAY_TYPES.contains(kind))
        .map(str::to_owned)
    {
        let defaults = match kind.as_str() {
            "item" => json!({"description":"","cost":0,"category":"misc"}),
            "martial" => json!({"description":"","cost":0}),
            "support" => json!({"description":"","trigger":"round_start","chance":100,"uses":1}),
            "talent" => json!({"description":""}),
            _ => {
                json!({"description":"","action":"attack","power":0,"stamina_cost":0,"accuracy":100,"cooldown":0,"ai_chance":100,"effects":[]})
            }
        };
        for (key, value) in defaults.as_object().unwrap() {
            draft
                .as_object_mut()
                .unwrap()
                .entry(key.clone())
                .or_insert_with(|| value.clone());
        }
        if draft["category"] == "consumable" {
            draft
                .as_object_mut()
                .unwrap()
                .entry("use_in")
                .or_insert_with(|| json!("field"));
        }
        if let Some(animation) = draft["animation"].as_object_mut() {
            for (key, value) in [("fps", 12), ("hit_frame", 0), ("scale", 100)] {
                animation.entry(key).or_insert_with(|| json!(value));
            }
        }
        if let Some(levels) = draft["levels"].as_array_mut() {
            for level in levels {
                if let Some(object) = level.as_object_mut() {
                    for field in ["requirements", "bonuses"] {
                        object.entry(field).or_insert_with(|| json!([]));
                    }
                }
            }
        }
    }
    if draft["type"] == "character" {
        for (key, default) in [
            ("title", json!("")),
            ("scale", json!(100)),
            ("art_facing", json!("left")),
            ("mood_x", json!(50)),
            ("mood_y", json!(90)),
        ] {
            if draft.get(key).is_none() {
                draft[key] = default;
            }
        }
    }
    draft
}
fn uuid_name() -> String {
    format!(
        "asset_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    )
}

pub(crate) fn portrait_files(
    folder: &std::path::Path,
    prefix: &str,
) -> anyhow::Result<Vec<std::path::PathBuf>> {
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let path = entry.path();
        if entry.file_name().to_string_lossy().starts_with(prefix)
            && path
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| lom_core::content::IMAGE_EXTENSIONS.contains(&s.to_ascii_lowercase().as_str()))
        {
            paths.push(path);
        }
    }
    paths.sort();
    anyhow::ensure!(!paths.is_empty(), "文件夹中没有匹配前缀的 PNG/JPEG/GIF 图片");
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adding_portraits_keeps_default_and_existing_expressions() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("happy.png");
        image::RgbaImage::from_pixel(16, 24, image::Rgba([255, 80, 30, 255]))
            .save(&path)
            .unwrap();
        let mut panel = ContentPanel::default();
        panel.draft = json!({"type":"character","files":{"main":"normal.png"},"portraits":{"normal":"normal.png","happy":"old-happy.png"}});
        let original = panel.draft.clone();
        panel.add_portraits(&[path.clone(), path]).unwrap();
        assert_eq!(panel.draft["files"], original["files"]);
        assert_eq!(panel.draft["portraits"]["normal"], "normal.png");
        assert_eq!(panel.draft["portraits"]["happy"], "old-happy.png");
        assert_eq!(panel.draft["portraits"].as_object().unwrap().len(), 4);
        assert!(panel.draft["portraits"].get("happy_2").is_some());
        assert!(panel.draft["portraits"].get("happy_3").is_some());
        let saved = (panel.draft.clone(), panel.files.clone());
        let bad = temp.path().join("broken.png");
        std::fs::write(&bad, b"broken").unwrap();
        assert!(panel.add_portraits(&[bad]).is_err());
        assert_eq!((panel.draft, panel.files), saved);
    }
    #[test]
    fn folder_portraits_filter_by_prefix_and_ignore_subfolders() {
        let temp = tempfile::tempdir().unwrap();
        for file in [
            "shen_happy.png",
            "shen_angry.JPG",
            "other.png",
            "shen_note.txt",
        ] {
            std::fs::write(temp.path().join(file), b"fixture").unwrap();
        }
        std::fs::create_dir(temp.path().join("shen_subfolder.png")).unwrap();
        let files = portrait_files(temp.path(), "shen_").unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(portrait_files(temp.path(), "").unwrap().len(), 3);
        assert!(portrait_files(temp.path(), "missing_").is_err());
    }
    #[test]
    fn operation_errors_use_the_component_even_without_pending_edits_and_success_keeps_its_path() {
        let mut panel = ContentPanel::default();
        assert!(!panel.has_pending());
        panel.set_message(Err(
            anyhow::anyhow!("Permission denied (os error 5)").context("C:/shared/content.json")
        ));
        let raw = panel.message.clone();
        let read = |panel: &ContentPanel| {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| panel.show_message(ui));
            });
            output
                .platform_output
                .accesskit_update
                .unwrap()
                .nodes
                .iter()
                .filter_map(|(_, node)| node.label().or_else(|| node.value()))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let shown = read(&panel);
        assert!(
            shown.contains("读写权限") && shown.contains("复制诊断信息"),
            "{shown}"
        );
        assert!(!shown.contains("C:/shared") && !shown.contains("Permission denied"));
        assert_eq!(panel.message, raw);
        let success = "已保存到共享库：C:/shared/MyCustomAsset";
        panel.set_message(Ok(success.into()));
        assert!(read(&panel).contains(success));
        assert!(!panel.message_is_error);
    }

    #[test]
    fn replacing_an_extension_main_image_leaves_its_portrait_slots_alone() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("cover.png");
        let png = include_bytes!(
            "../../../samples/showcase3/assets/user/character/showcase.xia_extra/tired.png"
        );
        std::fs::write(&path, png).unwrap();
        let mut panel = ContentPanel::default();
        panel.draft = json!({"type":"character","extends":"player",
            "files":{"main":"tired.png"},"portraits":{"tired":"tired.png"}});
        let original = panel.draft["portraits"].clone();
        panel.replace_file(&path).unwrap();
        let cover = panel.draft["files"]["main"].as_str().unwrap();
        assert_ne!(cover, "tired.png");
        assert_eq!(&*panel.files[cover].read().unwrap(), png);
        assert_eq!(panel.draft["portraits"], original);

        panel.slot = 1;
        panel.portrait = "normal".into();
        panel.replace_file(&path).unwrap();
        let overridden = panel.draft["portraits"].clone();
        assert!(overridden["normal"].is_string());
        panel.slot = 0;
        panel.replace_file(&path).unwrap();
        assert_eq!(panel.draft["portraits"], overridden);

        panel.draft.as_object_mut().unwrap().remove("extends");
        panel.replace_file(&path).unwrap();
        assert_eq!(
            panel.draft["portraits"]["normal"],
            panel.draft["files"]["main"]
        );
    }

    #[test]
    fn skill_frames_import_in_order_and_a_bad_batch_preserves_the_draft() {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(2, 2)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        let png = bytes.into_inner();
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first");
        let second = dir.path().join("second");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        let a = first.join("帧.png");
        let b = second.join("帧.png");
        std::fs::write(&a, &png).unwrap();
        std::fs::write(&b, &png).unwrap();
        let mut project = Project::new();
        let key = "assets/user/skill/demo.test/content.json".to_owned();
        project.assets.insert(key.clone(),serde_json::to_vec(&json!({"schema":1,"id":"demo.test","type":"skill","name":"试招","files":{"main":"icon.png"}})).unwrap());
        project
            .assets
            .insert("assets/user/skill/demo.test/icon.png".into(), png.clone());
        let mut panel = ContentPanel::default();
        let mut selection = key.clone();
        panel.select(&mut project, &mut selection);
        panel
            .append_animation_frames(&project, &[a.clone(), b])
            .unwrap();
        let frames = panel.draft["animation"]["frames"].as_array().unwrap();
        assert_eq!(frames.len(), 2);
        assert_ne!(frames[0], frames[1]);
        assert_eq!(frames[0], "帧.png");
        let previous_draft = panel.draft.clone();
        let previous_files = panel.files.clone();
        let bad = dir.path().join("bad.png");
        std::fs::write(&bad, b"not an image").unwrap();
        assert!(panel
            .append_animation_frames(&project, &[a.clone(), bad])
            .is_err());
        assert_eq!(panel.draft, previous_draft);
        assert_eq!(panel.files, previous_files);
        assert!(panel
            .append_animation_frames(&project, &vec![a; 119])
            .is_err());
        panel.apply_pending(&mut project).unwrap();
        let saved: Value = project.assets[&key].json().unwrap();
        assert_eq!(
            saved["animation"]["frames"],
            previous_draft["animation"]["frames"]
        );
        for file in lom_core::content::listed_content_files(&saved) {
            assert_eq!(
                &*project.assets[&format!("assets/user/skill/demo.test/{file}")].read().unwrap(),
                png
            );
        }
    }

    #[test]
    fn item_purpose_round_trip_preserves_legacy_body_and_clears_without_a_label() {
        let original = "梁家《无常针》谱，只传给梁家后人。";
        let legacy = format!("{original}\r\n\r\n用途：剧情里没有判定或收走它的地方");
        let (body, usage, prefix) = split_item_description(&legacy);
        assert_eq!(body, original);
        assert_eq!(usage, "剧情里没有判定或收走它的地方");
        let updated = item_description(body, "交给掌门\n可换取信物", prefix);
        assert_eq!(updated, format!("{original}\n\n用途：交给掌门\n可换取信物"));
        assert_eq!(
            split_item_description(&updated),
            (original, "交给掌门\n可换取信物", "用途：")
        );
        assert_eq!(item_description(body, "", prefix), original);
        assert_eq!(
            split_item_description("用途:交给掌门"),
            ("", "交给掌门", "用途:")
        );
        assert_eq!(split_item_description("原用途：救人").0, "原用途：救人");
        assert_eq!(item_description("", "寻人", prefix), "用途：寻人");
    }

    #[test]
    fn edited_special_item_purpose_survives_save_export_reopen() {
        let temp = tempfile::tempdir().unwrap();
        let mut project = Project::new();
        let key = "assets/user/item/demo.needle/content.json";
        project.stories.get_mut("main").unwrap()["nodes"][0] = json!({
            "type":"item","id":"say1","kind":"special","item":"user:demo.needle","count":1
        });
        project.assets.insert(
            key.into(),
            serde_json::to_vec(&json!({
                "type":"item","schema":1,"content_schema":1,"id":"demo.needle","name":"无常针",
                "category":"special","cost":120,"description":"梁家家传","files":{"main":"icon.png"}
            }))
            .unwrap(),
        );
        project.assets.insert(
            key.replace("content.json", "icon.png"),
            include_bytes!(
                "../../../samples/showcase3/assets/user/item/showcase.courier_token/icon.png"
            )
            .to_vec(),
        );
        let mut panel = ContentPanel::default();
        panel.select(&mut project, &mut key.to_string());
        panel.draft["description"] = json!(item_description("梁家家传", "交给掌门", "用途："));
        assert!(panel.apply_pending(&mut project).unwrap());
        let dir = temp.path().join("edited");
        project.save_to(&dir).unwrap();
        let reopened = Project::open(&dir).unwrap();
        let package = temp.path().join("edited.lommod");
        reopened.export(&package).unwrap();
        let from_package = Project::open(&package).unwrap();
        let raw = from_package.assets[key].json().unwrap();
        assert_eq!(raw["description"], "梁家家传\n\n用途：交给掌门");
        assert_eq!(raw["category"], "special");
    }
    #[test]
    fn gameplay_content_forms_preserve_documents_until_an_edit_is_committed() {
        for kind in lom_core::content::GAMEPLAY_TYPES {
            let mut project = Project::new();
            let key = format!("assets/user/{kind}/demo.test/content.json");
            let mut metadata = json!({"schema":1,"content_schema":1,"type":kind,"id":"demo.test","name":"测试内容","files":{"main":"icon.png"}});
            if *kind == "martial" {
                metadata["levels"] = json!([{"points":10}]);
            }
            if *kind == "support" {
                metadata["effects"] = json!([{"type":"heal","target":"self","value":10}]);
            }
            if *kind == "skill" {
                metadata["animation"] = json!({"frames":["icon.png"]});
            }
            project
                .assets
                .insert(key.clone(), serde_json::to_vec(&metadata).unwrap());
            project
                .assets
                .insert(key.replace("content.json", "icon.png"), b"icon".to_vec());
            let original = project.clone();
            let mut panel = ContentPanel::default();
            let mut selection = key.clone();
            panel.select(&mut project, &mut selection);
            assert!(!panel.has_pending());
            let ctx = egui::Context::default();
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    panel.show(
                        ui,
                        &mut project,
                        &mut selection,
                        &crate::forms::Catalog::new(),
                        0,
                    );
                });
            });
            assert_eq!(project, original, "{kind}");
            panel.draft["description"] = json!("修改后的说明");
            panel.apply_pending(&mut project).unwrap();
            let saved: Value = project.assets[&key].json().unwrap();
            assert_eq!(saved["description"], "修改后的说明");
            lom_core::content::normalize_content_metadata(&saved).unwrap();
        }
    }

    fn fixture() -> (Project, String, String) {
        let mut project = Project::new();
        let mut keys = Vec::new();
        for (id, kind) in [("demo.hero", "character"), ("demo.scene", "image")] {
            let prefix = format!("assets/user/{kind}/{id}/");
            let key = format!("{prefix}content.json");
            project.assets.insert(
                key.clone(),
                serde_json::to_vec(&json!({
                    "schema":1,"content_schema":1,"id":id,"type":kind,"name":id,
                    "files":{"main":"main.png"}
                }))
                .unwrap(),
            );
            project
                .assets
                .insert(format!("{prefix}main.png"), vec![1, 2, 3]);
            keys.push(key);
        }
        (project, keys[0].clone(), keys[1].clone())
    }

    #[test]
    fn viewing_content_does_not_materialize_defaults_or_mark_dirty() {
        let (mut project, first, second) = fixture();
        let original = project.assets.clone();
        let mut panel = ContentPanel::default();
        let mut selection = first;
        assert!(!panel.select(&mut project, &mut selection));
        assert_eq!(panel.draft["art_facing"], "left");
        assert!(!panel.has_pending());
        selection = second;
        assert!(!panel.select(&mut project, &mut selection));
        assert_eq!(project.assets, original);
    }

    #[test]
    fn switching_content_applies_names_and_files_before_loading_the_next_item() {
        let (mut project, first, second) = fixture();
        let mut panel = ContentPanel::default();
        let mut selection = first.clone();
        panel.select(&mut project, &mut selection);
        panel.draft["name"] = json!("新角色名");
        panel.draft["files"]["main"] = json!("new.png");
        panel.files.insert("new.png".into(), vec![4, 5, 6]);
        assert!(panel.has_pending());
        selection = second.clone();
        assert!(panel.select(&mut project, &mut selection));
        assert_eq!(selection, second);
        assert!(!panel.has_pending());
        let metadata: Value = project.assets[&first].json().unwrap();
        assert_eq!(metadata["name"], "新角色名");
        assert_eq!(metadata["files"]["main"], "new.png");
        assert_eq!(
            &*project.assets["assets/user/character/demo.hero/new.png"].read().unwrap(),
            vec![4, 5, 6]
        );
    }

    #[test]
    fn invalid_content_keeps_input_and_selection_and_cannot_be_saved() {
        let (mut project, first, second) = fixture();
        let original = project.assets.clone();
        let mut panel = ContentPanel::default();
        let mut selection = first.clone();
        panel.select(&mut project, &mut selection);
        panel.draft["files"]["main"] = json!("missing.png");
        let input = panel.draft.clone();
        selection = second;
        assert!(!panel.select(&mut project, &mut selection));
        assert_eq!(selection, first);
        assert_eq!(panel.draft, input);
        assert!(panel.has_pending());
        assert!(panel.apply_pending(&mut project).is_err());
        assert_eq!(project.assets, original);
        panel.reset();
        panel.select(&mut project, &mut selection);
        assert!(!panel.has_pending());
        assert_eq!(panel.draft["files"]["main"], "main.png");
    }

    #[test]
    fn committing_normalized_content_keeps_editor_and_saved_values_in_sync() {
        let (mut project, first, _) = fixture();
        let mut panel = ContentPanel::default();
        let mut selection = first.clone();
        panel.select(&mut project, &mut selection);
        panel.draft["name"] = json!("  林灯 旅人  ");
        panel.draft["scale"] = json!(200);
        assert!(panel.apply_pending(&mut project).unwrap());
        let saved: Value = project.assets[&first].json().unwrap();
        assert_eq!(saved["name"], "林灯 旅人");
        assert_eq!(saved["scale"], 200);
        assert_eq!(panel.draft["name"], saved["name"]);
        assert_eq!(panel.draft["scale"], saved["scale"]);
        assert!(!panel.has_pending());
    }

    #[test]
    fn recovery_snapshot_includes_pending_content_without_normalizing_active_input() {
        let (mut project, first, _) = fixture();
        let mut panel = ContentPanel::default();
        let mut selection = first.clone();
        panel.select(&mut project, &mut selection);
        panel.draft["name"] = json!("  林灯 旅人  ");
        panel.draft["files"]["main"] = json!("new.png");
        panel.files.insert("new.png".into(), vec![4, 5, 6]);
        let original = project.clone();
        let source = panel.source.clone();
        let baseline = panel.baseline.clone();
        let input = panel.draft.clone();
        let files = panel.files.clone();
        let mut recovery = project.clone();
        assert!(panel.apply_pending_to_snapshot(&mut recovery).unwrap());

        let dir = tempfile::tempdir().unwrap();
        recovery.save_to(dir.path()).unwrap();
        let restored = Project::open(dir.path()).unwrap();
        let metadata: Value = restored.assets[&first].json().unwrap();
        assert_eq!(metadata["name"], "林灯 旅人");
        assert_eq!(metadata["files"]["main"], "new.png");
        assert_eq!(
            &*restored.assets["assets/user/character/demo.hero/new.png"].read().unwrap(),
            vec![4, 5, 6]
        );
        assert_eq!(project, original);
        assert_eq!(panel.source, source);
        assert_eq!(panel.baseline, baseline);
        assert_eq!(panel.draft, input);
        assert_eq!(panel.files, files);
        assert!(panel.has_pending());
    }

    #[test]
    fn invalid_pending_content_cannot_partially_modify_recovery_snapshot() {
        let (mut project, first, _) = fixture();
        let mut panel = ContentPanel::default();
        let mut selection = first;
        panel.select(&mut project, &mut selection);
        panel.draft["name"] = json!("保留输入");
        panel.draft["files"]["main"] = json!("missing.png");
        let input = panel.draft.clone();
        let mut recovery = project.clone();
        assert!(panel.apply_pending_to_snapshot(&mut recovery).is_err());
        assert_eq!(recovery, project);
        assert_eq!(panel.draft, input);
        assert!(panel.has_pending());
    }
}
