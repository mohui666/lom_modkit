use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 48
        && key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

pub fn extension_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && id.split('.').all(|part| {
            !part.is_empty() && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        })
}

const OPTIONS: &[&str] = &[
    "enabled",
    "levels",
    "icon",
    "required_level",
    "from_project",
    "refund_percent",
    "reset_max",
    "notify",
    "unlock_text",
    "extension",
    "args",
];

pub fn advanced(node: &Value) -> bool {
    node["type"] == "develop"
        && (node["library"] == true
            || node["template"]
                .as_str()
                .is_some_and(|s| s.starts_with("new_"))
            || OPTIONS.iter().any(|k| node.get(k).is_some()))
}

pub fn definition(node: &Value) -> Value {
    let mut result = json!({"name":node["name"],"description":node["description"],"template":node["template"],"points":node["points"],"money":node["money"],"sect":node["sect"]});
    if !node["description"].is_string() {
        result.as_object_mut().unwrap().remove("description");
    }
    for &field in OPTIONS {
        if let Some(value) = node.get(field) {
            result[field] = value.clone();
        }
    }
    result
}

fn category(name: &str) -> &str {
    name.strip_prefix("new_")
        .unwrap_or(name)
        .split('_')
        .next()
        .unwrap_or_default()
}

/// Steps keep their own control flow. Definitions belong to the editable manifest.
pub fn library_nodes(manifest: &Value) -> impl Iterator<Item = Value> + '_ {
    manifest["development_library"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, row)| {
            let mut node = if row.is_object() {
                row.clone()
            } else {
                json!({})
            };
            node["type"] = json!("develop");
            node["id"] = json!(key);
            node["key"] = json!(key);
            node
        })
}

pub fn collect(
    manifest: &Value,
    stories: &BTreeMap<String, Value>,
) -> Result<BTreeMap<String, Value>> {
    let mut projects = BTreeMap::new();
    if let Some(library) = manifest.get("development_library") {
        for (key, row) in library
            .as_object()
            .context("manifest.json 中的 development_library 必须是对象")?
        {
            ensure!(
                row.is_object()
                    && ["type", "id", "key", "library", "goto", "_editor"]
                        .iter()
                        .all(|k| row.get(k).is_none()),
                "manifest.json 开发项目 {key} 只允许项目配置，编号由项目库提供"
            );
        }
        for node in library_nodes(manifest) {
            let key = node["key"].as_str().unwrap();
            crate::validate::validate_development_entry(&node)
                .with_context(|| format!("manifest.json 用户内容中的开发项目 {key}"))?;
            projects.insert(key.to_owned(), definition(&node));
        }
    }
    for (chapter, story) in stories {
        for node in story["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|n| n["type"] == "develop")
        {
            let key = node["key"].as_str().context("缺少开发项目编号")?;
            let in_library = manifest["development_library"].get(key).is_some();
            if node["library"] == true {
                ensure!(in_library,"story/{chapter}.json 步骤 {} 找不到开发项目 {key}，请在用户内容中新建或重新选择",node["id"]);
                continue;
            }
            ensure!(!in_library,"story/{chapter}.json 步骤 {} 与用户内容中的开发项目 {key} 重名，请改为引用该项目或更换编号",node["id"]);
            let def = definition(node);
            if let Some(old) = projects.get(key) {
                ensure!(
                    old == &def,
                    "story/{chapter}.json 步骤 {} 的开发项目 {key} 与已有定义冲突，请改用独立编号",
                    node["id"]
                );
            } else {
                projects.insert(key.to_owned(), def);
            }
        }
    }
    validate_links(&projects)?;
    Ok(projects)
}

fn validate_links(projects: &BTreeMap<String, Value>) -> Result<()> {
    let templates = crate::validate::node_schema()["enums"]["develop_template"]
        .as_array()
        .unwrap();
    for (key, entry) in projects {
        let Some(source) = entry["from_project"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        let template = if let Some(previous) = projects.get(source) {
            ensure!(*key != source, "开发项目 {key} 不能以自身为前置");
            if let Some(levels) = previous["levels"].as_array().filter(|l| !l.is_empty()) {
                ensure!(
                    entry["required_level"].as_u64().unwrap_or(0) <= levels.len() as u64,
                    "开发项目 {key} 的前置等级超过 {source} 的最高等级"
                );
            }
            previous["template"].as_str().unwrap_or_default()
        } else {
            ensure!(
                !source.starts_with("new_") && templates.iter().any(|x| x == source),
                "开发项目 {key} 找不到前置项目 {source}，请填写同作品项目编号或原版编号"
            );
            source
        };
        ensure!(
            category(template) == category(entry["template"].as_str().unwrap_or_default()),
            "开发项目 {key} 与前置 {source} 的开发类别必须一致"
        );
    }
    // Every chain must start at an accessible original item.
    let mut done = std::collections::BTreeSet::new();
    for start in projects.keys() {
        let mut chain = std::collections::BTreeSet::new();
        let mut key = start.as_str();
        while !done.contains(key) {
            let Some(entry) = projects.get(key) else {
                break;
            };
            ensure!(
                chain.insert(key),
                "开发项目 {key} 的前置关系形成循环，请移除其中一项前置"
            );
            let Some(prev) = entry["from_project"].as_str() else {
                break;
            };
            key = prev;
        }
        done.extend(chain);
    }
    Ok(())
}
