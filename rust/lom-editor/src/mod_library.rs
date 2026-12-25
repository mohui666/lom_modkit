//! Player-facing library. Imported copies live outside game and project directories.
use super::*;
#[path = "legacy_manager.rs"]
mod legacy_manager;
use anyhow::{ensure, Context, Result};
use lom_core::legacy_sources::Sources;
use std::{fs, io, path::Path};

#[derive(Default)]
pub(super) struct Manager {
    pub page: usize,
    pub legacy: legacy_manager::Panel,
    legacy_install: Option<PathBuf>,
    pub query: String,
    pub filter: usize,
    pub open: Option<PathBuf>,
    rows: Option<Vec<PathBuf>>,
    info: std::collections::BTreeMap<PathBuf, (String, String, bool)>,
    import: Option<mpsc::Receiver<Vec<String>>>,
    messages: Vec<String>,
    remove: Option<PathBuf>,
}

fn root() -> PathBuf {
    super::settings_path().with_file_name("mod-library")
}
fn standard(path: &Path) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("lommod"))
}
fn list(dir: &Path) -> Result<Vec<PathBuf>> {
    if !dir.exists() {
        return Ok(vec![]);
    }
    ensure!(dir.is_dir() && !dir.is_symlink(), "MOD 库目录无效");
    let mut rows = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_file()
            && (standard(&path)
                || path
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("zip")))
        {
            rows.push(path);
        }
    }
    rows.sort_by_cached_key(|p| {
        p.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase()
    });
    Ok(rows)
}

fn copy_new(path: &Path, out: &Path) -> Result<()> {
    let mut file = fs::File::open(path)?;
    let mut temp = tempfile::NamedTempFile::new_in(out.parent().context("缺少目标目录")?)?;
    io::copy(&mut file, &mut temp)?;
    temp.persist_noclobber(out)
        .context("目标文件已存在，请换一个文件名")?;
    Ok(())
}

fn import(dir: &Path, path: &Path) -> Result<PathBuf> {
    if path.is_file()
        && path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    {
        ensure!(
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .to_ascii_lowercase()
                .starts_with("hrs-installer"),
            "不能导入可执行程序，请选择 MOD 压缩包或目录"
        );
        let archive = path.with_file_name("HaRyeongSeoEnhanced.zip");
        ensure!(archive.is_file(), "HRS 安装器不含剧情。请从作者发布页下载 HaRyeongSeoEnhanced.zip 后导入，或选择已安装的 Mods/HaRyeongSeoEnhanced 目录。");
        return import(dir, &archive);
    }
    fs::create_dir_all(dir)?;
    ensure!(!dir.is_symlink(), "MOD 库不能使用链接目录");
    let directory = path.is_dir();
    let package = !directory && standard(path);
    let stem = if directory {
        path.file_name()
    } else {
        path.file_stem()
    }
    .context("没有作品名称")?;
    let mut name = stem.to_owned();
    name.push(if package { ".lommod" } else { ".zip" });
    let target = dir.join(name);
    ensure!(
        !target.exists(),
        "已经有同名作品，未覆盖。请先重命名副本或移出旧版。"
    );
    if package {
        Project::open(path)?;
        copy_new(path, &target)?;
    } else {
        ensure!(
            !directory || !dir.canonicalize()?.starts_with(path.canonicalize()?),
            "请选择具体作品目录"
        );
        let src = Sources::open(path)?;
        src.save(&target)?;
    }
    Ok(target)
}
impl Manager {
    fn scan(&mut self) {
        match list(&root()) {
            Ok(rows) => {
                self.info.clear();
                for path in &rows {
                    let len = path.metadata().map(|m| m.len()).unwrap_or(0);
                    let size = if len < 1024 {
                        format!("{len} B")
                    } else if len < 1048576 {
                        format!("{:.1} KiB", len as f64 / 1024.)
                    } else {
                        format!("{:.1} MiB", len as f64 / 1048576.)
                    };
                    let (kind, compatible) = if standard(path) {
                        (
                            if lom_core::hrs::declared(path) {
                                "标准包 · HRS 只读指令及插件"
                            } else {
                                "标准包"
                            }
                            .to_string(),
                            false,
                        )
                    } else {
                        match Sources::open(path) {
                            Ok(src) => {
                                let count = src.files.len();
                                let timeback = src.timeback_root().is_some();
                                let hhg = src.files.keys().any(|k| k.ends_with("/hh_bst_4f.lua"));
                                let ok = !timeback && !hhg && legacy_manager::validate(&src).is_ok();
                                let label = if timeback {
                                    "TimeBack · 可转原生包"
                                } else if hhg {
                                    "4.17 · 可转只读原生包"
                                } else if legacy_manager::is_hrs(&src) {
                                    "HRS · 旧包只读"
                                } else if ok {
                                    "ModSupport 目录"
                                } else if src.files.keys().any(|k| k.ends_with("scenario.json")) {
                                    "场景源码"
                                } else if src.files.keys().any(|k| k.ends_with(".lua")) {
                                    "混合脚本"
                                } else {
                                    "翻译与数据"
                                };
                                (format!("{label} · {count} 个文件"), ok)
                            }
                            Err(_) => ("无法读取".into(), false),
                        }
                    };
                    self.info.insert(path.clone(), (size, kind, compatible));
                }
                self.rows = Some(rows);
            }
            Err(e) => {
                self.rows = Some(vec![]);
                self.messages.push(format!("{e:#}"));
            }
        }
    }
    pub fn poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.import else {
            return;
        };
        match rx.try_recv() {
            Ok(messages) => {
                self.messages = messages;
                self.legacy = Default::default();
            }
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(120));
                return;
            }
            Err(_) => self.messages = vec!["导入中断，请重新扫描。".into()],
        }
        self.import = None;
        self.scan();
    }
    fn start(&mut self, paths: Vec<PathBuf>) {
        let (tx, rx) = mpsc::channel();
        self.import = Some(rx);
        self.messages.clear();
        self.query.clear();
        self.filter = 0;
        self.page = 1;
        let dir = root();
        std::thread::spawn(move || {
            let mut summary = vec![];
            let mut added = 0;
            for path in paths {
                match import(&dir, &path) {
                    Ok(_) => added += 1,
                    Err(e) => summary.push(format!("{} · {e:#}", path.display())),
                }
            }
            summary.insert(
                0,
                format!("已入库 {added} 个，跳过 {} 个。原文件保留。", summary.len()),
            );
            let _ = tx.send(summary);
        });
    }
    pub fn top(&mut self, ui: &mut egui::Ui, game: bool, mods: &[Value]) {
        if self.rows.is_none() && (self.page == 1 || !game) {
            self.scan();
        }
        if !game {
            self.page = 1;
        }
        let count = self
            .rows
            .as_ref()
            .map_or_else(|| "本地库".to_string(), |v| format!("本地库  {}", v.len()));
        let enabled = mods.iter().filter(|r| r["enabled"] == true).count();
        ui.horizontal_wrapped(|ui| {
            ui.heading(crate::i18n::tr("MOD 管理器"));
            if game
                && ui
                    .selectable_label(
                        self.page == 0,
                        format!("已安装 · 标准包 {enabled}/{}", mods.len()),
                    )
                    .clicked()
            {
                self.page = 0;
                self.filter = 0;
            }
            if ui.selectable_label(self.page == 1, count).clicked() {
                self.page = 1;
                self.filter = 0;
                self.scan();
            }
            if game && ui.selectable_label(self.page == 2, crate::i18n::tr("游戏配置")).clicked() {
                self.page = 2;
            }
            ui.separator();
            ui.add_enabled_ui(self.import.is_none(), |ui| {
                if ui
                    .button(crate::i18n::tr("导入 MOD…"))
                    .on_hover_text(
                        crate::i18n::tr("可多选 .lommod 和旧 MOD ZIP、7z。选择 HRS 安装器时仅查找同目录作品包"),
                    )
                    .clicked()
                {
                    if let Some(files) = rfd::FileDialog::new()
                        .add_filter("MOD 文件", &["lommod", "zip", "7z", "exe"])
                        .pick_files()
                    {
                        self.start(files);
                    }
                }
                if ui.button(crate::i18n::tr("导入旧目录…")).clicked() {
                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                        self.start(vec![dir]);
                    }
                }
            });
            if self.import.is_some() {
                ui.spinner();
                ui.label(crate::i18n::tr("正在校验并复制…"));
            }
        });
        if self.page != 2 {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .desired_width(245.)
                        .hint_text(if self.page == 1 {
                            "搜索库内文件名"
                        } else {
                            "搜索名称、作者、编号或文件名"
                        }),
                );
                if !self.query.is_empty() && ui.small_button(crate::i18n::tr("清空")).clicked() {
                    self.query.clear();
                }
                let labels: &[&str] = if self.page == 1 {
                    &["全部", "标准包", "旧格式"]
                } else {
                    &["全部", "已启用", "已停用", "有问题"]
                };
                for (i, title) in labels.iter().enumerate() {
                    ui.selectable_value(&mut self.filter, i, *title);
                }
            });
        }
        ui.separator();
    }
    pub fn matches(&self, item: &Value, duplicate: bool) -> bool {
        let state = match self.filter {
            1 => item["enabled"] == true,
            2 => item["enabled"] == false,
            3 => duplicate || !item["error"].is_null(),
            _ => true,
        };
        let query = self.query.trim().to_lowercase();
        state
            && (query.is_empty()
                || [
                    &item["path"],
                    &item["manifest"]["name"],
                    &item["manifest"]["author"],
                    &item["manifest"]["id"],
                ]
                .iter()
                .any(|v| {
                    v.as_str()
                        .is_some_and(|s| s.to_lowercase().contains(&query))
                }))
    }
    pub fn library(&mut self, ui: &mut egui::Ui, ready: bool, game: &Path) -> Option<PathBuf> {
        let mut install = None;
        let mut deploy = None;
        let mut refresh = false;
        ui.horizontal_wrapped(|ui| {
            ui.strong(crate::i18n::tr("本地库"));
            if ui.button(crate::i18n::tr("刷新")).clicked() {
                self.scan();
            }
            ui.weak("只管理副本。标准包可以安装，旧格式可编辑、另存或转换。");
        });
        for msg in self.messages.iter().take(6) {
            ui.add(egui::Label::new(msg).wrap());
            if msg.contains("HRS 安装器不含剧情") {
                ui.hyperlink_to(
                    "打开 HRS 作者发布页",
                    "https://github.com/haryeongseo-mod/HaRyeongSeoEnhanced/releases/latest",
                );
            }
        }
        let rows = self.rows.as_deref().unwrap_or_default();
        let key = self.query.trim().to_lowercase();
        let mut shown = 0;
        for path in rows {
            let package = standard(path);
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            if (self.filter == 1 && !package)
                || (self.filter == 2 && package)
                || !path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase()
                    .contains(&key)
            {
                continue;
            }
            shown += 1;
            let Some((size, kind, compatible)) = self.info.get(path) else {
                continue;
            };
            ui.push_id(path, |ui| {
                ui.group(|ui| {
                    ui.set_min_width((ui.available_width() - 18.).max(0.));
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(name.as_ref());
                        ui.weak(kind);
                        ui.weak(size);
                        ui.separator();
                        if ui
                            .button(if package {
                                "打开编辑"
                            } else {
                                "打开 / 转换"
                            })
                            .clicked()
                        {
                            self.open = Some(path.clone());
                        }
                        if package {
                            if ui
                                .add_enabled(ready, egui::Button::new(if kind.contains("HRS") {"安装 HRS 及插件"}else{"安装到游戏"}))
                                .on_disabled_hover_text("请先完成游戏配置")
                                .clicked()
                            {
                                install = Some(path.clone());
                            }
                        } else {
                            if *compatible && ui.add_enabled(!game.as_os_str().is_empty()&&self.import.is_none(),egui::Button::new(crate::i18n::tr("安装到 Mods…"))).on_hover_text(crate::i18n::tr("仅适用于 Binarizer ModSupport 的剧情目录。其他框架请按作者说明安装。")).clicked(){self.legacy_install=Some(path.clone());}
                            ui.weak(if kind.starts_with("HRS") {"请安装 .lommod 版"}else if *compatible {"运行需原框架"}else if kind.starts_with("TimeBack") || kind.starts_with("4.17") {"转换后导出 .lommod"}else{"仅编辑，按作者说明安装"});
                        }
                        if ui.button(crate::i18n::tr("导出副本…")).clicked() {
                            if let Some(out) = rfd::FileDialog::new()
                                .set_file_name(path.file_name().unwrap().to_string_lossy())
                                .add_filter("MOD", &[if package { "lommod" } else { "zip" }])
                                .save_file()
                            {
                                self.messages = vec![match copy_new(path, &out) {
                                    Ok(()) => format!("已导出 {}", out.display()),
                                    Err(e) => format!("{e:#}"),
                                }];
                            }
                        }
                        if ui.button(crate::i18n::tr("移出库")).clicked() {
                            self.remove = Some(path.clone());
                        }
                    });
                    if self.legacy_install.as_ref()==Some(path){
                        ui.label(crate::i18n::tr("仅将单个作品的剧情资源复制到游戏 Mods 目录，跳过外层插件和配置，不覆盖已有目录。需要原作指定的 ModSupport 和依赖。请仅安装信任的脚本。"));
                        ui.horizontal(|ui|{
                            if ui.button(crate::i18n::tr("确认安装")).clicked(){deploy=Some(path.clone());self.legacy_install=None;}
                            if ui.button(crate::i18n::tr("取消安装")).clicked(){self.legacy_install=None;}
                        });
                    }
                    if self.remove.as_ref() == Some(path) {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(crate::i18n::tr("仅删除这份库内副本，不影响原件和已安装版本。"));
                            if ui.button(crate::i18n::tr("确认移出")).clicked() {
                                self.messages = vec![match fs::remove_file(path) {
                                    Ok(()) => format!("已移出 {name}"),
                                    Err(e) => e.to_string(),
                                }];
                                self.remove = None;
                                refresh = true;
                            }
                            if ui.button(crate::i18n::tr("取消")).clicked() {
                                self.remove = None;
                            }
                        });
                    }
                })
            });
        }
        if shown == 0 {
            ui.label(if rows.is_empty() {
                "本地库为空。可以导入 .lommod、旧 MOD ZIP、7z 或单个作品目录。"
            } else {
                "没有符合筛选条件的作品。"
            });
        }
        if let Some(path) = deploy {
            let (tx, rx) = mpsc::channel();
            self.import = Some(rx);
            self.messages.clear();
            self.legacy = Default::default();
            let target = game.to_owned();
            std::thread::spawn(move || {
                let message = match legacy_manager::install(&target, &path) {
                    Ok(dest) => format!(
                        "已复制到 {}。请在已安装页确认旧框架启用状态。",
                        dest.display()
                    ),
                    Err(e) => format!("{e:#}"),
                };
                let _ = tx.send(vec![message]);
            });
        }
        if refresh {
            self.scan();
        }
        install
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn import_and_manage_private_copies() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("library");
        let legacy = temp.path().join("old");
        fs::create_dir_all(legacy.join("story")).unwrap();
        fs::write(legacy.join("story/main.lua"), "wait(1)").unwrap();
        let old = import(&dir, &legacy).unwrap();
        assert!(import(&dir, &legacy).is_err());
        let standard = temp.path().join("work.lommod");
        Sources::open(&old)
            .unwrap()
            .convert()
            .unwrap()
            .export(&standard)
            .unwrap();
        let managed = import(&dir, &standard).unwrap();
        assert_eq!(list(&dir).unwrap().len(), 2);
        Project::open(&managed).unwrap();
        fs::remove_file(managed).unwrap();
        Project::open(&standard).unwrap();
        assert_eq!(list(&dir).unwrap(), vec![old]);
        assert!(legacy.join("story/main.lua").exists());
        let bad = temp.path().join("bad.lommod");
        fs::write(&bad, "not a mod").unwrap();
        assert!(import(&dir, &bad).is_err());
        assert_eq!(list(&dir).unwrap().len(), 1);
    }
}
