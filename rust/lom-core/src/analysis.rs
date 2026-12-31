//! Conservative authoring analysis and deterministic offline story tests.
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
type Graph = BTreeMap<String, BTreeSet<String>>;
fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}
fn nodes(story: &Value) -> &[Value] {
    story["nodes"].as_array().map(Vec::as_slice).unwrap_or(&[])
}
fn checks(kind: &str) -> bool {
    [
        "stat_check",
        "native_branch",
        "affinity_check",
        "item_check",
        "talent_check",
        "flag_check",
        "activity",
        "quest_check",
        "persistent_check",
        "custom_flag_check",
    ]
    .contains(&kind)
}
fn terminal(kind: &str) -> bool {
    [
        "end",
        "goto_scene",
        "death",
        "combat",
        "battle",
        "battle_result",
    ]
    .contains(&kind)
        || checks(kind)
}
fn final_ending(node: &Value) -> bool {
    matches!(text(node, "type"), "end" | "goto_scene" | "death")
        || crate::native_instructions::returns(node)
}

/// The structured dispatcher returns when the final linear step has no successor.
pub fn implicit_original_ending(story: &Value, index: usize) -> bool {
    let ns = nodes(story);
    story["vanilla_import"]["schema"] == 2
        && index + 1 == ns.len()
        && ns.get(index).is_some_and(|node| {
            node.get("goto").is_none()
                && !crate::validate::node_schema()["no_goto_types"]
                    .as_array()
                    .unwrap()
                    .contains(&node["type"])
        })
}
/// True when this step can continue at the next physical step in the story.
pub fn follows_next(node: &Value) -> bool {
    let kind = text(node, "type");
    !terminal(kind)
        && !crate::native_instructions::returns(node)
        && !["choice", "dice"].contains(&kind)
        && !(kind == "branch" && crate::validate::branch_covered(node))
        && (kind == "branch" || text(node, "goto").is_empty())
}

pub fn successors(story: &Value, index: usize) -> Vec<String> {
    collect_successors(story, index, str::to_owned)
}

/// Borrow identifiers while building a graph. All callers share the same
/// ordering, fallthrough, duplicate and original-resume rules.
pub fn successor_ids(story: &Value, index: usize) -> Vec<&str> {
    collect_successors(story, index, |id| id)
}

fn collect_successors<'a, T: Ord>(
    story: &'a Value,
    index: usize,
    convert: impl Fn(&'a str) -> T,
) -> Vec<T> {
    let ns = nodes(story);
    let Some(node) = ns.get(index) else {
        return vec![];
    };
    let kind = text(node, "type");
    // Linear lines have at most one successor. Keep the same lexicographic
    // order and de-duplication for choices without allocating a tree per step.
    let mut out = Vec::new();
    let mut add = |v: &'a Value| {
        if let Some(target) = v.as_str().filter(|s| !s.is_empty()) {
            out.push(convert(target));
        }
    };
    add(&node["goto"]);
    match kind {
        "end" if node["resume_original"] == true && story.get("vanilla_import").is_some() => {
            if let Some(next) = crate::vanilla_import::resume_index(story, index) {
                add(&ns[next]["id"]);
            }
        }
        "choice" => {
            for opt in node["options"].as_array().into_iter().flatten() {
                add(&opt["goto"]);
            }
        }
        "branch" if node["source"] == "multiple" => {
            add(&node["success"]);
            add(&node["failure"]);
        }
        "branch" => {
            for case in node["cases"].as_array().into_iter().flatten() {
                add(&case["goto"]);
            }
        }
        "dice" => {
            for band in node["bands"].as_array().into_iter().flatten() {
                add(&band["goto"]);
            }
            for opt in node["options"].as_array().into_iter().flatten() {
                for key in ["goto_大成功", "goto_成功", "goto_失败"] {
                    add(&opt[key]);
                }
            }
        }
        "combat" | "battle" | "battle_result" => {
            add(&node["win"]);
            add(&node["lose"]);
            add(&node["draw"]);
        }
        kind if checks(kind) => {
            add(&node["success"]);
            add(&node["failure"]);
        }
        _ => {}
    }
    if follows_next(node) {
        if let Some(next) = ns.get(index + 1) {
            add(&next["id"]);
        }
    }
    if out.len() > 1 {
        out.sort_unstable();
        out.dedup();
    }
    out
}
fn reachable<'a>(
    graph: &'a Graph,
    roots: impl IntoIterator<Item = &'a str>,
    blocked: impl Fn(&str) -> bool,
) -> BTreeSet<&'a str> {
    let mut pending: Vec<_> = roots.into_iter().collect();
    let mut seen = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if blocked(id) {
            continue;
        }
        if let Some(edges) = graph.get(id) {
            if seen.insert(id) {
                pending.extend(edges.iter().map(String::as_str));
            }
        }
    }
    seen
}
fn story_graph(story: &Value) -> Graph {
    nodes(story)
        .iter()
        .enumerate()
        .map(|(i, n)| {
            (
                text(n, "id").into(),
                successors(story, i).into_iter().collect(),
            )
        })
        .collect()
}
fn node_key(story: &str, node: &str) -> String {
    format!("{story}/{node}")
}
fn reversed(graph: &Graph) -> Graph {
    let mut reverse: Graph = graph
        .keys()
        .map(|id| (id.clone(), BTreeSet::new()))
        .collect();
    for (from, targets) in graph {
        for target in targets {
            if let Some(incoming) = reverse.get_mut(target) {
                incoming.insert(from.clone());
            }
        }
    }
    reverse
}
/// A path into a dead cycle is not itself a cycle. Compute the components
/// once on the reachable subgraph without an exit. Both DFS passes use
/// explicit stacks so even a very long, unfinished chapter is safe.
fn no_exit_cycles<'a>(
    graph: &'a Graph,
    reverse: &'a Graph,
    reached: &BTreeSet<&'a str>,
    can_finish: &BTreeSet<&str>,
) -> HashSet<&'a str> {
    let mut unseen: HashSet<_> = reached.difference(can_finish).copied().collect();
    let mut order = Vec::with_capacity(unseen.len());
    let mut stack = Vec::new();
    for &root in reached {
        if unseen.is_empty() {
            break;
        }
        if !unseen.contains(root) {
            continue;
        }
        stack.push((root, false));
        while let Some((id, returning)) = stack.pop() {
            if returning {
                order.push(id);
            } else if unseen.remove(id) {
                stack.push((id, true));
                stack.extend(graph[id].iter().map(|next| (next.as_str(), false)));
            }
        }
    }
    let mut cycles = HashSet::new();
    unseen.extend(order.iter().copied());
    let mut group = Vec::new();
    for root in order.into_iter().rev() {
        if !unseen.remove(root) {
            continue;
        }
        group.clear();
        group.push(root);
        let mut pos = 0;
        while pos < group.len() {
            for prev in &reverse[group[pos]] {
                if unseen.remove(prev.as_str()) {
                    group.push(prev.as_str());
                }
            }
            pos += 1;
        }
        if group.len() > 1 || graph[root].contains(root) {
            cycles.extend(group.iter().copied());
        }
    }
    cycles
}

fn dominated_flag_reads<'a>(
    story: &'a Value,
    graph: &'a Graph,
    reached: &BTreeSet<&str>,
) -> BTreeSet<(&'a str, &'a str)> {
    // Native raw Lua can mutate flags. A path through raw before this read
    // cannot prove a constant condition, even when a prior writer dominates.
    let raw_roots = nodes(story)
        .iter()
        .filter(|node| text(node, "type") == "raw")
        .map(|node| text(node, "id"))
        .filter(|id| reached.contains(id));
    let after_raw = reachable(graph, raw_roots, |_| false);
    let mut readers: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut writers: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for node in nodes(story) {
        let id = text(node, "id");
        let flag = text(node, "flag");
        match text(node, "type") {
            "flag" => {
                writers.entry(flag).or_default().insert(id);
            }
            "branch"
                if node["source"].as_str().unwrap_or("mod") == "mod"
                    && reached.contains(id)
                    && !after_raw.contains(id) =>
            {
                readers.entry(flag).or_default().push(id);
            }
            _ => {}
        }
    }
    let mut proven = BTreeSet::new();
    for (flag, targets) in readers {
        let Some(blocked) = writers.get(flag) else {
            continue;
        };
        let without_writes = reachable(graph, [text(story, "start")], |id| blocked.contains(id));
        proven.extend(
            targets
                .into_iter()
                .filter(|id| !without_writes.contains(id))
                .map(|id| (flag, id)),
        );
    }
    proven
}

/// Count project content without building graphs or evaluating conditions.
pub fn project_statistics(stories: &BTreeMap<String, Value>) -> Value {
    let mut count = 0usize;
    let mut dialogue = 0;
    let mut voiced = 0;
    let mut choice_count = 0;
    let mut characters = BTreeSet::new();
    for node in stories.values().flat_map(nodes) {
        count += 1;
        match text(node, "type") {
            "say" => {
                dialogue += 1;
                voiced += usize::from(!text(node, "voice").is_empty());
            }
            "choice" => choice_count += 1,
            _ => {}
        }
        characters.extend(
            crate::parallel::actions(node)
                .iter()
                .map(|action| text(action, "character"))
                .filter(|character| !character.is_empty()),
        );
    }
    json!({
        "stories": stories.len(),
        "nodes": count,
        "dialogue": dialogue,
        "voiced": voiced,
        "unvoiced": dialogue - voiced,
        "voice_coverage": if dialogue == 0 { 0.0 } else { voiced as f64 / dialogue as f64 * 100.0 },
        "choice_nodes": choice_count,
        "characters": characters.len(),
    })
}

pub fn analyze_project(stories: &BTreeMap<String, Value>, manifest: &Value) -> Value {
    let mut issues = Vec::new();
    let mut conditions = Vec::new();
    let mut uses: BTreeMap<(String, String), Vec<Value>> = BTreeMap::new();
    let mut project_graph = Graph::new();
    let mut has_raw = false;
    for (sid, story) in stories {
        let graph = story_graph(story);
        let reached = reachable(&graph, [text(story, "start")], |_| false);
        let dominated = dominated_flag_reads(story, &graph, &reached);
        let finals = nodes(story)
            .iter()
            .enumerate()
            .filter(|(index, n)| final_ending(n) || implicit_original_ending(story, *index))
            .map(|(_, n)| text(n, "id"));
        let reverse = reversed(&graph);
        let can_finish = reachable(&reverse, finals, |_| false);
        let cycles = no_exit_cycles(&graph, &reverse, &reached, &can_finish);
        for id in graph.keys().filter(|id| !reached.contains(id.as_str())) {
            issues.push(json!({"severity":"warning","code":"unreachable","story":sid,"node":id,"detail":"节点不可达"}));
        }
        for (id, targets) in &graph {
            for target in targets {
                if !graph.contains_key(target) {
                    issues.push(json!({"severity":"error","code":"broken_target","story":sid,"node":id,"detail":format!("目标不存在: {target}")}));
                }
            }
            if reached.contains(id.as_str()) && !can_finish.contains(id.as_str()) {
                if cycles.contains(id.as_str()) {
                    issues.push(json!({"severity":"error","code":"no_exit_scc","story":sid,"node":id,"detail":"循环没有可达出口"}));
                } else if targets.is_empty() {
                    issues.push(json!({"severity":"error","code":"dead_end","story":sid,"node":id,"detail":"节点缺少后继"}));
                }
            }
        }
        for n in nodes(story) {
            let kind = text(n, "type");
            let nid = text(n, "id");
            has_raw |= kind == "raw";
            let mut targets: BTreeSet<_> = graph[nid].iter().map(|id| node_key(sid, id)).collect();
            if kind == "end" {
                let next_id = text(n, "next_script");
                if let Some(next) = stories.get(next_id) {
                    targets.insert(node_key(next_id, text(next, "start")));
                }
            }
            project_graph.insert(node_key(sid, nid), targets);
            if kind == "choice" {
                for rule in choice_conditions(n) {
                    let (family, name) = match text(rule, "type") {
                        "custom_flag_check" => ("custom_flag", text(rule, "key")),
                        "flag_check" => branch_subject(rule),
                        _ => continue,
                    };
                    uses.entry((family.into(), name.into()))
                        .or_default()
                        .push(json!({"story":sid,"node":nid,"access":"read"}));
                }
            }
            let symbol = match kind {
                "custom_flag" => Some(("custom_flag", "write", text(n, "key"))),
                "custom_flag_check" => Some(("custom_flag", "read", text(n, "key"))),
                "flag" => Some(("mod_flag", "write", text(n, "flag"))),
                "game_flag" => Some(("game_flag", "write", text(n, "flag"))),
                "branch" if n["source"] == "multiple" => {
                    conditions.push(json!({
                        "story":sid,"node":nid,"source":"multiple","match":n["match"].as_str().unwrap_or("all"),
                        "conditions":n["conditions"],"proof":"unknown","reason":"依赖各条件的运行时状态"
                    }));
                    for condition in n["conditions"].as_array().into_iter().flatten() {
                        let (family, subject) = branch_subject(condition);
                        if !subject.is_empty() {
                            uses.entry((family.into(), subject.into()))
                                .or_default()
                                .push(json!({"story":sid,"node":nid,"access":"read"}));
                        }
                    }
                    None
                }
                "branch" => {
                    let source = n["source"].as_str().unwrap_or("mod");
                    let flag = text(n, "flag");
                    let proven = source == "mod" && dominated.contains(&(flag, nid));
                    conditions.push(json!({"story":sid,"node":nid,"source":source,"subject":if source=="stat"{text(n,"stat")}else{flag},"cases":n["cases"],"proof":if proven{"always_true"}else{"unknown"},"reason":if proven{"所有可达路径都先设置了该 Mod Flag"}else{"依赖未知运行时状态或存在未写入路径"}}));
                    if proven {
                        for case in n["cases"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|c| c["value"] == 2)
                        {
                            issues.push(json!({"severity":"warning","code":"dead_branch","story":sid,"node":nid,"detail":format!("Flag 已设置，此 false 分支不可达: {}",text(case,"goto"))}));
                        }
                    }
                    let (family, subject) = branch_subject(n);
                    Some((family, "read", subject))
                }
                _ => None,
            };
            if let Some((family, access, name)) = symbol {
                if name.is_empty() {
                    continue;
                }
                uses.entry((family.into(), name.into()))
                    .or_default()
                    .push(json!({"story":sid,"node":nid,"access":access}));
            }
            if kind == "block" {
                for (i, variable) in n["vars"].as_array().into_iter().flatten().enumerate() {
                    if let Some(name) = variable["name"].as_str().filter(|s| !s.is_empty()) {
                        uses.entry(("flow_variable".into(),name.into())).or_default()
                            .push(json!({"story":sid,"node":nid,"access":"write","field":format!("vars[{i}].name")}));
                    }
                }
            }
        }
    }
    let entry = text(manifest, "entry");
    let mut roots = BTreeSet::new();
    if let Some(story) = stories.get(entry) {
        roots.insert(node_key(entry, text(story, "start")));
    } else {
        for (sid, story) in stories {
            roots.insert(node_key(sid, text(story, "start")));
        }
        if !entry.is_empty() {
            issues.push(json!({"severity":"error","code":"bad_entry","story":entry,"detail":"入口章节不存在"}));
        }
    }
    for (i, trigger) in manifest["campaign"]["triggers"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let target = text(trigger, "script");
        for field in ["when_flag_set", "when_flag_clear"] {
            if let Some(name) = trigger[field].as_str().filter(|s| !s.is_empty()) {
                uses.entry(("mod_flag".into(),name.into())).or_default().push(json!({"story":target,"node":null,"access":"read","field":format!("manifest.campaign.triggers[{i}].{field}")}));
            }
        }
        if let Some(story) = stories.get(target) {
            roots.insert(node_key(target, text(story, "start")));
        } else {
            issues.push(json!({"severity":"error","code":"bad_trigger","story":target,"detail":"触发器章节不存在"}));
        }
    }
    let mut symbols = Vec::new();
    for ((family, name), refs) in uses {
        let reads = refs.iter().filter(|u| u["access"] == "read").count();
        let writes = refs.len() - reads;
        let (unused, before) = if matches!(family.as_str(), "mod_flag" | "custom_flag") && !has_raw
        {
            let before = if refs.iter().any(|u| u["node"].is_null()) {
                Value::Null
            } else if reads == 0 {
                json!(false)
            } else {
                let blockers: BTreeSet<_> = refs
                    .iter()
                    .filter(|u| u["access"] == "write")
                    .map(|u| node_key(text(u, "story"), text(u, "node")))
                    .collect();
                let reached = reachable(&project_graph, roots.iter().map(String::as_str), |id| {
                    blockers.contains(id)
                });
                json!(refs.iter().filter(|u| u["access"] == "read").any(|u| {
                    reached.contains(node_key(text(u, "story"), text(u, "node")).as_str())
                }))
            };
            (json!(reads == 0), before)
        } else {
            (Value::Null, Value::Null)
        };
        symbols.push(json!({"kind":family,"name":name,"reads":reads,"writes":writes,"unused":unused,"possibly_read_before_write":before,"uses":refs}));
    }
    // Prove a final ending over cross-chapter edges; reachable raw Lua keeps the result unknown.
    let reverse = reversed(&project_graph);
    let mut finals = Vec::new();
    let mut unknown = Vec::new();
    for (sid, s) in stories {
        for (index, n) in nodes(s).iter().enumerate() {
            if text(n, "type") == "raw" {
                unknown.push(node_key(sid, text(n, "id")));
            }
            if final_ending(n) && !(text(n, "type") == "end" && !text(n, "next_script").is_empty())
                || implicit_original_ending(s, index)
            {
                finals.push(node_key(sid, text(n, "id")));
            }
            if text(n, "type") == "end"
                && !text(n, "next_script").is_empty()
                && !stories.contains_key(text(n, "next_script"))
            {
                issues.push(json!({"severity":"error","code":"bad_next_script","story":sid,"node":n["id"],"detail":"下一章节不存在"}));
            }
        }
    }
    let can_finish = reachable(&reverse, finals.iter().map(String::as_str), |_| false);
    let may_unknown = reachable(&reverse, unknown.iter().map(String::as_str), |_| false);
    for (sid, s) in stories {
        let root = node_key(sid, text(s, "start"));
        if !can_finish.contains(root.as_str()) && !may_unknown.contains(root.as_str()) {
            issues.push(json!({"severity":"error","code":"missing_ending","story":sid,"detail":"从章节入口无法到达最终结局"}));
        }
    }
    json!({"issues":issues,"conditions":conditions,"symbols":symbols,"stats":project_statistics(stories)})
}
fn branch_subject(node: &Value) -> (&'static str, &str) {
    let family = match node["source"].as_str().unwrap_or("mod") {
        "mod" => "mod_flag",
        "flag_value" => "game_flag",
        "game" => "checkpoint",
        "condition" => "condition",
        _ => return ("stat", text(node, "stat")),
    };
    (family, text(node, "flag"))
}

/// Mirror the generated Lua, using a separate table from game variables and boolean flags.
pub fn custom_flag_value(flags: &Value, node: &Value) -> i32 {
    flags[text(node, "key")]
        .as_i64()
        .and_then(|v| i32::try_from(v).ok())
        .unwrap_or(0)
}

pub fn custom_flag_update(flags: &Value, node: &Value) -> Option<i32> {
    let value = i32::try_from(node["value"].as_i64()?).ok()?;
    match text(node, "op") {
        "add" => Some(custom_flag_value(flags, node).saturating_add(value)),
        "set" => Some(value),
        _ => None,
    }
}

pub fn custom_flag_target<'a>(flags: &Value, node: &'a Value) -> Option<&'a str> {
    let value = i32::try_from(node["value"].as_i64()?).ok()?;
    let matches = compare(
        custom_flag_value(flags, node).into(),
        text(node, "op"),
        value.into(),
    );
    node[if matches { "success" } else { "failure" }].as_str()
}

pub fn choice_conditions(node: &Value) -> impl Iterator<Item = &Value> {
    node["options"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|row| row["conditions"].as_array().into_iter().flatten())
}

/// Three-valued logic: preview has no live save. A decisive term can still
/// resolve the whole group even when a different term needs the game.
pub fn choice_unlocked(
    row: &Value,
    stats: &Value,
    game_flags: &Value,
    flags: &Value,
    custom: &Value,
) -> Option<bool> {
    choice_with_observations(row, stats, game_flags, flags, custom, &Value::Null)
}

// Values recorded *before* a step. Runtime actions which can change these
// values still stop offline execution; an observation never simulates a write.
fn observed_predicate(rule: &Value, observed: &Value) -> Option<bool> {
    let lookup = |name: &str, field: &str| observed.get(format!("{name}:{}", text(rule, field)));
    let v = match text(rule, "type") {
        "affinity_check" => lookup("affinity", "character")?,
        "talent_check" => lookup("talent", "talent")?,
        "persistent_check" => lookup("persistent", "key")?,
        "item_check" => {
            let count = observed
                .get(format!(
                    "item:{}:{}",
                    text(rule, "category"),
                    text(rule, "item")
                ))?
                .as_u64()?;
            return Some((count > 0) ^ (rule["invert"] == true));
        }
        "quest_check" => {
            return Some(lookup("quest", "quest")?.as_str()? == rule["state"].as_str()?)
        }
        _ => return None,
    };
    Some(compare(
        v.as_f64()?,
        text(rule, "op"),
        rule["value"].as_f64()?,
    ))
}
fn choice_with_observations(
    row: &Value,
    stats: &Value,
    game_flags: &Value,
    flags: &Value,
    custom: &Value,
    observed: &Value,
) -> Option<bool> {
    if text(row, "text").starts_with('~') {
        return Some(false);
    }
    let Some(rows) = row.get("conditions") else {
        return Some(true);
    };
    let any = row["match"] == "any";
    let mut result = Some(!any);
    for rule in rows.as_array()?.iter() {
        let check = |v: &Value| {
            Some(compare(
                v.as_f64()?,
                text(rule, "op"),
                rule["value"].as_f64()?,
            ))
        };
        let value = match text(rule, "type") {
            "custom_flag_check" => check(&json!(custom_flag_value(custom, rule))),
            "stat_check" => check(&stats[text(rule, "key")]),
            "flag_check" => {
                let key = text(rule, "flag");
                let invert = rule["invert"] == true;
                match text(rule, "source") {
                    "mod" => Some(truth(&flags[key]) ^ invert),
                    "condition" => game_flags.get(key).map(|v| truth(v) ^ invert),
                    "flag_value" => check(&game_flags[key]),
                    _ => None,
                }
            }
            _ => observed_predicate(rule, observed),
        };
        if value == Some(any) {
            return value;
        }
        if value.is_none() {
            result = None;
        }
    }
    result
}

fn compare(value: f64, op: &str, expected: f64) -> bool {
    match op {
        ">=" => value >= expected,
        ">" => value > expected,
        "<=" => value <= expected,
        "<" => value < expected,
        "==" | "=" => value == expected,
        "!=" => value != expected,
        _ => false,
    }
}

fn truth(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(v) => *v,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}
// One index per visited chapter, shared by cases in this run only. Scan just
// enough of the chapter to resolve each new ID, retaining the first duplicate.
#[derive(Default)]
struct TestRouteIndex<'a> {
    ids: HashMap<&'a str, usize>,
    scanned: usize,
    probes: u8,
}

impl<'a> TestRouteIndex<'a> {
    fn locate(&mut self, nodes: &'a [Value], id: &str) -> Option<usize> {
        // A choice can jump straight to the end of a very large chapter.
        // Avoid allocating an entire index for only a handful of lookups.
        if self.probes < 4 {
            self.probes += 1;
            return nodes.iter().position(|node| text(node, "id") == id);
        }
        if let Some(&index) = self.ids.get(id) {
            return Some(index);
        }
        while let Some(node) = nodes.get(self.scanned) {
            let index = self.scanned;
            self.scanned += 1;
            let key = text(node, "id");
            self.ids.entry(key).or_insert(index);
            if key == id {
                return Some(index);
            }
        }
        None
    }
}

pub fn run_story_tests(stories: &BTreeMap<String, Value>, cases: &Value) -> Result<Value> {
    fn fields(value: &Value, allowed: &[&str], label: &str) -> Result<()> {
        for key in value
            .as_object()
            .with_context(|| format!("{label} 必须是对象"))?
            .keys()
        {
            ensure!(
                allowed.contains(&key.as_str()),
                "{label} 含未知字段 {key}；预期检查请写入 assert"
            );
        }
        Ok(())
    }
    let cases = cases.as_array().context("测试定义必须为数组")?;
    let mut indexes = HashMap::<&str, TestRouteIndex>::new();
    let mut names = BTreeSet::new();
    let mut results = Vec::new();
    for case in cases {
        fields(
            case,
            &["name", "story", "initial", "actions", "assert"],
            "测试配置",
        )?;
        let name = text(case, "name").trim();
        ensure!(
            !name.is_empty() && names.insert(name),
            "测试名不能为空或重复"
        );
        ensure!(!text(case, "story").is_empty(), "测试缺少 story");
        for key in ["initial", "actions", "assert"] {
            ensure!(
                case.get(key).is_none_or(Value::is_object),
                "测试 {key} 必须是对象"
            );
        }
        if let Some(initial) = case.get("initial") {
            fields(
                initial,
                &[
                    "variables",
                    "flags",
                    "custom_flags",
                    "observed",
                    "game_flags",
                ],
                "initial",
            )?;
            for field in ["observed", "game_flags"] {
                ensure!(
                    initial.get(field).is_none_or(Value::is_object),
                    "initial.{field} 需要对象"
                );
            }
            for (name, value) in initial["observed"].as_object().into_iter().flatten() {
                let valid = match name.split_once(':') {
                    Some(("quest", id)) => !id.is_empty() && value.is_string(),
                    Some(("item", id)) => {
                        id.split_once(':')
                            .is_some_and(|(c, k)| !c.is_empty() && !k.is_empty())
                            && value.is_u64()
                    }
                    Some(("talent" | "affinity" | "persistent", id)) => {
                        !id.is_empty() && value.is_i64()
                    }
                    _ => false,
                };
                ensure!(valid, "initial.observed.{name} 类型或编号无效");
            }
        }
        if let Some(actions) = case.get("actions") {
            fields(actions, &["choices"], "actions")?;
        }
        if let Some(assertions) = case.get("assert") {
            fields(
                assertions,
                &[
                    "reaches_node",
                    "reaches_ending",
                    "route",
                    "route_prefix",
                    "variables",
                    "flags",
                    "custom_flags",
                ],
                "assert",
            )?;
            if let Some(required) = assertions.get("reaches_node") {
                ensure!(
                    required.is_string()
                        || required
                            .as_array()
                            .is_some_and(|rows| rows.iter().all(Value::is_string)),
                    "assert.reaches_node 必须是节点 ID 或 ID 数组"
                );
            }
            if assertions.get("route_prefix").is_some() {
                ensure!(
                    assertions.get("route").is_none() && assertions.get("reaches_ending").is_none(),
                    "检查前段不能同时断言完整路线或结局"
                );
            }
            if let Some(route) = assertions
                .get("route")
                .or_else(|| assertions.get("route_prefix"))
            {
                ensure!(
                    route.as_array().is_some_and(|a| !a.is_empty()
                        && a.iter().all(|v| v.as_array().is_some_and(
                            |pair| pair.len() == 2 && pair.iter().all(Value::is_string)
                        ))),
                    "assert.route 需要按经过顺序填写 [章节, 步骤] 数组"
                );
            }
            ensure!(
                assertions
                    .get("reaches_ending")
                    .is_none_or(Value::is_boolean),
                "assert.reaches_ending 必须是布尔值"
            );
            for key in ["variables", "flags", "custom_flags"] {
                ensure!(
                    assertions.get(key).is_none_or(Value::is_object),
                    "assert.{key} 必须是对象"
                );
            }
        }
        for key in ["variables", "flags", "custom_flags"] {
            ensure!(
                case["initial"].get(key).is_none_or(Value::is_object),
                "测试 initial.{key} 必须是对象"
            );
        }
        ensure!(
            case["actions"].get("choices").is_none_or(Value::is_array),
            "actions.choices 必须是数组"
        );
        let mut variables = case["initial"]
            .get("variables")
            .cloned()
            .unwrap_or(json!({}));
        let mut game_flags = case["initial"].get("game_flags").cloned();
        let observed = &case["initial"]["observed"];
        let prefix = case["assert"]["route_prefix"].as_array();
        let mut custom_flags = case["initial"]
            .get("custom_flags")
            .cloned()
            .unwrap_or(json!({}));
        for value in custom_flags
            .as_object()
            .into_iter()
            .flatten()
            .map(|(_, v)| v)
        {
            ensure!(
                value.as_i64().and_then(|v| i32::try_from(v).ok()).is_some(),
                "自定义旗标初值须为 Int32 整数"
            );
        }
        let mut flags = json!({});
        for (key, v) in case["initial"]["flags"].as_object().into_iter().flatten() {
            flags[key] = json!(truth(v));
        }
        let mut actions: BTreeMap<&str, BTreeMap<&str, VecDeque<&Value>>> = BTreeMap::new();
        for action in case["actions"]["choices"].as_array().into_iter().flatten() {
            fields(action, &["story", "node", "option", "text"], "选项测试动作")?;
            ensure!(
                action.get("story").is_none_or(Value::is_string)
                    && action.get("text").is_none_or(Value::is_string),
                "choice 动作中的 story 和 text 必须是字符串"
            );
            ensure!(
                action["node"].is_string() && action["option"].is_u64(),
                "choice 动作需要 node 和非负整数 option"
            );
            actions
                .entry(text(action, "story"))
                .or_default()
                .entry(text(action, "node"))
                .or_default()
                .push_back(action);
        }
        let mut visited = Vec::new();
        let mut sid = text(case, "story").to_string();
        let mut nid = stories
            .get(&sid)
            .map(|s| text(s, "start"))
            .unwrap_or("")
            .to_string();
        let mut ending = false;
        let execution = (|| -> Result<()> {
            for _ in 0..1000 {
                let (chapter, story) = stories
                    .get_key_value(&sid)
                    .context("起始或下一章节不存在")?;
                let ns = nodes(story);
                let index = indexes
                    .entry(chapter.as_str())
                    .or_default()
                    .locate(ns, &nid)
                    .context("节点不存在")?;
                let n = &ns[index];
                visited.push(json!([sid, nid]));
                // A prefix only proves arrival. Never execute the final
                // boundary step (e.g. a battle or reward) to claim success.
                if prefix.is_some_and(|rows| rows.len() == visited.len()) {
                    return Ok(());
                }
                let kind = text(n, "type");
                if checks(kind) && kind != "custom_flag_check" {
                    let result = match kind {
                        "stat_check" => variables[text(n, "key")]
                            .as_f64()
                            .zip(n["value"].as_f64())
                            .map(|(a, b)| compare(a, text(n, "op"), b)),
                        "flag_check" => match text(n, "source") {
                            "mod" => Some(truth(&flags[text(n, "flag")]) ^ (n["invert"] == true)),
                            "flag_value" => game_flags.as_ref().unwrap_or(&variables)
                                [text(n, "flag")]
                            .as_f64()
                            .zip(n["value"].as_f64())
                            .map(|(a, b)| compare(a, text(n, "op"), b)),
                            _ => None,
                        },
                        _ => observed_predicate(n, observed),
                    };
                    if let Some(taken) = result {
                        nid = text(n, if taken { "success" } else { "failure" }).to_owned();
                        continue;
                    }
                }
                if [
                    "raw",
                    "dice",
                    "block",
                    "panel",
                    "enemy",
                    "battle_skill",
                    "mission",
                    "time",
                    "autosave",
                    "affinity",
                    "talent",
                    "item",
                    "combat",
                    "battle",
                    "reward",
                    "result_screen",
                    "custom_shop",
                    "mod_quest",
                    "persistent_var",
                    "battle_result",
                ]
                .contains(&kind)
                    || (checks(kind) && kind != "custom_flag_check")
                {
                    bail!("UNSUPPORTED: 节点 {sid}/{nid} 类型 {kind} 需要 Runtime");
                }
                let mut next = if !text(n, "goto").is_empty() {
                    text(n, "goto").to_string()
                } else {
                    ns.get(index + 1)
                        .map(|n| text(n, "id"))
                        .unwrap_or("")
                        .to_string()
                };
                match kind {
                    "custom_flag" => {
                        let value = custom_flag_update(&custom_flags, n)
                            .context("自定义旗标操作或数值无效")?;
                        custom_flags[text(n, "key")] = json!(value);
                    }
                    "custom_flag_check" => {
                        next = custom_flag_target(&custom_flags, n)
                            .context("自定义旗标判断缺少目标或数值无效")?
                            .into();
                    }
                    "flag" => flags[text(n, "flag")] = json!(true),
                    "stat_set" => variables[text(n, "key")] = n["value"].clone(),
                    "stat" | "game_flag" => {
                        let variables = if kind == "game_flag" {
                            game_flags.as_mut().unwrap_or(&mut variables)
                        } else {
                            &mut variables
                        };
                        let key = if kind == "stat" {
                            text(n, "key")
                        } else {
                            text(n, "flag")
                        };
                        let val = if kind == "stat" {
                            &n["delta"]
                        } else {
                            &n["value"]
                        };
                        if kind == "stat" || n["op"] == "add" {
                            let Some(old) = variables[key].as_f64() else {
                                bail!("UNSUPPORTED: {kind} {key} 没有初值");
                            };
                            variables[key] = json!(old + val.as_f64().context("变量增量不是数值")?);
                        } else {
                            variables[key] = val.clone();
                        }
                    }
                    "branch" if n["source"] == "multiple" => {
                        let any = n["match"] == "any";
                        let mut matched = !any;
                        for row in n["conditions"].as_array().into_iter().flatten() {
                            let source = text(row, "source");
                            let (_, key) = branch_subject(row);
                            let holds = if source == "mod" {
                                truth(&flags[key]) ^ (row["invert"] == true)
                            } else {
                                let source_values = if source == "flag_value" {
                                    game_flags.as_ref().unwrap_or(&variables)
                                } else {
                                    &variables
                                };
                                let value = source_values.get(key).with_context(|| {
                                    format!("UNSUPPORTED: {source} {key} 没有初值")
                                })?;
                                if source == "condition" {
                                    truth(value) ^ (row["invert"] == true)
                                } else {
                                    compare(
                                        value.as_f64().context("分支变量不是数值")?,
                                        row["op"].as_str().unwrap_or(if source == "game" {
                                            "=="
                                        } else {
                                            ">="
                                        }),
                                        row["value"].as_f64().context("条件 value 不是数值")?,
                                    )
                                }
                            };
                            if holds == any {
                                matched = any;
                                break;
                            }
                        }
                        next = text(n, if matched { "success" } else { "failure" }).into();
                    }
                    "branch" => {
                        let source = n["source"].as_str().unwrap_or("mod");
                        let key = if source == "stat" {
                            text(n, "stat")
                        } else {
                            text(n, "flag")
                        };
                        let val = if source == "mod" {
                            if truth(&flags[key]) {
                                1.0
                            } else {
                                2.0
                            }
                        } else {
                            let source_values = if source == "flag_value" {
                                game_flags.as_ref().unwrap_or(&variables)
                            } else {
                                &variables
                            };
                            let Some(value) = source_values.get(key) else {
                                bail!("UNSUPPORTED: {source} {key} 没有初值");
                            };
                            if source == "condition" {
                                if truth(value) {
                                    1.0
                                } else {
                                    2.0
                                }
                            } else {
                                value.as_f64().context("分支变量不是数值")?
                            }
                        };
                        for case in n["cases"].as_array().into_iter().flatten() {
                            let expect = case["value"].as_f64().context("case.value 不是数值")?;
                            let op = if ["stat", "flag_value"].contains(&source) {
                                case["op"].as_str().unwrap_or(">=")
                            } else {
                                "=="
                            };
                            if compare(val, op, expect) {
                                next = text(case, "goto").into();
                                break;
                            }
                        }
                    }
                    "choice" => {
                        let action = actions
                            .get_mut(sid.as_str())
                            .and_then(|m| m.get_mut(nid.as_str()))
                            .and_then(VecDeque::pop_front)
                            .or_else(|| {
                                actions
                                    .get_mut("")
                                    .and_then(|m| m.get_mut(nid.as_str()))
                                    .and_then(VecDeque::pop_front)
                            })
                            .with_context(|| {
                                format!("UNSUPPORTED: choice {nid} 没有 actions.choices")
                            })?;
                        let option = action["option"]
                            .as_u64()
                            .and_then(|v| usize::try_from(v).ok())
                            .context("选项序号越界")?;
                        let row = n["options"].get(option).context("choice option 越界")?;
                        ensure!(
                            action.get("text").is_none_or(|t| *t == row["text"]),
                            "{sid}/{nid} 第 {} 项文字或次序已变化，请核对测试用例",
                            option + 1
                        );
                        let slot = option + 1;
                        match choice_with_observations(row,&variables,game_flags.as_ref().unwrap_or(&variables),&flags,&custom_flags,observed) {
                            Some(true) => {}
                            Some(false) => bail!("{sid}/{nid} 第 {slot} 个选项尚未解锁，请检查初值或选择其他选项"),
                            None => bail!("UNSUPPORTED: {sid}/{nid} 第 {slot} 个选项缺少条件初值或需要游戏存档"),
                        }
                        next = row["goto"].as_str().context("choice 缺少 goto")?.into();
                    }
                    "end" => {
                        if n["resume_original"] == true && story.get("vanilla_import").is_some() {
                            if let Some(target) = crate::vanilla_import::resume_index(story, index)
                            {
                                nid = text(&ns[target], "id").into();
                                continue;
                            }
                            ending = true;
                            return Ok(());
                        }
                        if !text(n, "next_script").is_empty() {
                            sid = text(n, "next_script").into();
                            nid = stories
                                .get(&sid)
                                .map(|s| text(s, "start"))
                                .context("next_script 不存在")?
                                .into();
                            continue;
                        }
                        ending = true;
                        return Ok(());
                    }
                    _ if final_ending(n) => {
                        ending = true;
                        return Ok(());
                    }
                    _ => {}
                }
                if next.is_empty() && implicit_original_ending(story, index) {
                    ending = true;
                    return Ok(());
                }
                ensure!(!next.is_empty(), "节点没有后继: {sid}/{nid}");
                nid = next;
            }
            bail!("UNSUPPORTED: 超过 1000 步，可能存在循环")
        })();
        let (status, message) = match execution {
            Err(err) => {
                let message = format!("{err:#}");
                (
                    if message.starts_with("UNSUPPORTED:") {
                        "unsupported"
                    } else {
                        "fail"
                    },
                    message,
                )
            }
            Ok(()) => {
                let mut failures = Vec::new();
                let assertions = &case["assert"];
                if let Some(route) = assertions["route"].as_array().or(prefix) {
                    if route != &visited {
                        let pos = route
                            .iter()
                            .zip(&visited)
                            .take_while(|(a, b)| a == b)
                            .count();
                        let where_at = |v: Option<&Value>| {
                            v.map_or_else(|| "已结束".into(), |p| format!("{}/{}", p[0], p[1]))
                        };
                        failures.push(format!(
                            "第 {} 步首次分歧，预期 {}，实际 {}",
                            pos + 1,
                            where_at(route.get(pos)),
                            where_at(visited.get(pos))
                        ));
                    }
                    if actions
                        .values()
                        .flat_map(|m| m.values())
                        .any(|v| !v.is_empty())
                    {
                        failures.push("仍有未执行的选择".into());
                    }
                }
                let required = if assertions["reaches_node"].is_string() {
                    vec![assertions["reaches_node"].clone()]
                } else {
                    assertions["reaches_node"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                };
                for id in required {
                    if !visited.iter().any(|v| v[1] == id) {
                        failures.push(format!("未到达节点 {id}"));
                    }
                }
                if assertions["reaches_ending"] == true && !ending {
                    failures.push("未到达结局".into());
                }
                for field in ["variables", "flags", "custom_flags"] {
                    let actual = match field {
                        "variables" => &variables,
                        "custom_flags" => &custom_flags,
                        _ => &flags,
                    };
                    for (key, expected) in assertions[field].as_object().into_iter().flatten() {
                        let zero = json!(0);
                        let got = if field == "custom_flags" {
                            actual.get(key).unwrap_or(&zero)
                        } else {
                            &actual[key]
                        };
                        let equal = if field == "flags" {
                            truth(got) == truth(expected)
                        } else {
                            got == expected
                                || got.is_number()
                                    && expected.is_number()
                                    && got.as_f64() == expected.as_f64()
                        };
                        if !equal {
                            failures.push(format!("{field}.{key}: 期望 {expected}，实际 {got}"));
                        }
                    }
                }
                (
                    if failures.is_empty() { "pass" } else { "fail" },
                    if failures.is_empty() {
                        if prefix.is_some() {
                            "已验证到达边界步骤，后续效果需实机复测".into()
                        } else {
                            "断言通过".into()
                        }
                    } else {
                        failures.join("；")
                    },
                )
            }
        };
        results.push(json!({"name":name,"status":status,"message":message,"visited":visited,"variables":variables,"flags":flags,"custom_flags":custom_flags}));
    }
    Ok(Value::Array(results))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn statistics_count_parallel_cast_without_counting_actions_as_steps() {
        let stories = BTreeMap::from([
            (
                "main".into(),
                json!({"start":"voiced","nodes":[
                    {"id":"voiced","type":"say","character":"a","voice":"voice.ogg"},
                    {"id":"group","type":"parallel","actions":[
                        {"type":"show","character":"b"}, {"type":"move","character":"a"}
                    ]},
                    {"id":"choice","type":"choice","options":[{"goto":"end"}]},
                    {"id":"end","type":"end"}
                ]}),
            ),
            (
                "extra".into(),
                json!({"start":"text","nodes":[
                    {"id":"text","type":"say","character":"b"}, {"id":"end","type":"end"}
                ]}),
            ),
        ]);
        let summary = project_statistics(&stories);
        assert_eq!(
            summary,
            json!({"stories":2,"nodes":6,"dialogue":2,"voiced":1,"unvoiced":1,
                "voice_coverage":50.0,"choice_nodes":1,"characters":2})
        );
        assert_eq!(analyze_project(&stories, &json!({}))["stats"], summary);
    }
    #[test]
    fn no_exit_components_match_individual_path_probes() {
        // Include self loops, multiple components, joins, branches to
        // real exits, and targets that do not exist in the chapter.
        let ids = ["a", "b", "c"];
        for mask in 0..512 {
            let mut graph = Graph::new();
            for (i, id) in ids.iter().enumerate() {
                let mut to = BTreeSet::new();
                for (j, next) in ids.iter().enumerate() {
                    if mask & (1 << (i * 3 + j)) != 0 {
                        to.insert(next.to_string());
                    }
                }
                to.insert("missing".into());
                graph.insert(id.to_string(), to);
            }
            let reverse = reversed(&graph);
            let reached = reachable(&graph, ["a"], |_| false);
            for exits in 0..8 {
                let can_finish = reachable(
                    &reverse,
                    (0..3).filter(|i| exits & (1 << i) != 0).map(|i| ids[i]),
                    |_| false,
                );
                let actual = no_exit_cycles(&graph, &reverse, &reached, &can_finish);
                for id in ids {
                    let expected = reached.contains(id)
                        && !can_finish.contains(id)
                        && graph[id].iter().any(|target| {
                            reachable(&graph, [target.as_str()], |_| false).contains(id)
                        });
                    assert_eq!(actual.contains(id), expected, "{mask} {exits} {id}");
                }
            }
        }
    }

    #[test]
    fn shared_flag_traversal_preserves_each_reads_proof() {
        let story = json!({"start":"first","nodes":[
            {"id":"first","type":"branch","flag":"x","cases":[{"value":1,"goto":"set"},{"value":2,"goto":"set"}]},
            {"id":"set","type":"flag","flag":"x"},
            {"id":"pick","type":"choice","options":[{"goto":"safe"},{"goto":"raw"}]},
            {"id":"safe","type":"branch","flag":"x","cases":[{"value":1,"goto":"end"},{"value":2,"goto":"end"}]},
            {"id":"raw","type":"raw","goto":"unsafe"},
            {"id":"unsafe","type":"branch","flag":"x","cases":[{"value":1,"goto":"end"},{"value":2,"goto":"end"}]},
            {"id":"unreachable_raw","type":"raw","goto":"safe"},
            {"id":"end","type":"end"}
        ]});
        let report = analyze_project(&BTreeMap::from([("main".into(), story)]), &json!({}));
        let proofs: Vec<_> = report["conditions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|read| (text(read, "node"), text(read, "proof")))
            .collect();
        assert_eq!(
            proofs,
            [
                ("first", "unknown"),
                ("safe", "always_true"),
                ("unsafe", "unknown")
            ]
        );
        let dead_branches: Vec<_> = report["issues"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|issue| issue["code"] == "dead_branch")
            .map(|issue| text(issue, "node"))
            .collect();
        assert_eq!(dead_branches, ["safe"]);
        assert!(report["symbols"][0]["possibly_read_before_write"].is_null());
    }
    #[test]
    fn branch_bypass_is_unknown_and_cross_chapter_cycles_have_no_ending() {
        let stories = BTreeMap::from([
            (
                "a".into(),
                json!({"start":"pick","nodes":[{"id":"pick","type":"choice","options":[{"goto":"set"},{"goto":"read"}]},{"id":"set","type":"flag","flag":"x"},{"id":"read","type":"branch","flag":"x","cases":[{"value":1,"goto":"end"},{"value":2,"goto":"end"}]},{"id":"end","type":"end","next_script":"b"}]}),
            ),
            (
                "b".into(),
                json!({"start":"end","nodes":[{"id":"end","type":"end","next_script":"a"}]}),
            ),
        ]);
        let report = analyze_project(&stories, &json!({"entry":"a"}));
        assert_eq!(report["conditions"][0]["proof"], "unknown");
        assert_eq!(report["symbols"][0]["possibly_read_before_write"], true);
        assert_eq!(
            report["issues"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|v| v["code"] == "missing_ending")
                .count(),
            2
        );
    }
    #[test]
    fn tests_do_not_fake_runtime_actions() {
        let stories = BTreeMap::from([(
            "main".into(),
            json!({"start":"n","nodes":[{"id":"n","type":"reward","entries":[]},{"id":"end","type":"end"}]}),
        )]);
        assert_eq!(
            run_story_tests(&stories, &json!([{"name":"x","story":"main"}])).unwrap()[0]["status"],
            "unsupported"
        );
    }
    #[test]
    fn deterministic_choices_flags_and_assertions() {
        let stories = BTreeMap::from([(
            "main".into(),
            json!({"start":"n","nodes":[{"id":"n","type":"flag","flag":"x"},{"id":"c","type":"choice","options":[{"goto":"e"}]},{"id":"e","type":"end"}]}),
        )]);
        let result=run_story_tests(&stories,&json!([{"name":"walk","story":"main","actions":{"choices":[{"node":"c","option":0}]},"assert":{"reaches_node":"e","flags":{"x":true},"reaches_ending":true}}])).unwrap();
        assert_eq!(result[0]["status"], "pass");
    }
    #[test]
    fn misspelled_expectations_are_rejected_instead_of_reported_as_passed() {
        let stories = BTreeMap::from([(
            "main".into(),
            json!({"start":"e","nodes":[{"id":"e","type":"end"}]}),
        )]);
        let error = run_story_tests(
            &stories,
            &json!([{"name":"typo","story":"main","expect":{"reaches_node":["missing"]}}]),
        )
        .unwrap_err();
        assert!(error.to_string().contains("expect"));
        assert!(error.to_string().contains("assert"));
        assert!(run_story_tests(
            &stories,
            &json!([{"name":"typo","story":"main","assert":{"reaches_nodes":["missing"]}}])
        )
        .is_err());
    }
}
