//! Reuse stage prefixes without retaining a full stage for every story node.
use super::{effects, initial_state, text, Simulation};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, VecDeque};

const CHECKPOINT_STRIDE: usize = 64;
// Keep an entry for each stride of a long chapter as well as recent clicks.
// A large stage still consumes the same shared byte budget as before.
const RECENT_TARGETS: usize = 12;
const MAX_CHECKPOINTS: usize = 256;
const MAX_CHECKPOINT_BYTES: usize = 4 * 1024 * 1024;

#[derive(Default)]
struct Routes {
    has_nodes: bool,
    nodes: HashMap<String, usize>,
    previous: HashMap<String, Previous>,
    forks: BTreeMap<usize, Vec<String>>,
    incoming: Vec<Vec<usize>>,
}
struct Previous {
    node: Option<String>,
    depth: usize,
}
impl Routes {
    fn new(story: &Value, choices: &mut BTreeMap<String, String>) -> Self {
        let Some(nodes) = story["nodes"].as_array() else {
            return Self::default();
        };
        let mut result = Self {
            has_nodes: true,
            nodes: HashMap::with_capacity(nodes.len()),
            previous: HashMap::with_capacity(nodes.len()),
            ..Self::default()
        };
        let mut links: HashMap<&str, Vec<String>> = HashMap::with_capacity(nodes.len());
        for (index, node) in nodes.iter().enumerate() {
            if let Some(id) = node["id"].as_str() {
                // The existing simulator applies the first duplicate ID, while
                // route discovery includes links from every occurrence.
                result.nodes.entry(id.to_owned()).or_insert(index);
            }
            let targets = lom_core::analysis::successors(story, index);
            match links.entry(text(node, "id")) {
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(targets);
                }
                std::collections::hash_map::Entry::Occupied(mut e) => e.get_mut().extend(targets),
            }
        }
        result.incoming.resize_with(nodes.len(), Vec::new);
        for (id, targets) in &links {
            let Some(&index) = result.nodes.get(*id) else {
                continue;
            };
            let mut valid = Vec::new();
            for target in targets {
                if let Some(&next) = result.nodes.get(target) {
                    result.incoming[next].push(index);
                    if targets.len() > 1 {
                        valid.push(target.clone());
                    }
                }
            }
            if valid.len() > 1 {
                result.forks.insert(index, valid);
            }
        }
        choices.retain(|id, to| {
            result
                .nodes
                .get(id)
                .and_then(|i| result.forks.get(i))
                .is_some_and(|targets| targets.contains(to))
        });
        let Some(start) = story["start"]
            .as_str()
            .or_else(|| nodes.first()?.get("id")?.as_str())
        else {
            return result;
        };

        // Finish every path that respects the selected exits before trying
        // alternatives. Keep unselected arms reachable for direct editing.
        // Each vertex gets one parent, even when a choice loops back.
        let mut queue = VecDeque::from([(start, None, 1usize)]);
        let mut deferred = VecDeque::new();
        loop {
            while let Some((id, parent, depth)) = queue.pop_front() {
                if result.previous.contains_key(id) {
                    continue;
                }
                result.previous.insert(
                    id.to_owned(),
                    Previous {
                        node: parent.map(str::to_owned),
                        depth,
                    },
                );
                for next in links.get(id).into_iter().flatten() {
                    let edge = (next.as_str(), Some(id), depth + 1);
                    if choices.get(id).is_some_and(|chosen| chosen != next) {
                        deferred.push_back(edge);
                    } else {
                        queue.push_back(edge);
                    }
                }
            }
            if deferred.is_empty() {
                break;
            }
            std::mem::swap(&mut queue, &mut deferred);
        }
        result
            .forks
            .retain(|i, _| result.previous.contains_key(text(&nodes[*i], "id")));
        choices.retain(|id, _| result.previous.contains_key(id));
        result
    }

    fn path(&self, target: &str) -> Option<Vec<String>> {
        self.previous.get(target)?;
        let mut path = vec![target.to_owned()];
        let mut current = target;
        while let Some(previous) = self
            .previous
            .get(current)
            .and_then(|route| route.node.as_ref())
        {
            path.push(previous.clone());
            current = previous;
        }
        path.reverse();
        Some(path)
    }
}

#[derive(Clone)]
struct Stage {
    value: Value,
    effects: effects::Simulation,
    // Offline state exposes uncaptured effects. Rendering additionally needs
    // library-aware restart/end decisions, so keep that timeline separately.
    rendered_effects: Option<effects::Simulation>,
}
impl Stage {
    fn new(story: &Value, library: Option<&effects::Library>, has_effects: bool) -> Self {
        Self {
            value: initial_state(story),
            effects: effects::Simulation::default(),
            rendered_effects: (has_effects && library.is_some()).then(effects::Simulation::default),
        }
    }

    fn apply(
        &mut self,
        node: &Value,
        id: &str,
        managed: bool,
        has_effects: bool,
        library: Option<&effects::Library>,
    ) {
        super::apply(&mut self.value, node);
        if has_effects {
            self.effects.apply_node(node, id, managed, None);
            if let Some(effects) = &mut self.rendered_effects {
                effects.apply_node(node, id, managed, library);
            }
        }
    }

    fn advance_after(
        &mut self,
        node: &Value,
        has_effects: bool,
        library: Option<&effects::Library>,
    ) {
        if has_effects {
            self.effects.advance_after(node, None);
            if let Some(effects) = &mut self.rendered_effects {
                effects.advance_after(node, library);
            }
        }
    }

    fn retained_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + value_bytes(&self.value)
            + self.effects.retained_bytes()
            + self
                .rendered_effects
                .as_ref()
                .map_or(0, effects::Simulation::retained_bytes)
    }
}

struct Checkpoint {
    touched: u64,
    depth: usize,
    stage: Stage,
    bytes: usize,
}

fn effect_mode(node: &Value) -> (bool, bool) {
    let actions = lom_core::parallel::actions(node);
    (
        actions.iter().any(|a| a["type"] == "effect"),
        actions.iter().any(effects::manages_effects),
    )
}

#[derive(Default)]
pub(crate) struct Cache {
    story: Option<Value>,
    revision: Option<u64>,
    routes: Routes,
    choices: BTreeMap<String, String>,
    chapter: String,
    has_effects: bool,
    managed_effects: bool,
    checkpoints: HashMap<String, Checkpoint>,
    tick: u64,
    checkpoint_bytes: usize,
    #[cfg(test)]
    last_applied_nodes: usize,
}
pub(crate) struct Fork {
    pub index: usize,
    pub active: Option<usize>,
    pub exits: Vec<usize>,
}

impl Cache {
    pub(crate) fn choices(&self) -> &BTreeMap<String, String> {
        &self.choices
    }

    pub(crate) fn playback_exit(&self, from: &str) -> Option<&str> {
        let next = self.choices.get(from)?;
        // Replaying a selected loop indefinitely would hide the exit prompt.
        (self.routes.previous.get(next)?.node.as_deref() == Some(from)).then_some(next)
    }

    pub(crate) fn has_forks(&self) -> bool {
        !self.routes.forks.is_empty()
    }

    fn distances_to(&self, last: usize) -> Vec<usize> {
        let mut distance = vec![usize::MAX; self.routes.incoming.len()];
        let mut queue = VecDeque::from([last]);
        distance[last] = 0;
        while let Some(i) = queue.pop_front() {
            for &parent in &self.routes.incoming[i] {
                if distance[parent] == usize::MAX {
                    distance[parent] = distance[i] + 1;
                    queue.push_back(parent);
                }
            }
        }
        distance
    }

    pub(crate) fn is_merge(&self, index: usize) -> bool {
        self.routes
            .incoming
            .get(index)
            .is_some_and(|sources| sources.len() > 1)
    }

    // Include nested forks skipped by the shortest path. Sort by proximity
    // to the current step, independently of which arm is being previewed.
    pub(crate) fn forks_to(&self, target: &str) -> Vec<Fork> {
        let Some(path) = self.routes.path(target) else {
            return Vec::new();
        };
        let Some(&last) = self.routes.nodes.get(target) else {
            return Vec::new();
        };
        let distance = self.distances_to(last);
        let mut active = vec![None; distance.len()];
        for pair in path.windows(2) {
            if let Some(&i) = self.routes.nodes.get(&pair[0]) {
                active[i] = self.routes.nodes.get(&pair[1]).copied();
            }
        }
        let mut result = Vec::new();
        for (&index, exits) in &self.routes.forks {
            if distance[index] == usize::MAX {
                continue;
            }
            let options: Vec<_> = exits
                .iter()
                .filter_map(|to| self.routes.nodes.get(to).copied())
                .filter(|&to| index == last || distance[to] != usize::MAX)
                .collect();
            if options.len() > 1 {
                result.push(Fork {
                    index,
                    active: active[index],
                    exits: options,
                });
            }
        }
        result.sort_by_key(|fork| (distance[fork.index], std::cmp::Reverse(fork.index)));
        result
    }

    pub(super) fn path(&self, target: &str) -> Option<Vec<String>> {
        self.routes.path(target)
    }

    pub(super) fn choose(&mut self, story: &Value, from: &str, to: Option<&str>) -> bool {
        if let Some(to) = to {
            let Some(exits) = self
                .routes
                .nodes
                .get(from)
                .and_then(|i| self.routes.forks.get(i))
            else {
                return false;
            };
            if !exits.iter().any(|id| id == to) {
                return false;
            }
            // A longer scene in an inner arm must not make an outer shortcut
            // win. Pin just the upstream forks needed to reach this decision.
            let Some(path) = self.routes.path(from) else {
                return false;
            };
            let distance = self.distances_to(self.routes.nodes[from]);
            for pair in path.windows(2) {
                let Some(&i) = self.routes.nodes.get(&pair[0]) else {
                    continue;
                };
                if let Some(exits) = self.routes.forks.get(&i) {
                    if exits
                        .iter()
                        .any(|id| distance[self.routes.nodes[id]] == usize::MAX)
                        || self.choices.get(&pair[0]).is_some_and(|id| id != &pair[1])
                    {
                        self.choices.insert(pair[0].clone(), pair[1].clone());
                    }
                }
            }
            self.choices.insert(from.into(), to.into());
        } else if from.is_empty() {
            self.choices.clear();
        } else {
            self.choices.remove(from);
        }
        self.routes = Routes::new(story, &mut self.choices);
        self.checkpoints.clear();
        self.checkpoint_bytes = 0;
        true
    }

    // Keep an explicit branch choice through later merges. For a linear link,
    // override only the incoming edge and never install a parent pointer cycle.
    pub(super) fn prefer_incoming(&mut self, story: &Value, from: &str, to: &str) -> bool {
        if self
            .routes
            .nodes
            .get(from)
            .and_then(|i| self.routes.forks.get(i))
            .is_some()
        {
            return !self.choices.get(from).is_some_and(|id| id == to)
                && self.choose(story, from, Some(to));
        }
        if self
            .routes
            .previous
            .get(to)
            .is_none_or(|e| e.node.as_deref() == Some(from))
        {
            return false;
        }
        let Some(path) = self.routes.path(from) else {
            return false;
        };
        if path.iter().any(|id| id == to) {
            return false;
        }
        let Some(&index) = self.routes.nodes.get(from) else {
            return false;
        };
        if !lom_core::analysis::successors(story, index)
            .iter()
            .any(|id| id == to)
        {
            return false;
        }
        let Some(edge) = self.routes.previous.get_mut(to) else {
            return false;
        };
        edge.node = Some(from.into());
        edge.depth = path.len() + 1;
        let mut dependents = BTreeMap::<String, Vec<String>>::new();
        for (id, edge) in &self.routes.previous {
            if let Some(parent) = &edge.node {
                dependents
                    .entry(parent.clone())
                    .or_default()
                    .push(id.clone());
            }
        }
        let mut todo = vec![(to.to_owned(), path.len() + 1)];
        while let Some((id, depth)) = todo.pop() {
            for child in dependents.remove(&id).into_iter().flatten() {
                if let Some(e) = self.routes.previous.get_mut(&child) {
                    e.depth = depth + 1;
                }
                todo.push((child, depth + 1));
            }
        }
        self.checkpoints.clear();
        self.checkpoint_bytes = 0;
        true
    }

    pub(crate) fn node_index(&self, id: &str) -> Option<usize> {
        self.routes.nodes.get(id).copied()
    }

    /// Keep the same first-duplicate and unreachable-step rules as the stage.
    /// Follow the chosen parents without allocating an owned ID for every step.
    pub(crate) fn node_path(&self, target: &str) -> Vec<Option<usize>> {
        let mut cursor = target;
        let mut path = Vec::new();
        loop {
            path.push(self.node_index(cursor));
            let Some(parent) = self
                .routes
                .previous
                .get(cursor)
                .and_then(|p| p.node.as_deref())
            else {
                break;
            };
            cursor = parent;
        }
        path.reverse();
        path
    }

    pub(super) fn update_line(&mut self, index: usize, node: &Value, revision: u64) -> bool {
        if self.revision != Some(revision) {
            return false;
        }
        let Some(story) = &mut self.story else {
            return false;
        };
        let Some(previous) = story["nodes"].get_mut(index) else {
            return false;
        };
        if previous["id"] != node["id"] {
            return false;
        }
        *previous = node.clone();
        if let Some(route) = self.routes.previous.get(text(node, "id")) {
            self.discard_from(route.depth);
        }
        self.revision = Some(revision.wrapping_add(1));
        true
    }

    pub(super) fn synchronize(&mut self, story: &Value, revision: Option<u64>) -> bool {
        self.synchronize_source(story, revision, true)
    }

    /// A screening player owns an immutable chapter and resets its cache when
    /// restarting. It never needs a second copy for detecting partial edits.
    pub(super) fn synchronize_playback(&mut self, story: &Value, revision: u64) -> bool {
        self.synchronize_source(story, Some(revision), false)
    }

    fn synchronize_source(&mut self, story: &Value, revision: Option<u64>, editable: bool) -> bool {
        if revision.is_some() && revision == self.revision {
            return false;
        }
        // This pass compares the story and discovers the changed nodes at
        // once. Only a change to an action's effect mode needs a global rescan.
        if let Some((depth, changed)) = self.unchanged_prefix_depth(story) {
            self.revision = revision;
            if changed.is_empty() {
                return false;
            }
            self.discard_from(depth);
            let nodes = self.story.as_mut().unwrap()["nodes"]
                .as_array_mut()
                .unwrap();
            for index in changed {
                nodes[index] = story["nodes"][index].clone();
            }
            return true;
        }
        if self
            .story
            .as_ref()
            .is_some_and(|cached| crate::json::same(cached, story))
        {
            self.revision = revision;
            return false;
        }
        let has_effects =
            lom_core::parallel::story_actions(story).any(|(_, node)| node["type"] == "effect");
        let managed_effects = effects::managed(story);
        // A tracked import already has a document revision. Its checkpoints
        // rebuild on changes, so copying all the immutable source AST here
        // buys nothing and delays every edit on a large original chapter.
        let remember_story =
            editable && (revision.is_none() || story.get("vanilla_import").is_none());
        let chapter = text(story, "id").to_owned();
        let mut choices = if chapter == self.chapter {
            std::mem::take(&mut self.choices)
        } else {
            BTreeMap::new()
        };
        *self = Self {
            story: remember_story.then(|| story.clone()),
            revision,
            routes: Routes::new(story, &mut choices),
            choices,
            chapter,
            has_effects,
            managed_effects,
            ..Self::default()
        };
        true
    }

    fn unchanged_prefix_depth(&self, story: &Value) -> Option<(usize, Vec<usize>)> {
        let cached = self.story.as_ref()?;
        // Imported resume links may depend on other, unchanged nodes too.
        if story.get("vanilla_import").is_some() {
            return None;
        }
        let (old_fields, fields) = (cached.as_object()?, story.as_object()?);
        if old_fields.len() != fields.len()
            || old_fields.iter().any(|(key, value)| {
                key != "nodes"
                    && fields
                        .get(key)
                        .is_none_or(|current| !crate::json::same(value, current))
            })
        {
            return None;
        }
        let (old_nodes, nodes) = (cached["nodes"].as_array()?, story["nodes"].as_array()?);
        if old_nodes.len() != nodes.len() {
            return None;
        }
        let mut depth = usize::MAX;
        let mut changed = Vec::new();
        for (index, (old, node)) in old_nodes.iter().zip(nodes).enumerate() {
            if crate::json::same(old, node) {
                continue;
            }
            if old["id"] != node["id"]
                || effect_mode(old) != effect_mode(node)
                || lom_core::analysis::successors(cached, index)
                    != lom_core::analysis::successors(story, index)
            {
                return None;
            }
            if let Some(previous) = self.routes.previous.get(text(node, "id")) {
                depth = depth.min(previous.depth);
            }
            changed.push(index);
        }
        Some((depth, changed))
    }

    fn discard_from(&mut self, depth: usize) {
        self.checkpoints.retain(|_, point| {
            if point.depth < depth {
                return true;
            }
            self.checkpoint_bytes -= point.bytes;
            false
        });
    }

    fn remember(&mut self, node: &str, depth: usize, stage: &Stage) {
        let bytes =
            std::mem::size_of::<(String, Checkpoint)>() + node.len() + stage.retained_bytes();
        if bytes > MAX_CHECKPOINT_BYTES {
            return;
        }
        if let Some(previous) = self.checkpoints.remove(node) {
            self.checkpoint_bytes -= previous.bytes;
        }
        let capacity =
            (RECENT_TARGETS + self.routes.nodes.len() / CHECKPOINT_STRIDE).min(MAX_CHECKPOINTS);
        while self.checkpoints.len() >= capacity
            || self.checkpoint_bytes + bytes > MAX_CHECKPOINT_BYTES
        {
            // A run of adjacent clicks should not evict every earlier stride.
            // New strides can replace old ones in chapters larger than the cap.
            let click = !depth.is_multiple_of(CHECKPOINT_STRIDE);
            let oldest = self
                .checkpoints
                .iter()
                .min_by_key(|(_, point)| {
                    (
                        click && point.depth.is_multiple_of(CHECKPOINT_STRIDE),
                        point.touched,
                    )
                })
                .unwrap()
                .0
                .clone();
            self.checkpoint_bytes -= self.checkpoints.remove(&oldest).unwrap().bytes;
        }
        self.tick = self.tick.wrapping_add(1);
        self.checkpoints.insert(
            node.to_owned(),
            Checkpoint {
                touched: self.tick,
                depth,
                stage: stage.clone(),
                bytes,
            },
        );
        self.checkpoint_bytes += bytes;
    }

    pub(super) fn simulate(
        &mut self,
        story: &Value,
        target: &str,
        library: Option<&effects::Library>,
    ) -> Simulation {
        #[cfg(test)]
        {
            self.last_applied_nodes = 0;
        }
        if !self.routes.has_nodes {
            let stage = Stage::new(story, library, self.has_effects);
            return Simulation {
                target: target.to_owned(),
                before: stage.value.clone(),
                after: stage.value,
                has_effects: self.has_effects,
                effects: effects::Simulation::default(),
            };
        }
        let route = self.routes.previous.get(target);
        let reached = route.is_some();
        let steps = route.map_or(1, |route| route.depth);
        let mut walk = Vec::new();
        let mut closest = None;
        if reached {
            // Only prefixes preceding the target are usable: state_before must
            // still contain the old dialog, actors and effects at that boundary.
            let mut current = target;
            while let Some(previous) = self
                .routes
                .previous
                .get(current)
                .and_then(|route| route.node.as_ref())
            {
                if let Some(point) = self.checkpoints.get_mut(previous) {
                    self.tick = self.tick.wrapping_add(1);
                    point.touched = self.tick;
                    closest = Some((point.stage.clone(), point.depth));
                    break;
                }
                // Store only the first matching node index. Avoid allocating
                // and re-hashing every parent ID on a long uncached jump.
                walk.push(self.routes.nodes.get(previous).copied());
                current = previous;
            }
        }
        let (mut stage, completed) =
            closest.unwrap_or_else(|| (Stage::new(story, library, self.has_effects), 0));
        let nodes = story["nodes"].as_array().unwrap();
        for (index, location) in walk.into_iter().rev().enumerate() {
            if let Some(location) = location {
                let node = &nodes[location];
                let id = text(node, "id");
                stage.apply(node, id, self.managed_effects, self.has_effects, library);
                stage.advance_after(node, self.has_effects, library);
                #[cfg(test)]
                {
                    self.last_applied_nodes += 1;
                }
                let depth = completed + index + 1;
                if depth.is_multiple_of(CHECKPOINT_STRIDE) {
                    self.remember(id, depth, &stage);
                }
            }
        }
        let mut before = stage.value.clone();
        before["effects"] = stage.effects.sample(0.0, None);
        let node = self.routes.nodes.get(target).map(|index| &nodes[*index]);
        if let Some(node) = node {
            stage.apply(
                node,
                target,
                self.managed_effects,
                self.has_effects,
                library,
            );
            #[cfg(test)]
            {
                self.last_applied_nodes += 1;
            }
        }
        let effects = stage
            .rendered_effects
            .as_ref()
            .unwrap_or(&stage.effects)
            .clone();
        let after_effects = stage.effects.sample(0.0, None);
        if reached {
            if let Some(node) = node {
                stage.advance_after(node, self.has_effects, library);
            }
            self.remember(target, steps, &stage);
        }
        let mut after = stage.value;
        for state in [&mut before, &mut after] {
            state["reached"] = reached.into();
            state["steps"] = steps.into();
        }
        after["effects"] = after_effects;
        Simulation {
            target: target.to_owned(),
            before,
            after,
            has_effects: self.has_effects,
            effects,
        }
    }
}

// Conservative accounting of cloned JSON payloads. The checkpoint count is
// separately capped, so allocator/map overhead cannot grow with node count.
pub(super) fn value_bytes(value: &Value) -> usize {
    std::mem::size_of::<Value>()
        + match value {
            Value::String(value) => value.len(),
            Value::Array(values) => values.iter().map(value_bytes).sum(),
            Value::Object(values) => values
                .iter()
                .map(|(key, value)| {
                    key.len() + 8 * std::mem::size_of::<usize>() + value_bytes(value)
                })
                .sum(),
            _ => 0,
        }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn assert_states(cache: &mut Cache, story: &Value, target: &str) {
        let actual = cache.simulate(story, target, None);
        assert_eq!(
            actual.before,
            super::super::simulate_until(story, target, false)
        );
        assert_eq!(actual.after, super::super::simulate(story, target));
    }

    #[test]
    fn screening_uses_the_same_states_without_an_edit_snapshot() {
        let story = json!({"start":"a","nodes":[
            {"id":"a","type":"say","character":"player","text":"还没来。"},
            {"id":"b","type":"music","name":"theme"},
            {"id":"c","type":"say","character":"player","text":"到了！"}]});
        let mut cache = Cache::default();
        assert!(cache.synchronize_playback(&story, 1));
        assert!(!cache.synchronize(&story, Some(1)));
        assert_eq!(cache.node_path("c"), [Some(0), Some(1), Some(2)]);
        assert!(cache.story.is_none());
        assert_states(&mut cache, &story, "c");
        assert_states(&mut cache, &story, "b");
    }

    #[test]
    fn adjacent_targets_apply_only_new_nodes_and_checkpoints_remain_bounded() {
        let mut nodes = vec![json!({"id":"n0","type":"show","character":"player"})];
        nodes.extend((1..1800).map(|index| {
            json!({"id":format!("n{index}"),"type":"offset","character":"player","x":index})
        }));
        let story = json!({"start":"n0","nodes":nodes});
        let mut cache = Cache::default();
        assert!(cache.synchronize(&story, None));
        assert_states(&mut cache, &story, "n1500");
        assert_eq!(cache.last_applied_nodes, 1501);
        assert_states(&mut cache, &story, "n1501");
        assert_eq!(cache.last_applied_nodes, 1);
        assert_states(&mut cache, &story, "n1502");
        assert_eq!(cache.last_applied_nodes, 1);
        for target in ["n80", "n81", "n1700", "n1701", "n0"] {
            assert_states(&mut cache, &story, target);
            if target == "n80" {
                assert!(cache.last_applied_nodes <= CHECKPOINT_STRIDE);
            }
            assert!(cache.checkpoints.len() <= MAX_CHECKPOINTS);
            assert!(cache.checkpoint_bytes <= MAX_CHECKPOINT_BYTES);
        }
    }

    #[test]
    fn distant_jumps_keep_stride_boundaries_after_clicks_and_discard_edited_suffixes() {
        let nodes = (0..2048).map(|i| json!({
            "id":format!("s{i}"), "type":"say", "mode":"narrative", "text":format!("第{i}句")
        })).collect::<Vec<_>>();
        let mut story = json!({"start":"s0","nodes":nodes});
        let mut cache = Cache::default();
        assert!(cache.synchronize(&story, Some(1)));
        cache.simulate(&story, "s2047", None);
        for i in 0..48 {
            let name = format!("s{}", (i * 373 + 83) % 2048);
            cache.simulate(&story, &name, None);
            assert!(cache.last_applied_nodes <= CHECKPOINT_STRIDE, "{name}");
            assert_eq!(
                cache.checkpoint_bytes,
                cache.checkpoints.values().map(|c| c.bytes).sum::<usize>()
            );
            assert!(cache.checkpoint_bytes <= MAX_CHECKPOINT_BYTES);
            assert!(cache.checkpoints.len() <= 2048 / CHECKPOINT_STRIDE + RECENT_TARGETS);
        }
        // A checkpoint *at* the target must not be used as the pre-step stage.
        assert_states(&mut cache, &story, "s127");
        story["nodes"][127]["text"] = json!("边界句已修改");
        story["nodes"][1950]["text"] = json!("第二处修改");
        assert!(cache.synchronize(&story, Some(2)));
        assert!(cache.checkpoints.values().all(|point| point.depth < 128));
        assert_states(&mut cache, &story, "s128");
        assert_states(&mut cache, &story, "s1951");
        assert_eq!(
            cache.checkpoint_bytes,
            cache.checkpoints.values().map(|c| c.bytes).sum::<usize>()
        );
    }

    #[test]
    fn parallel_effect_mode_changes_refresh_even_earlier_stages() {
        let mut story = json!({"start":"a","nodes":[
            {"id":"a","type":"say","text":"前文"},
            {"id":"b","type":"parallel","actions":[{"type":"wait","seconds":0.2}]},
            {"id":"c","type":"end"}
        ]});
        let mut cache = Cache::default();
        cache.synchronize(&story, Some(1));
        for (i, action) in [
            json!({"type":"effect","name":"Rain_001"}),
            json!({"type":"effect","name":"Rain_001","tag":"rain","start_delay":0.25}),
            json!({"type":"render_priority"}),
            json!({"type":"wait","seconds":0.2}),
        ]
        .into_iter()
        .enumerate()
        {
            assert_states(&mut cache, &story, "a");
            story["nodes"][1]["actions"][0] = action;
            assert!(cache.synchronize(&story, Some(2 + i as u64)));
            assert!(cache.checkpoints.is_empty());
            assert_eq!(cache.checkpoint_bytes, 0);
            assert_eq!(cache.managed_effects, effects::managed(&story));
            assert_states(&mut cache, &story, "c");
        }
    }

    #[test]
    fn branch_loop_parallel_unreachable_and_missing_targets_match_full_replay() {
        let story = json!({"start":"start","mood":true,"nodes":[
            {"id":"start","type":"choice","options":[{"goto":"left"},{"goto":"right"}]},
            {"id":"left","type":"parallel","goto":"join","actions":[
                {"type":"show","character":"left","position":"L1"},
                {"type":"effect","name":"Rain_001","tag":"weather","stop_after":0.2,"wait_after":0.1},
                {"type":"camera","name":"Gray","active":true}]},
            {"id":"right","type":"show","character":"right","goto":"join"},
            {"id":"join","type":"choice","options":[{"goto":"loop"},{"goto":"done"}]},
            {"id":"loop","type":"hide","character":"left","goto":"join"},
            {"id":"done","type":"end"},
            {"id":"isolated","type":"parallel","actions":[
                {"type":"show","character":"isolated"},
                {"type":"effect","name":"Glow_001","c":0}]}
        ]});
        let mut cache = Cache::default();
        cache.synchronize(&story, None);
        for target in [
            "left", "join", "right", "done", "loop", "isolated", "missing", "join",
        ] {
            assert_states(&mut cache, &story, target);
        }
        let join = cache.simulate(&story, "join", None);
        assert!(join.before["actors"].get("left").is_some());
        assert!(join.before["actors"].get("right").is_none());
        assert_eq!(join.after["steps"], 3);
    }

    #[test]
    fn duplicate_ids_and_missing_start_nodes_preserve_existing_route_rules() {
        for story in [
            json!({"start":"same","nodes":[
                {"id":"same","type":"show","character":"first","goto":"a"},
                {"id":"same","type":"show","character":"second","goto":"b"},
                {"id":"a","type":"end"},{"id":"b","type":"end"}]}),
            json!({"start":"missing","nodes":[{"id":"a","type":"show","character":"first"}]}),
            json!({"start":"missing","nodes":[]}),
            json!({"nodes":[]}),
            json!({"mood":true}),
        ] {
            let mut cache = Cache::default();
            cache.synchronize(&story, None);
            for target in ["a", "same", "b", "missing"] {
                assert_eq!(
                    cache.routes.path(target),
                    super::super::route(&story, target)
                );
                assert_states(&mut cache, &story, target);
            }
        }
    }

    #[test]
    fn revisions_preserve_unchanged_checkpoints_and_edits_or_undo_invalidate_them() {
        let original = json!({"start":"a","nodes":[
            {"id":"a","type":"show","character":"player","position":"L1"},
            {"id":"b","type":"say","text":"before"} ]});
        let mut cache = Cache::default();
        assert!(cache.synchronize(&original, Some(1)));
        assert_states(&mut cache, &original, "a");
        assert!(!cache.synchronize(&original.clone(), Some(1)));
        assert!(!cache.synchronize(&original, Some(2)));
        assert_eq!(cache.checkpoints.len(), 1);
        let mut edited = original.clone();
        edited["nodes"][0]["position"] = json!("R1");
        assert!(cache.synchronize(&edited, Some(3)));
        assert!(cache.checkpoints.is_empty());
        assert_states(&mut cache, &edited, "b");
        assert!(cache.synchronize(&original, Some(4)));
        assert_states(&mut cache, &original, "b");
        edited["nodes"][0]["goto"] = json!("missing");
        assert!(cache.synchronize(&edited, None));
        assert_states(&mut cache, &edited, "b");
    }

    #[test]
    fn typing_and_parallel_edits_keep_the_unchanged_large_chapter_prefix() {
        let mut nodes = vec![json!({"id":"n0","type":"show","character":"player"})];
        nodes.extend(
            (1..999).map(|index| json!({"id":format!("n{index}"),"type":"say","text":"原对白"})),
        );
        nodes.push(json!({"id":"target","type":"say","text":"末句"}));
        let original = json!({"start":"n0","nodes":nodes});
        let mut story = original.clone();
        let mut cache = Cache::default();
        cache.synchronize(&story, Some(1));
        assert_states(&mut cache, &story, "target");
        assert_eq!(cache.last_applied_nodes, 1000);

        for revision in 2..6 {
            story["nodes"][999]["text"] = json!(format!("连续输入 {revision}"));
            assert!(cache.synchronize(&story, Some(revision)));
            assert_states(&mut cache, &story, "target");
            assert!(cache.last_applied_nodes <= CHECKPOINT_STRIDE);
        }
        story["nodes"][999] = json!({"id":"target","type":"parallel","actions":[
            {"type":"offset","character":"player","x":40,"duration":0.5},
            {"type":"wait","seconds":1}
        ]});
        cache.synchronize(&story, Some(6));
        assert_states(&mut cache, &story, "target");
        assert!(cache.last_applied_nodes <= CHECKPOINT_STRIDE);
        story["nodes"][999]["actions"][0]["x"] = json!(60);
        cache.synchronize(&story, Some(7));
        assert_states(&mut cache, &story, "target");
        assert!(cache.last_applied_nodes <= CHECKPOINT_STRIDE);

        // Undo an earlier stage change as well as the text/action edits.
        story["nodes"][0]["position"] = json!("R1");
        cache.synchronize(&story, Some(8));
        assert!(cache.checkpoints.is_empty());
        assert_states(&mut cache, &story, "target");
        cache.synchronize(&original, Some(9));
        assert_states(&mut cache, &original, "target");
        assert!(cache.checkpoints.len() <= MAX_CHECKPOINTS);
        assert!(cache.checkpoint_bytes <= MAX_CHECKPOINT_BYTES);
    }

    #[test]
    fn editing_routes_initial_state_or_global_effect_mode_discards_prefixes() {
        let original = json!({"start":"show","nodes":[
            {"id":"show","type":"show","character":"player"},
            {"id":"line","type":"say","text":"正文"},
            {"id":"end","type":"end"}
        ]});
        for edited in [
            {
                let mut s = original.clone();
                s["nodes"][0]["goto"] = json!("end");
                s
            },
            {
                let mut s = original.clone();
                s["mood"] = json!(true);
                s
            },
            {
                let mut s = original.clone();
                s["nodes"][1] = json!({"id":"line","type":"effect","name":"Rain_001","tag":"rain","start_delay":0.5});
                s
            },
        ] {
            let mut cache = Cache::default();
            cache.synchronize(&original, Some(1));
            assert_states(&mut cache, &original, "end");
            cache.synchronize(&edited, Some(2));
            assert!(cache.checkpoints.is_empty());
            assert_states(&mut cache, &edited, "end");
        }
    }

    #[test]
    fn cached_prefixes_keep_delayed_effect_time_and_temporary_narrative_dimming() {
        let story = json!({"start":"enter","nodes":[
            {"id":"enter","type":"parallel","actions":[
                {"type":"show","character":"a"}, {"type":"show","character":"b"}]},
            {"id":"group","type":"parallel","actions":[
                {"type":"effect","name":"Rain_001","c":0,"start_delay":0.5},
                {"type":"wait","seconds":1.0}]},
            {"id":"focus","type":"say","mode":"narrative","highlight_characters":["a"],"text":"旁白"},
            {"id":"wait","type":"wait","seconds":0.5},
            {"id":"line","type":"say","character":"b","text":"对话"}
        ]});
        let mut cache = Cache::default();
        cache.synchronize(&story, Some(1));
        for target in ["group", "focus", "wait", "line", "focus", "wait"] {
            assert_states(&mut cache, &story, target);
        }
        let waited = cache.simulate(&story, "wait", None);
        assert_eq!(waited.before["actors"]["b"]["dimmed"], true);
        assert_eq!(waited.after["actors"]["b"]["dimmed"], false);
    }

    #[test]
    fn oversized_stages_are_not_retained_as_checkpoints() {
        let story =
            json!({"nodes":[{"id":"a","type":"say","text":"x".repeat(MAX_CHECKPOINT_BYTES)}]});
        let mut cache = Cache::default();
        cache.synchronize(&story, None);
        let result = cache.simulate(&story, "a", None);
        assert_eq!(
            result.after["dialog"]["text"].as_str().unwrap().len(),
            MAX_CHECKPOINT_BYTES
        );
        assert!(cache.checkpoints.is_empty());
        assert_eq!(cache.checkpoint_bytes, 0);
    }
}
