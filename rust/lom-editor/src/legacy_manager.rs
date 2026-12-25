//! Binarizer ModSupport (Mortal branch, HookMods) uses Mods/<name> and
//! the comma-separated "Mod Name" key under [Mod Support].
use super::*;

fn child(parent: &Path, name: &str) -> Result<PathBuf> {
    lom_core::package::canonical_archive_name(name)?;
    ensure!(!name.contains('/'), "目录名称不能包含路径");
    let path = parent.join(name);
    match fs::symlink_metadata(&path) {
        Ok(meta) => {
            ensure!(!meta.is_symlink(), "不能操作链接目录");
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                ensure!(meta.file_attributes() & 0x400 == 0, "不能操作重解析点");
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    Ok(path)
}
fn config(game: &Path) -> Result<PathBuf> {
    game_tools::validate_root(game)?;
    child(
        &child(&child(game, "BepInEx")?, "config")?,
        "binarizer.plugin.mortal.cfg",
    )
}
fn key(text: &str) -> Result<std::ops::Range<usize>> {
    let mut inside = false;
    let mut found = None;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start_matches('\u{feff}').trim();
        if trimmed.starts_with('[') {
            inside = trimmed == "[Mod Support]";
        }
        if inside
            && line
                .split_once('=')
                .is_some_and(|(k, _)| k.trim() == "Mod Name")
        {
            ensure!(found.is_none(), "旧框架配置有重复的 Mod Name");
            let end = offset + line.trim_end_matches(['\n', '\r']).len();
            found = Some(offset + line.find('=').unwrap() + 1..end);
        }
        offset += line.len();
    }
    found.context("缺少 [Mod Support] 下的 Mod Name")
}
fn names(text: &str) -> Result<Vec<&str>> {
    Ok(text[key(text)?]
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect())
}
fn toggle(game: &Path, name: &str, on: bool) -> Result<()> {
    let file = config(game)?;
    ensure!(
        child(&child(game, "Mods")?, name)?.is_dir()
            && !name.contains([',', '\r', '\n'])
            && name.trim() == name,
        "旧 MOD 目录名无效"
    );
    let old = fs::read_to_string(&file)?;
    let mut items = names(&old)?;
    items.retain(|s| !s.eq_ignore_ascii_case(name));
    if on {
        items.push(name);
    }
    let mut updated = old.clone();
    updated.replace_range(key(&old)?, &format!(" {}", items.join(",")));
    ensure!(fs::read_to_string(&file)? == old, "配置已更新，请刷新");
    lom_core::project::atomic_write(&file, updated.as_bytes())
}

pub(super) fn is_hrs(src: &Sources) -> bool {
    src.files.keys().any(|k| {
        k.split('/')
            .any(|part| part.eq_ignore_ascii_case("HaRyeongSeoEnhanced"))
    })
}

// An installer bundle may contain a loader and a whole BepInEx tree alongside
// Mods. Only deploy a single unambiguous mod, never those shared files.
pub(super) fn validate(src: &Sources) -> Result<&str> {
    ensure!(!is_hrs(src), "HRS 需要配套插件，请使用原安装器");
    let mut nested = std::collections::BTreeSet::new();
    for key in src.files.keys() {
        let relative = &key[src.root.len()..];
        let mut parts = relative.split('/');
        if parts.next().is_some_and(|p| p.eq_ignore_ascii_case("Mods")) {
            if let (Some(name), Some(_)) = (parts.next(), parts.next()) {
                nested.insert(&key[..src.root.len() + 6 + name.len()]);
            }
        }
    }
    ensure!(nested.len() <= 1, "整合包中有多个 MOD，请分别导入作品目录");
    let prefix = nested.first().copied().unwrap_or(&src.root);
    let keys = || src.files.keys().filter(|k| k.starts_with(prefix));
    ensure!(
        keys().any(|k| {
            let k = k[prefix.len()..].to_ascii_lowercase();
            matches!(k.as_str(), "stringtable.csv" | "customstory.csv")
                || (k == "story/ch1_1.lua" && src.timeback_root().is_some())
                || k.starts_with("datatable/")
                || k.starts_with("luaequivalent/")
        }),
        "此包需要其他框架，请按作者说明安装。可继续在库中编辑。"
    );
    for key in keys() {
        let lower = key[prefix.len()..].to_ascii_lowercase();
        let ext = lower.rsplit('.').next().unwrap();
        let script =
            ext == "lua" && (lower.starts_with("story/") || lower.starts_with("luaequivalent/"));
        ensure!(
            script
                || matches!(
                    ext,
                    "csv"
                        | "json"
                        | "txt"
                        | "md"
                        | "png"
                        | "jpg"
                        | "jpeg"
                        | "gif"
                        | "mp3"
                        | "ogg"
                        | "wav"
                        | "mp4"
                )
                || lower
                    .strip_prefix("stringtable.csv.bak_")
                    .is_some_and(|s| s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')),
            "文件 {key} 无法作为旧框架剧情资源安装，请按作者说明安装。"
        );
    }
    Ok(prefix)
}

pub(super) fn install(game: &Path, path: &Path) -> Result<PathBuf> {
    game_tools::validate_root(game)?;
    let src = Sources::open(path)?;
    let prefix = validate(&src)?;
    let name = if prefix.is_empty() {
        path.file_stem()
            .and_then(|s| s.to_str())
            .context("无效作品名称")?
    } else {
        prefix.trim_end_matches('/').rsplit('/').next().unwrap()
    };
    ensure!(
        !name.contains([',', '\r', '\n']) && name.trim() == name,
        "旧 MOD 名称无效"
    );
    let mods = child(game, "Mods")?;
    let dest = child(&mods, name)?;
    ensure!(!dest.exists(), "已存在同名目录，未覆盖：{}", dest.display());
    fs::create_dir_all(&mods)?;
    let tmp = tempfile::tempdir_in(game)?;
    for key in src.files.keys().filter(|k| k.starts_with(prefix)) {
        let rel = &key[prefix.len()..];
        let file = tmp
            .path()
            .join(lom_core::package::canonical_archive_name(rel)?);
        fs::create_dir_all(file.parent().unwrap())?;
        let mut output = fs::File::create_new(&file)?;
        src.copy_to(key, &mut output)?;
    }
    ensure!(!dest.exists(), "目标目录已存在");
    fs::rename(tmp.path(), &dest)?;
    Ok(dest)
}

fn move_mod(game: &Path, name: &str, restore: bool) -> Result<()> {
    game_tools::validate_root(game)?;
    let mods = child(game, "Mods")?;
    let archive = child(game, "Mods_disabled")?;
    let (from, to) = if restore {
        (&archive, &mods)
    } else {
        (&mods, &archive)
    };
    let src = child(from, name)?;
    let dest = child(to, name)?;
    ensure!(src.is_dir() && !dest.exists(), "来源目录不存在或目标已占用");
    if let Ok(file) = config(game) {
        if file.exists() {
            let content = fs::read_to_string(file)?;
            ensure!(
                !names(&content)?
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case(name)),
                "请先在原框架中停用该作品。"
            );
        }
    }
    fs::create_dir_all(to)?;
    fs::rename(src, dest)?;
    Ok(())
}

#[derive(Default)]
pub struct Panel {
    game: PathBuf,
    rows: Vec<(String, Option<bool>)>,
    notice: String,
    archived: Vec<String>,
    confirm: Option<String>,
}
impl Panel {
    pub fn refresh(&mut self, game: &Path) {
        if self.game != game {
            self.notice.clear();
        }
        self.game = game.into();
        self.archived.clear();
        self.confirm = None;
        self.rows.clear();
        if game_tools::validate_root(game).is_err() {
            return;
        }
        if let Ok(folder) = child(game, "Mods_disabled") {
            if let Ok(list) = fs::read_dir(&folder) {
                for item in list.flatten() {
                    if let Some(name) = item.file_name().to_str() {
                        if child(&folder, name).is_ok_and(|p| {
                            p.is_dir()
                                && [
                                    "StringTable.csv",
                                    "story",
                                    "DataTable",
                                    "LuaEquivalent",
                                    "Portraits",
                                ]
                                .iter()
                                .any(|n| p.join(n).exists())
                        }) {
                            self.archived.push(name.into());
                        }
                    }
                }
                self.archived.sort();
            }
        }
        let Ok(dir) = child(game, "Mods") else { return };
        let Ok(list) = fs::read_dir(&dir) else { return };
        let cfg = config(game).ok().and_then(|p| fs::read_to_string(p).ok());
        let active = cfg.as_deref().and_then(|s| names(s).ok());
        for entry in list.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Ok(path) = child(&dir, &name) else {
                continue;
            };
            if !path.is_dir()
                || ![
                    "story",
                    "StringTable.csv",
                    "DataTable",
                    "LuaEquivalent",
                    "Portraits",
                ]
                .iter()
                .any(|n| path.join(n).exists())
            {
                continue;
            }
            let on = active
                .as_ref()
                .filter(|_| !name.eq_ignore_ascii_case("HaRyeongSeoEnhanced"))
                .map(|v| v.iter().any(|s| s.eq_ignore_ascii_case(&name)));
            self.rows.push((name, on));
        }
        self.rows.sort();
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        game: &Path,
        query: &str,
        filter: usize,
    ) -> Option<PathBuf> {
        if self.game != game {
            self.refresh(game);
        }
        let mut open = None;
        if self.rows.is_empty() && self.archived.is_empty() {
            return None;
        }
        ui.separator();
        ui.strong(crate::i18n::message("legacy.mods_count", &[("count", self.rows.len().to_string())]));
        if !self.notice.is_empty() {
            ui.label(&self.notice);
        }
        let mut refresh = false;
        for (name, on) in &self.rows {
            if !name.to_lowercase().contains(&query.trim().to_lowercase())
                || !matches!(
                    (filter, on),
                    (0, _) | (1, Some(true)) | (2, Some(false)) | (3, None)
                )
            {
                continue;
            }
            ui.horizontal_wrapped(|ui| {
                ui.strong(name);
                if ui.button(crate::i18n::tr("打开编辑")).clicked() {
                    open = Some(game.join("Mods").join(name));
                }
                if name.eq_ignore_ascii_case("HaRyeongSeoEnhanced") {
                    ui.weak("HRS 含独立插件，请用原安装器管理启停和卸载");
                    return;
                }
                if *on != Some(true) && ui.button(crate::i18n::tr("移出游戏…")).clicked() {
                    self.confirm = Some(name.clone());
                }
                if self.confirm.as_ref() == Some(name) {
                    ui.label(crate::i18n::tr("保留文件并移至 Mods_disabled"));
                    if ui.button(crate::i18n::tr("确认移出")).clicked() {
                        self.notice = match move_mod(game, name, false) {
                            Ok(()) => "已移出，可在下方恢复。".into(),
                            Err(e) => format!("{e:#}"),
                        };
                        refresh = true;
                    }
                    if ui.button(crate::i18n::tr("取消")).clicked() {
                        self.confirm = None;
                    }
                }
                if let Some(enabled) = on {
                    ui.label(if *enabled { "已启用" } else { "已停用" });
                    if ui
                        .button(if *enabled { "停用" } else { "启用" })
                        .on_hover_text(crate::i18n::tr("更新 Binarizer 的 Mod Name，重启游戏生效"))
                        .clicked()
                    {
                        self.notice = match toggle(game, name, !enabled) {
                            Ok(()) => "配置已更新，重启游戏生效。".into(),
                            Err(e) => format!("{e:#}"),
                        };
                        refresh = true;
                    }
                } else {
                    ui.weak("未找到可用的 ModSupport 配置，启用状态未知");
                }
            });
        }
        if matches!(filter, 0 | 2) {
            for name in &self.archived {
                if name.to_lowercase().contains(&query.trim().to_lowercase()) {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(name);
                        ui.weak("已移出");
                        if ui.button(crate::i18n::tr("恢复到 Mods")).clicked() {
                            self.notice = match move_mod(game, name, true) {
                                Ok(()) => "已恢复。".into(),
                                Err(e) => format!("{e:#}"),
                            };
                            refresh = true;
                        }
                    });
                }
            }
        }
        if refresh {
            self.refresh(game);
        }
        open
    }
}

#[test]
fn install_and_toggle_without_touching_other_mods() {
    let temp = tempfile::tempdir().unwrap();
    let game = temp.path();
    fs::create_dir_all(game.join("Mortal_Data/Managed")).unwrap();
    fs::write(game.join("Mortal.exe"), "").unwrap();
    fs::create_dir_all(game.join("BepInEx/config")).unwrap();
    let file = config(game).unwrap();
    let before = "[Mod Support]\r\nMod Name = test,other\r\n[Extra]\r\nMod Name = third\r\n";
    fs::write(&file, before).unwrap();
    let source = game.join("storymod");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("StringTable.csv"), "key,value").unwrap();
    let path = import(&game.join("library"), &source).unwrap();
    install(game, &path).unwrap();
    assert!(install(game, &path).is_err());
    toggle(game, "storymod", true).unwrap();
    assert_eq!(
        names(&fs::read_to_string(&file).unwrap()).unwrap(),
        vec!["test", "other", "storymod"]
    );
    assert!(move_mod(game, "storymod", false).is_err());
    toggle(game, "storymod", false).unwrap();
    move_mod(game, "storymod", false).unwrap();
    assert!(game
        .join("Mods_disabled/storymod/StringTable.csv")
        .is_file());
    move_mod(game, "storymod", true).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), before);
    fs::write(source.join("unknown.dll"), "").unwrap();
    let other = game.join("unsafe-mod");
    fs::rename(&source, &other).unwrap();
    assert!(install(game, &other).is_err());
    assert!(!game.join("Mods/unsafe-mod").exists());
}

#[test]
#[ignore = "set LOM_LEGACY_ARCHIVE to a loose ModSupport zip"]
fn copy_real_mod_into_temporary_game() {
    let temp = tempfile::tempdir().unwrap();
    let game = temp.path();
    fs::create_dir_all(game.join("Mortal_Data/Managed")).unwrap();
    fs::write(game.join("Mortal.exe"), "").unwrap();
    fs::create_dir_all(game.join("BepInEx/config")).unwrap();
    let file = config(game).unwrap();
    let before = "[Mod Support]\r\nMod Name = test,other\r\n";
    fs::write(&file, before).unwrap();
    let original = PathBuf::from(std::env::var_os("LOM_LEGACY_ARCHIVE").unwrap());
    let path = import(&game.join("library"), &original).unwrap();
    let dest = install(game, &path).unwrap();
    let mut panel = Panel::default();
    panel.refresh(game);
    let name = panel.rows[0].0.clone();
    assert_eq!(panel.rows[0].1, Some(false));
    toggle(game, &name, true).unwrap();
    panel.refresh(game);
    assert_eq!(panel.rows[0].1, Some(true));
    toggle(game, &name, false).unwrap();
    assert_eq!(fs::read_to_string(file).unwrap(), before);
    let src = Sources::open(&original).unwrap();
    let dst = Sources::open(&dest).unwrap();
    let prefix = validate(&src).unwrap();
    let keys: Vec<_> = src.files.keys().filter(|k| k.starts_with(prefix)).collect();
    assert_eq!(keys.len(), dst.files.len());
    if name == "TimeBack" {
        assert_eq!(keys.len(), 198);
        assert!(!game.join("winhttp.dll").exists());
        assert!(!game.join("BepInEx/plugins").exists());
        assert!(dst.files.contains_key("story/ch1_1.lua"));
        if let Some(out) = std::env::var_os("LOM_TIMEBACK_COPY") {
            Sources::open(&game.join("Mods"))
                .unwrap()
                .save(Path::new(&out))
                .unwrap();
        }
    }
    for key in keys {
        assert!(
            src.load(key).unwrap() == dst.load(&key[prefix.len()..]).unwrap(),
            "{key}"
        );
    }
    println!(
        "Installed {} files, toggled and verified all files",
        dst.files.len()
    );
}

#[test]
#[ignore = "local HRS fixtures"]
fn hrs_installer_is_only_a_hint() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let exe = PathBuf::from(std::env::var_os("LOM_HRS_EXE").unwrap());
    let hint = dir.join(exe.file_name().unwrap());
    fs::copy(exe, &hint).unwrap();
    let library = dir.join("library");
    assert!(import(&library, &hint)
        .unwrap_err()
        .to_string()
        .contains("HaRyeongSeoEnhanced.zip"));
    fs::copy(
        std::env::var_os("LOM_HRS_DATA").unwrap(),
        dir.join("HaRyeongSeoEnhanced.zip"),
    )
    .unwrap();
    let path = import(&library, &hint).unwrap();
    let src = Sources::open(&path).unwrap();
    assert!(is_hrs(&src));
    assert!(validate(&src).is_err());
    assert!(!src.files.keys().any(|k| k.ends_with(".exe")));
}
