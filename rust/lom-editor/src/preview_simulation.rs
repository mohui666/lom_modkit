//! Reuse stage prefixes without retaining a full stage for every story node.
use super::{effects, initial_state, text, Simulation};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;

const CHECKPOINT_STRIDE: usize = 64;
// Keep an entry for each stride of a long chapter as well as recent clicks.
// A large stage still consumes the same shared byte budget as before.
const RECENT_TARGETS: usize = 12;
const MAX_CHECKPOINTS: usize = 256;
const MAX_CHECKPOINT_BYTES: usize = 4 * 1024 * 1024;

// A slot identifies a single ID for the lifetime of a route index. Inserting
// rows moves display indices, never the slots used by graph edges or parents.
// Missing targets still get a slot so malformed stories remain previewable.
#[derive(Default)]
struct Routes {
    has_nodes: bool,
    slots: HashMap<Arc<str>, usize>,
    vertices: Vec<Vertex>,
    start: Option<usize>,
    forks: BTreeMap<usize, Vec<usize>>,
    options: std::cell::RefCell<Option<Options>>,
    incoming: Vec<Vec<usize>>,
    can_insert: bool,
    resumes: Vec<usize>,
}
struct Vertex {
    id: Arc<str>,
    row: Option<usize>,
    exits: Vec<usize>,
    previous: Option<Previous>,
    unchanged: bool,
    visited: bool,
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct Previous {
    node: Option<usize>,
    depth: usize,
}
impl Routes {
    fn intern(&mut self, id: &str) -> usize {
        if let Some(&slot) = self.slots.get(id) {
            return slot;
        }
        let id: Arc<str> = id.into();
        let slot = self.vertices.len();
        self.slots.insert(id.clone(), slot);
        self.vertices.push(Vertex {
            id,
            row: None,
            exits: Vec::new(),
            previous: None,
            unchanged: false,
            visited: false,
        });
        slot
    }

    fn vertex(&self, id: &str) -> Option<&Vertex> {
        self.vertices.get(*self.slots.get(id)?)
    }

    fn row(&self, id: &str) -> Option<usize> {
        self.vertex(id)?.row
    }

    fn previous(&self, id: &str) -> Option<Previous> {
        self.vertex(id)?.previous
    }

    fn register(&mut self, node: &Value, row: usize) -> usize {
        let id = text(node, "id");
        let slot = self.intern(id);
        let vertex = &mut self.vertices[slot];
        // The first occurrence supplies the stage. All occurrences supply
        // links. Implicit resumes can acquire a different target after a paste.
        self.can_insert &= !id.is_empty() && vertex.row.is_none();
        if node["type"] == "end" && node["resume_original"] == true {
            self.resumes.push(slot);
        }
        if node["id"].is_string() {
            vertex.row.get_or_insert(row);
        }
        slot
    }

    fn link(&mut self, story: &Value, row: usize, slot: usize) {
        for target in lom_core::analysis::successor_ids(story, row) {
            let dest = self.intern(target);
            self.vertices[slot].exits.push(dest);
        }
    }

    fn new(story: &Value, choices: &mut BTreeMap<String, String>) -> Self {
        let Some(nodes) = story["nodes"].as_array() else {
            return Self::default();
        };
        let mut result = Self {
            has_nodes: true,
            slots: HashMap::with_capacity(nodes.len()),
            vertices: Vec::with_capacity(nodes.len()),
            can_insert: true,
            ..Self::default()
        };
        for (row, node) in nodes.iter().enumerate() {
            let slot = result.register(node, row);
            result.link(story, row, slot);
        }
        result.start = story["start"]
            .as_str()
            .or_else(|| nodes.first()?.get("id")?.as_str())
            .map(|id| result.intern(id));
        result.can_insert &= result.vertices.len() == nodes.len();
        result.rebuild(nodes.len(), choices, None);
        result
    }

    fn rebuild(
        &mut self,
        rows: usize,
        choices: &mut BTreeMap<String, String>,
        anchor: Option<usize>,
    ) {
        self.incoming.resize_with(rows, Vec::new);
        for parents in &mut self.incoming {
            parents.clear();
        }
        self.forks.clear();
        for vertex in &self.vertices {
            let Some(index) = vertex.row else { continue };
            let mut valid = Vec::new();
            for &target in &vertex.exits {
                let dest = &self.vertices[target];
                if let Some(next) = dest.row {
                    self.incoming[next].push(index);
                    if vertex.exits.len() > 1 {
                        valid.push(next);
                    }
                }
            }
            if valid.len() > 1 {
                self.forks.insert(index, valid);
            }
        }
        choices.retain(|id, to| {
            self.row(id)
                .and_then(|i| self.forks.get(&i))
                .zip(self.row(to))
                .is_some_and(|(targets, row)| targets.contains(&row))
        });
        self.trace(choices, anchor);
    }

    // Switching an incoming route only changes the preferred parents. Keep
    // the ID table, adjacency lists, and the set of available exits intact.
    fn trace(&mut self, choices: &mut BTreeMap<String, String>, anchor: Option<usize>) {
        *self.options.get_mut() = None;
        let Some(start) = self.start else { return };
        for v in &mut self.vertices {
            v.visited = false;
        }
        // Traverse selected exits first. Checkpoint validity requires the
        // entire path, not just the same length or the same immediate parent.
        let mut queue = VecDeque::from([(start, None::<usize>, 1usize)]);
        let mut deferred = VecDeque::new();
        loop {
            while let Some((slot, parent, depth)) = queue.pop_front() {
                if self.vertices[slot].visited {
                    continue;
                }
                let edge = Previous {
                    node: parent,
                    depth,
                };
                let unchanged = self.vertices[slot].previous == Some(edge)
                    && Some(slot) != anchor
                    && parent.is_none_or(|p| self.vertices[p].unchanged);
                self.vertices[slot].visited = true;
                self.vertices[slot].previous = Some(edge);
                self.vertices[slot].unchanged = unchanged;
                let vertex = &self.vertices[slot];
                let selected = if vertex.exits.len() > 1 {
                    choices.get(vertex.id.as_ref())
                } else {
                    None
                };
                for &next in &vertex.exits {
                    let step = (next, Some(slot), depth + 1);
                    if selected.is_some_and(|chosen| chosen != self.vertices[next].id.as_ref()) {
                        deferred.push_back(step);
                    } else {
                        queue.push_back(step);
                    }
                }
            }
            if deferred.is_empty() {
                break;
            }
            std::mem::swap(&mut queue, &mut deferred);
        }
        for v in &mut self.vertices {
            if !v.visited {
                v.previous = None;
                v.unchanged = false;
                if v.exits.len() > 1 {
                    if let Some(row) = v.row {
                        self.forks.remove(&row);
                    }
                }
            }
        }
        choices.retain(|id, _| self.previous(id).is_some());
    }

    fn insert(
        &mut self,
        story: &Value,
        at: usize,
        count: usize,
        choices: &mut BTreeMap<String, String>,
    ) -> bool {
        let Some(nodes) = story["nodes"].as_array() else {
            return false;
        };
        if !self.can_insert
            || at == 0
            || count == 0
            || at > self.incoming.len()
            || nodes.len() != self.incoming.len() + count
        {
            return false;
        }
        let Some(&anchor) = self.slots.get(text(&nodes[at - 1], "id")) else {
            return false;
        };
        if self.vertices[anchor].row != Some(at - 1) {
            return false;
        }
        let inserted = &nodes[at..at + count];
        let mut seen = std::collections::HashSet::with_capacity(count);
        for node in inserted {
            let id = text(node, "id");
            if id.is_empty()
                || self.slots.contains_key(id)
                || !seen.insert(id)
                || effect_mode(node) != (false, false)
            {
                return false;
            }
        }
        for v in &mut self.vertices {
            if let Some(row) = &mut v.row {
                if *row >= at {
                    *row += count;
                }
            }
        }
        // An inserted row may claim an origin before its old owner. Refresh
        // implicit resumes even when they sit outside the edited range.
        for n in 0..self.resumes.len() {
            let slot = self.resumes[n];
            if slot != anchor {
                if let Some(row) = self.vertices[slot].row {
                    self.vertices[slot].exits.clear();
                    self.link(story, row, slot);
                }
            }
        }
        self.vertices[anchor].exits.clear();
        self.link(story, at - 1, anchor);
        for (n, node) in inserted.iter().enumerate() {
            let slot = self.register(node, at + n);
            self.link(story, at + n, slot);
        }
        self.can_insert &= self.vertices.len() == nodes.len();
        self.rebuild(nodes.len(), choices, Some(anchor));
        true
    }

    fn path(&self, target: &str) -> Option<Vec<String>> {
        let mut cursor = self.vertex(target)?;
        let mut path = Vec::with_capacity(cursor.previous?.depth);
        loop {
            path.push(cursor.id.to_string());
            let Some(parent) = cursor.previous?.node else {
                break;
            };
            cursor = &self.vertices[parent];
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
    pending_insert: Option<(usize, usize)>,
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
// Keep only the current route picker's result, including its active rows.
struct Options {
    target: usize,
    forks: Arc<[Fork]>,
}

#[derive(Debug, PartialEq, Eq)]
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
        let parent = self.routes.previous(next)?.node?;
        (self.routes.vertices[parent].id.as_ref() == from).then_some(next)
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
    pub(crate) fn forks_to(&self, target: &str) -> Arc<[Fork]> {
        let Some(vertex) = self.routes.vertex(target).filter(|v| v.previous.is_some()) else {
            return Arc::default();
        };
        let Some(last) = vertex.row else {
            return Arc::default();
        };
        if let Some(hit) = self
            .routes
            .options
            .borrow()
            .as_ref()
            .filter(|hit| hit.target == last)
        {
            return hit.forks.clone();
        }
        let distance = self.distances_to(last);
        let mut active = vec![None; distance.len()];
        let mut child = vertex;
        while let Some(parent) = child.previous.and_then(|e| e.node) {
            let previous = &self.routes.vertices[parent];
            if let Some(row) = previous.row {
                active[row] = child.row;
            }
            child = previous;
        }
        let mut result = Vec::new();
        for (&index, exits) in &self.routes.forks {
            if distance[index] == usize::MAX {
                continue;
            }
            let options: Vec<_> = exits
                .iter()
                .copied()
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
        let forks: Arc<[Fork]> = result.into();
        self.routes.options.replace(Some(Options {
            target: last,
            forks: forks.clone(),
        }));
        forks
    }

    pub(super) fn path(&self, target: &str) -> Option<Vec<String>> {
        self.routes.path(target)
    }

    pub(super) fn choose(&mut self, from: &str, to: Option<&str>) -> bool {
        if let Some(to) = to {
            let Some(mut child) = self.routes.vertex(from).filter(|v| v.previous.is_some()) else {
                return false;
            };
            let (Some(index), Some(target)) = (child.row, self.routes.row(to)) else {
                return false;
            };
            if !self
                .routes
                .forks
                .get(&index)
                .is_some_and(|exits| exits.contains(&target))
            {
                return false;
            }
            // A longer scene in an inner arm must not make an outer shortcut
            // win. Pin just the upstream forks needed to reach this decision.
            let distance = self.distances_to(index);
            while let Some(parent) = child.previous.and_then(|e| e.node) {
                let previous = &self.routes.vertices[parent];
                if let Some(exits) = previous.row.and_then(|i| self.routes.forks.get(&i)) {
                    if exits.iter().any(|&row| distance[row] == usize::MAX)
                        || self
                            .choices
                            .get(previous.id.as_ref())
                            .is_some_and(|id| id != child.id.as_ref())
                    {
                        self.choices
                            .insert(previous.id.to_string(), child.id.to_string());
                    }
                }
                child = previous;
            }
            self.choices.insert(from.into(), to.into());
        } else if from.is_empty() {
            self.choices.clear();
        } else {
            self.choices.remove(from);
        }
        self.routes.trace(&mut self.choices, None);
        self.retain_unchanged_paths();
        true
    }

    // Keep an explicit branch choice through later merges. For a linear link,
    // override only the incoming edge and never install a parent pointer cycle.
    pub(super) fn prefer_incoming(&mut self, story: &Value, from: &str, to: &str) -> bool {
        if self
            .routes
            .row(from)
            .and_then(|i| self.routes.forks.get(&i))
            .is_some()
        {
            return !self.choices.get(from).is_some_and(|id| id == to)
                && self.choose(from, Some(to));
        }
        let (Some(&source), Some(&dest)) = (self.routes.slots.get(from), self.routes.slots.get(to))
        else {
            return false;
        };
        if self
            .routes
            .previous(to)
            .is_none_or(|e| e.node == Some(source))
        {
            return false;
        }
        let Some(source_path) = self.routes.previous(from) else {
            return false;
        };
        let mut cursor = Some(source);
        while let Some(slot) = cursor {
            if slot == dest {
                return false;
            }
            cursor = self.routes.vertices[slot].previous.and_then(|p| p.node);
        }
        let Some(index) = self.routes.row(from) else {
            return false;
        };
        if !lom_core::analysis::successor_ids(story, index).contains(&to) {
            return false;
        }
        *self.routes.options.get_mut() = None;
        let depth = source_path.depth + 1;
        self.routes.vertices[dest].previous = Some(Previous {
            node: Some(source),
            depth,
        });
        // Every preferred child is already an outgoing edge. Only paths
        // below this merge need new depths and discarded stage checkpoints.
        let mut todo = vec![(dest, depth)];
        let mut seen = vec![false; self.routes.vertices.len()];
        while let Some((slot, depth)) = todo.pop() {
            if std::mem::replace(&mut seen[slot], true) {
                continue;
            }
            let vertex = &mut self.routes.vertices[slot];
            if let Some(edge) = &mut vertex.previous {
                edge.depth = depth;
            }
            if let Some(point) = self.checkpoints.remove(vertex.id.as_ref()) {
                self.checkpoint_bytes -= point.bytes;
            }
            for &child in &self.routes.vertices[slot].exits {
                if self.routes.vertices[child]
                    .previous
                    .is_some_and(|e| e.node == Some(slot))
                {
                    todo.push((child, depth + 1));
                }
            }
        }
        true
    }

    pub(crate) fn node_index(&self, id: &str) -> Option<usize> {
        self.routes.row(id)
    }

    /// Keep the same first-duplicate and unreachable-step rules as the stage.
    /// Follow the chosen parents without allocating an owned ID for every step.
    pub(crate) fn node_path(&self, target: &str) -> Vec<Option<usize>> {
        let mut path = Vec::new();
        let mut cursor = self.routes.vertex(target);
        loop {
            path.push(cursor.and_then(|v| v.row));
            let Some(parent) = cursor.and_then(|v| v.previous?.node) else {
                break;
            };
            cursor = self.routes.vertices.get(parent);
        }
        path.reverse();
        path
    }

    pub(super) fn note_insertion(&mut self, at: usize, count: usize, revision: u64) {
        self.pending_insert = (self.revision == Some(revision)).then_some((at, count));
    }

    fn apply_insertion(&mut self, story: &Value, at: usize, count: usize) -> bool {
        if text(story, "id") != self.chapter
            || !self.routes.insert(story, at, count, &mut self.choices)
        {
            return false;
        }
        if story.get("vanilla_import").is_some() {
            self.story = None;
        } else if let Some(cached) = &mut self.story {
            let Some(nodes) = cached["nodes"].as_array_mut() else {
                return false;
            };
            let Some(changed) = story["nodes"]
                .as_array()
                .and_then(|v| v.get(at - 1..at + count))
            else {
                return false;
            };
            nodes.splice(at - 1..at, changed.iter().cloned());
        }
        self.retain_unchanged_paths();
        true
    }

    fn retain_unchanged_paths(&mut self) {
        self.checkpoints.retain(|id, point| {
            if self
                .routes
                .vertex(id)
                .is_some_and(|v| v.previous.is_some() && v.unchanged)
            {
                return true;
            }
            self.checkpoint_bytes -= point.bytes;
            false
        });
    }

    pub(super) fn update_line(&mut self, index: usize, node: &Value, revision: u64) -> bool {
        if self.revision != Some(revision) {
            return false;
        }
        if let Some(story) = &mut self.story {
            let Some(previous) = story["nodes"].get_mut(index) else {
                return false;
            };
            if previous["id"] != node["id"] {
                return false;
            }
            *previous = node.clone();
        } else if self.routes.row(text(node, "id")) != Some(index) {
            // Tracked imports deliberately retain no AST. The caller proved
            // that the live edit preserves the route and origin association.
            return false;
        }
        if let Some(route) = self.routes.previous(text(node, "id")) {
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
        if let Some((at, count)) = self.pending_insert.take() {
            if editable
                && self
                    .revision
                    .is_some_and(|old| revision == Some(old.wrapping_add(1)))
                && self.apply_insertion(story, at, count)
            {
                self.revision = revision;
                return true;
            }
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
            if let Some(previous) = self.routes.previous(text(node, "id")) {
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
            (RECENT_TARGETS + self.routes.incoming.len() / CHECKPOINT_STRIDE).min(MAX_CHECKPOINTS);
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
        let route = self.routes.previous(target);
        let reached = route.is_some();
        let steps = route.map_or(1, |route| route.depth);
        let mut walk = Vec::new();
        let mut closest = None;
        if reached {
            // Only prefixes preceding the target are usable: state_before must
            // still contain the old dialog, actors and effects at that boundary.
            let mut cursor = route;
            while let Some(parent) = cursor.and_then(|p| p.node) {
                let previous = &self.routes.vertices[parent];
                if let Some(point) = self.checkpoints.get_mut(previous.id.as_ref()) {
                    self.tick = self.tick.wrapping_add(1);
                    point.touched = self.tick;
                    closest = Some((point.stage.clone(), point.depth));
                    break;
                }
                walk.push(previous.row);
                cursor = previous.previous;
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
        let node = self.routes.row(target).map(|index| &nodes[index]);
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
    #[ignore = "manual timing for switching and inspecting incoming routes"]
    fn measure_engine_incoming_routes() {
        let mut nodes = Vec::new();
        for i in 0..1_000 {
            let next = format!("fork{}", i + 1);
            nodes.push(json!({"id":format!("fork{i}"),"type":"choice","options":[
                {"goto":format!("a{i}")},{"goto":format!("b{i}")}
            ]}));
            for arm in ["a", "b"] {
                nodes.push(
                    json!({"id":format!("{arm}{i}"),"type":"wait","seconds":0.1,"goto":next}),
                );
            }
        }
        nodes.push(json!({"id":"fork1000","type":"end"}));
        let story = json!({"id":"sample","start":"fork0","nodes": nodes});
        let mut cache = Cache::default();
        cache.synchronize(&story, Some(1));
        let mut times = [vec![], vec![], vec![]];
        for i in 0..44 {
            let target = if i % 2 == 0 { "b750" } else { "a750" };
            let start = std::time::Instant::now();
            assert!(cache.choose("fork750", Some(target)));
            let select = start.elapsed();
            let start = std::time::Instant::now();
            let options = cache.forks_to("fork1000");
            let build = start.elapsed();
            let start = std::time::Instant::now();
            let hit = std::hint::black_box(cache.forks_to("fork1000"));
            let read = start.elapsed();
            assert_eq!(options.len(), 1000);
            assert_eq!(hit.len(), options.len());
            assert_eq!(
                hit.iter().find(|f| f.index == 2250).unwrap().active,
                cache.node_index(target)
            );
            if i >= 4 {
                for (samples, time) in times.iter_mut().zip([select, build, read]) {
                    samples.push(time.as_secs_f64() * 1e6);
                }
            }
        }
        for (label, mut samples) in ["select", "options", "repeated"].into_iter().zip(times) {
            samples.sort_by(f64::total_cmp);
            println!(
                "INCOMING {label} median_us={:.2} p95_us={:.2}",
                samples[20], samples[38]
            );
        }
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
    fn changing_a_route_reuses_the_topology_and_only_unchanged_stage_prefixes() {
        let story = json!({"id":"sample","start":"start","nodes":[
            {"id":"start","type":"wait","seconds":0.5},
            {"id":"fork","type":"choice","options":[{"goto":"a"},{"goto":"b"}]},
            {"id":"a","type":"show","character":"A","goto":"join"},
            {"id":"b","type":"show","character":"B","goto":"join"},
            {"id":"join","type":"wait","seconds":0.5},
            {"id":"done","type":"end"}
        ]});
        let mut cache = Cache::default();
        cache.synchronize(&story, Some(1));
        let options = cache.forks_to("done");
        assert_eq!(
            options.as_ref(),
            [Fork {
                index: 1,
                active: Some(2),
                exits: vec![2, 3]
            }]
        );
        assert!(Arc::ptr_eq(&options, &cache.forks_to("done")));
        for id in ["start", "a", "b", "join", "done"] {
            assert_states(&mut cache, &story, id);
        }
        let vertices = cache.routes.vertices.as_ptr();
        assert!(cache.choose("fork", Some("b")));
        assert_eq!(cache.routes.vertices.as_ptr(), vertices);
        assert!(cache.checkpoints.contains_key("start") && cache.checkpoints.contains_key("a"));
        assert!(!cache.checkpoints.contains_key("join") && !cache.checkpoints.contains_key("done"));
        let switched = cache.forks_to("done");
        assert_eq!(switched[0].active, Some(3));
        assert_eq!(
            cache.node_path("done"),
            [Some(0), Some(1), Some(3), Some(4), Some(5)]
        );
        let via_b = cache.simulate(&story, "done", None).after;
        assert!(via_b["actors"].get("B").is_some());
        assert!(via_b["actors"].get("A").is_none());
        assert!(cache.prefer_incoming(&story, "a", "join"));
        assert_eq!(cache.forks_to("done"), options);
        assert_states(&mut cache, &story, "done");
        assert!(cache.choose("", None));
        assert!(cache.choices().is_empty());
        assert!(cache.forks_to("missing").is_empty());
        assert_eq!(cache.forks_to("fork")[0].active, None);
        assert_eq!(cache.forks_to("done"), options);
    }

    #[test]
    fn insertion_keeps_only_checkpoints_with_identical_parent_chains() {
        // Initially the two arms of the choice have equal length. A paste
        // changes which arm first reaches the join, including all descendants.
        let mut story = json!({"id":"story","start":"first","nodes":[
            {"id":"first","type":"wait","seconds":0.1},
            {"id":"fork","type":"choice","options":[{"goto":"b"},{"goto":"a"}]},
            {"id":"a","type":"show","character":"actor_a","goto":"join"},
            {"id":"b","type":"show","character":"actor_b","goto":"join"},
            {"id":"join","type":"say","text":"joined"},
            {"id":"done","type":"end"}]});
        let mut cache = Cache::default();
        cache.synchronize(&story, Some(17));
        for id in ["first", "a", "b", "join", "done"] {
            assert_states(&mut cache, &story, id);
        }
        assert_eq!(
            cache.path("done").unwrap(),
            ["first", "fork", "a", "join", "done"]
        );
        story["nodes"][2]["goto"] = json!("new");
        story["nodes"].as_array_mut().unwrap().insert(
            3,
            json!({"id":"new","type":"wait","seconds":1,"goto":"join"}),
        );
        cache.note_insertion(3, 1, 17);
        assert!(cache.synchronize(&story, Some(18)));
        assert!(cache.checkpoints.contains_key("first") && cache.checkpoints.contains_key("b"));
        assert!(!cache.checkpoints.contains_key("done") && !cache.checkpoints.contains_key("a"));
        assert_eq!(
            cache.node_path("done"),
            [Some(0), Some(1), Some(4), Some(5), Some(6)]
        );
        assert_eq!(cache.story.as_ref(), Some(&story));
        assert!(cache.is_merge(5));
        assert_states(&mut cache, &story, "done");
        assert_eq!(cache.last_applied_nodes, 2);
        assert_states(&mut cache, &story, "new");
        assert!(cache.choose("fork", Some("a")));
        cache.note_insertion(4, 1, 18);
        story["nodes"][3]["goto"] = json!("loop");
        story["nodes"]
            .as_array_mut()
            .unwrap()
            .insert(4, json!({"id":"loop","type":"wait","seconds":1,"goto":"a"}));
        assert!(cache.synchronize(&story, Some(19)));
        let mut rebuilt = Cache::default();
        rebuilt.synchronize(&story, Some(19));
        assert!(rebuilt.choose("fork", Some("a")));
        for id in ["a", "b", "loop", "new", "join", "done"] {
            assert_eq!(cache.node_path(id), rebuilt.node_path(id));
            assert_eq!(
                cache.simulate(&story, id, None).after,
                rebuilt.simulate(&story, id, None).after
            );
        }
    }

    #[test]
    fn inserting_an_earlier_origin_claim_changes_a_remote_resume_edge() {
        let mut story = json!({"id":"test","start":"resume",
        "vanilla_import":{"schema":2,"origins":[{},{}]},
        "nodes":[
            {"id":"pad","type":"wait","seconds":1},
            {"id":"resume","type":"end","resume_original":true},
            {"id":"a","type":"show","character":"a","_editor":{"vanilla_origin":0}},
            {"id":"b","type":"show","character":"b","_editor":{"vanilla_origin":1}},
            {"id":"last","type":"end","resume_original":true}
        ]});
        let mut cache = Cache::default();
        cache.synchronize(&story, Some(4));
        assert_eq!(cache.path("last").unwrap(), ["resume", "a", "b", "last"]);
        assert_states(&mut cache, &story, "last");
        cache.note_insertion(1, 1, 4);
        story["nodes"].as_array_mut().unwrap().insert(
            1,
            json!({"id":"claim","type":"wait","_editor":{"vanilla_origin":0}}),
        );
        cache.synchronize(&story, Some(5));
        assert_eq!(cache.path("last").unwrap(), ["resume", "b", "last"]);
        assert!(cache.routes.vertex("resume").unwrap().unchanged);
        assert!(cache.checkpoints.is_empty());
        assert_states(&mut cache, &story, "last");
        assert_states(&mut cache, &story, "a");
    }

    #[test]
    fn insertion_rebuilds_for_unknown_targets_new_effects_and_missed_revisions() {
        for (id, kind, next_revision) in [
            ("new", "effect", 2),
            ("n2", "wait", 2),
            ("new", "wait", 3),
            ("missing", "wait", 2),
        ] {
            let mut story = json!({"start":"n0","nodes":[
                {"id":"n0","type":"wait","seconds":1},
                {"id":"n1","type":"wait","seconds":1},
                {"id":"n2","type":"end"}]});
            if id == "missing" {
                story["nodes"][1]["goto"] = json!("missing");
            }
            let mut cache = Cache::default();
            cache.synchronize(&story, Some(1));
            cache.simulate(&story, "n0", None);
            cache.note_insertion(2, 1, 1);
            story["nodes"].as_array_mut().unwrap().insert(
                2,
                json!({"id":id,"type":kind,"seconds":0.5,"effect":"test"}),
            );
            if next_revision == 3 {
                story["mood"] = json!(true);
            }
            assert!(cache.synchronize(&story, Some(next_revision)));
            assert!(cache.checkpoints.is_empty());
            assert_eq!(cache.has_effects, kind == "effect");
            assert_states(&mut cache, &story, "n2");
        }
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
        assert!(cache.checkpoints.contains_key("s63"));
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
