//! The editor's local and cross-chapter preflight terminal rules.
use super::{nodes, text, PreflightIssue, Stories};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
type Graph = BTreeMap<String, BTreeSet<String>>;
fn terminal(node: &Value) -> bool {
    if crate::native_instructions::returns(node) {
        return true;
    }
    [
        "end",
        "goto_scene",
        "death",
        "combat",
        "battle",
        "battle_result",
        "stat_check",
        "affinity_check",
        "item_check",
        "talent_check",
        "flag_check",
        "activity",
        "quest_check",
        "persistent_check",
        "custom_flag_check",
    ]
    .contains(&text(node, "type"))
}
fn walk(graph: &Graph, roots: impl IntoIterator<Item = String>) -> BTreeSet<String> {
    let mut todo: Vec<_> = roots.into_iter().collect();
    let mut seen = BTreeSet::new();
    while let Some(n) = todo.pop() {
        if let Some(edges) = graph.get(&n) {
            if seen.insert(n) {
                todo.extend(edges.iter().cloned());
            }
        }
    }
    seen
}
fn reverse(graph: &Graph) -> Graph {
    let mut result: Graph = graph
        .keys()
        .map(|key| (key.clone(), BTreeSet::new()))
        .collect();
    for (from, targets) in graph {
        for to in targets {
            if let Some(edges) = result.get_mut(to) {
                edges.insert(from.clone());
            }
        }
    }
    result
}
pub(super) fn flow_issues(stories: &Stories, mod_id: &str) -> Vec<PreflightIssue> {
    let prefix = format!("MOD_{mod_id}_");
    let mut issues = Vec::new();
    let mut chapter_edges: Graph = stories
        .keys()
        .map(|s| (s.clone(), BTreeSet::new()))
        .collect();
    let mut edge_node = BTreeMap::new();
    let mut finals = BTreeSet::new();
    let mut uncertain = BTreeSet::new();
    for (sid, story) in stories {
        let known: BTreeSet<_> = nodes(story)
            .iter()
            .map(|n| text(n, "id").to_owned())
            .filter(|id| !id.is_empty())
            .collect();
        let graph: Graph = nodes(story)
            .iter()
            .enumerate()
            .filter(|(_, n)| !text(n, "id").is_empty())
            .map(|(i, n)| {
                (
                    text(n, "id").to_owned(),
                    crate::analysis::successors(story, i)
                        .into_iter()
                        .filter(|target| known.contains(target))
                        .collect(),
                )
            })
            .collect();
        // A new setter supersedes the previous target. Stop at terminal steps.
        let reversed = reverse(&graph);
        let mut loads = BTreeSet::new();
        if nodes(story).iter().any(|n| {
            matches!(
                crate::native_instructions::chapter_target(n),
                Some((_, false))
            )
        }) {
            let mut stack = Vec::new();
            let mut stops = BTreeSet::new();
            for n in nodes(story) {
                let id = text(n, "id");
                if crate::native_instructions::chapter_target(n).is_some() || terminal(n) {
                    stops.insert(id);
                } else if crate::native_instructions::loads_chapter(n) {
                    stack.push(id);
                }
            }
            while let Some(id) = stack.pop() {
                if loads.insert(id) && !stops.contains(id) {
                    stack.extend(reversed.get(id).into_iter().flatten().map(String::as_str));
                }
            }
        }
        let reached = walk(&graph, [text(story, "start").to_owned()]);
        if crate::vanilla_import::uses_duel_continuation(story) {
            if let Ok(Some(imported)) = crate::vanilla_import::parse(story) {
                let steps = nodes(story);
                let before_duel = walk(
                    &reversed,
                    steps
                        .iter()
                        .filter(|n| n["type"] == "combat")
                        .map(|n| text(n, "id").to_owned()),
                );
                for (node, origin) in steps.iter().zip(imported.associations(steps)) {
                    let nid = text(node, "id");
                    if !reached.contains(nid) || !before_duel.contains(nid) {
                        continue;
                    }
                    let original =
                        origin.filter(|o| crate::vanilla_import::Imported::unchanged(o, node));
                    if crate::vanilla_import::native_operations(node, original).is_some_and(|ops| {
                        crate::native_flow::duel_effect_keys(ops, true).is_none()
                    }) {
                        issues.push(PreflightIssue::new(
                            "warning",
                            "duel_untracked_write",
                            sid,
                            nid,
                            format!("story/{sid}.json 的步骤 {nid} 写入了决斗续接无法保存的全局变量或场景对象。经过此步骤再进入决斗会中断剧情，请将写入移到决斗之后，或用局部变量保存临时数据。"),
                        ));
                    }
                }
            }
        }
        let can_finish = walk(
            &reversed,
            nodes(story)
                .iter()
                .filter(|n| terminal(n))
                .map(|n| text(n, "id").to_owned()),
        );
        for node in nodes(story) {
            let nid = text(node, "id");
            if nid.is_empty() {
                continue;
            }
            if !reached.contains(nid) {
                issues.push(PreflightIssue::new(
                    "warning",
                    "unreachable_node",
                    sid,
                    nid,
                    "节点不可达",
                ));
            } else {
                if !terminal(node) && graph.get(nid).is_some_and(BTreeSet::is_empty) {
                    issues.push(PreflightIssue::new(
                        "warning",
                        "broken_flow",
                        sid,
                        nid,
                        "节点缺少后继",
                    ));
                }
                if !can_finish.contains(nid)
                    && walk(&graph, graph.get(nid).into_iter().flatten().cloned()).contains(nid)
                {
                    issues.push(PreflightIssue::new(
                        "error",
                        "no_exit_scc",
                        sid,
                        nid,
                        "循环没有可达出口",
                    ));
                }
                if node["type"] == "raw" {
                    uncertain.insert(sid.clone());
                }
                if let Some((target, immediate)) = crate::native_instructions::chapter_target(node)
                {
                    let owned = target.strip_prefix(&prefix);
                    if target.trim().is_empty() || owned.is_some_and(|id| !stories.contains_key(id))
                    {
                        issues.push(PreflightIssue::new(
                            "warning",
                            "unknown_script_target",
                            sid,
                            nid,
                            "脚本目标为空或作品章节不存在，请重新选择目标章节",
                        ));
                    } else if stories.contains_key(target) && owned.is_none() {
                        issues.push(PreflightIssue::new("warning","literal_story_target",sid,nid,
                            "这里使用的是原版脚本名。若要进入同名作品章节，请在跳转设置中选择作品章节"));
                    }
                    if !immediate
                        && !graph
                            .get(nid)
                            .into_iter()
                            .flatten()
                            .any(|id| loads.contains(id.as_str()))
                    {
                        issues.push(PreflightIssue::new(
                            "warning",
                            "script_not_loaded",
                            sid,
                            nid,
                            "仅设置了脚本名，后续未发现加载章节的 Init。要直接播放，请选择立即跳转",
                        ));
                    }
                    if immediate {
                        if let Some(to) = owned.filter(|to| stories.contains_key(*to)) {
                            chapter_edges.get_mut(sid).unwrap().insert(to.into());
                            edge_node.insert((sid.clone(), to.to_owned()), nid.to_owned());
                            continue;
                        }
                    }
                }
                if terminal(node) {
                    let next = text(node, "next_script");
                    if node["type"] == "end" && stories.contains_key(next) {
                        chapter_edges.get_mut(sid).unwrap().insert(next.into());
                        edge_node.insert((sid.clone(), next.to_owned()), nid.to_owned());
                    } else if !(node["type"] == "end" && !next.is_empty()) {
                        finals.insert(sid.clone());
                    }
                }
            }
            if node["type"] == "end"
                && !text(node, "next_script").is_empty()
                && !stories.contains_key(text(node, "next_script"))
            {
                issues.push(PreflightIssue::new(
                    "error",
                    "invalid_cross_story_goto",
                    sid,
                    nid,
                    format!("下一章节不存在: {}", text(node, "next_script")),
                ));
            }
        }
    }
    let can_finish = walk(&reverse(&chapter_edges), finals);
    let reach_by_story: BTreeMap<_, _> = chapter_edges
        .iter()
        .map(|(sid, next)| (sid.clone(), walk(&chapter_edges, next.iter().cloned())))
        .collect();
    for (sid, reached) in &reach_by_story {
        if can_finish.contains(sid) || !reached.contains(sid) {
            continue;
        }
        let component: BTreeSet<_> = reached
            .iter()
            .filter(|other| {
                reach_by_story
                    .get(*other)
                    .is_some_and(|set| set.contains(sid))
            })
            .cloned()
            .collect();
        if !component.is_disjoint(&uncertain) {
            continue;
        }
        let nid = chapter_edges[sid]
            .iter()
            .find(|target| component.contains(*target))
            .and_then(|target| edge_node.get(&(sid.clone(), target.clone())))
            .map(String::as_str)
            .unwrap_or("");
        issues.push(PreflightIssue::new(
            "error",
            "no_exit_scc",
            sid,
            nid,
            "跨章节循环没有可达出口",
        ));
    }
    issues
}

#[cfg(test)]
mod jump_tests {
    use super::*;
    use crate::native_instructions::chapter_operations;
    use serde_json::json;
    #[test]
    fn chapter_jump_checks_targets_and_reachable_loads() {
        let mut stories = Stories::from([(
            "main".into(),
            json!({"start":"set","nodes":[{"id":"set","type":"native_action","operations":chapter_operations("main",false)},{"id":"exit","type":"end"}]}),
        )]);
        let codes = |s: &Stories| {
            flow_issues(s, "demo")
                .into_iter()
                .map(|i| i.code)
                .collect::<Vec<_>>()
        };
        assert!(codes(&stories).iter().any(|s| s == "literal_story_target"));
        assert!(codes(&stories).iter().any(|s| s == "script_not_loaded"));
        let set = &mut stories.get_mut("main").unwrap()["nodes"][0];
        set["operations"] = chapter_operations("MOD_demo_main", true);
        assert!(codes(&stories).iter().any(|s| s == "no_exit_scc"));
        stories.get_mut("main").unwrap()["nodes"][0]["operations"] =
            chapter_operations("MOD_demo_missing", false);
        assert!(codes(&stories).iter().any(|s| s == "unknown_script_target"));
        stories.get_mut("main").unwrap()["nodes"][1] = json!({"id":"exit","type":"native_action","operations":[{"kind":"call","expression":crate::native_instructions::call_template("luamanager.Init").unwrap()}]});
        assert!(!codes(&stories).iter().any(|s| s == "script_not_loaded"));
    }
}
