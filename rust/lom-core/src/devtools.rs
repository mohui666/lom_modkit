//! Project-aware developer workflows. All writes use Project after validation.
//! No operations accept executable Lua, arbitrary paths into archives, or shell code.
use crate::project::Project;
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

mod compare;
pub mod request;
pub use compare::*;
mod checks;
pub use checks::*;
mod reproduce;
pub use reproduce::*;

pub fn check_project(p: &Project) -> Result<()> {
    let issues = crate::release::run_preflight(
        p,
        crate::release::Profile::Editing,
        env!("CARGO_PKG_VERSION"),
    );
    if let Some(issue) = issues.iter().find(|i| i.severity == "error") {
        bail!("{} / {} · {}", issue.story_id, issue.node_id, issue.message);
    }
    Ok(())
}

/// Stable across paths and file mtimes. Includes asset bytes and the authored
/// document, so updating one column in an obsolete copy cannot lose another edit.
pub fn revision(p: &Project) -> Result<String> {
    let mut digest = Sha256::new();
    digest.update(b"lom-project-v1\0");
    fn part(h: &mut Sha256, bytes: &[u8]) {
        h.update((bytes.len() as u64).to_le_bytes());
        h.update(bytes);
    }
    part(&mut digest, &crate::compact_json(&p.manifest)?);
    part(
        &mut digest,
        &crate::compact_json(p.scenario.as_ref().unwrap_or(&Value::Null))?,
    );
    digest.update((p.stories.len() as u64).to_le_bytes());
    for (key, story) in &p.stories {
        part(&mut digest, key.as_bytes());
        part(&mut digest, &crate::compact_json(story)?);
    }
    for (path, data) in &p.assets {
        part(&mut digest, path.as_bytes());
        digest.update(data.len().to_le_bytes());
        data.copy_to(&mut digest)?;
    }
    Ok(format!("{:x}", digest.finalize()))
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub story: String,
    #[serde(default)]
    pub node: Option<String>,
    pub path: String,
    #[serde(default)]
    pub remove: bool,
    pub value: Option<Value>,
}
fn check_safe(node: &Value) -> Result<()> {
    ensure!(
        !matches!(
            node["type"].as_str(),
            Some("raw" | "block" | "native_action" | "native_branch" | "original" | "lua")
        ),
        "原版脚本和原生指令请在原版工具中修改"
    );
    ensure!(
        node["_editor"].get("suspended").is_none(),
        "请先恢复已禁用的步骤"
    );
    Ok(())
}

/// JSON pointer relative to an identified chapter/node. Index-based mutation
/// of the chapter's nodes array would silently address the wrong node after a move.
fn replace_field(root: &mut Value, edit: &Edit) -> Result<()> {
    let path = &edit.path;
    ensure!(
        path.starts_with('/') && path.len() <= 1024 && path.split('/').count() <= 32,
        "字段路径需要使用 / 开头的 JSON Pointer"
    );
    ensure!(
        path.split('/').skip(1).all(|s| !s.is_empty()
            && !s
                .bytes()
                .enumerate()
                .any(|(i, b)| b == b'~' && !matches!(s.as_bytes().get(i + 1), Some(b'0' | b'1')))),
        "字段路径不是有效的 JSON Pointer"
    );
    let first = path.split('/').nth(1).unwrap_or_default();
    ensure!(
        !matches!(
            first,
            "id" | "type"
                | "nodes"
                | "vanilla_import"
                | "vanilla_patch"
                | "raw"
                | "lua"
                | "external_lua"
                | "story_schema"
                | "source"
        ) && !first.starts_with('_'),
        "禁止直接修改标识、结构或脚本来源，请使用编辑器专用工具"
    );
    let (parent, leaf) = path.rsplit_once('/').context("字段路径不完整")?;
    let key = leaf.replace("~1", "/").replace("~0", "~");
    let target = root
        .pointer_mut(parent)
        .with_context(|| format!("找不到字段上级 {parent}"))?;
    ensure!(
        edit.remove != edit.value.is_some(),
        "提供 value 或指定 remove=true，二选一"
    );
    match target {
        Value::Object(obj) => {
            if let Some(v) = &edit.value {
                obj.insert(key, v.clone());
            } else {
                ensure!(obj.remove(&key).is_some(), "待删除的字段不存在");
            }
        }
        Value::Array(arr) => {
            let i: usize = key.parse().context("数组下标无效")?;
            ensure!(i < arr.len(), "数组下标越界");
            if let Some(v) = &edit.value {
                arr[i] = v.clone();
            } else {
                arr.remove(i);
            }
        }
        _ => bail!("上级字段不是对象或数组"),
    }
    Ok(())
}
pub fn apply_edits(p: &Project, edits: &[Edit]) -> Result<Project> {
    ensure!(
        !edits.is_empty() && edits.len() <= 10000,
        "每批需要 1 至 10000 处修改"
    );
    let mut result = p.clone();
    let mut indices: BTreeMap<&str, BTreeMap<String, usize>> = BTreeMap::new();
    for (i, e) in edits.iter().enumerate() {
        let story = result
            .stories
            .get_mut(&e.story)
            .with_context(|| format!("章节不存在 {}", e.story))?;
        let root = if let Some(id) = &e.node {
            let map = indices.entry(&e.story).or_insert_with(|| {
                story["nodes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                    .filter_map(|(i, n)| Some((n["id"].as_str()?.to_owned(), i)))
                    .collect()
            });
            let &index = map
                .get(id)
                .with_context(|| format!("找不到步骤 {}/{}", e.story, id))?;
            let node = &mut story["nodes"][index];
            check_safe(node)?;
            node
        } else {
            ensure!(
                matches!(
                    e.path.as_str(),
                    "/title" | "/start" | "/description" | "/localization"
                ) || e.path.starts_with("/localization/"),
                "章节修改仅支持标题、起点、说明和翻译，请按编号修改步骤"
            );
            story
        };
        replace_field(root, e).with_context(|| {
            format!(
                "第 {} 项 · {}/{} {}",
                i + 1,
                e.story,
                e.node.as_deref().unwrap_or(""),
                e.path
            )
        })?;
    }
    check_project(&result)?;
    Ok(result)
}

pub fn replace_node(p: &Project, story: &str, id: &str, node: Value) -> Result<Project> {
    let mut result = p.clone();
    let current = result
        .stories
        .get_mut(story)
        .and_then(|s| s["nodes"].as_array_mut())
        .and_then(|ns| ns.iter_mut().find(|n| n["id"] == id))
        .context("待修改步骤已移动或删除")?;
    check_safe(current)?;
    check_safe(&node)?;
    ensure!(
        node["id"] == id && node["type"] == current["type"] && node["type"].is_string(),
        "请保留步骤的编号和类型"
    );
    ensure!(
        node.get("_editor") == current.get("_editor"),
        "请保留来源和编辑器记录，备注等可在表单中修改"
    );
    *current = node;
    check_project(&result)?;
    Ok(result)
}

/// Store a newly authored copy. A misspelled output must never overwrite the input.
pub fn save_new(p: &mut Project, dir: &Path) -> Result<()> {
    ensure!(
        !dir.try_exists()?
            && !matches!(
                dir.extension().and_then(|s| s.to_str()),
                Some("json" | "lommod")
            ),
        "请选择不存在的新工程目录"
    );
    check_project(p)?;
    let parent = dir
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    let tmp = tempfile::Builder::new()
        .prefix(".lom-dev-")
        .tempdir_in(parent)?;
    let staging = tmp.path().join("project");
    // A copy keeps the original chapter filenames and never acquires ownership
    // of files in the author's directory.
    p.save_to(&staging)?;
    let opened = Project::open(&staging)?;
    check_project(&opened)?;
    ensure!(!dir.try_exists()?, "输出目录已被占用");
    std::fs::rename(&staging, dir)?;
    *p = Project::open(dir)?;
    Ok(())
}

#[cfg(test)]
mod tests;
