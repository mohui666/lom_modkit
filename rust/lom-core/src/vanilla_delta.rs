//! Compact author edits against the installed original chapter.
use crate::{game_story, vanilla_import, Value};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub(crate) const MIN_HOST: &str = "1.6.24";

pub(crate) fn lua_reference(id: &str) -> String {
    format!("-- LoM original delta v1\n-- Source: story/{id}.json\nerror(\"此章节需要支持原版差量的 Host\")\n")
}

pub(crate) fn can_pack(story: &Value) -> bool {
    story["vanilla_import"]["schema"] == 2 && story["vanilla_import"]["external"] != true
}

pub(crate) struct Game {
    path: PathBuf,
    sources: game_story::Stories,
}

impl Game {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        Ok(Self {
            path: path.to_owned(),
            sources: game_story::Stories::open(path, true)?,
        })
    }

    pub(crate) fn discover() -> Result<Option<Self>> {
        if let Some(path) = std::env::var_os("LOM_GAME_DIR").filter(|p| !p.is_empty()) {
            return Self::open(Path::new(&path)).map(Some);
        }
        let settings = crate::content::default_repository_root().with_file_name("settings.json");
        if let Ok(settings) = crate::load_json(settings) {
            if let Some(path) = settings["game_dir"]
                .as_str()
                .filter(|path| !path.is_empty())
            {
                let path = Path::new(path);
                if path.join("Mortal_Data/globalgamemanagers").is_file() {
                    return Self::open(path).map(Some);
                }
            }
        }
        #[cfg(windows)]
        return crate::game_discovery::installed_games()?
            .first()
            .map(|path| Self::open(path))
            .transpose();
        #[cfg(not(windows))]
        Ok(None)
    }

    fn source(&self, target: &str) -> Option<&str> {
        self.sources
            .sources
            .iter()
            .find_map(|(name, source)| name.eq_ignore_ascii_case(target).then_some(source.as_str()))
    }

    fn import(&self, source: &str, target: &str, story: &Value) -> Result<Value> {
        let translations = game_story::translations(&self.path, source)?;
        vanilla_import::import(
            source,
            story["id"].as_str().context("差量章节缺少 id")?,
            story["title"].as_str().unwrap_or(""),
            target,
            &translations,
        )
        .with_context(|| format!("无法读取原版章节 {target} 的编辑基线"))
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Delta {
    version: u32,
    target: String,
    base_sha256: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    origins: BTreeMap<usize, Change>,
    nodes: Vec<NodeEdit>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum NodeEdit {
    Keep { start: usize, count: usize },
    Modify { index: usize, changes: Change },
    Insert(Value),
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Change {
    Set(Value),
    Fields {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        remove: Vec<String>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        update: BTreeMap<String, Change>,
    },
    Items(BTreeMap<usize, Change>),
    Splice {
        start: usize,
        remove: usize,
        insert: Vec<Value>,
    },
}

fn diff(before: &Value, after: &Value) -> Option<Change> {
    if before == after {
        return None;
    }
    Some(match (before, after) {
        (Value::Object(before), Value::Object(after)) => Change::Fields {
            remove: before
                .keys()
                .filter(|key| !after.contains_key(*key))
                .cloned()
                .collect(),
            update: after
                .iter()
                .filter_map(|(key, value)| {
                    let change = match before.get(key) {
                        Some(previous) => diff(previous, value)?,
                        None => Change::Set(value.clone()),
                    };
                    Some((key.clone(), change))
                })
                .collect(),
        },
        (Value::Array(before), Value::Array(after)) if before.len() == after.len() => {
            Change::Items(
                before
                    .iter()
                    .zip(after)
                    .enumerate()
                    .filter_map(|(index, (a, b))| diff(a, b).map(|change| (index, change)))
                    .collect(),
            )
        }
        (Value::Array(before), Value::Array(after)) => {
            let start = before.iter().zip(after).take_while(|(a, b)| a == b).count();
            let tail = before[start..]
                .iter()
                .rev()
                .zip(after[start..].iter().rev())
                .take_while(|(a, b)| a == b)
                .count();
            Change::Splice {
                start,
                remove: before.len() - start - tail,
                insert: after[start..after.len() - tail].to_vec(),
            }
        }
        _ => Change::Set(after.clone()),
    })
}

fn apply(value: &mut Value, change: Change) -> Result<()> {
    match change {
        Change::Set(new) => *value = new,
        Change::Fields { remove, update } => {
            let object = value.as_object_mut().context("差量字段的原值不是对象")?;
            for key in remove {
                ensure!(
                    object.remove(&key).is_some(),
                    "差量删除了不存在的字段 {key}"
                );
            }
            for (key, change) in update {
                apply(object.entry(key).or_insert(Value::Null), change)?;
            }
        }
        Change::Items(items) => {
            let array = value.as_array_mut().context("差量项的原值不是列表")?;
            for (index, change) in items {
                apply(array.get_mut(index).context("差量项下标越界")?, change)?;
            }
        }
        Change::Splice {
            start,
            remove,
            insert,
        } => {
            let array = value.as_array_mut().context("差量片段的原值不是列表")?;
            ensure!(
                start <= array.len() && remove <= array.len() - start,
                "差量片段越界"
            );
            array.splice(start..start + remove, insert);
        }
    }
    Ok(())
}

fn source_hash(source: &str) -> String {
    format!(
        "{:X}",
        Sha256::digest(source.trim_start_matches('\u{feff}').as_bytes())
    )
}

pub(crate) fn pack(story: &Value, game: &Game) -> Result<Option<Value>> {
    let target = story["vanilla_import"]["target"]
        .as_str()
        .context("整章导入缺少原版章节编号")?;
    let Some(source) = game.source(target) else {
        return Ok(None);
    };
    let imported = vanilla_import::parse(story)?.context("整章导入缺少来源")?;
    let hash = source_hash(source);
    ensure!(
        source_hash(&imported.source()) == hash,
        "原版章节 {target} 与导入时不同，请使用导入时的游戏版本重新导出"
    );
    let base = game.import(source, target, story)?;

    let before = base["vanilla_import"]["origins"].as_array().unwrap();
    let after = story["vanilla_import"]["origins"].as_array().unwrap();
    ensure!(
        before.len() == after.len()
            && before
                .iter()
                .zip(after)
                .all(|(a, b)| a["code"] == b["code"]),
        "章节 {target} 的原版步骤布局已变化，请先在编辑器更新原版来源"
    );
    let origins = before
        .iter()
        .zip(after)
        .enumerate()
        .filter_map(|(index, (a, b))| diff(a, b).map(|change| (index, change)))
        .collect();

    let original_nodes = base["nodes"].as_array().unwrap();
    let by_id = original_nodes
        .iter()
        .enumerate()
        .filter_map(|(i, node)| node["id"].as_str().map(|id| (id, i)))
        .collect::<BTreeMap<_, _>>();
    let mut nodes = Vec::new();
    for node in story["nodes"].as_array().context("整章导入缺少编辑步骤")? {
        let Some(index) = node["id"].as_str().and_then(|id| by_id.get(id)).copied() else {
            nodes.push(NodeEdit::Insert(node.clone()));
            continue;
        };
        if let Some(changes) = diff(&original_nodes[index], node) {
            nodes.push(NodeEdit::Modify { index, changes });
        } else {
            match nodes.last_mut() {
                Some(NodeEdit::Keep { start, count }) if *start + *count == index => *count += 1,
                _ => nodes.push(NodeEdit::Keep {
                    start: index,
                    count: 1,
                }),
            }
        }
    }
    let mut stored: Map<String, Value> = story.as_object().unwrap().clone();
    stored.remove("vanilla_import");
    stored.remove("nodes");
    stored.insert(
        "vanilla_delta".into(),
        json!(Delta {
            version: 1,
            target: target.to_owned(),
            base_sha256: hash,
            origins,
            nodes,
        }),
    );
    Ok(Some(Value::Object(stored)))
}

pub(crate) fn expand(mut stored: Value, game: &Game) -> Result<Value> {
    let patch = stored
        .as_object_mut()
        .context("差量章节必须是对象")?
        .remove("vanilla_delta")
        .context("章节缺少原版差量记录")?;
    ensure!(
        stored.get("nodes").is_none()
            && stored.get("vanilla_import").is_none()
            && stored.get("vanilla_patch").is_none(),
        "差量章节包含重叠来源"
    );
    let delta: Delta = serde_json::from_value(patch)?;
    ensure!(
        delta.version == 1 && crate::vanilla_patch::valid_target(&delta.target),
        "原版差量版本或目标无效"
    );
    let source = game
        .source(&delta.target)
        .with_context(|| format!("当前游戏缺少原版章节 {}", delta.target))?;
    ensure!(
        source_hash(source) == delta.base_sha256,
        "原版章节 {} 版本不匹配，请使用制作差量时的游戏版本",
        delta.target
    );
    let mut base = game.import(source, &delta.target, &stored)?;
    let origins = base["vanilla_import"]["origins"].as_array_mut().unwrap();
    for (index, change) in delta.origins {
        let origin = origins.get_mut(index).context("原版来源步骤下标越界")?;
        let code = origin["code"].clone();
        apply(origin, change)?;
        ensure!(origin["code"] == code, "差量不能改写原版来源文本");
    }
    let original = base["nodes"].as_array().unwrap();
    let mut nodes = Vec::new();
    for edit in delta.nodes {
        match edit {
            NodeEdit::Keep { start, count } => {
                ensure!(
                    count > 0 && start <= original.len() && count <= original.len() - start,
                    "原版连续步骤范围越界"
                );
                // A misdeclared run cannot allocate beyond the authored graph limit.
                ensure!(
                    count <= 16384usize.saturating_sub(nodes.len()),
                    "差量章节步骤超过上限"
                );
                nodes.extend_from_slice(&original[start..start + count]);
            }
            NodeEdit::Modify { index, changes } => {
                let mut node = original
                    .get(index)
                    .context("修改的原版步骤下标越界")?
                    .clone();
                apply(&mut node, changes)?;
                nodes.push(node);
            }
            NodeEdit::Insert(node) => nodes.push(node),
        }
        ensure!(nodes.len() <= 16384, "差量章节步骤超过上限");
    }
    stored["nodes"] = json!(nodes);
    stored["vanilla_import"] = base
        .as_object_mut()
        .unwrap()
        .remove("vanilla_import")
        .unwrap();
    Ok(stored)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_changes_skip_unchanged_text_and_restore_deletions_and_insertions() {
        let before = json!({"type":"choice","options":[{"text":"native1"},{"text":"native2"}],
            "goto":"original_2","old":true});
        let after = json!({"type":"choice","options":[{"text":"native1"},{"text":"custom"},{"text":"native2"}],
            "goto":"custom_1"});
        let change = diff(&before, &after).unwrap();
        let text = serde_json::to_string(&change).unwrap();
        assert!(!text.contains("native1") && !text.contains("native2"));
        let mut materialized = before;
        apply(&mut materialized, serde_json::from_str(&text).unwrap()).unwrap();
        assert_eq!(materialized, after);
    }
}
