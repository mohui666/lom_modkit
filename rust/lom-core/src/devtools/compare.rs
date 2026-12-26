//! Three-way merge at field granularity. Chapter order is independent of
//! node content. Unordered JSON objects never generate spurious edits.
use super::*;
use crate::project::{Asset, Assets};
use serde_json::Map;

fn escaped(s: &str) -> String {
    s.replace('~', "~0").replace('/', "~1")
}
fn join(path: &str, field: &str) -> String {
    format!("{path}/{}", escaped(field))
}
fn unpack_key(s: &str) -> String {
    s.replace("~1", "/").replace("~0", "~")
}
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Change {
    pub path: String,
    pub kind: &'static str,
    pub before: Option<Value>,
    pub after: Option<Value>,
    pub story: String,
    pub node: String,
}
#[derive(Debug, Clone, Serialize)]
pub struct Conflict {
    pub path: String,
    pub base: Option<Value>,
    pub ours: Option<Value>,
    pub theirs: Option<Value>,
    pub resolved: bool,
}
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Risk {
    pub path: String,
    pub message: String,
}
#[derive(Serialize)]
pub struct Comparison {
    pub changes: Vec<Change>,
    pub risks: Vec<Risk>,
    pub conflicts: Vec<Conflict>,
    #[serde(skip)]
    pub candidate: Option<Project>,
}

fn key_set(values: &[Option<&Value>]) -> BTreeSet<String> {
    values
        .iter()
        .filter_map(|v| v.and_then(Value::as_object))
        .flat_map(|obj| obj.keys().cloned())
        .collect()
}

fn describe_asset(a: &Asset) -> Result<Value> {
    let mut h = Sha256::new();
    a.copy_to(&mut h)?;
    Ok(json!({"size":a.len(),"sha256":format!("{:x}",h.finalize())}))
}
fn chapter_tree(s: &Value) -> Result<Value> {
    let mut meta = Map::new();
    let mut steps = Map::new();
    let mut order = Vec::new();
    for (k, v) in s.as_object().context("章节不是对象")? {
        if k != "nodes" {
            meta.insert(k.clone(), v.clone());
        }
    }
    for n in s["nodes"].as_array().context("章节没有步骤")? {
        let id = n["id"].as_str().context("步骤缺少标识")?;
        ensure!(
            steps.insert(id.into(), n.clone()).is_none(),
            "重复步骤 {id}"
        );
        order.push(Value::String(id.into()));
    }
    Ok(Value::Object(Map::from_iter([
        ("metadata".into(), Value::Object(meta)),
        ("order".into(), Value::Array(order)),
        ("nodes".into(), Value::Object(steps)),
    ])))
}
fn tree(p: &Project, asset_cache: &mut BTreeMap<u64, Value>) -> Result<Value> {
    let mut chapters = Map::new();
    for (id, s) in &p.stories {
        chapters.insert(
            id.clone(),
            chapter_tree(s).with_context(|| format!("章节 {id}"))?,
        );
    }
    let mut assets = Map::new();
    for (path, data) in &p.assets {
        let value = if let Some(v) = asset_cache.get(&data.revision()) {
            v.clone()
        } else {
            let v = describe_asset(data).with_context(|| format!("素材 {path}"))?;
            asset_cache.insert(data.revision(), v.clone());
            v
        };
        assets.insert(path.clone(), value);
    }
    let mut out = json!({"manifest":p.manifest,"scenario":p.scenario});
    out["stories"] = Value::Object(chapters);
    out["assets"] = Value::Object(assets);
    Ok(out)
}
fn changes(path: &str, a: Option<&Value>, b: Option<&Value>, out: &mut Vec<Change>) {
    if a == b {
        return;
    }
    // Each binary payload is a single change, regardless of hash and size.
    if a.is_some_and(Value::is_object)
        && b.is_some_and(Value::is_object)
        && !path.starts_with("/assets/")
    {
        for k in key_set(&[a, b]) {
            changes(
                &join(path, &k),
                a.and_then(|v| v.get(&k)),
                b.and_then(|v| v.get(&k)),
                out,
            );
        }
        return;
    }
    let parts: Vec<_> = path.split('/').collect();
    let story = if parts.get(1) == Some(&"stories") {
        parts.get(2).map(|s| unpack_key(s)).unwrap_or_default()
    } else {
        String::new()
    };
    let node = if parts.get(3) == Some(&"nodes") {
        parts.get(4).map(|s| unpack_key(s)).unwrap_or_default()
    } else {
        String::new()
    };
    out.push(Change {
        path: path.into(),
        kind: if a.is_none() {
            "add"
        } else if b.is_none() {
            "delete"
        } else {
            "modify"
        },
        before: a.cloned(),
        after: b.cloned(),
        story,
        node,
    });
}
fn decisions(
    path: &str,
    base: Option<&Value>,
    ours: Option<&Value>,
    theirs: Option<&Value>,
    chosen: &BTreeMap<String, String>,
    conflicts: &mut Vec<Conflict>,
) -> Option<Value> {
    if ours == theirs || base == theirs {
        return ours.cloned();
    }
    if base == ours {
        return theirs.cloned();
    }
    // Fields of different step kinds are incompatible. In particular,
    // temporary disabling replaces a full step with a reversible wait/end.
    // Resolving only its text would mix the original and the placeholder.
    let is_node = path.starts_with("/stories/")
        && path.split('/').nth(3) == Some("nodes")
        && path.matches('/').count() == 4;
    let incompatible = is_node
        && ours.zip(theirs).is_some_and(|(a, b)| {
            a.get("type") != b.get("type")
                || crate::authoring_lab::is_disabled(a) != crate::authoring_lab::is_disabled(b)
        });
    if !incompatible
        && !path.starts_with("/assets/")
        && [base, ours, theirs]
            .iter()
            .all(|v| v.is_some_and(Value::is_object))
    {
        let mut obj = Map::new();
        for k in key_set(&[base, ours, theirs]) {
            let v = decisions(
                &join(path, &k),
                base.and_then(|x| x.get(&k)),
                ours.and_then(|x| x.get(&k)),
                theirs.and_then(|x| x.get(&k)),
                chosen,
                conflicts,
            );
            if let Some(v) = v {
                obj.insert(k, v);
            }
        }
        return Some(Value::Object(obj));
    }
    conflict(path, base, ours, theirs, chosen, conflicts)
}
fn conflict(
    path: &str,
    base: Option<&Value>,
    ours: Option<&Value>,
    theirs: Option<&Value>,
    chosen: &BTreeMap<String, String>,
    conflicts: &mut Vec<Conflict>,
) -> Option<Value> {
    let side = chosen.get(path).map(String::as_str);
    conflicts.push(Conflict {
        path: path.into(),
        base: base.cloned(),
        ours: ours.cloned(),
        theirs: theirs.cloned(),
        resolved: matches!(side, Some("ours" | "theirs" | "base")),
    });
    match side {
        Some("theirs") => theirs.cloned(),
        Some("base") => base.cloned(),
        _ => ours.cloned(),
    }
}

// Return only typed control-flow targets. Captions, condition values, notes
// and IDs in user text must never be interpreted as a destination.
fn route_targets(node: &Value) -> Vec<String> {
    let mut edges = Vec::new();
    crate::authoring_lab::update_edges(&mut node.clone(), |id| {
        edges.push(id.to_owned());
        None
    });
    edges
}

/// A change in one side may make an otherwise independent edit point at a
/// deleted step. Check start and changed incoming edges even when the side
/// editing the edge left the order untouched.
fn deleted_target(base: &Value, removed: &Value, edited: &Value) -> bool {
    if removed["order"] == base["order"] {
        return false;
    }
    let missing = |id: &str| base["nodes"].get(id).is_some() && removed["nodes"].get(id).is_none();
    if edited["metadata"]["start"] != base["metadata"]["start"]
        && edited["metadata"]["start"].as_str().is_some_and(missing)
    {
        return true;
    }
    edited["nodes"]
        .as_object()
        .into_iter()
        .flatten()
        .any(|(id, n)| {
            if n == &base["nodes"][id] {
                return false;
            }
            let targets = route_targets(n);
            targets.iter().any(|t| missing(t)) && targets != route_targets(&base["nodes"][id])
        })
}

// Disabling a range moves both the original nodes and their translations
// into a batch. Allow unrelated fields to merge normally, but never restore
// only half a batch when resolving a conflict at one of its members.
fn split_suspension(base: &Value, left: &Value, right: &Value) -> bool {
    let localized = |v: &Value| {
        v["metadata"]["localization"]["translations"]
            != base["metadata"]["localization"]["translations"]
    };
    let mut touched = BTreeMap::<&str, (usize, bool)>::new();
    for source in [base, left] {
        for (id, v) in source["nodes"].as_object().into_iter().flatten() {
            let Some(batch) = v["_editor"]["suspended"]["batch"].as_str() else {
                continue;
            };
            if left["nodes"][id] == base["nodes"][id] || left["nodes"][id] == right["nodes"][id] {
                continue;
            }
            // A single translated step can also span two places. Choosing the
            // active node while accepting the other side's locale removal would
            // leave neither an active translation nor a restorable copy.
            if localized(right)
                || right["order"] != base["order"]
                || (right["nodes"][id] != base["nodes"][id] && localized(left))
            {
                return true;
            }
            let counts = touched.entry(batch).or_default();
            counts.0 += 1;
            counts.1 |= right["nodes"][id] != base["nodes"][id];
        }
    }
    touched.values().any(|&(size, edited)| size > 1 && edited)
}

/// Topology conflicts (delete vs edit, or concurrent insertions) cannot be
/// resolved by accidentally eliding a child whose order came from the other side.
/// Pick one chapter structure, but retain independent fields on all common nodes.
fn merged_chapter(
    path: &str,
    base: Option<&Value>,
    ours: Option<&Value>,
    theirs: Option<&Value>,
    choices: &BTreeMap<String, String>,
    out: &mut Vec<Conflict>,
) -> Option<Value> {
    let (Some(b), Some(o), Some(t)) = (base, ours, theirs) else {
        return decisions(path, base, ours, theirs, choices, out);
    };
    if o == t || o == b || t == b {
        return decisions(path, base, ours, theirs, choices, out);
    }
    // Parking affects start, incoming edges and editor restoration data at
    // the same time. If a concurrent edit touches that structure, offer the
    // entire chapter, including all three versions, as one decision.
    let parked = |v: &Value| v["metadata"]["_editor"]["parked"].is_array();
    let parking_changed = [b, o, t].into_iter().any(parked)
        && o["metadata"]["_editor"]["parked"] != t["metadata"]["_editor"]["parked"];
    let changed_shape = |s: &Value| s["order"] != b["order"];
    let delete_edit = |left: &Value, right: &Value| {
        b["nodes"]
            .as_object()
            .into_iter()
            .flatten()
            .any(|(id, old)| {
                left["nodes"].get(id).is_none() && right["nodes"].get(id).is_some_and(|n| n != old)
            })
    };
    // Two independently inserted steps can share an ID even if the final
    // orders match. Their base is absent: accepting it as a node-level choice
    // would leave a dangling order entry or silently ignore the decision.
    let competing_insert = changed_shape(o)
        && changed_shape(t)
        && o["nodes"]
            .as_object()
            .into_iter()
            .flatten()
            .any(|(id, node)| {
                b["nodes"].get(id).is_none()
                    && t["nodes"].get(id).is_some_and(|other| node != other)
            });
    let structural = changed_shape(o) && changed_shape(t) && o["order"] != t["order"]
        || delete_edit(o, t)
        || delete_edit(t, o);
    let shared_edges_changed = || {
        o["nodes"].as_object().into_iter().flatten().any(|(id, a)| {
            t["nodes"].get(id).is_some_and(|z| {
                a != z && (a["type"] != z["type"] || route_targets(a) != route_targets(z))
            })
        })
    };
    let start_changed = o["metadata"]["start"] != t["metadata"]["start"];
    let coupled = structural
        && (start_changed
            || shared_edges_changed()
            || o["metadata"]["_editor"]["sections"] != t["metadata"]["_editor"]["sections"]
            || o["metadata"]["localization"] != t["metadata"]["localization"]);
    if competing_insert
        || (parking_changed
            && (structural || changed_shape(o) && changed_shape(t) || start_changed))
        || coupled
        || deleted_target(b, o, t)
        || deleted_target(b, t, o)
        || split_suspension(b, o, t)
        || split_suspension(b, t, o)
    {
        return conflict(path, base, ours, theirs, choices, out);
    }
    if !structural {
        return decisions(path, base, ours, theirs, choices, out);
    }
    let key = join(path, "order");
    let side = choices.get(&key).map(String::as_str);
    let topology = match side {
        Some("base") => b,
        Some("theirs") => t,
        _ => o,
    };
    out.push(Conflict {
        path: key,
        base: Some(b["order"].clone()),
        ours: Some(o["order"].clone()),
        theirs: Some(t["order"].clone()),
        resolved: matches!(side, Some("ours" | "theirs" | "base")),
    });
    let mut merged = topology.clone();
    for id in topology["nodes"]
        .as_object()
        .into_iter()
        .flat_map(|v| v.keys())
    {
        if o["nodes"].get(id).is_some() && t["nodes"].get(id).is_some() {
            if let Some(v) = decisions(
                &join(&join(path, "nodes"), id),
                b["nodes"].get(id),
                o["nodes"].get(id),
                t["nodes"].get(id),
                choices,
                out,
            ) {
                merged["nodes"][id] = v;
            }
        }
    }
    merged["metadata"] = decisions(
        &join(path, "metadata"),
        b.get("metadata"),
        o.get("metadata"),
        t.get("metadata"),
        choices,
        out,
    )?;
    Some(merged)
}
/// Field diffs for edit proposals that are restricted to existing stories.
/// Neither the editor nor the local API needs to rehash unrelated media.
pub fn story_changes(before: &Project, after: &Project) -> Result<Vec<Change>> {
    ensure!(
        before.stories.keys().eq(after.stories.keys()),
        "修改不能增删章节"
    );
    let mut out = Vec::new();
    for (id, old) in &before.stories {
        let new = &after.stories[id];
        if old != new {
            changes(
                &join("/stories", id),
                Some(&chapter_tree(old)?),
                Some(&chapter_tree(new)?),
                &mut out,
            );
        }
    }
    Ok(out)
}
pub fn compare(before: &Project, after: &Project) -> Result<Comparison> {
    let mut cache = BTreeMap::new();
    let a = tree(before, &mut cache)?;
    let b = tree(after, &mut cache)?;
    let mut change = Vec::new();
    changes("", Some(&a), Some(&b), &mut change);
    Ok(Comparison {
        changes: change,
        risks: save_risks(before, after)?,
        conflicts: Vec::new(),
        candidate: None,
    })
}

pub fn merge(
    base: &Project,
    ours: &Project,
    theirs: &Project,
    choices: &BTreeMap<String, String>,
) -> Result<Comparison> {
    for k in ["id", "campaign_id", "play_mode"] {
        ensure!(
            base.manifest.get(k) == ours.manifest.get(k)
                && base.manifest.get(k) == theirs.manifest.get(k),
            "三方合并要求同一作品，{k} 不一致。不同作品请使用「合并其他项目」。"
        );
    }
    let mut cache = BTreeMap::new();
    let b = tree(base, &mut cache)?;
    let o = tree(ours, &mut cache)?;
    let t = tree(theirs, &mut cache)?;
    let mut result = Value::Object(Map::new());
    let mut conflicts = Vec::new();
    for k in ["manifest", "scenario", "assets"] {
        result[k] = decisions(
            &join("", k),
            b.get(k),
            o.get(k),
            t.get(k),
            choices,
            &mut conflicts,
        )
        .context("工程根字段缺失")?;
    }
    let mut chapters = Map::new();
    for k in key_set(&[b.get("stories"), o.get("stories"), t.get("stories")]) {
        if let Some(v) = merged_chapter(
            &join("/stories", &k),
            b["stories"].get(&k),
            o["stories"].get(&k),
            t["stories"].get(&k),
            choices,
            &mut conflicts,
        ) {
            chapters.insert(k, v);
        }
    }
    result["stories"] = Value::Object(chapters);
    ensure!(
        choices
            .keys()
            .all(|k| conflicts.iter().any(|c| c.path == *k && c.resolved)),
        "冲突已变化，请刷新对比结果"
    );
    let mut delta = Vec::new();
    changes("", Some(&o), Some(&result), &mut delta);
    if conflicts.iter().any(|v| !v.resolved) {
        return Ok(Comparison {
            changes: delta,
            conflicts,
            candidate: None,
            risks: vec![],
        });
    }
    let mut p = ours.clone();
    p.manifest = result["manifest"].take();
    p.scenario = (!result["scenario"].is_null()).then(|| result["scenario"].take());
    p.stories.clear();
    for (id, info) in result["stories"].as_object().context("合并章节不完整")? {
        let mut s = info["metadata"].clone();
        let ids = info["order"].as_array().context("合并顺序无效")?;
        let steps = info["nodes"].as_object().context("合并步骤缺失")?;
        ensure!(steps.len() == ids.len(), "{id} 步骤数量与次序冲突");
        let mut ordered = Vec::with_capacity(ids.len());
        for k in ids {
            ordered.push(
                steps
                    .get(k.as_str().context("合并后步骤编号无效")?)
                    .context("请处理步骤次序冲突")?
                    .clone(),
            );
        }
        s["nodes"] = Value::Array(ordered);
        p.stories.insert(id.clone(), s);
    }
    p.paths.retain(|id, _| p.stories.contains_key(id));
    let mut assets = Assets::new();
    for (name, desc) in result["assets"].as_object().context("合并素材无效")? {
        let v = [(ours, &o), (theirs, &t), (base, &b)]
            .into_iter()
            .find_map(|(p, tree)| {
                (tree["assets"].get(name) == Some(desc))
                    .then(|| p.assets.get(name))
                    .flatten()
            })
            .context("找不到原始素材")?;
        assets.insert(name.clone(), v.clone());
    }
    crate::package::check_names(assets.keys().map(String::as_str))?;
    p.assets = assets;
    let risks = save_risks(ours, &p)?;
    Ok(Comparison {
        changes: delta,
        risks,
        conflicts,
        candidate: Some(p),
    })
}

fn save_keys(p: &Project) -> Result<BTreeMap<String, String>> {
    use crate::authoring_lab::{Domain, VariableIndex};
    let project_identity = |row: &Value| {
        let template = row["template"].as_str().unwrap_or_default();
        let source = row["from_project"].as_str().unwrap_or_default();
        let requirement = row["required_level"].as_u64().unwrap_or_default();
        let levels = row["levels"].as_array().map_or(0, Vec::len);
        let mut label = format!("项目 {template} · {levels} 级");
        if !source.is_empty() {
            label.push_str(&format!(" · 前置 {source} {requirement} 级"));
        }
        label
    };
    let mut keys = BTreeMap::new();
    for (symbol, sites) in VariableIndex::scan(p).all {
        if !sites
            .iter()
            .any(|site| !site.dormant && !site.path.starts_with("/_editor/"))
        {
            continue;
        }
        let (path, label) = match symbol.domain {
            Domain::Persistent => ("/variable", "持久变量"),
            Domain::Quest => ("/quest", "任务"),
            Domain::EventVar => ("/event-variable", "事件变量"),
            _ => continue,
        };
        keys.insert(join(path, &symbol.name), label.into());
    }
    for k in ["id", "campaign_id", "play_mode"] {
        keys.insert(format!("/manifest/{k}"), p.manifest[k].to_string());
    }
    for (key, row) in p.manifest["development_library"]
        .as_object()
        .into_iter()
        .flatten()
    {
        keys.insert(join("/development", key), project_identity(row));
    }
    for (path, a) in p
        .assets
        .iter()
        .filter(|(k, _)| k.ends_with("/content.json"))
    {
        let m = a.json().with_context(|| format!("{path} 读取失败"))?;
        let id = m["id"].as_str().unwrap_or(path);
        if let Some(v) = m.get("lover_id") {
            keys.insert(join("/lover", id), v.to_string());
        }
        if matches!(
            m["type"].as_str(),
            Some("item" | "martial" | "talent" | "skill" | "character")
        ) {
            keys.insert(
                join("/content", id),
                match m["type"].as_str() {
                    Some("item") => format!("物品 {}", m["category"].as_str().unwrap_or("misc")),
                    Some("martial") => {
                        format!("功法 {} 级", m["levels"].as_array().map_or(0, Vec::len))
                    }
                    _ => m["type"].as_str().unwrap_or_default().to_owned(),
                },
            );
        }
    }
    for s in p.stories.values() {
        for n in s["nodes"].as_array().into_iter().flatten() {
            if n["type"] == "develop" {
                if let Some(k) = n["key"].as_str() {
                    keys.entry(join("/development", k))
                        .or_insert_with(|| project_identity(n));
                }
            }
            for opt in n["options"].as_array().into_iter().flatten() {
                if let Some(k) = opt["remember"].as_str() {
                    keys.insert(join("/choice", k), "记住的选择".into());
                }
            }
        }
    }
    if let Some(sc) = &p.scenario {
        for task in sc["tasks"].as_array().into_iter().flatten() {
            if let Some(k) = task["id"].as_str() {
                let path = join("/task", k);
                keys.insert(path.clone(), "事件任务".into());
                for state in task["states"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    keys.insert(join(&path, state), "可用状态".into());
                }
            }
        }
        for e in sc["events"].as_array().into_iter().flatten() {
            if let Some(k) = e["id"].as_str() {
                keys.insert(join("/event", k), "已触发记录".into());
            }
        }
    }
    Ok(keys)
}
pub fn save_risks(previous: &Project, new: &Project) -> Result<Vec<Risk>> {
    let a = save_keys(previous)?;
    let b = save_keys(new)?;
    let mut out = Vec::new();
    for (path, before) in a {
        let message = match b.get(&path) {
            None => format!("已移除 {before}，请检查旧存档的引用"),
            Some(after) if *after != before => format!("{before} → {after}，请用旧进度验证"),
            _ => continue,
        };
        out.push(Risk { path, message });
    }
    Ok(out)
}
