//! HRS 1.3.2 only. The allowlist is compiled into the tool, never supplied by a mod.
use crate::{package::Entries, project::Project};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Cursor},
    path::{Path, PathBuf},
};
pub const ASSET: &str = "assets/native/hrs-1.3.2.bin";
const DIGEST: &str = "315e30869ffd85ce7395834af4fc253ff36b85c672d8e4e35f05c6405b920bfd";
const ID: &str = "hrs_ha_ryeong_seo";
pub fn present(m: &Value) -> bool {
    m.get("hrs_module").is_some()
}
fn index(data: &[u8]) -> Result<Value> {
    ensure!(
        format!("{:x}", Sha256::digest(data)) == DIGEST,
        "HRS 原生指令文件与受支持的 1.3.2 版本不符，不能修改或替换"
    );
    let zip = zip::ZipArchive::new(Cursor::new(data))?;
    let mut groups = std::collections::BTreeMap::<String, Vec<String>>::new();
    for key in zip.file_names() {
        let rel = key.strip_prefix("Mods/HaRyeongSeoEnhanced/").unwrap_or(key);
        let (class, name) = rel.split_once('/').unwrap_or(("资料", rel));
        if class == "BepInEx" && !name.contains("/HRS.") {
            continue;
        }
        let title = match class {
            "story" => "剧情",
            "story_patch" => "剧情补丁",
            "position_patch" => "位置补丁",
            "LuaEquivalent" => "条件与分支",
            "BepInEx" => "专属插件",
            "DataTable" => "数据表",
            "Voice" => "语音",
            "Locale" => "本地化",
            _ => continue,
        };
        groups.entry(title.into()).or_default().push(
            name.trim_start_matches("plugins/HaRyeongSeoEnhanced/")
                .to_owned(),
        );
    }
    for items in groups.values_mut() {
        items.sort();
    }
    Ok(json!({"version":"1.3.2","instructions":groups}))
}
pub fn create(data: Vec<u8>) -> Result<Project> {
    let module = index(&data)?;
    let mut p = Project::new();
    p.stories.clear();
    p.manifest["id"] = json!(ID);
    p.manifest["campaign_id"] = json!("campaign_hrs_132");
    p.manifest["version"] = json!("1.3.2");
    p.manifest["name"] = json!("夏灵犀 · HRS");
    p.manifest["author"] = json!("HaRyeongSeoEnhanced");
    p.manifest["description"] =
        json!("HRS 1.3.2 · 原创机制只读，使用 MOD 管理器安装。此版未含菜单音乐与两段舞蹈视频。");
    p.manifest["legacy"] = json!({"schema":1,"strings":{"PlayerInfo/Lover/25":"夏灵犀"},"resources":{"sprites":{},"voices":{}}});
    crate::legacy_activation::bootstrap(&mut p)?;
    p.stories.get_mut("main").unwrap()["title"] = json!("追加剧情");
    p.manifest["hrs_module"] = module;
    p.assets.insert(ASSET.into(), data);
    Ok(p)
}
pub(crate) fn validate(m: &Value, data: Option<&[u8]>) -> Result<()> {
    if !present(m) && data.is_none() && m["id"] != ID {
        return Ok(());
    }
    let bytes = data.context("缺少 HRS 只读指令，请重新打开完整包")?;
    ensure!(m["hrs_module"] == index(bytes)?, "HRS 原生指令目录已改动");
    ensure!(
        m["id"] == ID && m["campaign_id"] == "campaign_hrs_132" && m["play_mode"] == "addon",
        "HRS 模块须使用原作品标识及附加模式"
    );
    Ok(())
}
pub(crate) fn validate_entries(m: &Value, entries: &Entries) -> Result<()> {
    validate(m, entries.get(ASSET).map(Vec::as_slice))
}
pub(crate) fn validate_project(p: &Project) -> Result<()> {
    validate(&p.manifest, p.assets.read(ASSET)?.as_deref())
}

// Only the reviewed image can supply these fixed paths. No path or executable
// from a mod's own manifest is ever selected for installation.
const ROOTS: [&str; 5] = [
    "Mods/HaRyeongSeoEnhanced",
    "BepInEx/plugins/HaRyeongSeoEnhanced",
    "BepInEx/plugins/NAudio.dll",
    "BepInEx/core/Unity.Addressables.dll",
    "BepInEx/plugins/LoM.HrsCompatibility.dll",
];
fn safe(base: &Path, rel: &str) -> Result<PathBuf> {
    crate::package::canonical_archive_name(rel)?;
    let mut p = base.to_owned();
    for part in rel.split('/') {
        p.push(part);
        match fs::symlink_metadata(&p) {
            Ok(meta) => {
                ensure!(!meta.is_symlink(), "HRS 路径含链接：{}", p.display());
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    ensure!(
                        meta.file_attributes() & 0x400 == 0,
                        "HRS 路径含重解析点：{}",
                        p.display()
                    );
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(p)
}
fn check_tree(root: &Path, data: &[u8]) -> Result<()> {
    let mut z = zip::ZipArchive::new(Cursor::new(data))?;
    let mut count = 0;
    for rel in ROOTS {
        let mut pending = vec![rel.to_string()];
        while let Some(name) = pending.pop() {
            let p = safe(root, &name)?;
            if p.is_dir() {
                ensure!(
                    z.file_names().any(|n| n.starts_with(&format!("{name}/"))),
                    "检测到额外目录，已保留：{name}"
                );
                for e in fs::read_dir(p)? {
                    let child = e?
                        .file_name()
                        .into_string()
                        .map_err(|_| anyhow::anyhow!("目录名称无效"))?;
                    pending.push(format!("{name}/{child}"));
                }
            } else {
                let mut expected = z
                    .by_name(&name)
                    .with_context(|| format!("检测到额外文件，已保留：{name}"))?;
                let mut actual = fs::File::open(&p)?;
                let mut a = Sha256::new();
                let mut b = Sha256::new();
                io::copy(&mut actual, &mut a)?;
                io::copy(&mut expected, &mut b)?;
                ensure!(a.finalize() == b.finalize(), "文件已被修改，未覆盖：{name}");
                count += 1;
            }
        }
    }
    ensure!(count == z.len(), "HRS 模块缺少文件，请先核对原安装");
    Ok(())
}
pub(crate) fn change<T>(
    root: &Path,
    entries: &Entries,
    on: bool,
    write: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let Some(data) = entries.get(ASSET) else {
        return write();
    };
    let manifest = serde_json::from_slice(&entries["manifest.json"])?;
    validate(&manifest, Some(data))?;
    let receipt = "BepInEx/plugins/MortalModHost/hrs-132.installed";
    let marker = safe(root, receipt)?;
    if on {
        ensure!(
            !safe(root, "BepInEx/plugins/FunctionalPlugin_Binarizer.dll")?.exists(),
            "旧 Binarizer 已安装，请先移出旧加载器，勿同时启用"
        );
        let cfg = safe(root, "BepInEx/config/binarizer.plugin.mortal.cfg")?;
        if cfg.is_file() {
            let settings = fs::read_to_string(cfg)?;
            for line in settings.lines() {
                if let Some((key, v)) = line.split_once('=') {
                    ensure!(
                        key.trim() != "Mod Name" || v.trim() == "HaRyeongSeoEnhanced",
                        "已有旧 MOD 配置，未覆盖。请使用独立游戏目录"
                    );
                }
            }
        }
    }
    if marker.exists() {
        ensure!(fs::read_to_string(&marker)? == DIGEST, "HRS 安装记录不匹配");
        check_tree(root, data)?;
        if on {
            return write();
        }
    } else if !on {
        return write();
    }
    let stage = tempfile::Builder::new()
        .prefix(".lom-hrs-")
        .tempdir_in(root)?;
    if on {
        for rel in ROOTS {
            ensure!(
                !safe(root, rel)?.exists(),
                "HRS 所需位置已被占用，未覆盖：{rel}。请使用独立游戏目录"
            );
        }
        let mut z = zip::ZipArchive::new(Cursor::new(data))?;
        for i in 0..z.len() {
            let mut f = z.by_index(i)?;
            let dest = safe(stage.path(), f.name())?;
            fs::create_dir_all(dest.parent().unwrap())?;
            io::copy(&mut f, &mut fs::File::create_new(dest)?)?;
        }
        let p = stage.path().join(receipt);
        fs::create_dir_all(p.parent().unwrap())?;
        fs::write(p, DIGEST)?;
    }
    let mut moved = Vec::new();
    let result = (|| {
        for rel in ROOTS.into_iter().chain([receipt]) {
            let mut src = stage.path().join(rel);
            let mut dst = safe(root, rel)?;
            if !on {
                std::mem::swap(&mut src, &mut dst);
            }
            ensure!(!dst.exists(), "目标已存在：{}", dst.display());
            fs::create_dir_all(dst.parent().unwrap())?;
            fs::rename(&src, &dst).with_context(|| format!("移动 {rel} 失败，请关闭游戏后重试"))?;
            moved.push((src, dst));
        }
        if !on {
            check_tree(stage.path(), data)?;
        }
        write()
    })();
    if result.is_err() {
        let mut failed = false;
        for (src, dst) in moved.into_iter().rev() {
            if src.exists() || fs::rename(dst, src).is_err() {
                failed = true;
            }
        }
        if failed {
            anyhow::bail!("HRS 回滚未完成，文件保留在 {}", stage.keep().display());
        }
    }
    result
}

pub fn declared(path: &Path) -> bool {
    fs::File::open(path)
        .ok()
        .and_then(|file| zip::ZipArchive::new(file).ok())
        .is_some_and(|archive| archive.file_names().any(|k| k == ASSET))
}
