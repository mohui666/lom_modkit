//! File management for the existing C# host protocol. No game API is invoked.
use crate::{load_json, package, project::atomic_write, stable_json};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};

pub const HOST_FILES: [&str; 2] = ["MortalModHost.dll", "NVorbis.dll"];
pub const BEPINEX_FILES: [&str; 3] = [
    "BepInEx/core/BepInEx.Core.dll",
    "BepInEx/core/BepInEx.Unity.Mono.dll",
    "BepInEx/core/0Harmony.dll",
];
pub const PREVIEW_ID: &str = "lom_modkit_preview";

pub struct BepInExDistribution {
    pub filename: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
}

/// Keep the existing BepInEx version; select its native loader by game bitness,
/// independently of the editor/OS architecture. Managed Host DLLs remain AnyCPU.
pub fn bepinex_distribution(architecture: &str) -> Result<BepInExDistribution> {
    match architecture {
        "x86" => Ok(BepInExDistribution {
            filename: "BepInEx-Unity.Mono-win-x86-6.0.0-be.692+851521c.zip",
            url: "https://builds.bepinex.dev/projects/bepinex_be/692/BepInEx-Unity.Mono-win-x86-6.0.0-be.692%2B851521c.zip",
            sha256: "97720c5f5c70abfb2ae19dba6000529049ae67f053303b3ce2b49e6ad6c0eca6",
        }),
        "x64" => Ok(BepInExDistribution {
            filename: "BepInEx-Unity.Mono-win-x64-6.0.0-be.692+851521c.zip",
            url: "https://builds.bepinex.dev/projects/bepinex_be/692/BepInEx-Unity.Mono-win-x64-6.0.0-be.692%2B851521c.zip",
            sha256: "9a3472f5eefb35a84ae8c6dea16814b728aff807c67c14fbfd448e20112951a6",
        }),
        _ => anyhow::bail!("不支持的游戏架构：{architecture}"),
    }
}

pub fn bundled_doorstop(architecture: &str) -> Result<&'static [u8]> {
    match architecture {
        "x86" => Ok(include_bytes!(
            "../../../editor/assets/doorstop/win-x86-doorstop.dll"
        )),
        "x64" => Ok(include_bytes!(
            "../../../editor/assets/doorstop/win-x64-doorstop.dll"
        )),
        _ => anyhow::bail!("不支持的游戏架构：{architecture}"),
    }
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
pub fn validate_root(root: &Path) -> Result<()> {
    ensure!(
        root.join("Mortal.exe").is_file() && root.join("Mortal_Data/Managed").is_dir(),
        "这不是《活侠传》游戏目录：缺少 Mortal.exe 或 Mortal_Data/Managed"
    );
    Ok(())
}
pub fn plugin_dir(root: &Path) -> PathBuf {
    root.join("BepInEx/plugins/MortalModHost")
}
pub(crate) fn confined(root: &Path, relative: &Path) -> Result<PathBuf> {
    ensure!(
        !relative.as_os_str().is_empty()
            && relative
                .components()
                .all(|c| matches!(c, Component::Normal(_))),
        "不安全相对路径"
    );
    let mut target = root.to_path_buf();
    for part in relative.components() {
        target.push(part);
        if let Ok(m) = fs::symlink_metadata(&target) {
            ensure!(
                !m.file_type().is_symlink(),
                "拒绝符号链接 {}",
                target.display()
            );
        }
    }
    Ok(target)
}
pub fn installation_report(root: &Path) -> Result<Value> {
    validate_root(root)?;
    let mut findings = vec![];
    for rel in BEPINEX_FILES
        .iter()
        .copied()
        .chain(HOST_FILES.iter().map(|_| ""))
    {
        if rel.is_empty() {
            continue;
        }
        findings.push(json!({"path":rel,"present":root.join(rel).is_file()}));
    }
    for name in HOST_FILES {
        let rel = format!("BepInEx/plugins/MortalModHost/{name}");
        findings.push(json!({"path":rel,"present":root.join(&rel).is_file()}));
    }
    let mut duplicates: BTreeMap<String, Vec<String>> = BTreeMap::new();
    fn scan(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<String>>) -> Result<()> {
        if !dir.is_dir() {
            return Ok(());
        }
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let ty = entry.file_type()?;
            if ty.is_symlink() {
                continue;
            }
            let path = entry.path();
            if ty.is_dir() {
                if entry.file_name() != ".runtime_rollback" {
                    scan(root, &path, out)?;
                }
            } else if HOST_FILES
                .iter()
                .any(|n| n.eq_ignore_ascii_case(&entry.file_name().to_string_lossy()))
            {
                out.entry(entry.file_name().to_string_lossy().to_lowercase())
                    .or_default()
                    .push(path.strip_prefix(root)?.to_string_lossy().into());
            }
        }
        Ok(())
    }
    scan(root, &root.join("BepInEx/plugins"), &mut duplicates)?;
    let healthy =
        findings.iter().all(|f| f["present"] == true) && duplicates.values().all(|v| v.len() == 1);
    Ok(json!({"healthy":healthy,"files":findings,"host_locations":duplicates,"game_tested":false}))
}
pub fn list_mods(root: &Path) -> Result<Value> {
    let (rows, _) = scan_mods(root, false)?;
    Ok(Value::Array(rows))
}
pub fn mods_with_conflicts(root: &Path) -> Result<(Vec<Value>, Vec<crate::conflicts::Finding>)> {
    scan_mods(root, true)
}
fn scan_mods(root: &Path, analyze: bool) -> Result<(Vec<Value>, Vec<crate::conflicts::Finding>)> {
    validate_root(root)?;
    let mut result = vec![];
    let mut index = crate::conflicts::Index::default();
    for enabled in [true, false] {
        let dir = plugin_dir(root).join(if enabled { "mods" } else { "mods_disabled" });
        if !dir.exists() {continue;}
        let mut paths = vec![];
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            if entry.file_type()?.is_file() && entry.path().extension().is_some_and(|s|s.eq_ignore_ascii_case("lommod")){
                paths.push(entry.path());
            }
        }
        // Match the Host's OrdinalIgnoreCase ordering before comparing edits.
        paths.sort_by_cached_key(|p|p.to_string_lossy().to_uppercase().encode_utf16().collect::<Vec<_>>());
        let preferred=if enabled && analyze{
            paths.iter().find(|p|p.file_name().is_some_and(|s|s.eq_ignore_ascii_case("__lom_modkit_preview.lommod")))
                .and_then(|p|package::open_project(p.clone()).ok())
                .filter(|p|p.manifest["id"]=="lom_modkit_preview" && p.manifest["campaign_id"]=="lom_modkit_preview")
        }else{None};
        let mut preferred=preferred;
        let has_preview=preferred.is_some();
        for path in paths{
            let actual=path.file_name().is_some_and(|s|s.eq_ignore_ascii_case("__lom_modkit_preview.lommod"));
            let read = if actual && preferred.is_some(){preferred.take().context("缺少试玩包")}else{package::open_project(path.clone())};
            match read{
                Ok(p)=>{
                    if enabled && analyze{
                        let stale=has_preview && !actual && (p.manifest["id"]=="lom_modkit_preview" || p.manifest["campaign_id"]=="lom_modkit_preview");
                        if stale{index.invalid(&path,"已忽略旧预览包，__lom_modkit_preview.lommod 优先");}
                        else{index.push(&path,&p);}
                    }
                    result.push(json!({"path":path,"enabled":enabled,"manifest":p.manifest}));
                }
                Err(e)=>{
                    if enabled && analyze{index.invalid(&path,&e.to_string());}
                    result.push(json!({"path":path,"enabled":enabled,"error":e.to_string()}));
                }
            }
        }
    }
    Ok((result, index.finish()))
}
pub fn install_mod(root: &Path, source: &Path, enabled: bool) -> Result<PathBuf> {
    validate_root(root)?;
    ensure!(
        source.extension().and_then(|s| s.to_str()) == Some("lommod"),
        "请选择 .lommod 文件"
    );
    // Validate the captured bytes, then install exactly that immutable snapshot.
    // Reopening the caller's path after validation could copy a replaced package.
    let workspace = crate::workdir::create()?;
    let mut snapshot = tempfile::NamedTempFile::new_in(workspace.path())?;
    std::io::copy(&mut fs::File::open(source)?, &mut snapshot)?;
    let entries = package::read_package(snapshot.path())?;
    let manifest: Value = serde_json::from_slice(&entries["manifest.json"])?;
    let installed = matching_installed_mod(root, &manifest)?;
    let (name, enabled) = if let Some(row) = &installed {
        (
            Path::new(row["path"].as_str().unwrap())
                .file_name()
                .context("无效安装包文件名")?
                .to_owned(),
            row["enabled"] == true,
        )
    } else {
        (
            source.file_name().context("无效包文件名")?.to_owned(),
            enabled,
        )
    };
    let dir = if enabled { "mods" } else { "mods_disabled" };
    let target = confined(
        root,
        &PathBuf::from("BepInEx/plugins/MortalModHost")
            .join(dir)
            .join(&name),
    )?;
    let other = confined(
        root,
        &PathBuf::from("BepInEx/plugins/MortalModHost")
            .join(if enabled { "mods_disabled" } else { "mods" })
            .join(&name),
    )?;
    ensure!(
        !other.exists(),
        "另一状态已有同名包，请先通过 MOD 管理切换状态，避免覆盖"
    );
    if target.exists() {
        let previous = package::read_package(&target)
            .context("目标已有无法读取的 MOD，未覆盖；请在 MOD 列表中核对")?;
        let previous: Value = serde_json::from_slice(&previous["manifest.json"])?;
        ensure!(
            previous["id"] == manifest["id"],
            "同名文件属于另一作品（{}），未覆盖：{}",
            previous["id"],
            target.display()
        );
        ensure_same_mod_identity(&manifest, &previous, &target)?;
    }
    let install = || crate::project::atomic_write_from(&target, snapshot.reopen()?);
    if enabled {crate::hrs::change(root,&entries,true,install)?;} else {install()?;}
    Ok(target)
}

/// A package filename or display name is not its identity. Keep a legitimate
/// update at its existing path, and reject a second work reusing the same ID.
pub fn ensure_same_mod_identity(manifest: &Value, previous: &Value, path: &Path) -> Result<()> {
    ensure!(
        manifest["id"] != previous["id"] || manifest["campaign_id"] == previous["campaign_id"],
        "作品编号 {} 已被另一作品「{}」使用：{}。请打开作品设置，修改作品编号后重新导出；原 MOD 未被覆盖。",
        manifest["id"].as_str().unwrap_or(""),
        previous["name"].as_str().unwrap_or("未命名作品"), path.display()
    );
    Ok(())
}

pub fn matching_installed_mod(root: &Path, manifest: &Value) -> Result<Option<Value>> {
    let rows = list_mods(root)?;
    let installed: Vec<_> = rows
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["manifest"]["id"] == manifest["id"])
        .collect();
    ensure!(installed.len() <= 1,
        "作品编号 {} 已存在多个安装包：{}。请在游戏与 MOD 列表删除多余包，或在作品设置修改作品编号。",
        manifest["id"].as_str().unwrap_or(""),
        installed.iter().filter_map(|r| r["path"].as_str()).collect::<Vec<_>>().join("、"));
    if let Some(row) = installed.first() {
        ensure_same_mod_identity(
            manifest,
            &row["manifest"],
            Path::new(row["path"].as_str().unwrap()),
        )?;
        return Ok(Some((*row).clone()));
    }
    Ok(None)
}

/// Check the selected export directory, including packages with other filenames.
/// This reads bounded manifests only; normal export still verifies the entire package.
pub fn check_export_mod_ids(target: &Path, manifest: &Value) -> Result<()> {
    let folder = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if !folder.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type()?.is_file()
            || path.extension().and_then(|s| s.to_str()) != Some("lommod")
        {
            continue;
        }
        let previous = (|| -> Result<Value> {
            let file = fs::File::open(&path)?;
            let mut archive = zip::ZipArchive::new(file)?;
            let mut manifest = archive.by_name("manifest.json")?;
            Ok(serde_json::from_slice(&package::read_entry_bytes(&mut manifest)?)?)
        })();
        if let Ok(previous) = previous {
            ensure_same_mod_identity(manifest, &previous, &path)?;
        }
    }
    Ok(())
}

pub fn remove_mod(root: &Path, source: &Path) -> Result<()> {
    validate_root(root)?;
    ensure!(
        source.extension().and_then(|s| s.to_str()) == Some("lommod"),
        "不是 MOD 文件"
    );
    let relative = source
        .strip_prefix(root)
        .context("MOD 路径不属于此游戏目录")?;
    let source = confined(root, relative)?;
    let parent = source.parent().context("无效 MOD 路径")?.canonicalize()?;
    let in_mod_directory = ["mods", "mods_disabled"]
        .iter()
        .any(|folder| plugin_dir(root).join(folder).canonicalize().ok().as_ref() == Some(&parent));
    ensure!(
        in_mod_directory && fs::symlink_metadata(&source)?.file_type().is_file(),
        "只能删除当前游戏 MOD 列表中的普通 .lommod 文件"
    );
    let remove=||fs::remove_file(&source).with_context(|| format!("无法删除 MOD：{}",source.display()));
    if parent == plugin_dir(root).join("mods").canonicalize().unwrap_or_default() && plugin_dir(root).join("hrs-132.installed").exists() && crate::hrs::declared(&source) {
        return crate::hrs::change(root,&package::read_package(&source)?,false,remove);
    }
    remove()
}
pub fn set_enabled(root: &Path, source: &Path, enabled: bool) -> Result<PathBuf> {
    validate_root(root)?;
    let from = plugin_dir(root).join(if enabled { "mods_disabled" } else { "mods" });
    ensure!(
        !fs::symlink_metadata(source)?.file_type().is_symlink()
            && source.canonicalize()?.parent() == Some(from.canonicalize()?.as_path()),
        "Mod 当前状态已改变或路径不属于此安装目录"
    );
    ensure!(
        source.is_file() && source.extension().and_then(|s| s.to_str()) == Some("lommod"),
        "不是 Mod 文件"
    );
    let target = confined(
        root,
        &PathBuf::from("BepInEx/plugins/MortalModHost")
            .join(if enabled { "mods" } else { "mods_disabled" })
            .join(source.file_name().unwrap()),
    )?;
    ensure!(!target.exists(), "目标目录已经有同名文件");
    let entries=if enabled || crate::hrs::declared(source) {package::read_package(source).context("MOD 包校验失败")?} else {package::Entries::new()};
    if enabled {
        let manifest: Value = serde_json::from_slice(&entries["manifest.json"])?;
        matching_installed_mod(root, &manifest)?;
    }
    fs::create_dir_all(target.parent().unwrap())?;
    crate::hrs::change(root,&entries,enabled,|| Ok(fs::rename(source,&target)?))?;
    Ok(target)
}
pub fn install_runtime(root: &Path, bundle: &Path) -> Result<Value> {
    validate_root(root)?;
    for name in BEPINEX_FILES {
        ensure!(root.join(name).is_file(), "BepInEx 不完整：{name}");
    }
    let mut files = BTreeMap::new();
    for name in HOST_FILES {
        let path = bundle.join(name);
        ensure!(path.is_file(), "运行时依赖缺失：{name}");
        files.insert(
            name,
            fs::read(&path)
                .with_context(|| format!("无法读取所选 C# 宿主文件：{}", path.display()))?,
        );
    }
    let plugin = confined(root, Path::new("BepInEx/plugins/MortalModHost"))?;
    for name in HOST_FILES {
        confined(
            root,
            &PathBuf::from("BepInEx/plugins/MortalModHost").join(name),
        )?;
    }
    let changed = files
        .iter()
        .any(|(n, b)| fs::read(plugin.join(n)).ok().as_ref() != Some(b));
    if !changed {
        return Ok(json!({"changed":false}));
    }
    #[cfg(windows)]
    if plugin.join("MortalModHost.dll").is_file() {
        let installed_version = host_file_version(&plugin.join("MortalModHost.dll"))
            .context("无法核对已安装 Host 的版本，未覆盖文件")?;
        let bundled_version = host_file_version(&bundle.join("MortalModHost.dll"))
            .context("无法核对待安装 Host 的版本，未覆盖文件")?;
        let version = |value: &str| {
            value
                .split('.')
                .map(str::parse::<u32>)
                .collect::<std::result::Result<Vec<_>, _>>()
        };
        ensure!(
            version(&bundled_version)? >= version(&installed_version)?,
            "拒绝降级：游戏已安装 Host {installed_version}，所选目录只有 {bundled_version}。请使用新版编辑器内置 Host；已安装文件未修改。"
        );
    }
    let backup = confined(
        root,
        Path::new("BepInEx/plugins/MortalModHost/.runtime_rollback"),
    )?;
    let mut previous = BTreeMap::new();
    let mut before = BTreeMap::new();
    for name in HOST_FILES {
        let old = if plugin.join(name).exists() {
            Some(fs::read(plugin.join(name)).with_context(|| {
                format!(
                    "无法读取游戏中已安装的 C# 宿主文件：{}",
                    plugin.join(name).display()
                )
            })?)
        } else {
            None
        };
        if let Some(bytes) = &old {
            let hash = digest(bytes);
            atomic_write(&backup.join(format!("{name}.{hash}.rollback")), bytes)?;
            previous.insert(name, json!(hash));
        } else {
            previous.insert(name, Value::Null);
        }
        before.insert(name, old);
    }
    if before.values().any(Option::is_some) {
        atomic_write(
            &backup.join("previous.json"),
            &stable_json(&json!({"format":1,"files":previous}))?,
        )?;
    }
    for (name, bytes) in &files {
        if let Err(e) = atomic_write(&plugin.join(name), bytes) {
            for (n, old) in &before {
                if let Some(old) = old {
                    atomic_write(&plugin.join(n), old)
                        .with_context(|| format!("安装失败且回滚 {n} 失败；原错误 {e}"))?;
                } else if plugin.join(n).exists() {
                    fs::remove_file(plugin.join(n))?;
                }
            }
            return Err(e);
        }
    }
    Ok(json!({"changed":true,"rollback_available":before.values().any(Option::is_some)}))
}
/// Synchronize an existing Host after an editor update or an extracted bundle overwrite.
pub fn sync_installed_runtime(root: &Path, bundle: &Path) -> Result<Value> {
    let installed = plugin_dir(root).join("MortalModHost.dll");
    if !installed.is_file() {
        return Ok(json!({"changed":false}));
    }
    validate_root(root)?;
    let bundled_version = host_file_version(&bundle.join("MortalModHost.dll"))?;
    let installed_version = host_file_version(&installed)?;
    let version = |value: &str| {
        value
            .split('.')
            .map(str::parse::<u32>)
            .collect::<std::result::Result<Vec<_>, _>>()
    };
    if version(&installed_version)? > version(&bundled_version)? {
        return Ok(json!({"changed":false}));
    }
    let mut changed = false;
    for name in HOST_FILES {
        let bundled = fs::read(bundle.join(name))
            .with_context(|| format!("无法读取随包 Host 文件：{name}"))?;
        changed |= !plugin_dir(root).join(name).is_file()
            || fs::read(plugin_dir(root).join(name))? != bundled;
    }
    if !changed {
        return Ok(json!({"changed":false}));
    }
    ensure!(
        !is_game_running()?,
        "游戏正在运行，Host 尚未同步。请退出游戏后，在“游戏与 MOD”中点击“更新游戏 Host”。"
    );
    let mut result = install_runtime(root, bundle)?;
    result["message"] = json!(format!("游戏 Host 已同步至 {bundled_version}。"));
    Ok(result)
}

pub fn restore_runtime(root: &Path) -> Result<()> {
    validate_root(root)?;
    let plugin = confined(root, Path::new("BepInEx/plugins/MortalModHost"))?;
    let backup = confined(
        root,
        Path::new("BepInEx/plugins/MortalModHost/.runtime_rollback"),
    )?;
    let metadata = load_json(backup.join("previous.json"))?;
    ensure!(
        metadata["format"] == 1 && metadata["files"].as_object().is_some_and(|m| m.len() == 2),
        "无效回滚元数据"
    );
    let mut restored = BTreeMap::new();
    for name in HOST_FILES {
        confined(
            root,
            &PathBuf::from("BepInEx/plugins/MortalModHost").join(name),
        )?;
        let hash = metadata["files"].get(name).context("回滚缺少文件记录")?;
        if hash.is_null() {
            restored.insert(name, None);
        } else {
            let hash = hash.as_str().context("无效回滚哈希")?;
            ensure!(
                hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit()),
                "无效回滚哈希"
            );
            let bytes = fs::read(backup.join(format!("{name}.{hash}.rollback")))?;
            ensure!(digest(&bytes) == hash, "回滚文件校验失败：{name}");
            restored.insert(name, Some(bytes));
        }
    }
    for (name, bytes) in restored {
        if let Some(bytes) = bytes {
            atomic_write(&plugin.join(name), &bytes)?;
        } else if plugin.join(name).exists() {
            fs::remove_file(plugin.join(name))?;
        }
    }
    Ok(())
}
/// Installs the pinned official BepInEx archive matching Mortal.exe's bitness.
pub fn install_bepinex_archive(root: &Path, archive: &Path) -> Result<()> {
    validate_root(root)?;
    ensure!(!is_game_running()?, "游戏正在运行，请退出后再安装 BepInEx");
    let architecture = game_architecture(root)?;
    let distribution = bepinex_distribution(&architecture)?;
    ensure!(
        fs::metadata(archive)?.len() <= 32 * 1024 * 1024,
        "BepInEx 压缩包过大"
    );
    let bytes = fs::read(archive)?;
    ensure!(
        digest(&bytes) == distribution.sha256,
        "BepInEx 压缩包版本或位数不符：游戏为 {architecture}，请选择 {}",
        distribution.filename
    );
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
    let mut staged = BTreeMap::new();
    let mut total = 0;
    for i in 0..zip.len() {
        let mut f = zip.by_index(i)?;
        if f.is_dir() {
            continue;
        }
        ensure!(
            f.unix_mode().is_none_or(|m| m & 0o170000 != 0o120000),
            "压缩包包含符号链接"
        );
        let name = f.name().replace('\\', "/");
        package::canonical_archive_name(&name)?;
        total += f.size();
        ensure!(total <= 160 * 1024 * 1024, "解压内容过大");
        let mut data = vec![];
        f.read_to_end(&mut data)?;
        ensure!(staged.insert(name, data).is_none(), "压缩包包含重复路径");
    }
    // Recheck the process immediately before applying the reviewed file plan.
    let writes = bepinex_install_plan(root, &staged, is_game_running()?)?;
    for (name, data) in writes {
        let path = confined(root, Path::new(&name))?;
        if path.is_file() && fs::read(&path)? != data {
            backup_current(&path, &fs::read(&path)?)?;
        }
        atomic_write(&path, &data)?;
    }
    Ok(())
}
/// Pure installation planning for an already authenticated loader archive.
/// Only loader-owned paths are eligible; original game binaries/data and existing
/// plugins, mods, and user configuration are never archive replacement targets.
pub fn bepinex_install_plan(
    root: &Path,
    entries: &package::Entries,
    game_running: bool,
) -> Result<package::Entries> {
    validate_root(root)?;
    ensure!(!game_running, "游戏正在运行，请退出后再安装 BepInEx");
    let architecture = game_architecture(root)?;
    for name in [
        "BepInEx/core/BepInEx.Core.dll",
        "BepInEx/core/BepInEx.Unity.Mono.dll",
        "winhttp.dll",
    ] {
        ensure!(entries.contains_key(name), "BepInEx 压缩包结构不完整");
    }
    ensure_native_architecture(&entries["winhttp.dll"], &architecture, "winhttp.dll")?;
    let mut writes = package::Entries::new();
    for (name, data) in entries {
        package::canonical_archive_name(name)?;
        let is_core = name.starts_with("BepInEx/core/");
        let loader_file = [
            "winhttp.dll",
            "doorstop_config.ini",
            ".doorstop_version",
            "changelog.txt",
        ]
        .contains(&name.as_str());
        ensure!(
            is_core || loader_file,
            "BepInEx 安装包包含非加载器路径，拒绝覆盖游戏或用户文件：{name}"
        );
        let path = confined(root, Path::new(name))?;
        ensure!(
            !path.exists() || path.is_file(),
            "安装目标不是普通文件：{name}"
        );
        if name == "doorstop_config.ini" && path.exists() {
            continue;
        }
        writes.insert(name.clone(), data.clone());
    }
    Ok(writes)
}
pub fn request_preview(root: &Path, script: &str, node: &str) -> Result<PathBuf> {
    write_preview_request(root, script, node, json!({}))
}

/// Publish a preview request with an independently queryable acknowledgement.
/// A sent request is not evidence that the game entered its script or node.
pub fn request_tracked_preview(
    root: &Path,
    script: &str,
    node: &str,
    request_id: &str,
) -> Result<PathBuf> {
    write_preview_launch_status(
        root,
        script,
        node,
        request_id,
        "sent",
        "试玩请求已发送，等待游戏 Host 确认",
    )?;
    let result = write_preview_request(root, script, node, json!({"request_id":request_id}));
    if let Err(error) = &result {
        write_preview_launch_status(
            root,
            script,
            node,
            request_id,
            "failed",
            &format!("试玩请求未能发布：{error:#}"),
        )?;
    }
    result
}

fn preview_status_path(root: &Path, request_id: &str) -> Result<PathBuf> {
    validate_root(root)?;
    ensure!(
        request_id.len() == 32
            && request_id
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)),
        "无效试玩状态编号"
    );
    confined(
        root,
        &Path::new("BepInEx/plugins/MortalModHost/playtest-status")
            .join(format!("{request_id}.json")),
    )
}

/// Read one status snapshot. Does not launch, poll or infer game execution.
pub fn read_preview_status(root: &Path, request_id: &str) -> Result<Value> {
    let path = preview_status_path(root, request_id)?;
    let mut value =
        load_json(&path).with_context(|| format!("无法读取试玩状态：{}", path.display()))?;
    ensure!(
        value["format"] == 1 && value["request_id"] == request_id,
        "试玩状态与请求编号不匹配"
    );
    ensure!(
        matches!(
            value["state"].as_str(),
            Some(
                "sent"
                    | "game_started"
                    | "chapter_entered"
                    | "node_entered"
                    | "predecessor_entered"
                    | "original_target_entered"
                    | "event_not_triggered"
                    | "restart_required"
                    | "failed"
            )
        ),
        "未知试玩状态"
    );
    value["status_file"] = json!(path);
    Ok(value)
}

/// Editor-owned launch results. Only the Host may acknowledge chapter/node entry.
pub fn write_preview_launch_status(
    root: &Path,
    script: &str,
    node: &str,
    request_id: &str,
    state: &str,
    message: &str,
) -> Result<Value> {
    validate_preview_entry(script, node)?;
    ensure!(
        matches!(state, "sent" | "restart_required" | "failed"),
        "编辑器不能声明游戏已进入目标章节"
    );
    let path = preview_status_path(root, request_id)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();
    let evidence = match state {
        "sent" => "editor_request",
        "restart_required" => "runtime_installation",
        _ => "editor_error",
    };
    let value = json!({"format":1,"request_id":request_id,"state":state,"script_id":script,"node_id":node,
        "message":message,"evidence":evidence,"visual_checked":false,"updated_at":now});
    atomic_write(&path, &stable_json(&value)?)?;
    read_preview_status(root, request_id)
}

pub fn request_video_preview(
    root: &Path,
    script: &str,
    node: &str,
    job_id: &str,
) -> Result<PathBuf> {
    write_preview_request(root, script, node, video_preview_fields(job_id)?)
}

/// Complete IPC for an editor-owned worker; does not write into a game install.
pub fn video_preview_payload(script: &str, node: &str, job_id: &str) -> Result<Value> {
    preview_payload(script, node, video_preview_fields(job_id)?)
}

fn video_preview_fields(job_id: &str) -> Result<Value> {
    ensure!(
        job_id.len() == 32 && job_id.bytes().all(|value| value.is_ascii_hexdigit()),
        "无效视频生成编号"
    );
    Ok(json!({"video_render_id":job_id}))
}

pub fn request_event_preview(
    root: &Path,
    script: &str,
    node: &str,
    event: &Value,
) -> Result<PathBuf> {
    write_preview_request(root, script, node, event_preview_fields(event)?)
}

/// Keep the setup chapter distinct from the authored event being observed.
pub fn request_tracked_event_preview(
    root: &Path,
    setup: &str,
    event: &Value,
    event_node: &str,
    source_script: Option<&str>,
    request_id: &str,
) -> Result<PathBuf> {
    request_tracked_event_preview_with_developer(
        root,
        setup,
        event,
        event_node,
        source_script,
        false,
        request_id,
    )
}

/// Development navigation is an explicit IPC capability. Historical event
/// requests keep format 2 so an older Host never silently ignores this mode.
pub fn request_tracked_event_preview_with_developer(
    root: &Path,
    setup: &str,
    event: &Value,
    event_node: &str,
    source_script: Option<&str>,
    developer_mode: bool,
    request_id: &str,
) -> Result<PathBuf> {
    let mut request = event_preview_fields(event)?;
    let event_script = event["script"].as_str().context("事件缺少剧情章节")?;
    validate_preview_entry(setup, "notice")?;
    validate_preview_entry(event_script, event_node)?;
    if let Some(source) = source_script {
        ensure!(
            event["trigger"] == "story_entry"
                && crate::vanilla_patch::valid_target(source)
                && event["target"] != source,
            "前置章节必须是目标入口之前的有效原版章节"
        );
        request["source_script"] = json!(source);
    }
    request["request_id"] = json!(request_id);
    request["event_script"] = json!(event_script);
    request["event_node"] = json!(event_node);
    // An older Host must reject this request rather than ignore source_script
    // and silently run its legacy boundary-only event test.
    request["format"] = json!(if developer_mode { 3 } else { 2 });
    if developer_mode {
        request["developer_mode"] = json!(true);
    }
    write_preview_launch_status(
        root,
        event_script,
        event_node,
        request_id,
        "sent",
        "事件试玩请求已发送，等待真实事件调度与剧情执行",
    )?;
    let result = write_preview_request(root, setup, "notice", request);
    if let Err(error) = &result {
        write_preview_launch_status(
            root,
            event_script,
            event_node,
            request_id,
            "failed",
            &format!("发布事件试玩请求失败：{error:#}"),
        )?;
    }
    result
}

fn event_preview_fields(event: &Value) -> Result<Value> {
    let id = event["id"].as_str().context("事件测试缺少事件编号")?;
    ensure!(
        !id.is_empty()
            && id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-'),
        "无效事件测试编号：{id}"
    );
    let mut request = json!({"fresh_campaign":true,"event_id":id});
    if event["trigger"] == "story_entry" {
        for field in ["target", "from"] {
            if field == "from" && event.get(field).is_none() {
                continue;
            }
            let target = event[field]
                .as_str()
                .filter(|s| crate::vanilla_patch::valid_target(s))
                .with_context(|| format!("事件测试 {field} 必须是有效原版章节"))?;
            request[field] = json!(target);
        }
    }
    Ok(request)
}

fn write_preview_request(root: &Path, script: &str, node: &str, request: Value) -> Result<PathBuf> {
    validate_root(root)?;
    let target = confined(
        root,
        Path::new("BepInEx/plugins/MortalModHost/preview-request.json"),
    )?;
    let request = preview_payload(script, node, request)?;
    atomic_write(&target, &stable_json(&request)?)?;
    Ok(target)
}

fn preview_payload(script: &str, node: &str, mut request: Value) -> Result<Value> {
    validate_preview_entry(script, node)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();
    request
        .as_object_mut()
        .unwrap()
        .entry("format")
        .or_insert(json!(1));
    request.as_object_mut().unwrap().extend(
        json!({"mod_id":PREVIEW_ID,"script_id":script,"node_id":node,"requested_at":now})
            .as_object()
            .unwrap()
            .clone(),
    );
    Ok(request)
}

fn validate_preview_entry(script: &str, node: &str) -> Result<()> {
    for id in [script, node] {
        ensure!(
            !id.is_empty()
                && id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-'),
            "无效试玩编号"
        );
    }
    Ok(())
}
pub fn launch_game() -> Result<()> {
    #[cfg(windows)]
    {
        if is_game_running()? {
            return Ok(());
        }
        let status = std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", "steam://rungameid/1859910"])
            .status()?;
        ensure!(status.success(), "Steam 启动请求失败");
        Ok(())
    }
    #[cfg(not(windows))]
    {
        anyhow::bail!("游戏接入仅支持 Windows；当前系统只提供编辑、编译和预览")
    }
}

pub fn parse_tasklist(text: &str) -> bool {
    text.lines().any(|line| {
        line.trim_start()
            .to_ascii_lowercase()
            .starts_with("\"mortal.exe\"")
    })
}
/// Read-only process detection. Failure is surfaced instead of approving writes to a running game.
pub fn is_game_running() -> Result<bool> {
    #[cfg(windows)]
    {
        use std::{
            os::windows::process::CommandExt,
            process::{Command, Stdio},
            time::{Duration, Instant},
        };
        let mut child = Command::new("tasklist")
            .args(["/FI", "IMAGENAME eq Mortal.exe", "/FO", "CSV", "/NH"])
            .creation_flags(0x08000000)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("无法检查 Mortal.exe 进程")?;
        let start = Instant::now();
        loop {
            if let Some(status) = child.try_wait()? {
                ensure!(status.success(), "进程查询失败，未修改游戏文件");
                let mut output = Vec::new();
                if let Some(mut stream) = child.stdout.take() {
                    stream.read_to_end(&mut output)?;
                }
                return Ok(parse_tasklist(&String::from_utf8_lossy(&output)));
            }
            if start.elapsed() >= Duration::from_secs(5) {
                let _ = child.kill();
                let _ = child.wait();
                anyhow::bail!("进程查询超时，未修改游戏文件");
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    #[cfg(not(windows))]
    {
        Ok(false)
    }
}
pub fn game_architecture(root: &Path) -> Result<String> {
    pe_architecture(&root.join("Mortal.exe"))
}

/// Reads the native PE machine field. Do not use this to classify managed
/// assemblies: AnyCPU DLLs can have an x86 PE header and still run in x64 Mono.
pub fn pe_architecture(path: &Path) -> Result<String> {
    read_pe_architecture(&mut fs::File::open(path)?)
        .with_context(|| format!("无法读取 PE 架构：{}", path.display()))
}

fn read_pe_architecture(file: &mut (impl Read + std::io::Seek)) -> Result<String> {
    use std::io::SeekFrom;
    let mut header = [0u8; 64];
    file.read_exact(&mut header)?;
    ensure!(&header[..2] == b"MZ", "无效的 DOS 头");
    let offset = u32::from_le_bytes(header[0x3c..0x40].try_into().unwrap());
    file.seek(SeekFrom::Start(offset.into()))?;
    let mut pe = [0u8; 6];
    file.read_exact(&mut pe)?;
    ensure!(&pe[..4] == b"PE\0\0", "无效的 PE 头");
    match u16::from_le_bytes([pe[4], pe[5]]) {
        0x014c => Ok("x86".into()),
        0x8664 => Ok("x64".into()),
        machine => anyhow::bail!("不支持的 PE 架构：0x{machine:04X}"),
    }
}

fn ensure_native_architecture(bytes: &[u8], expected: &str, name: &str) -> Result<()> {
    let actual = read_pe_architecture(&mut std::io::Cursor::new(bytes))
        .with_context(|| format!("无法读取 {name} 的架构"))?;
    ensure!(
        actual == expected,
        "{name} 架构为 {actual}，游戏需要 {expected}；请安装对应位数的 BepInEx 并修复 Steam 启动"
    );
    Ok(())
}

pub fn system_version_dll(windows: &Path, architecture: &str) -> Result<PathBuf> {
    let directories = match architecture {
        "x86" => ["SysWOW64", "System32"],
        // Sysnative bypasses WOW64 redirection when the editor itself is 32-bit.
        "x64" => ["Sysnative", "System32"],
        _ => anyhow::bail!("不支持的游戏架构：{architecture}"),
    };
    for directory in directories {
        let candidate = windows.join(directory).join("version.dll");
        if pe_architecture(&candidate).is_ok_and(|arch| arch == architecture) {
            return Ok(candidate);
        }
    }
    anyhow::bail!("找不到 {architecture} 系统 VERSION.dll，未更改游戏文件")
}
pub fn ensure_ignore_disable_switch(text: &str) -> (String, bool) {
    let re = regex::Regex::new(r"(?im)^([ \t]*ignore_disable_switch[ \t]*=[ \t]*)(\S+)").unwrap();
    if let Some(caps) = re.captures(text) {
        if caps[2].eq_ignore_ascii_case("true") {
            return (text.into(), false);
        }
        let value = caps.get(2).unwrap();
        let mut result = text.to_owned();
        result.replace_range(value.range(), "true");
        return (result, true);
    }
    (
        format!(
            "{text}{}ignore_disable_switch = true\n",
            if text.is_empty() || text.ends_with('\n') {
                ""
            } else {
                "\n"
            }
        ),
        true,
    )
}
pub fn steam_launch_fix_applied(root: &Path) -> Result<bool> {
    if !root.join("version.dll").is_file() || !root.join("doorstop_config.ini").is_file() {
        return Ok(false);
    }
    let architecture = game_architecture(root)?;
    for name in ["version.dll", "version_alt.dll"] {
        let path = root.join(name);
        if path.exists() && !pe_architecture(&path).is_ok_and(|arch| arch == architecture) {
            return Ok(false);
        }
    }
    if root.join("winhttp.dll").exists() {
        return Ok(false);
    }
    let bytes = fs::read(root.join("doorstop_config.ini"))?;
    let text = String::from_utf8_lossy(&bytes);
    let re = regex::Regex::new(r"(?im)^([ \t]*ignore_disable_switch[ \t]*=[ \t]*)(\S+)")?;
    Ok(re
        .captures(&text)
        .is_some_and(|c| c[2].eq_ignore_ascii_case("true")))
}
fn first_backup(path: &Path, bytes: &[u8], suffix: &str) -> Result<PathBuf> {
    use std::io::Write;
    let backup = path.with_file_name(format!(
        "{}{suffix}",
        path.file_name()
            .context("无效备份文件名")?
            .to_string_lossy()
    ));
    ensure!(!backup.is_symlink(), "备份路径不能是符号链接");
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&backup)
    {
        Ok(mut file) => {
            file.write_all(bytes)?;
            file.sync_all()?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            ensure!(backup.is_file(), "备份路径不是文件");
        }
        Err(e) => {
            return Err(e).with_context(|| {
                format!("无法创建原始备份，请检查目录写入权限：{}", backup.display())
            })
        }
    }
    Ok(backup)
}

fn backup_current(path: &Path, bytes: &[u8]) -> Result<PathBuf> {
    let mut backup = first_backup(path, bytes, ".lom_bak")?;
    // Keep both the first backup and any later bytes being replaced during a
    // bitness migration. An old .lom_bak must not silently discard a newer DLL.
    if fs::read(&backup)? != bytes {
        backup = first_backup(path, bytes, &format!(".{}.lom_bak", digest(bytes)))?;
        ensure!(fs::read(&backup)? == bytes, "既有代理备份校验失败");
    }
    Ok(backup)
}
pub fn apply_steam_launch_fix(
    root: &Path,
    doorstop: Option<&Path>,
    system_version: Option<&Path>,
) -> Result<Vec<String>> {
    validate_root(root)?;
    for rel in &BEPINEX_FILES[..2] {
        ensure!(root.join(rel).is_file(), "BepInEx 不完整：{rel}");
    }
    ensure!(!is_game_running()?, "游戏正在运行，请退出后再修复");
    let architecture = game_architecture(root)?;
    let ini = confined(root, Path::new("doorstop_config.ini"))?;
    let winhttp = confined(root, Path::new("winhttp.dll"))?;
    let version = confined(root, Path::new("version.dll"))?;
    let alt = confined(root, Path::new("version_alt.dll"))?;
    for path in [&ini, &winhttp, &version, &alt] {
        ensure!(
            !path.exists() || path.is_file(),
            "修复目标不是普通文件：{}",
            path.display()
        );
    }
    let original = if ini.exists() {
        String::from_utf8_lossy(&fs::read(&ini)?).into_owned()
    } else {
        "[General]\nenabled = true\ntarget_assembly = BepInEx\\core\\BepInEx.Unity.Mono.Preloader.dll\n".into()
    };
    let (patched, changed) = ensure_ignore_disable_switch(&original);
    let proxy = if let Some(path) = doorstop {
        Some(fs::read(path)?)
    } else if !version.exists() && winhttp.is_file() {
        Some(fs::read(&winhttp)?)
    } else {
        None
    };
    ensure!(
        proxy.is_some() || version.is_file(),
        "缺少 version.dll / winhttp.dll 和 Doorstop 补丁，请先安装 BepInEx"
    );
    if let Some(bytes) = &proxy {
        ensure_native_architecture(bytes, &architecture, "Doorstop")?;
    } else {
        ensure_native_architecture(&fs::read(&version)?, &architecture, "version.dll")?;
    }
    // Validate all selected bytes before touching even the config. A stale x86
    // version_alt.dll must be replaced as well as the Doorstop proxy on upgrade.
    let alt_bytes = if let Some(path) = system_version {
        let bytes = fs::read(path)?;
        ensure_native_architecture(&bytes, &architecture, "系统 VERSION.dll")?;
        (fs::read(&alt).ok().as_ref() != Some(&bytes)).then_some(bytes)
    } else {
        if alt.is_file() {
            ensure_native_architecture(&fs::read(&alt)?, &architecture, "version_alt.dll")?;
        }
        None
    };
    let mut actions = vec![];
    if changed {
        if ini.is_file() {
            first_backup(&ini, &fs::read(&ini)?, ".lom_bak")?;
        }
        atomic_write(&ini, patched.as_bytes())?;
        actions.push("已打开 ignore_disable_switch".into());
    }
    if let Some(bytes) = proxy {
        if fs::read(&version).ok().as_ref() != Some(&bytes) {
            if version.is_file() {
                backup_current(&version, &fs::read(&version)?)?;
            }
            atomic_write(&version, &bytes)?;
            actions.push("已安装 Doorstop 为 version.dll".into());
        }
    }
    if winhttp.is_file() {
        let bytes = fs::read(&winhttp)?;
        let backup = backup_current(&winhttp, &bytes)?;
        fs::remove_file(&winhttp)?;
        actions.push(format!(
            "已移走 winhttp.dll，原文件保存在 {}",
            backup.display()
        ));
    }
    if let Some(bytes) = alt_bytes {
        if alt.is_file() {
            backup_current(&alt, &fs::read(&alt)?)?;
        }
        atomic_write(&alt, &bytes)?;
        actions.push("已复制系统 VERSION.dll 为 version_alt.dll".into());
    }
    if actions.is_empty() {
        actions.push("Steam 启动修复已经就绪，无需再改。".into());
    }
    Ok(actions)
}
pub fn host_file_version(path: &Path) -> Result<String> {
    ensure!(path.is_file(), "尚未安装");
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO,
        };
        let name: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        unsafe {
            let size = GetFileVersionInfoSizeW(name.as_ptr(), std::ptr::null_mut());
            ensure!(size > 0, "文件缺少可读取的版本信息");
            let mut data = vec![0u8; size as usize];
            ensure!(
                GetFileVersionInfoW(name.as_ptr(), 0, size, data.as_mut_ptr().cast()) != 0,
                "读取文件版本失败"
            );
            let mut value = std::ptr::null_mut();
            let mut length = 0;
            ensure!(
                VerQueryValueW(
                    data.as_ptr().cast(),
                    [92u16, 0].as_ptr(),
                    &mut value,
                    &mut length
                ) != 0
                    && !value.is_null()
                    && length as usize >= std::mem::size_of::<VS_FIXEDFILEINFO>(),
                "文件版本结构无效"
            );
            let info = std::ptr::read_unaligned(value.cast::<VS_FIXEDFILEINFO>());
            ensure!(info.dwSignature == 0xfeef04bd, "文件版本签名无效");
            let version = format!(
                "{}.{}.{}",
                info.dwFileVersionMS >> 16,
                info.dwFileVersionMS & 0xffff,
                info.dwFileVersionLS >> 16
            );
            return Ok(if info.dwFileVersionLS & 0xffff == 0 {
                version
            } else {
                format!("{version}.{}", info.dwFileVersionLS & 0xffff)
            });
        }
    }
    #[cfg(not(windows))]
    anyhow::bail!("游戏 Host 版本读取仅在 Windows 提供");
}

fn runtime_fresh(value: &Value, now: u64) -> bool {
    value["format"] == 1
        && value["ready"] == true
        && value["session"]
            .as_str()
            .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        && value["host"]
            .as_str()
            .is_some_and(|v| !v.is_empty() && v.len() <= 64)
        && value["time_ms"]
            .as_u64()
            .and_then(|stamp| now.checked_sub(stamp))
            .is_some_and(|age| age <= 20_000)
}

pub fn active_runtime(root: &Path) -> Option<Value> {
    let path = confined(
        root,
        Path::new("BepInEx/plugins/MortalModHost/runtime-session.json"),
    )
    .ok()?;
    let meta = fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > 4096 {
        return None;
    }
    let value = load_json(path).ok()?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis() as u64;
    (runtime_fresh(&value, now) && is_game_running().unwrap_or(false)).then_some(value)
}

#[test]
fn runtime_session_must_be_live_ready_and_from_current_time() {
    let mut v =
        json!({"format":1,"session":"ab".repeat(16),"ready":true,"host":"1.7.0","time_ms":50000});
    assert!(runtime_fresh(&v, 54000));
    assert!(!runtime_fresh(&v, 49999));
    assert!(!runtime_fresh(&v, 71000));
    v["ready"] = json!(false);
    assert!(!runtime_fresh(&v, 50001));
}

pub fn diagnose_installation(root: &Path, bundle: &Path) -> Result<Value> {
    let mut report = installation_report(root)?;
    report["versions"] = json!({
        "running": active_runtime(root),
        "editor": env!("CARGO_PKG_VERSION"),
        "bundled_host": host_file_version(&bundle.join("MortalModHost.dll")).unwrap_or_else(|error| error.to_string()),
        "installed_host": host_file_version(&plugin_dir(root).join("MortalModHost.dll")).unwrap_or_else(|error| error.to_string()),
    });
    let mut findings = vec![];
    let bepinex = BEPINEX_FILES.iter().all(|p| root.join(p).is_file());
    let bundled = HOST_FILES.iter().all(|p| bundle.join(p).is_file());
    match game_architecture(root) {
        Ok(architecture) => {
            findings.push(json!({"code":"architecture_ok","severity":"ok","detail":architecture,"fixable":false}));
            let mut has_proxy = false;
            for name in ["winhttp.dll", "version.dll", "version_alt.dll"] {
                let path = root.join(name);
                if !path.exists() {
                    continue;
                }
                has_proxy |= name != "version_alt.dll";
                match pe_architecture(&path) {
                    Ok(actual) => {
                        let matches = actual == architecture;
                        findings.push(json!({
                            "code":if matches {"loader_architecture_ok"} else {"loader_architecture_mismatch"},
                            "severity":if matches {"ok"} else {"error"},
                            "path":path,"expected":architecture,"actual":actual,"fixable":false,
                            "detail":if matches {"加载器位数匹配"} else {"游戏更新后仍有旧位数 DLL；安装匹配的 BepInEx 后点击修复 Steam 启动"}
                        }));
                    }
                    Err(error) => findings.push(json!({"code":"loader_architecture_unknown","severity":"error","path":path,"detail":format!("{error:#}"),"fixable":false})),
                }
            }
            if !has_proxy {
                findings.push(json!({"code":"loader_missing","severity":"error","detail":"缺少 winhttp.dll / version.dll，请安装 BepInEx","fixable":false}));
            }
        }
        Err(error) => findings.push(json!({"code":"architecture_unknown","severity":"error","detail":format!("{error:#}"),"fixable":false})),
    }
    findings.push(json!({"code":if bepinex{"bepinex_ok"}else{"bepinex_incomplete"},"severity":if bepinex{"ok"}else{"error"},"fixable":false}));
    for (index, name) in HOST_FILES.iter().enumerate() {
        let source = bundle.join(name);
        let target = plugin_dir(root).join(name);
        let (severity, code) = if !source.is_file() {
            (
                "error",
                if index == 0 {
                    "bundled_runtime_missing"
                } else {
                    "bundled_dependency_missing"
                },
            )
        } else if !target.is_file() {
            (
                "error",
                if index == 0 {
                    "runtime_missing"
                } else {
                    "runtime_dependency_missing"
                },
            )
        } else if fs::read(&source)? != fs::read(&target)? {
            (
                "warning",
                if index == 0 {
                    "runtime_obsolete"
                } else {
                    "runtime_dependency_obsolete"
                },
            )
        } else {
            (
                "ok",
                if index == 0 {
                    "runtime_current"
                } else {
                    "runtime_dependency_current"
                },
            )
        };
        findings.push(json!({"code":code,"severity":severity,"path":target,"fixable":severity!="ok" && bepinex && bundled}));
    }
    for name in ["mods", "mods_disabled"] {
        let path = plugin_dir(root).join(name);
        let missing = !path.is_dir();
        findings.push(json!({"code":if missing{"mods_directory_missing"}else{"mods_directory_ok"},"severity":if missing{"warning"}else{"ok"},"path":path,"fixable":missing && bepinex}));
    }
    let mut duplicates = vec![];
    if let Some(locations) = report["host_locations"].as_object() {
        for name in HOST_FILES {
            let expected = format!("BepInEx/plugins/MortalModHost/{name}");
            for path in locations
                .get(&name.to_lowercase())
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                if path.replace('\\', "/") != expected {
                    duplicates.push(path.to_owned());
                }
            }
        }
    }
    findings.push(json!({"code":if duplicates.is_empty(){"no_duplicate_runtime_dll"}else{"duplicate_runtime_dll"},"severity":if duplicates.is_empty(){"ok"}else{"warning"},"paths":duplicates,"fixable":false,"detail":"重复第三方 DLL 不会自动删除，请核对后手工处理"}));
    report["healthy"] = json!(findings.iter().all(|f| f["severity"] == "ok"));
    report["fixable_count"] = json!(findings.iter().filter(|f| f["fixable"] == true).count());
    report["findings"] = json!(findings);
    Ok(report)
}
pub fn apply_installation_doctor_fixes(root: &Path, bundle: &Path) -> Result<Vec<String>> {
    ensure!(!is_game_running()?, "游戏正在运行，请退出后再修复");
    let report = diagnose_installation(root, bundle)?;
    let mut actions = vec![];
    let findings = report["findings"].as_array().unwrap();
    if findings.iter().any(|f| {
        f["fixable"] == true
            && f["code"]
                .as_str()
                .is_some_and(|s| s.starts_with("runtime_"))
    }) {
        install_runtime(root, bundle)?;
        actions.push("已修复 Runtime 与依赖（保留上一版回滚副本）".into());
    }
    if findings
        .iter()
        .any(|f| f["fixable"] == true && f["code"] == "mods_directory_missing")
    {
        for name in ["mods", "mods_disabled"] {
            let relative = PathBuf::from("BepInEx/plugins/MortalModHost").join(name);
            let target = confined(root, &relative)?;
            if !target.is_dir() {
                fs::create_dir_all(&target)?;
                actions.push(format!("已创建 {}", target.display()));
            }
        }
    }
    Ok(actions)
}
pub fn remove_preview_packages(root: &Path) -> Result<Vec<PathBuf>> {
    validate_root(root)?;
    let mut removed = vec![];
    for dir in ["mods", "mods_disabled"] {
        let folder = confined(
            root,
            &PathBuf::from("BepInEx/plugins/MortalModHost").join(dir),
        )?;
        if !folder.is_dir() {
            continue;
        }
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("lommod") {
                continue;
            }
            // Historical preview packs can predate current Lua integrity records.
            // Read only their identity manifest; never import or execute them.
            let manifest = (|| -> Result<Value> {
                let mut archive = zip::ZipArchive::new(fs::File::open(&path)?)?;
                let mut entry = archive.by_name("manifest.json")?;
                Ok(serde_json::from_slice(&package::read_entry_bytes(&mut entry)?)?)
            })();
            if let Ok(manifest) = manifest {
                if manifest["id"] == PREVIEW_ID || manifest["campaign_id"] == PREVIEW_ID {
                    fs::remove_file(&path)?;
                    removed.push(path);
                }
            }
        }
    }
    removed.sort();
    Ok(removed)
}

fn validated_read_keys(mod_id: &str, keys: &[String]) -> Result<Vec<String>> {
    ensure!(
        !mod_id.is_empty()
            && mod_id
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_' || c == b'-'),
        "Mod 标识不可用"
    );
    let prefix = format!("MOD_{mod_id}_");
    let mut valid = std::collections::BTreeSet::new();
    for key in keys {
        let suffix = key
            .strip_prefix(&prefix)
            .context("已读记录键不属于指定 mod")?;
        ensure!(
            !suffix.is_empty()
                && suffix
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'),
            "已读记录键格式非法"
        );
        valid.insert(key.clone());
    }
    let mut result: Vec<_> = valid.into_iter().collect();
    result.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    Ok(result)
}
pub fn build_story_read_keys(
    mod_id: &str,
    stories: &BTreeMap<String, Value>,
) -> Result<Vec<String>> {
    let mut keys = vec![];
    for (fallback, story) in stories {
        let id = story["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback);
        for node in story["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|n| n["type"] == "say")
        {
            if let Some(nid) = node["id"].as_str().filter(|s| !s.is_empty()) {
                keys.push(format!("MOD_{mod_id}_{id}_{nid}"));
            }
        }
    }
    validated_read_keys(mod_id, &keys)
}
fn contains_bytes(raw: &[u8], needle: &[u8]) -> bool {
    raw.windows(needle.len()).any(|v| v == needle)
}
fn zombie_prefix(raw: &[u8], mod_id: &str) -> Result<Vec<u8>> {
    for prefix in ["mod_", "xod_", "yod_", "zod_", "wod_", "vod_"] {
        let candidate = format!("{prefix}{mod_id}_").into_bytes();
        if !contains_bytes(raw, &candidate) {
            return Ok(candidate);
        }
    }
    for digit in b'0'..=b'9' {
        let candidate = format!("{}od_{mod_id}_", digit as char).into_bytes();
        if !contains_bytes(raw, &candidate) {
            return Ok(candidate);
        }
    }
    let alphabet = b"abcdefghijklmnopqrstuvwxyz0123456789";
    for a in alphabet {
        for b in alphabet {
            for c in alphabet {
                let candidate =
                    format!("{}{}{}_{mod_id}_", *a as char, *b as char, *c as char).into_bytes();
                if !contains_bytes(raw, &candidate) {
                    return Ok(candidate);
                }
            }
        }
    }
    anyhow::bail!("无法为 mod 找到可用的等长已读标记前缀")
}
fn binary_string_prefix(raw: &[u8], start: usize, length: usize) -> bool {
    for width in 1..=5.min(start) {
        let begin = start - width;
        let encoded = &raw[begin..start];
        if encoded[..width - 1].iter().any(|b| b & 0x80 == 0) || encoded[width - 1] & 0x80 != 0 {
            continue;
        }
        let value = encoded
            .iter()
            .enumerate()
            .fold(0usize, |v, (i, b)| v | ((b & 0x7f) as usize) << (7 * i));
        if value == length && begin >= 5 && raw[begin - 5] == 6 {
            return true;
        }
    }
    false
}
/// Never deserializes BinaryFormatter: only changes a proven complete key's four-byte prefix.
pub fn rewrite_universe_dat(raw: &[u8], mod_id: &str, keys: &[String]) -> Result<(Vec<u8>, usize)> {
    let keys = validated_read_keys(mod_id, keys)?;
    let mut offsets = std::collections::BTreeSet::new();
    for key in keys {
        let needle = key.as_bytes();
        for (start, window) in raw.windows(needle.len()).enumerate() {
            if window != needle {
                continue;
            }
            let end = start + needle.len();
            if binary_string_prefix(raw, start, needle.len())
                || ((start == 0 || raw[start - 1] == 0) && (end == raw.len() || raw[end] == 0))
            {
                offsets.insert(start);
            }
        }
    }
    if offsets.is_empty() {
        return Ok((raw.into(), 0));
    }
    let prefix = zombie_prefix(raw, mod_id)?;
    let mut updated = raw.to_vec();
    for start in &offsets {
        updated[*start..*start + 4].copy_from_slice(&prefix[..4]);
    }
    Ok((updated, offsets.len()))
}
pub fn rewrite_universe_json(
    raw: &[u8],
    mod_id: &str,
    keys: &[String],
) -> Result<(Vec<u8>, usize)> {
    let keys = validated_read_keys(mod_id, keys)?;
    let mut document: Value =
        match serde_json::from_slice(raw.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(raw)) {
            Ok(v) => v,
            Err(_) => return Ok((raw.into(), 0)),
        };
    let Some(stories) = document
        .get_mut("ReadStoryData")
        .and_then(Value::as_array_mut)
    else {
        return Ok((raw.into(), 0));
    };
    let count = stories.len();
    stories.retain(|item| {
        let Some(key) = item.as_str() else {
            return true;
        };
        let mut chars = key.chars();
        let prefix: Vec<_> = chars.by_ref().take(4).collect();
        if prefix.len() != 4 || prefix[3] != '_' {
            return true;
        }
        let suffix = chars.collect::<String>().to_lowercase();
        !keys
            .iter()
            .any(|candidate| candidate[4..].to_lowercase() == suffix)
    });
    let count = count - stories.len();
    if count == 0 {
        return Ok((raw.into(), 0));
    }
    Ok((serde_json::to_vec(&document)?, count))
}
/// Only explicit files and the current project's exact say-key map are eligible.
pub fn reset_story_read_state(
    mod_id: &str,
    saves: &[PathBuf],
    extra_ids: &[String],
    read_keys_by_id: &BTreeMap<String, Vec<String>>,
) -> Result<Vec<(PathBuf, usize)>> {
    ensure!(!is_game_running()?, "游戏正在运行，请先退出再重置已读状态");
    let mut ids = vec![mod_id.to_owned()];
    for id in extra_ids {
        if !id.is_empty() && !ids.contains(id) {
            ids.push(id.clone());
        }
    }
    let mut validated = BTreeMap::new();
    for id in &ids {
        validated.insert(
            id,
            validated_read_keys(
                id,
                read_keys_by_id
                    .get(id)
                    .context("缺少当前项目完整对白 key 清单")?,
            )?,
        );
    }
    let mut results = vec![];
    for id in &ids {
        let keys = &validated[id];
        if keys.is_empty() {
            continue;
        }
        for save in saves {
            for (path, is_json) in [(save.clone(), false), (save.with_extension("json"), true)] {
                if !path.exists() {
                    continue;
                }
                ensure!(!path.is_symlink() && path.is_file(), "存档必须是普通文件");
                let original = fs::read(&path)?;
                let (updated, count) = if is_json {
                    rewrite_universe_json(&original, id, keys)?
                } else {
                    rewrite_universe_dat(&original, id, keys)?
                };
                if count > 0 {
                    first_backup(&path, &original, ".lomkit_bak")?;
                    atomic_write(&path, &updated)?;
                    results.push((path, count));
                }
            }
        }
    }
    Ok(results)
}
