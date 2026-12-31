//! Pure data repairs. A proposal keeps both snapshots so the editor can undo it.
use super::{nodes, text, Stories};
use anyhow::{ensure, Result};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

pub fn required_character(node: &Value) -> Option<&str> {
    let kind = text(node, "type");
    let needs = [
        "move", "face", "hide", "focus", "offset", "shock", "dim", "rotate", "portrait", "mood",
    ]
    .contains(&kind)
        || kind == "say" && ["", "character", "think"].contains(&text(node, "mode"));
    needs
        .then(|| text(node, "character"))
        .filter(|s| !s.is_empty())
}
pub fn missing_stage_linear(nodes: &[Value], index: usize) -> Option<String> {
    let cid = required_character(nodes.get(index)?)?;
    for prev in nodes[..index]
        .iter()
        .flat_map(crate::parallel::actions)
        .rev()
        .filter(|n| text(n, "character") == cid || n["type"] == "hide_all")
    {
        match text(prev, "type") {
            "show" => return None,
            "hide" | "hide_all" => return Some(cid.into()),
            _ => {}
        }
    }
    Some(cid.into())
}
pub(crate) fn reached(story: &Value) -> BTreeSet<String> {
    let by_id: BTreeMap<_, _> = nodes(story)
        .iter()
        .enumerate()
        .map(|(i, n)| (text(n, "id"), i))
        .collect();
    let mut pending = vec![text(story, "start").to_owned()];
    let mut seen = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if let Some(&index) = by_id.get(id.as_str()) {
            if seen.insert(id) {
                pending.extend(crate::analysis::successors(story, index));
            }
        }
    }
    seen
}
// Each bit describes a character who can be absent on entry. At a join an
// absence on either path is sufficient for a warning. Work in groups of 64
// so the scratch space stays linear even with thousands of distinct actors.
#[derive(Default)]
struct Presence {
    absent: u64,
    shown: u64,
    hidden: u64,
    queued: bool,
}
enum Action {
    Clear,
    Change(usize, bool),
}

fn propagate_absences(
    links: &[Vec<usize>],
    start: usize,
    actions: &[(usize, Action)],
    first: usize,
    state: &mut [Presence],
) {
    state.fill_with(Presence::default);
    state[start].absent = u64::MAX;
    for &(row, ref action) in actions {
        let entry = &mut state[row];
        match *action {
            Action::Clear => {
                entry.shown = 0;
                entry.hidden = u64::MAX;
            }
            Action::Change(index, show) if (first..first + 64).contains(&index) => {
                let bit = 1 << (index - first);
                if show {
                    entry.shown |= bit;
                    entry.hidden &= !bit;
                } else {
                    entry.hidden |= bit;
                    entry.shown &= !bit;
                }
            }
            _ => {}
        }
    }
    // Preserve the editor's conservative treatment of disconnected hide
    // operations that feed a reachable join. Only report on reachable rows.
    let mut work = VecDeque::new();
    for (row, entry) in state.iter_mut().enumerate() {
        if row == start || entry.hidden != 0 {
            work.push_back(row);
            entry.queued = true;
        }
    }
    while let Some(row) = work.pop_front() {
        let source = &mut state[row];
        source.queued = false;
        let outgoing = (source.absent & !source.shown) | source.hidden;
        for &next in &links[row] {
            let dest = &mut state[next];
            if outgoing & !dest.absent != 0 {
                dest.absent |= outgoing;
                if !dest.queued {
                    dest.queued = true;
                    work.push_back(next);
                }
            }
        }
    }
}

fn required_on_stage(action: &Value) -> impl Iterator<Item = &str> {
    let speaker = required_character(action);
    let mood = (action["type"] == "say" && !text(action, "mood_icon").is_empty())
        .then(|| text(action, "mood_character"))
        .filter(|cid| !cid.is_empty() && Some(*cid) != speaker);
    [speaker, mood].into_iter().flatten().chain(
        action["highlight_characters"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|_| {
                action["type"] == "say"
                    && action["mode"] == "narrative"
                    && action["inherit_dialog"] != true
            }),
    )
}

pub fn find_stage_issues(story: &Value) -> Vec<(String, String)> {
    let ns = nodes(story);
    let mut requests = Vec::new();
    for n in ns {
        let id = text(n, "id");
        if !id.is_empty() {
            for cid in crate::parallel::actions(n)
                .iter()
                .flat_map(required_on_stage)
            {
                requests.push((id, cid));
            }
        }
    }
    if requests.is_empty() {
        return Vec::new();
    }
    let index: HashMap<_, _> = ns
        .iter()
        .enumerate()
        .map(|(i, n)| (text(n, "id"), i))
        .collect();
    let Some(&start) = index.get(text(story, "start")) else {
        return Vec::new();
    };
    let mut links: Vec<Vec<_>> = (0..ns.len())
        .map(|i| {
            crate::analysis::successor_ids(story, i)
                .into_iter()
                .filter_map(|id| index.get(id).copied())
                .collect()
        })
        .collect();
    let mut reachable = vec![false; ns.len()];
    let mut todo = vec![start];
    while let Some(row) = todo.pop() {
        if !std::mem::replace(&mut reachable[row], true) {
            todo.extend_from_slice(&links[row]);
        }
    }
    // Keep diagnostic ordering and repetitions from the original actions.
    let mut actors = HashMap::new();
    let mut checks = Vec::new();
    for (id, cid) in requests {
        let row = index[id];
        if reachable[row] {
            let next = actors.len();
            let actor = *actors.entry(cid).or_insert(next);
            checks.push((row, cid, actor, cid.is_empty()));
        }
    }
    if checks.is_empty() {
        return Vec::new();
    }
    let mut changes = Vec::new();
    for (row, n) in ns.iter().enumerate() {
        let id = text(n, "id");
        if id.is_empty() {
            links[row].clear();
            continue;
        }
        // In an unfinished draft duplicate IDs share their final definition.
        // Incoming checks include edges declared on earlier copies as well.
        let owner = index[id];
        if owner != row {
            let extra = std::mem::take(&mut links[row]);
            links[owner].extend(extra);
            continue;
        }
        for action in crate::parallel::actions(n) {
            match text(action, "type") {
                "hide_all" => changes.push((row, Action::Clear)),
                kind @ ("show" | "hide") => {
                    let cid = text(action, "character");
                    if let Some(&actor) = actors.get(cid).filter(|_| !cid.is_empty()) {
                        changes.push((row, Action::Change(actor, kind == "show")));
                    }
                }
                _ => {}
            }
        }
    }
    let mut state: Vec<_> = std::iter::repeat_with(Presence::default)
        .take(ns.len())
        .collect();
    for first in (0..actors.len()).step_by(64) {
        propagate_absences(&links, start, &changes, first, &mut state);
        for &mut (row, _, actor, ref mut missing) in &mut checks {
            if (first..first + 64).contains(&actor) {
                *missing |= state[row].absent & (1 << (actor - first)) != 0;
            }
        }
    }
    checks
        .into_iter()
        .filter(|(_, _, _, missing)| *missing)
        .map(|(row, cid, _, _)| (text(&ns[row], "id").to_owned(), cid.to_owned()))
        .collect()
}
pub fn ensure_stage(story: &mut Value, node_id: &str) -> Option<Value> {
    let ns = nodes(story);
    let index = ns.iter().position(|n| text(n, "id") == node_id)?;
    let cid = find_stage_issues(story)
        .into_iter()
        .find(|(id, _)| id == node_id)
        .map(|(_, cid)| cid)
        .or_else(|| required_character(&ns[index]).map(str::to_owned))?;
    let used: BTreeSet<_> = ns.iter().map(|n| text(n, "id")).collect();
    let id = (1..)
        .map(|i| format!("show{i}"))
        .find(|s| !used.contains(s.as_str()))
        .unwrap();
    let show = json!({"id":id,"type":"show","character":cid,"position":"M"});
    let ns = story.get_mut("nodes")?.as_array_mut()?;
    ns.insert(index, show.clone());
    for node in ns {
        if text(node, "id") == id || text(node, "id") == node_id {
            continue;
        }
        // Includes every native control-flow edge, preserving target self-loops.
        for key in ["goto", "win", "lose", "draw", "success", "failure"] {
            if node[key] == node_id {
                node[key] = json!(id);
            }
        }
        for collection in ["options", "bands", "cases"] {
            if let Some(items) = node.get_mut(collection).and_then(Value::as_array_mut) {
                for item in items {
                    for key in ["goto", "goto_大成功", "goto_成功", "goto_失败"] {
                        if item[key] == node_id {
                            item[key] = json!(id);
                        }
                    }
                }
            }
        }
    }
    if story["start"] == node_id {
        story["start"] = json!(id);
    }
    Some(show)
}
#[derive(Clone, Debug)]
pub struct FixProposal {
    pub before: Stories,
    pub after: Stories,
    pub changes: Vec<String>,
}
impl FixProposal {
    pub fn apply(&self, stories: &mut Stories) -> Result<()> {
        ensure!(*stories == self.before, "项目已变化，请重新生成修复建议");
        *stories = self.after.clone();
        Ok(())
    }
    pub fn undo(&self, stories: &mut Stories) -> Result<()> {
        ensure!(
            *stories == self.after,
            "项目已变化，请通过编辑器撤销历史恢复"
        );
        *stories = self.before.clone();
        Ok(())
    }
}
pub fn propose_safe_fixes(stories: &Stories) -> FixProposal {
    let mut after = stories.clone();
    let mut changes = Vec::new();
    let catalog = crate::validate::editor_data();
    let valid: BTreeSet<_> = catalog["characters"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().or_else(|| v["id"].as_str()))
        .collect();
    let display = regex::Regex::new(r"^.*（([a-zA-Z0-9_\-]+)）$").unwrap();
    for (sid, story) in &mut after {
        if let Some(ns) = story.get_mut("nodes").and_then(Value::as_array_mut) {
            for node in ns {
                if let Some(m) = display.captures(text(node, "character").trim()) {
                    let id = m[1].to_owned();
                    if valid.contains(id.as_str()) {
                        node["character"] = json!(id);
                        changes.push(format!("章节 {sid}：修正人物内部 ID"));
                    }
                }
            }
        }
        let count = crate::parallel::story_actions(story).count();
        for _ in 0..=count {
            let Some((nid, cid)) = find_stage_issues(story).into_iter().next() else {
                break;
            };
            if ensure_stage(story, &nid).is_none() {
                break;
            }
            changes.push(format!(
                "章节 {sid} / 步骤 {nid}：在前面自动插入 {cid} 的登场"
            ));
        }
        if !nodes(story).is_empty() && !nodes(story).iter().any(|n| n["id"] == story["start"]) {
            if let Some(first) = nodes(story)
                .first()
                .and_then(|n| n["id"].as_str())
                .map(str::to_owned)
            {
                story["start"] = json!(first);
                changes.push(format!("章节 {sid}：把开头恢复为第一个步骤 {first}"));
            }
        }
        if let Some(ns) = story.get_mut("nodes").and_then(Value::as_array_mut) {
            for node in ns {
                if !node.is_object() {
                    continue;
                }
                let label = format!("章节 {sid} / 步骤 {}", text(node, "id"));
                for key in ["goto", "next_script"] {
                    if node[key] == "" && (key == "goto" || node["type"] == "end") {
                        node.as_object_mut().unwrap().remove(key);
                        changes.push(format!("{label}：移除空的 {key}"));
                    }
                }
                if node["type"] == "dice" {
                    if let Some(options) = node.get_mut("options").and_then(Value::as_array_mut) {
                        for opt in options {
                            if let Some(o) = opt.as_object_mut() {
                                let removed =
                                    o.remove("text").is_some() | o.remove("threshold").is_some();
                                if removed {
                                    changes.push(format!("{label}：移除已废弃的骰子字段"));
                                }
                            }
                        }
                    }
                }
                let kind = text(node, "type");
                let scene = text(node, "scene");
                let end = kind == "goto_scene" && scene == "End";
                if (end || kind == "death" || kind == "goto_scene" && scene == "GameOver")
                    && !node["next"].is_null()
                    && !["", "Title"].contains(&text(node, "next"))
                    && !(end && node["next"] == "Story")
                {
                    node["next"] = json!("Title");
                    changes.push(format!("{label}：把无效的结局去向恢复为标题画面"));
                }
            }
        }
    }
    FixProposal {
        before: stories.clone(),
        after,
        changes,
    }
}
