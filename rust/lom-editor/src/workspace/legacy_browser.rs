use super::*;
use lom_core::legacy_sources::{self, Sources};

pub(super) struct Browser {
    src: Sources,
    name: String,
    filter: String,
    current: String,
    doc: Doc,
    bom: Vec<u8>,
    changed: bool,
    dirty: bool,
    confirm: bool,
    message: String,
}
enum Doc {
    Text(String),
    Table {
        rows: Vec<Vec<String>>,
        recovered: bool,
        query: String,
        index: usize,
        hits: Vec<usize>,
    },
    Image(egui::TextureHandle),
    Other,
}
impl Browser {
    pub(super) fn open(path: &Path, ctx: &egui::Context) -> anyhow::Result<Self> {
        let src = Sources::open(path)?;
        let first = src
            .files
            .keys()
            .min_by_key(|k| {
                let k = k.to_ascii_lowercase();
                if k.ends_with("stringtable.csv")
                    || (k.rsplit('/').next().unwrap().starts_with("translation ")
                        && k.ends_with(".txt"))
                    || (k.rsplit('/').next().unwrap().starts_with("story_") && k.ends_with(".csv"))
                {
                    0
                } else if k.ends_with(".csv") {
                    1
                } else if k.ends_with(".lua") {
                    2
                } else {
                    3
                }
            })
            .unwrap()
            .clone();
        let mut browser = Self {
            src,
            name: path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            filter: String::new(),
            current: String::new(),
            doc: Doc::Other,
            bom: Vec::new(),
            changed: false,
            dirty: false,
            confirm: false,
            message: String::new(),
        };
        browser.select(ctx, first);
        Ok(browser)
    }
    fn flush(&mut self) {
        if !self.changed {
            return;
        }
        let mut data = self.bom.clone();
        let value = match &self.doc {
            Doc::Text(t) => t.clone(),
            Doc::Table { rows, .. } if self.current.to_ascii_lowercase().ends_with(".txt") => {
                legacy_sources::join_lines(rows)
            }
            Doc::Table { rows, .. } => legacy_sources::encode(rows),
            _ => return,
        };
        legacy_sources::replace_text(&mut data, &value);
        self.src.replace(self.current.clone(), data);
        self.changed = false;
    }
    fn select(&mut self, ctx: &egui::Context, name: String) {
        self.flush();
        self.message.clear();
        self.current = name;

        let lower = self.current.to_ascii_lowercase();
        let ext = lower.rsplit('.').next().unwrap();
        self.doc = Doc::Other;
        if !matches!(
            ext,
            "png"
                | "jpg"
                | "jpeg"
                | "gif"
                | "csv"
                | "lua"
                | "json"
                | "txt"
                | "md"
                | "yaml"
                | "yml"
                | "ini"
                | "cfg"
        ) {
            return;
        }
        let data = match self.src.load(&self.current) {
            Ok(d) => d,
            Err(e) => {
                self.message = format!("{e:#}");
                return;
            }
        };
        self.bom = [&b"\xef\xbb\xbf"[..], &[0xff, 0xfe], &[0xfe, 0xff]]
            .into_iter()
            .find(|b| data.starts_with(b))
            .unwrap_or_default()
            .to_vec();
        if matches!(ext, "png" | "jpg" | "jpeg" | "gif") {
            if let Ok(mut reader) =
                image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format()
            {
                let mut limits = image::Limits::default();
                limits.max_image_width = Some(8192);
                limits.max_image_height = Some(8192);
                limits.max_alloc = Some(128 * 1024 * 1024);
                reader.limits(limits);
                if let Ok(img) = reader.decode() {
                    let img = img.thumbnail(1280, 960).to_rgba8();
                    self.doc = Doc::Image(ctx.load_texture(
                        "legacy-preview",
                        egui::ColorImage::from_rgba_unmultiplied(
                            [img.width() as usize, img.height() as usize],
                            &img,
                        ),
                        Default::default(),
                    ));
                }
            }
        } else if matches!(
            ext,
            "csv" | "lua" | "json" | "txt" | "md" | "yaml" | "yml" | "ini" | "cfg"
        ) {
            if let Ok(source) = legacy_sources::text(&data, &self.current) {
                let text = source.as_str();
                if ext == "txt" && text.len() > 256 * 1024 {
                    let rows = legacy_sources::lines(text);
                    self.doc = Doc::Table {
                        hits: (0..rows.len()).collect(),
                        rows,
                        index: 0,
                        query: String::new(),
                        recovered: false,
                    };
                    return;
                }
                if ext == "csv" {
                    if let Ok((rows, recovered)) =
                        legacy_sources::table(text, lower.ends_with("stringtable.csv"))
                    {
                        if !rows.is_empty() {
                            let hits = (0..rows.len()).collect();
                            let index = usize::from(rows.len() > 1);
                            self.doc = Doc::Table {
                                rows,
                                recovered,
                                query: String::new(),
                                hits,
                                index,
                            };
                            return;
                        }
                    }
                }
                self.doc = Doc::Text(source);
            }
        }
    }
    fn document(&mut self, ui: &mut egui::Ui) {
        ui.add(egui::Label::new(RichText::new(&self.current).strong()).truncate())
            .on_hover_text(&self.current);
        ui.separator();
        if self.current.to_ascii_lowercase().ends_with(".lua") {
            if let Some(table) = self.src.script_table(&self.current) {
                if ui.button(crate::i18n::tr("按本章引用顺序查看译文")).clicked() {
                    if let Doc::Text(text) = &self.doc {
                        let keys = legacy_sources::dialogue_keys(text);
                        let chapter = self.current.clone();
                        self.select(ui.ctx(), table);
                        if let Doc::Table {
                            rows, hits, index, ..
                        } = &mut self.doc
                        {
                            let mut lookup = std::collections::HashMap::new();
                            for (i, row) in rows.iter().enumerate() {
                                lookup.entry(row[0].as_str()).or_insert(i);
                            }
                            *hits = keys
                                .iter()
                                .filter_map(|k| {
                                    lookup
                                        .get(format!("Story/{k}").as_str())
                                        .or_else(|| lookup.get(k.as_str()))
                                        .copied()
                                })
                                .collect();
                            if let Some(first) = hits.first() {
                                *index = *first;
                            }
                            self.message = format!(
                                "{} · 匹配 {} / {} 处静态引用，输入搜索词可查全表",
                                chapter,
                                hits.len(),
                                keys.len()
                            );
                        }
                    }
                }
            }
        }
        let plain = self.current.to_ascii_lowercase().ends_with(".txt");
        match &mut self.doc {
            Doc::Table {
                rows,
                recovered,
                query,
                index,
                hits,
            } => {
                if *recovered {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            "译表引号或换行异常，按键名推测分行。请核对后再应用。",
                        );
                        if ui.button(crate::i18n::tr("应用修复")).clicked() {
                            self.changed = true;
                            *recovered = false;
                        }
                    });
                }
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::TextEdit::singleline(query).hint_text(crate::i18n::tr("搜索键名或正文")))
                        .changed()
                    {
                        *hits = rows
                            .iter()
                            .enumerate()
                            .filter(|(_, r)| r.iter().any(|s| s.contains(query.as_str())))
                            .map(|(i, _)| i)
                            .collect();
                        if let Some(i) = hits.first() {
                            *index = *i;
                        }
                    }
                    ui.label(crate::i18n::message("legacy.hits", &[("hits", hits.len().to_string()), ("total", rows.len().to_string())]));
                });
                let height = ui.available_height() * 0.57;
                egui::ScrollArea::vertical()
                    .id_salt((&self.current, &*query))
                    .max_height(height)
                    .auto_shrink([false, false])
                    .show_rows(ui, 24., hits.len(), |ui, range| {
                        for n in range {
                            let i = hits[n];
                            let row = &rows[i];
                            let label = format!(
                                "{}    {}",
                                if plain {
                                    format!("{}", i + 1)
                                } else {
                                    row[0].clone()
                                },
                                row.get(1)
                                    .map_or("", |s| s.as_str())
                                    .lines()
                                    .next()
                                    .unwrap_or("")
                            );
                            if ui
                                .add_sized(
                                    [ui.available_width(), 24.],
                                    egui::Button::selectable(i == *index, label).truncate(),
                                )
                                .clicked()
                            {
                                *index = i;
                            }
                        }
                    });
                ui.separator();
                if !hits.is_empty() {
                    ui.label(crate::i18n::message("legacy.line", &[("line", (*index + 1).to_string())]));
                    ui.add_enabled_ui(!*recovered, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt(("fields", &self.current, *index))
                            .show(ui, |ui| {
                                for (col, value) in
                                    rows[*index].iter_mut().enumerate().skip(usize::from(plain))
                                {
                                    self.changed |= ui
                                        .add(
                                            egui::TextEdit::multiline(value)
                                                .desired_width(f32::INFINITY)
                                                .desired_rows(if col == 1 { 3 } else { 1 }),
                                        )
                                        .changed();
                                }
                            });
                    });
                }
            }
            Doc::Text(text) => {
                egui::ScrollArea::both()
                    .id_salt(&self.current)
                    .show(ui, |ui| {
                        self.changed |= ui
                            .add(
                                egui::TextEdit::multiline(text)
                                    .id_salt(&self.current)
                                    .code_editor()
                                    .desired_width(f32::INFINITY),
                            )
                            .changed();
                    });
            }
            Doc::Image(texture) => {
                ui.add(
                    egui::Image::new(&*texture)
                        .max_size(ui.available_size())
                        .shrink_to_fit(),
                );
            }
            Doc::Other => {
                ui.label(crate::i18n::message("legacy.bytes", &[("count", self.src.files[&self.current].to_string())]));
            }
        }
        self.dirty |= self.changed;
    }
}
impl App {
    pub(super) fn source_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut b) = self.source_browser.take() else {
            return;
        };
        let mut close = false;
        let locked = b.name.eq_ignore_ascii_case("HaRyeongSeoEnhanced")
            || b.src.files.keys().any(|k| {
                k.split('/')
                    .any(|s| s.eq_ignore_ascii_case("HaRyeongSeoEnhanced"))
            });
        egui::Modal::new(egui::Id::new("loose-sources")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 64.).min(1280.));
            ui.set_height((ctx.content_rect().height() - 84.).min(850.));
            ui.horizontal_wrapped(|ui| {
                ui.heading(if locked {"HRS 旧包 · 只读"}else{"旧 MOD 源文件"});
                ui.label(crate::i18n::message("legacy.files", &[("count", b.src.files.len().to_string())]));
                if ui
                    .button(if b.dirty {
                        "另存 ZIP *"
                    } else {
                        "另存 ZIP"
                    })
                    .clicked()
                {
                    if let Some(file) = rfd::FileDialog::new()
                        .set_file_name(format!("{}-编辑.zip", b.name))
                        .add_filter("ZIP", &["zip"])
                        .save_file()
                    {
                        b.flush();
                        match b.src.save(&file) {
                            Ok(()) => {
                                b.message = format!("已另存 {}", file.display());
                                b.dirty = false;
                                b.confirm = false;
                            }
                            Err(e) => b.message = format!("{e:#}"),
                        }
                    }
                }
                if !locked && ui
                    .button(if b.src.timeback_root().is_some() {
                        "转换 TimeBack 剧情（不含旧插件）"
                    } else if b.src.files.keys().any(|k| k.ends_with("/hh_bst_4f.lua")) {
                        "转换 4.17 原作只读包"
                    } else {
                        "转为节点工程"
                    })
                    .clicked()
                {
                    b.flush();
                    match b.src.convert() {
                        Ok(p) => {
                            self.install(p);
                            close = true;
                        }
                        Err(e) => b.message = format!("无法完整转换，仍可另存旧格式。{e:#}"),
                    }
                }
                if !locked && b.current.to_ascii_lowercase().ends_with(".lua")
                    && b.current
                        .split('/')
                        .any(|s| s.eq_ignore_ascii_case("story"))
                {
                    if ui
                        .add_enabled(!b.dirty, egui::Button::new(crate::i18n::tr("仅提取本章为节点")))
                        .on_hover_text(crate::i18n::tr("只转换本章和直接引用的译文，不含资源与其他脚本。"))
                        .on_disabled_hover_text("请先另存 ZIP 保留修改")
                        .clicked()
                    {
                        match b.src.chapter(&b.current) {
                            Ok(p) => {
                                self.install(p);
                                self.status = "已提取单章，资源、插件和其他章节需另行配置".into();
                                close = true;
                            }
                            Err(e) => b.message = format!("不能提取本章：{e:#}"),
                        }
                    }
                }
                if ui.button(crate::i18n::tr("关闭")).clicked() {
                    if b.dirty {
                        b.confirm = true;
                    } else {
                        close = true;
                    }
                }
                if b.confirm {
                    if ui.button(crate::i18n::tr("放弃修改并关闭")).clicked() {
                        close = true;
                    }
                    if ui.button(crate::i18n::tr("继续编辑")).clicked() {
                        b.confirm = false;
                    }
                }
            });
            ui.add(egui::Label::new(&b.name).truncate());
            if b.src.timeback_root().is_some() {
                ui.weak("转换后请导出 .lommod 并在 MOD 管理器中安装。无需另外安装原包里的加载器。");
            } else {
                ui.weak(
                    "源文件模式保留原目录与脚本，运行仍需原框架。仅完整转换成功后可导出 .lommod。",
                );
            }
            if !b.message.is_empty() {
                ui.add(egui::Label::new(&b.message).truncate())
                    .on_hover_text(b.message.chars().take(600).collect::<String>());
            }
            ui.separator();
            let h = ui.available_height().max(100.);
            ui.horizontal_top(|ui| {
                let w = (ui.available_width() * 0.28).min(350.);
                let mut next = None;
                ui.allocate_ui_with_layout(
                    Vec2::new(w, h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut b.filter)
                                .hint_text(crate::i18n::tr("按目录、文件名或后缀筛选"))
                                .desired_width(w),
                        );
                        ui.horizontal_wrapped(|ui| {
                            for (title, pattern) in [
                                ("全部", ""),
                                ("剧情", "story/"),
                                ("译表", ".csv"),
                                ("文本", ".txt"),
                                ("图片", ".png"),
                                ("数据", ".json"),
                            ] {
                                if ui.selectable_label(b.filter == pattern, title).clicked() {
                                    b.filter = pattern.into();
                                }
                            }
                        });
                        let key = b.filter.to_lowercase();
                        let names: Vec<_> = b
                            .src
                            .files
                            .keys()
                            .filter(|k| key.is_empty() || k.to_lowercase().contains(&key))
                            .collect();
                        egui::ScrollArea::vertical()
                            .id_salt(("source-list", &key))
                            .show_rows(ui, 24., names.len(), |ui, range| {
                                for i in range {
                                    let name = names[i];
                                    let label = name.strip_prefix(&b.src.root).unwrap_or(name);
                                    if ui
                                        .add_sized(
                                            [w, 24.],
                                            egui::Button::selectable(name == &b.current, label)
                                                .truncate(),
                                        )
                                        .on_hover_text(name)
                                        .clicked()
                                    {
                                        next = Some(name.clone());
                                    }
                                }
                            });
                    },
                );
                if let Some(name) = next {
                    b.select(ctx, name);
                }
                ui.separator();
                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        if locked {
                            ui.heading(crate::i18n::tr("HRS 原创指令"));
                            ui.label(&b.current);
                            ui.weak("专属逻辑由运行时执行，无法编辑。请导入 HRS 的 .lommod 版进行安装。");
                        } else { b.document(ui); }
                    },
                );
            });
        });
        if !close {
            self.source_browser = Some(b);
        }
    }
}

pub(super) fn zip(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("zip") || s.eq_ignore_ascii_case("7z"))
}
pub(super) fn directory(path: &Path) -> bool {
    path.is_dir()
        && !path.join("manifest.json").exists()
        && (path.join("story").is_dir()
            || path.join("Strings.csv").is_file()
            || path.join("Locale").is_dir()
            || lom_core::legacy_loose::has_content(path).unwrap_or(false))
}
impl Browser {
    pub(super) fn request_close(&mut self) {
        self.confirm = true;
    }
}

pub(super) fn instruction_window(ctx: &egui::Context, manifest: &serde_json::Value) {
    let (module, title) = if lom_core::hhg::present(manifest) {
        ("hhg_module", "4.17 原生指令 · 只读")
    } else {
        ("hrs_module", "HRS 原生指令 · 只读")
    };
    let Some(groups) = manifest[module]["instructions"].as_object() else {
        return;
    };
    let flag = egui::Id::new("hrs-native-view");
    let mut open = ctx.data(|d| d.get_temp::<bool>(flag).unwrap_or(false));
    if !open {
        return;
    }
    egui::Window::new(title)
        .open(&mut open)
        .default_width(530.)
        .default_height(420.)
        .show(ctx, |ui| {
            ui.label(crate::i18n::tr("原作指令随包安装，无法修改、删除或重排。可另行编辑追加剧情。"));
            ui.separator();
            let mut query =
                ctx.data(|d| d.get_temp::<String>(flag.with("query")).unwrap_or_default());
            ui.add(
                egui::TextEdit::singleline(&mut query)
                    .hint_text(crate::i18n::tr("搜索指令或章节编号"))
                    .desired_width(f32::INFINITY),
            );
            let needle = query.trim().to_lowercase();
            ctx.data_mut(|d| d.insert_temp(flag.with("query"), query));
            egui::ScrollArea::both()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (title, items) in groups {
                        let matches: Vec<_> = items
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|s| s.as_str())
                            .filter(|s| {
                                needle.is_empty()
                                    || title.contains(&needle)
                                    || s.to_lowercase().contains(&needle)
                            })
                            .collect();
                        if !matches.is_empty() {
                            egui::CollapsingHeader::new(format!("{}  ·  {}", title, matches.len()))
                                .id_salt((title, needle.is_empty()))
                                .default_open(!needle.is_empty())
                                .show(ui, |ui| {
                                    for item in matches {
                                        ui.monospace(item);
                                    }
                                });
                        }
                    }
                });
        });
    ctx.data_mut(|d| d.insert_temp(flag, open));
}
