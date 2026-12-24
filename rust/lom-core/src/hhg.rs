//! HahuranGongdong 4.17. Only the exact original script set is executable.
use crate::{legacy_loose::LegacyMod, package::Entries, project::Project};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const ASSET: &str = "assets/native/hhg-417.bin";
const ID: &str = "hahuran_gongdong_417";
const DIGEST: &str = "67a8760e56b1bea7694cd6f1b05a4d02fdec3f1a1be9703f4ce0c7cea0f501d2";
pub fn present(m: &Value) -> bool {
    m.get("hhg_module").is_some()
}
fn index(data: &[u8]) -> Result<Value> {
    ensure!(
        format!("{:x}", Sha256::digest(data)) == DIGEST,
        "4.17 原作脚本不匹配，请使用未改动的原版剧情文件"
    );
    let scripts: BTreeMap<String, serde::de::IgnoredAny> = serde_json::from_slice(data)?;
    Ok(json!({"version":"4.17","instructions":{"剧情":scripts.keys().collect::<Vec<_>>()}}))
}
pub(crate) fn create(mut src: LegacyMod) -> Result<Project> {
    ensure!(src.entries.is_empty(), "4.17 原作不支持附加旧版自定义入口");
    let data = serde_json::to_vec(&src.scripts)?;
    let module = index(&data)?;
    src.unsupported.retain(|f| {
        !matches!(
            f.path.as_str(),
            "StringTable.csv.bak_f1fix_20261218_084649"
                | "StringTable.csv.bak_kr2zh_20261213_223629"
                | "术语表_韩中.csv"
        )
    });
    src.require_supported()?;
    src.scripts.clear();
    let mut p = src.into_project()?;
    p.manifest["name"] = json!("夏侯崆峒神威＋樊啸天攻略路线 4.17");
    p.manifest["id"] = json!(ID);
    p.manifest["campaign_id"] = json!("campaign_hhg_417");
    p.manifest["version"] = json!("4.17.0");
    p.manifest["description"] =
        json!("4.17 原作剧情只读，依原版进度触发。需使用支持 4.17 的新版 Host。");
    p.manifest["hhg_module"] = module;
    p.stories.get_mut("main").context("缺少追加剧情入口")?["title"] = json!("追加剧情");
    p.assets.insert(ASSET.into(), data);
    Ok(p)
}
fn validate(m: &Value, data: Option<&[u8]>) -> Result<()> {
    if !present(m) && data.is_none() && m["id"] != ID {
        return Ok(());
    }
    ensure!(
        m["id"] == ID && m["campaign_id"] == "campaign_hhg_417" && m["play_mode"] == "addon",
        "4.17 作品标识和模式不可修改"
    );
    ensure!(
        m["hhg_module"] == index(data.context("4.17 缺少原作指令")?)?,
        "4.17 指令目录不可修改"
    );
    Ok(())
}
pub(crate) fn validate_entries(m: &Value, e: &Entries) -> Result<()> {
    validate(m, e.get(ASSET).map(Vec::as_slice))
}
pub(crate) fn validate_project(p: &Project) -> Result<()> {
    if present(&p.manifest) {
        let ids = p.manifest["hhg_module"]["instructions"]["剧情"]
            .as_array()
            .context("4.17 缺少原作章节清单")?;
        for key in p.stories.keys() {
            ensure!(
                !ids.iter()
                    .any(|id| id.as_str().is_some_and(|s| s.eq_ignore_ascii_case(key))),
                "追加章节 {key} 与 4.17 原作重复，请改名"
            );
        }
    }
    validate(&p.manifest, p.assets.read(ASSET)?.as_deref())
}
