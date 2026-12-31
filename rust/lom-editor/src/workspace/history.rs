//! Document snapshots, dirty state and undo/redo.
use super::*;
use crate::json::same as same_json;
use std::collections::HashSet;
use std::sync::Arc;

// Share small node blocks between edits. Contiguous values keep large-chapter
// comparisons fast without copying whole chapters into each undo entry.
const SNAPSHOT_BLOCK: usize = 32;
pub(super) struct ChapterView {
    chapter: String,
    sections: Value,
    pub(super) ids: Vec<String>,
    id_set: std::sync::OnceLock<HashSet<String>>,
    pub(super) rows: Vec<authoring::Row>,
    pub(super) sections_error: Option<String>,
}
pub(super) struct StepSearch {
    query: String,
    revision: u64,
    results: Arc<Vec<(String, usize)>>,
}
type SnapshotBlocks = Arc<Vec<Arc<Vec<Value>>>>;

#[derive(Clone, Debug)]
pub(crate) struct StorySnapshot {
    fields: Arc<Value>,
    nodes: Option<SnapshotBlocks>,
    origins: Option<SnapshotBlocks>,
}

fn same_block(old: &[Value], current: &[Value]) -> bool {
    old.len() == current.len() && old.iter().zip(current).all(|(a, b)| same_json(a, b))
}

fn capture_blocks(nodes: &[Value], old: &[Arc<Vec<Value>>]) -> Vec<Arc<Vec<Value>>> {
    let mut start = 0;
    // An insertion shifts the remaining indices. Match the untouched suffix
    // from the end so history still shares its original blocks.
    let prefix = old
        .iter()
        .take_while(|block| {
            let next = start + block.len();
            let matched = nodes
                .get(start..next)
                .is_some_and(|current| same_block(block, current));
            if matched {
                start = next;
            }
            matched
        })
        .count();
    let mut end = nodes.len();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .take_while(|block| {
            let Some(next) = end.checked_sub(block.len()).filter(|&next| next >= start) else {
                return false;
            };
            if same_block(block, &nodes[next..end]) {
                end = next;
                true
            } else {
                false
            }
        })
        .count();
    old[..prefix]
        .iter()
        .cloned()
        .chain(
            nodes[start..end]
                .chunks(SNAPSHOT_BLOCK)
                .map(|chunk| Arc::new(chunk.to_vec())),
        )
        .chain(old[old.len() - suffix..].iter().cloned())
        .collect()
}

impl PartialEq for StorySnapshot {
    fn eq(&self, other: &Self) -> bool {
        if !Arc::ptr_eq(&self.fields, &other.fields) && !same_json(&self.fields, &other.fields) {
            return false;
        }
        same_blocks(self.nodes.as_ref(), other.nodes.as_ref())
            && same_blocks(self.origins.as_ref(), other.origins.as_ref())
    }
}

fn same_blocks(a: Option<&SnapshotBlocks>, b: Option<&SnapshotBlocks>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) if Arc::ptr_eq(a, b) => true,
        (Some(a), Some(b)) => {
            if a.iter().map(|block| block.len()).sum::<usize>()
                != b.iter().map(|block| block.len()).sum::<usize>()
            {
                return false;
            }
            if a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| a.len() == b.len()) {
                return a
                    .iter()
                    .zip(b.iter())
                    .all(|(a, b)| Arc::ptr_eq(a, b) || same_block(a, b));
            }
            a.iter()
                .flat_map(|block| block.iter())
                .eq(b.iter().flat_map(|block| block.iter()))
        }
        (None, None) => true,
        _ => false,
    }
}

// Consecutive snapshots share entire untouched blocks. When an insertion
// breaks block alignment, compare only the remaining nodes in story order.
fn common_prefix(a: &SnapshotBlocks, b: &SnapshotBlocks) -> usize {
    let shared = a
        .iter()
        .zip(b.iter())
        .take_while(|(left, right)| Arc::ptr_eq(left, right))
        .count();
    let first = a[..shared].iter().map(|block| block.len()).sum::<usize>();
    first
        + a[shared..]
            .iter()
            .flat_map(|block| block.iter())
            .zip(b[shared..].iter().flat_map(|block| block.iter()))
            .take_while(|(left, right)| same_json(left, right))
            .count()
}

fn same_suffix(a: &SnapshotBlocks, b: &SnapshotBlocks, rows: usize) -> bool {
    let shared = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(left, right)| Arc::ptr_eq(left, right))
        .count();
    let remaining =
        rows.saturating_sub(a[a.len() - shared..].iter().map(|block| block.len()).sum());
    a[..a.len() - shared]
        .iter()
        .rev()
        .flat_map(|block| block.iter().rev())
        .zip(
            b[..b.len() - shared]
                .iter()
                .rev()
                .flat_map(|block| block.iter().rev()),
        )
        .take(remaining)
        .take_while(|(left, right)| same_json(left, right))
        .count()
        == remaining
}

// Older structured imports keep explicit jumps even on adjacent rows.
// Inserting there removes the jump from the row and sometimes its origin.
fn removed_link(before: &Value, after: &Value, target: &Value) -> bool {
    before.get("goto") == Some(target)
        && after.get("goto").is_none()
        && before
            .as_object()
            .zip(after.as_object())
            .is_some_and(|(a, b)| {
                a.len() == b.len() + 1 && b.iter().all(|(k, v)| a.get(k) == Some(v))
            })
}

fn share_blocks(values: &[Value], old: Option<&SnapshotBlocks>) -> SnapshotBlocks {
    let Some(old) = old else {
        return Arc::new(capture_blocks(values, &[]));
    };
    if old.iter().map(|block| block.len()).sum::<usize>() != values.len() {
        return Arc::new(capture_blocks(values, old));
    }

    // A mutable borrow alone need not copy the block index. Compare once and
    // fork the shared index only after finding a real content change.
    let mut next = old.clone();
    let mut start = 0;
    for (i, block) in old.iter().enumerate() {
        let current = &values[start..start + block.len()];
        if !same_block(block, current) {
            Arc::make_mut(&mut next)[i] = Arc::new(current.to_vec());
        }
        start += block.len();
    }
    next
}

fn materialize_blocks(blocks: &SnapshotBlocks) -> Value {
    let mut rows = Vec::with_capacity(blocks.iter().map(|block| block.len()).sum());
    for block in blocks.iter() {
        rows.extend_from_slice(block);
    }
    Value::Array(rows)
}

fn equal_fields_except(a: &Value, b: &Value, excluded: &str) -> bool {
    let (Some(a), Some(b)) = (a.as_object(), b.as_object()) else {
        return false;
    };
    a.len() == b.len()
        && a.iter().all(|(key, value)| {
            key == excluded || b.get(key).is_some_and(|other| same_json(value, other))
        })
}

impl Eq for StorySnapshot {}

impl ChapterView {
    pub(super) fn contains_id(&self, id: &str) -> bool {
        self.id_set
            .get_or_init(|| self.ids.iter().cloned().collect())
            .contains(id)
    }

    // Without section headers the rows contain only consecutive indices.
    // Extend their tail and splice just the new names into the directory.
    fn insert_rows(&mut self, at: usize, nodes: &[Value]) -> bool {
        if self.sections.as_array().is_some_and(|s| !s.is_empty())
            || self.rows.len() != self.ids.len()
            || at > self.ids.len()
        {
            return false;
        }
        let Some(ids) = nodes
            .iter()
            .map(|n| n["id"].as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
        else {
            return false;
        };
        if let Some(index) = self.id_set.get_mut() {
            index.extend(ids.iter().cloned());
        }
        self.ids.splice(at..at, ids);
        self.rows.extend(
            (self.rows.len()..self.ids.len()).map(|index| authoring::Row::Node { index, depth: 0 }),
        );
        true
    }

    fn still_valid(&self, previous: &StorySnapshot, next: &StorySnapshot) -> bool {
        if !Arc::ptr_eq(&previous.fields, &next.fields)
            && self.sections != next.fields["_editor"]["sections"]
        {
            return false;
        }
        let Some((before, after)) = previous.aligned_nodes(next) else {
            return false;
        };
        before.iter().zip(after.iter()).all(|(old, new)| {
            Arc::ptr_eq(old, new) || old.iter().zip(new.iter()).all(|(a, b)| a["id"] == b["id"])
        })
    }
}

// Both the form and the raw-document path must use the same conservative
// test before touching a cached simulation or preserving graph geometry.
struct StepReuse {
    same_id: bool,
    same_route: bool,
    update_step: bool,
}

fn step_reuse(story: &Value, previous: &Value, node: &Value) -> StepReuse {
    let same_id = previous["id"] == node["id"];
    let same_route = same_id
        && previous["type"] == node["type"]
        && matches!(
            node["type"].as_str(),
            Some("say" | "parallel" | "show" | "move" | "offset" | "face" | "wait")
        )
        // The raw editor can temporarily add off-schema fields. Edge labels
        // still read them even when the node normally has one successor.
        && ["goto", "operations", "options", "cases", "bands", "win", "lose",
            "draw", "success", "failure", "source"]
            .iter().all(|&field| previous.get(field) == node.get(field))
        // Imported resume edges depend on which step first owns each
        // origin. Editing dialogue leaves ownership intact.
        && (story.get("vanilla_import").is_none()
            || node["type"] == "say"
                && lom_core::vanilla_import::origin_index(previous)
                    == lom_core::vanilla_import::origin_index(node))
        && story.get("vanilla_patch").is_none();
    // Effects can change the simulation mode for the whole chapter.
    let update_step = same_route
        && ![previous, node].into_iter().any(|n| {
            lom_core::parallel::actions(n)
                .iter()
                .any(|a| matches!(a["type"].as_str(), Some("effect" | "render_priority")))
        });
    StepReuse {
        same_id,
        same_route,
        update_step,
    }
}

// A form edit retains exactly the displaced node. A batch that also touches
// another row, project metadata or assets needs the full pre-batch snapshot.
pub(super) enum Entry {
    Step {
        chapter: String,
        index: usize,
        node: Value,
    },
    Document(Box<Snapshot>),
}

impl StorySnapshot {
    fn replace(&mut self, mut index: usize, node: &Value) -> Option<()> {
        // Insertions leave partial blocks in the middle. Copy the index and
        // affected block only when a save, check or checkpoint still owns it.
        for block in Arc::make_mut(self.nodes.as_mut()?) {
            if index < block.len() {
                Arc::make_mut(block)[index] = node.clone();
                return Some(());
            }
            index -= block.len();
        }
        None
    }
    /// insert_nodes_after changes the inserted range, its predecessor and,
    /// for a structured import, that predecessor's origin. Other blocks keep
    /// their old identities even when their logical indices have shifted.
    fn with_insertion(&self, live: &Value, at: usize, count: usize) -> Option<Self> {
        let nodes = live["nodes"].as_array()?;
        let blocks = self.nodes.as_deref()?;
        if count == 0
            || at == 0
            || nodes.len() != count + blocks.iter().map(|b| b.len()).sum::<usize>()
        {
            return None;
        }
        let mut start = 0;
        let index = blocks.iter().position(|block| {
            if start + block.len() >= at {
                true
            } else {
                start += block.len();
                false
            }
        })?;
        let end = start + blocks[index].len() + count;
        let anchor = &blocks[index][at - 1 - start];
        let mut next = self.clone();
        let replacement = nodes
            .get(start..end)?
            .chunks(SNAPSHOT_BLOCK)
            .map(|b| Arc::new(b.to_vec()));
        Arc::make_mut(next.nodes.as_mut()?).splice(index..=index, replacement);

        if let Some(origin) = lom_core::vanilla_import::origin_index(anchor)
            .filter(|_| live["vanilla_import"]["schema"] == 2)
        {
            let updated = live["vanilla_import"]["origins"].get(origin)?;
            let origins = next.origins.as_mut()?;
            // Origin blocks can also have partial boundaries after a merge.
            let mut offset = origin;
            let index = origins.iter().position(|block| {
                if offset < block.len() {
                    true
                } else {
                    offset -= block.len();
                    false
                }
            })?;
            if !same_json(&origins[index][offset], updated) {
                Arc::make_mut(&mut Arc::make_mut(origins)[index])[offset] = updated.clone();
            }
        }
        Some(next)
    }

    pub(crate) fn capture(story: &Value, previous: Option<&Self>) -> Self {
        let Some(nodes) = story.get("nodes").and_then(Value::as_array) else {
            if let Some(old) =
                previous.filter(|old| old.nodes.is_none() && same_json(&old.fields, story))
            {
                return old.clone();
            }
            return Self {
                fields: Arc::new(story.clone()),
                nodes: None,
                origins: None,
            };
        };
        let origins = story["vanilla_import"]["origins"].as_array();
        let fields = previous
            .filter(|old| {
                old.nodes.is_some()
                    && old.origins.is_some() == origins.is_some()
                    && old.same_fields(story)
            })
            .map(|old| old.fields.clone())
            .unwrap_or_else(|| {
                Arc::new(Value::Object(
                    story
                        .as_object()
                        .unwrap()
                        .iter()
                        .map(|(key, value)| {
                            (
                                key.clone(),
                                match key.as_str() {
                                    "nodes" => Value::Null,
                                    "vanilla_import" if origins.is_some() => Value::Object(
                                        value
                                            .as_object()
                                            .unwrap()
                                            .iter()
                                            .map(|(key, value)| {
                                                (
                                                    key.clone(),
                                                    if key == "origins" {
                                                        Value::Null
                                                    } else {
                                                        value.clone()
                                                    },
                                                )
                                            })
                                            .collect(),
                                    ),
                                    _ => value.clone(),
                                },
                            )
                        })
                        .collect(),
                ))
            });
        Self {
            fields,
            nodes: Some(share_blocks(
                nodes,
                previous.and_then(|old| old.nodes.as_ref()),
            )),
            origins: origins.map(|origins| {
                share_blocks(origins, previous.and_then(|old| old.origins.as_ref()))
            }),
        }
    }

    fn same_fields(&self, story: &Value) -> bool {
        let (Some(fields), Some(current)) = (self.fields.as_object(), story.as_object()) else {
            return false;
        };
        fields.len() == current.len()
            && fields.iter().all(|(key, value)| {
                key == "nodes"
                    || current.get(key).is_some_and(|current| {
                        if key == "vanilla_import" && self.origins.is_some() {
                            equal_fields_except(value, current, "origins")
                        } else {
                            same_json(value, current)
                        }
                    })
            })
    }

    fn matches_directory(&self, ids: &[String], sections: &Value) -> bool {
        self.nodes.is_some()
            && self.fields["_editor"]["sections"] == *sections
            && self
                .steps()
                .map(|n| n["id"].as_str())
                .eq(ids.iter().map(|id| Some(id.as_str())))
    }

    // Insertions may leave short blocks anywhere in a chapter. Equal totals
    // alone do not establish the offsets of corresponding rows.
    fn aligned_nodes<'a, 'b>(
        &'a self,
        next: &'b Self,
    ) -> Option<(&'a SnapshotBlocks, &'b SnapshotBlocks)> {
        let (a, b) = (self.nodes.as_ref()?, next.nodes.as_ref()?);
        (a.len() == b.len() && a.iter().zip(b.iter()).all(|(l, r)| l.len() == r.len()))
            .then_some((a, b))
    }

    /// Only valid input can use this shortcut: a new ID could repair an
    /// existing dangling target. Preserve both sides of the insertion and
    /// prove the only old edit was an optional adjacent-link normalization.
    fn neutral_insertion(
        &self,
        next: &Self,
        catalog: &Value,
        ids: &mut Option<HashSet<String>>,
    ) -> bool {
        let (Some(a), Some(b)) = (&self.nodes, &next.nodes) else {
            return false;
        };
        let old_len = a.iter().map(|block| block.len()).sum::<usize>();
        let new_len = b.iter().map(|block| block.len()).sum::<usize>();
        if old_len >= new_len {
            return false;
        }
        let count = new_len - old_len;
        let first = common_prefix(a, b);
        let normalized = self
            .step(first)
            .zip(next.step(first))
            .is_some_and(|(old, new)| old["id"] == new["id"]);
        let at = first + usize::from(normalized);
        let Some(following) = self.step(at).filter(|_| at > 0) else {
            return false;
        };
        let Some(anchor) = next.step(at - 1) else {
            return false;
        };
        let target = &following["id"];
        if !lom_core::analysis::follows_next(anchor)
            || normalized
                && !self
                    .step(first)
                    .is_some_and(|old| removed_link(old, anchor, target))
            || !same_suffix(a, b, old_len - at)
        {
            return false;
        }
        if let (Some(old), Some(new)) = (&self.origins, &next.origins) {
            if !Arc::ptr_eq(old, new)
                && !(normalized
                    && old.len() == new.len()
                    && old.iter().zip(new.iter()).all(|(l, r)| {
                        Arc::ptr_eq(l, r)
                            || l.len() == r.len()
                                && l.iter().zip(r.iter()).all(|(l, r)| {
                                    same_json(l, r)
                                        || equal_fields_except(l, r, "node")
                                            && removed_link(&l["node"], &r["node"], target)
                                })
                    }))
            {
                return false;
            }
        }
        let mut inserted = HashSet::new();
        for node in next.steps().skip(at).take(count) {
            if !lom_core::validate::neutral_insertion(node, following, catalog)
                || !inserted.insert(node["id"].as_str().unwrap_or_default())
            {
                return false;
            }
        }
        // Build the chapter index only on the first successful insertion.
        // A failed reuse drops the entry, including this index.
        let ids = ids.get_or_insert_with(|| {
            self.steps()
                .filter_map(|n| n["id"].as_str().map(str::to_owned))
                .collect()
        });
        inserted.into_iter().all(|id| ids.insert(id.to_owned()))
    }

    pub(super) fn preserves_diagnostics(
        &self,
        next: &Self,
        catalog: &Value,
        valid: bool,
        ids: &mut Option<HashSet<String>>,
    ) -> bool {
        if !Arc::ptr_eq(&self.fields, &next.fields)
            || self.fields.get("vanilla_patch").is_some()
            || self.fields.get("localization").is_some()
        {
            return false;
        }
        // Structured imports validate the original instruction list separately.
        // A dialogue edit can reuse it only when all origins still share identity.
        let imported = self.fields.get("vanilla_import").is_some();
        if imported
            && (self.fields["vanilla_import"]["schema"] != 2
                || self.origins.is_none()
                || next.origins.is_none())
        {
            return false;
        }
        let Some((a, b)) = self.aligned_nodes(next) else {
            return valid && self.neutral_insertion(next, catalog, ids);
        };
        if imported
            && !matches!((&self.origins, &next.origins), (Some(old), Some(new)) if Arc::ptr_eq(old, new))
        {
            return false;
        }
        a.iter().zip(b.iter()).all(|(before, after)| {
            Arc::ptr_eq(before, after)
                || before.iter().zip(after.iter()).all(|(old, new)| {
                    same_json(old, new)
                        || (!imported || old["type"] == "say")
                            && lom_core::validate::preserves_live_diagnostics(old, new, catalog)
                })
        })
    }

    fn only_preview_edit<'a>(&self, next: &'a Self) -> Option<(usize, &'a Value)> {
        if !Arc::ptr_eq(&self.fields, &next.fields)
            || self.fields.get("vanilla_import").is_some()
            || self.fields.get("vanilla_patch").is_some()
        {
            return None;
        }
        let (before, after) = self.aligned_nodes(next)?;
        let mut edit = None;
        let mut offset = 0;
        for (left, right) in before.iter().zip(after.iter()) {
            if !Arc::ptr_eq(left, right) {
                for (i, (old, new)) in left.iter().zip(right.iter()).enumerate() {
                    if !same_json(old, new) {
                        if edit.is_some()
                            || new["id"].as_str().is_none_or(str::is_empty)
                            || !step_reuse(&self.fields, old, new).update_step
                        {
                            return None;
                        }
                        edit = Some((offset + i, new));
                    }
                }
            }
            offset += left.len();
        }
        edit
    }

    // Undoing a paste moves the suffix in the live Vec, but should never
    // rebuild thousands of nested JSON values or the original Lua source.
    fn restore_blocks(&self, previous: &Self, story: &mut Value) -> bool {
        fn rows(blocks: &[Arc<Vec<Value>>]) -> usize {
            blocks.iter().map(|b| b.len()).sum()
        }
        fn restore(values: &mut Vec<Value>, from: &SnapshotBlocks, to: &SnapshotBlocks) {
            if Arc::ptr_eq(from, to) {
                return;
            }
            let same = |(a, b): &(&Arc<Vec<Value>>, &Arc<Vec<Value>>)| Arc::ptr_eq(a, b);
            if from.len() == to.len() && from.iter().zip(to.iter()).all(|(a, b)| a.len() == b.len())
            {
                let mut offset = 0;
                for (old, new) in from.iter().zip(to.iter()) {
                    let end = offset + new.len();
                    if !Arc::ptr_eq(old, new) {
                        values[offset..end].clone_from_slice(new);
                    }
                    offset = end;
                }
            } else {
                let head = from.iter().zip(to.iter()).take_while(same).count();
                let old = &from[head..];
                let new = &to[head..];
                let tail = old
                    .iter()
                    .rev()
                    .zip(new.iter().rev())
                    .take_while(same)
                    .count();
                let start = rows(&from[..head]);
                let end = values.len() - rows(&old[old.len() - tail..]);
                let replacement = new[..new.len() - tail]
                    .iter()
                    .flat_map(|b| b.iter().cloned());
                values.splice(start..end, replacement);
            }
        }
        let (Some(before), Some(after)) = (&previous.nodes, &self.nodes) else {
            return false;
        };
        if !Arc::ptr_eq(&self.fields, &previous.fields)
            || story["nodes"].as_array().map(Vec::len) != Some(rows(before))
        {
            return false;
        }
        // Validate both lengths before writing either array.
        match (&previous.origins, &self.origins) {
            (None, None) => {}
            (Some(old), Some(new)) => {
                let Some(origins) = story
                    .get_mut("vanilla_import")
                    .and_then(|v| v.get_mut("origins"))
                    .and_then(Value::as_array_mut)
                else {
                    return false;
                };
                if origins.len() != rows(old) {
                    return false;
                }
                restore(origins, old, new);
            }
            _ => return false,
        }
        if let Some(nodes) = story["nodes"].as_array_mut() {
            restore(nodes, before, after);
            return true;
        }
        false
    }

    pub(super) fn snapshot_rows(&self) -> usize {
        self.nodes
            .iter()
            .chain(&self.origins)
            .flat_map(|blocks| blocks.iter())
            .map(|block| block.len())
            .sum()
    }

    fn step(&self, mut index: usize) -> Option<&Value> {
        for block in self.nodes.as_ref()?.iter() {
            if index < block.len() {
                return block.get(index);
            }
            index -= block.len();
        }
        None
    }
    pub(super) fn steps(&self) -> impl Iterator<Item = &Value> {
        self.nodes
            .iter()
            .flat_map(|blocks| blocks.iter())
            .flat_map(|block| block.iter())
    }
    pub(super) fn observed_node(&self, id: &str) -> Option<&Value> {
        self.steps().find(|node| node["id"] == id)
    }
    pub(super) fn original_target(&self) -> Option<&str> {
        lom_core::vanilla_import::target(&self.fields)
    }
    pub(super) fn entry_node(&self) -> Option<&str> {
        self.fields["start"].as_str()
    }
    pub(crate) fn to_value(&self) -> Value {
        let mut story = (*self.fields).clone();
        if let Some(nodes) = &self.nodes {
            story["nodes"] = materialize_blocks(nodes);
        }
        if let Some(origins) = &self.origins {
            story["vanilla_import"]["origins"] = materialize_blocks(origins);
        }
        story
    }
}

impl crate::persistence::StoryBaseline for Arc<StorySnapshot> {
    fn saved_story(&self) -> std::borrow::Cow<'_, Value> {
        std::borrow::Cow::Owned(self.to_value())
    }
}

#[test]
fn history_prefix_skips_shared_blocks_and_handles_split_boundaries() {
    let first = Arc::new(vec![json!(1), json!(2)]);
    let before = Arc::new(vec![first.clone(), Arc::new(vec![json!(3), json!(4)])]);
    let after = Arc::new(vec![first, Arc::new(vec![json!(3)]), Arc::new(vec![json!(5)])]);
    assert_eq!(common_prefix(&before, &after), 3);
    assert_eq!(common_prefix(&before, &before), 4);
    let shorter = Arc::new(vec![Arc::new(vec![json!(1), json!(2), json!(3)])]);
    assert_eq!(common_prefix(&before, &shorter), 3);
    assert_eq!(common_prefix(&shorter, &before), 3);
}

#[test]
fn history_snapshot_fast_paths_check_every_change_and_partial_block_boundary() {
    let mut story = json!({"id":"main","start":"n0","nodes": (0..96).map(|i|
        json!({"type":"parallel","id":format!("n{i}"),"actions":[{"type":"wait","seconds":1}]})
    ).collect::<Vec<_>>()});
    let initial = StorySnapshot::capture(&story, None);
    story["nodes"]
        .as_array_mut()
        .unwrap()
        .insert(37, json!({"type":"wait","id":"inserted","seconds":0}));
    let before = StorySnapshot::capture(&story, Some(&initial));
    assert!(initial.aligned_nodes(&before).is_none());
    let mut next = story.clone();
    next["nodes"][91]["actions"][0]["seconds"] = json!(2);
    let after = StorySnapshot::capture(&next, Some(&before));
    assert_eq!(
        before.only_preview_edit(&after),
        Some((91, &next["nodes"][91]))
    );
    let mut live = next.clone();
    assert!(before.restore_blocks(&after, &mut live));
    assert_eq!(live, story);
    assert!(after.restore_blocks(&before, &mut live));
    assert_eq!(live, next);

    for row in [2, 90] {
        let mut multiple = next.clone();
        multiple["nodes"][row]["actions"][0]["seconds"] = json!(3);
        let candidate = StorySnapshot::capture(&multiple, Some(&before));
        assert!(before.only_preview_edit(&candidate).is_none());
    }
    for field in [
        "goto",
        "operations",
        "id",
        "options",
        "cases",
        "bands",
        "win",
        "lose",
        "draw",
        "success",
        "failure",
        "source",
    ] {
        let mut route = next.clone();
        route["nodes"][91][field] = json!("changed");
        assert!(before
            .only_preview_edit(&StorySnapshot::capture(&route, Some(&before)))
            .is_none());
    }
    for kind in ["effect", "render_priority"] {
        let mut effect = next.clone();
        effect["nodes"][91]["actions"][0]["type"] = json!(kind);
        let snapshot = StorySnapshot::capture(&effect, Some(&before));
        assert!(before.only_preview_edit(&snapshot).is_none());
        assert!(snapshot.only_preview_edit(&before).is_none());
    }
    story["vanilla_import"] = json!({"schema":2, "origins":[{"source":"original"}]});
    let original = StorySnapshot::capture(&story, None);
    story["nodes"][91]["actions"][0]["seconds"] = json!(8);
    let edited = StorySnapshot::capture(&story, Some(&original));
    assert!(original.only_preview_edit(&edited).is_none());
    story["vanilla_import"]["origins"][0]["source"] = json!("new");
    let new_origin = StorySnapshot::capture(&story, Some(&edited));
    let mut live = edited.to_value();
    assert!(new_origin.restore_blocks(&edited, &mut live));
    assert_eq!(live, story);
    assert!(edited.restore_blocks(&new_origin, &mut live));
    assert_eq!(live, edited.to_value());
    live["nodes"].as_array_mut().unwrap().pop();
    let truncated = live.clone();
    assert!(!new_origin.restore_blocks(&edited, &mut live));
    assert_eq!(live, truncated);
}

#[test]
fn insert_snapshots_share_source_and_unchanged_blocks_across_shifted_indices() {
    let mut story = json!({
        "id":"main","start":"n0","vanilla_import":{"schema":2,"target":"chapter","origins":
            (0..96).map(|n| json!({"code":format!("original source {n}"),"node":{"goto":format!("n{}",n+1)}})).collect::<Vec<_>>()
        },
        "nodes": (0..96).map(|n| json!({"id":format!("n{n}"), "type":"say"})).collect::<Vec<_>>()
    });
    story["nodes"][34]["_editor"]["vanilla_origin"] = json!(34);
    let original = StorySnapshot::capture(&story, None);
    story["nodes"]
        .as_array_mut()
        .unwrap()
        .insert(35, json!({"id":"inserted","type":"say"}));
    story["vanilla_import"]["origins"][34]["node"]["goto"] = json!("inserted");
    let inserted = StorySnapshot::capture(&story, Some(&original));
    let local = original.with_insertion(&story, 35, 1).unwrap();
    assert_eq!(local, inserted);
    assert_eq!(local.to_value(), story);
    let mut live = story.clone();
    let tail_id = live["nodes"][96]["id"].as_str().unwrap().as_ptr();
    assert!(original.restore_blocks(&local, &mut live));
    assert_eq!(live, original.to_value());
    assert_eq!(live["nodes"][95]["id"].as_str().unwrap().as_ptr(), tail_id);
    assert!(local.restore_blocks(&original, &mut live));
    assert_eq!(live, story);
    assert!(Arc::ptr_eq(&original.fields, &inserted.fields));
    assert!(Arc::ptr_eq(
        original.nodes.as_ref().unwrap().last().unwrap(),
        inserted.nodes.as_ref().unwrap().last().unwrap(),
    ));
    assert!(Arc::ptr_eq(
        original.origins.as_ref().unwrap().last().unwrap(),
        inserted.origins.as_ref().unwrap().last().unwrap(),
    ));
    assert_eq!(inserted.to_value(), story);
    story["nodes"].as_array_mut().unwrap().remove(35);
    story["vanilla_import"]["origins"][34]["node"]["goto"] = json!("n35");
    assert_eq!(StorySnapshot::capture(&story, Some(&inserted)), original);
}

#[test]
fn local_inserts_span_partial_blocks_without_rewriting_unaffected_siblings() {
    let mut live = json!({
        "id":"main","start":"s0",
        "nodes": (0..129).map(|n| json!({"id":format!("s{n}"), "type":"say"})).collect::<Vec<_>>()
    });
    let mut old = StorySnapshot::capture(&live, None);
    for (at, size) in [(32, 1), (33, 4), (66, 76), (1, 2), (212, 1)] {
        let before = old.to_value();
        live["nodes"][at - 1]["goto"] = json!(format!("batch{at}_0"));
        live["nodes"].as_array_mut().unwrap().splice(
            at..at,
            (0..size).map(|i| json!({"id":format!("batch{at}_{i}"),"type":"wait","seconds":1})),
        );
        let new = old.with_insertion(&live, at, size).unwrap();
        assert_eq!(old.to_value(), before);
        assert_eq!(new.to_value(), live);
        assert_eq!(new, StorySnapshot::capture(&live, None));
        let mut history = live.clone();
        assert!(old.restore_blocks(&new, &mut history));
        assert_eq!(history, before);
        assert!(new.restore_blocks(&old, &mut history));
        assert_eq!(history, live);
        let old_blocks = old.nodes.as_ref().unwrap();
        let shared = old_blocks
            .iter()
            .filter(|old| {
                new.nodes
                    .as_ref()
                    .unwrap()
                    .iter()
                    .any(|current| Arc::ptr_eq(old, current))
            })
            .count();
        assert_eq!(shared, old_blocks.len() - 1);
        old = new;
    }
}

// Fast path for a raw editor that only knows the changed chapter. Inspect
// every block once; a single presentation change needs no ID index or split.
fn capture_local_edit(before: &StorySnapshot, live: &mut Value) -> Option<StorySnapshot> {
    if before.nodes.is_none()
        || before.fields.get("vanilla_import").is_some()
        || before.fields.get("vanilla_patch").is_some()
        || live["nodes"].as_array()?.len() != before.snapshot_rows()
        || !before.same_fields(live)
    {
        return None;
    }
    let mut after = StorySnapshot::capture(live, Some(before));
    if *before == after {
        return Some(after);
    }
    let (index, node) = before.only_preview_edit(&after)?;
    if recordings::voiced(node) {
        let edited = &mut live["nodes"][index];
        recordings::reconcile(before.step(index)?, edited);
        after.replace(index, edited)?;
    }
    Some(after)
}

fn changed_stories(
    left: &BTreeMap<String, Arc<StorySnapshot>>,
    right: &mut lom_core::project::Stories,
) -> Option<BTreeMap<String, Arc<StorySnapshot>>> {
    let changes = right.take_changes();
    if let Some(ids) = changes.as_ref().filter(|_| left.len() == right.len()) {
        let id = ids.first()?;
        if ids.len() == 1 {
            if let Some((before, live)) = left.get(id).zip(right.get_mut(id)) {
                if let Some(after) = capture_local_edit(before, live) {
                    let _ = right.take_changes();
                    if **before == after {
                        return None;
                    }
                    let mut updated = left.clone();
                    updated.insert(id.clone(), Arc::new(after));
                    return Some(updated);
                }
            }
        }
    }
    // Existing projects without a recording snapshot acquire it on the
    // first edit of that recorded line, never simply by opening the document.
    let edited = changes
        .as_ref()
        .map(|ids| ids.iter().cloned().collect::<Vec<_>>())
        .unwrap_or_else(|| right.keys().cloned().collect());
    for id in edited {
        // Normalize pasted legacy steps, merged chapters and recovered drafts
        // in the same history entry as the edit that introduced them.
        if let Some(story) = right.get_mut(&id) {
            lom_core::native_instructions::split_imported_actions(story);
        }
        let Some(old) = left.get(&id).and_then(|s| s.nodes.as_ref()) else {
            continue;
        };
        let Some(nodes) = right.get_mut(&id).and_then(|s| s["nodes"].as_array_mut()) else {
            continue;
        };
        if !nodes.iter().any(recordings::voiced) {
            continue;
        }
        let index = old
            .iter()
            .flat_map(|b| b.iter())
            .filter_map(|n| Some((n["id"].as_str()?, n)))
            .collect::<BTreeMap<_, _>>();
        for n in nodes.iter_mut().filter(|n| recordings::voiced(n)) {
            if let Some(prev) = n["id"].as_str().and_then(|id| index.get(id)) {
                recordings::reconcile(prev, n);
            }
        }
    }
    let _ = right.take_changes();
    let mut next = (left.len() != right.len()).then(|| left.clone());
    let candidates: Box<dyn Iterator<Item = &String> + '_> = match &changes {
        Some(changes) => Box::new(changes.iter()),
        None => Box::new(right.keys()),
    };
    for id in candidates {
        let Some(story) = right.get(id) else {
            if left.contains_key(id) {
                next.get_or_insert_with(|| left.clone()).remove(id);
            }
            continue;
        };
        let previous = left.get(id).map(Arc::as_ref);
        let captured = StorySnapshot::capture(story, previous);
        if previous != Some(&captured) {
            next.get_or_insert_with(|| left.clone())
                .insert(id.clone(), Arc::new(captured));
        }
    }
    if let Some(stories) = &mut next {
        stories.retain(|id, _| right.contains_key(id));
    }
    next
}

impl crate::forms::RowEdit {
    fn apply(self, story: &mut Value, id: &str, old_group: &Value, new_group: &Value) {
        let Some(translations) = story["localization"]["translations"].as_object_mut() else {
            return;
        };
        for catalog in translations.values_mut().filter_map(Value::as_object_mut) {
            match self {
                Self::PromoteBonus => {
                    for field in ["name", "status"] {
                        if let Some(value) = catalog.remove(&format!("{id}.bonus_{field}")) {
                            catalog.insert(format!("{id}.modifiers.0.{field}"), value);
                        }
                    }
                }
                Self::UseAddress => address::sync_translations(catalog, id, old_group, new_group),
                Self::RemoveAddress => {
                    let fallback = old_group["fallback"].as_str().unwrap_or_default();
                    let prefix = format!("{id}.address.");
                    let word = catalog.get(&format!("{prefix}fallback")).and_then(Value::as_str)
                        .unwrap_or(fallback).to_owned();
                    if let Some(Value::String(text)) = catalog.get_mut(&format!("{id}.text")) {
                        *text = text.replace(lom_core::address::TOKEN, &word);
                    }
                    catalog.retain(|key, _| !key.starts_with(&prefix));
                }
                Self::Swap(field, from, _) | Self::Remove(field, from) => {
                    let prefix = format!("{id}.{field}.");
                    // Extract before reinserting. Swaps and shifts may target a key
                    // that is still occupied in the old catalog.
                    let mut moved = Vec::new();
                    catalog.retain(|key, value| {
                        let Some((row, suffix)) = key.strip_prefix(&prefix)
                            .and_then(|path| path.split_once('.')) else { return true };
                        let Ok(row) = row.parse::<usize>() else { return true };
                        let index = match self {
                            Self::Swap(_, _, to) if row == from => to,
                            Self::Swap(_, _, to) if row == to => from,
                            Self::Remove(_, _) if row == from => return false,
                            Self::Remove(_, _) if row > from => row - 1,
                            _ => return true,
                        };
                        moved.push((format!("{prefix}{index}.{suffix}"), value.take()));
                        false
                    });
                    catalog.extend(moved);
                }
            }
        }
    }
}

#[test]
fn localized_edits_migrate_the_old_bonus_and_shift_only_the_expected_rows() {
    use crate::forms::RowEdit;
    let mut story = json!({"localization":{"translations":{"cht":{
        "roll.bonus_name":"心相","roll.bonus_status":"平靜","roll.bands.2.text":"成了",
        "line.cues.1.word":"鈴","line.address.rules.1.text":"師兄",
        "line.address.fallback":"少俠","line.text":"【当前称呼】，請聽。"
    }}}});
    RowEdit::PromoteBonus.apply(&mut story, "roll", &Value::Null, &Value::Null);
    RowEdit::Swap("modifiers", 0, 1).apply(&mut story, "roll", &Value::Null, &Value::Null);
    RowEdit::Remove("bands", 1).apply(&mut story, "roll", &Value::Null, &Value::Null);
    RowEdit::Remove("cues", 0).apply(&mut story, "line", &Value::Null, &Value::Null);
    RowEdit::Swap("address.rules", 0, 1).apply(&mut story, "line", &Value::Null, &Value::Null);
    let t = &story["localization"]["translations"]["cht"];
    assert_eq!(t["roll.modifiers.1.name"], "心相");
    assert_eq!(t["roll.modifiers.1.status"], "平靜");
    assert_eq!(t["roll.bands.1.text"], "成了");
    assert_eq!(t["line.cues.0.word"], "鈴");
    assert_eq!(t["line.address.rules.0.text"], "師兄");
    RowEdit::RemoveAddress.apply(&mut story, "line", &json!({"fallback":"少侠"}), &Value::Null);
    let t = &story["localization"]["translations"]["cht"];
    assert_eq!(t["line.text"], "少俠，請聽。");
    assert_eq!(t.as_object().unwrap().len(), 5);
}

impl App {
    // Most edits may change IDs, labels, branching, or the current source.
    // Only a known, single presentation change can reuse graph geometry.
    pub(super) fn invalidate_document(&mut self) {
        self.document_revision = self.document_revision.wrapping_add(1);
        self.graph_layout_revision = self.document_revision;
    }

    pub(super) fn replace_authored_step(
        &mut self,
        mut node: Value,
        edit: Option<crate::forms::RowEdit>,
    ) {
        // Account for other writes first. Only the assignment below can be
        // pending when we consume the change record for this chapter.
        self.track();
        let index = self.selected;
        let Some(previous) = self
            .project
            .stories
            .get(&self.current)
            .and_then(|s| s["nodes"].get(index))
        else {
            return;
        };
        if previous["type"] == "choice" {
            if let Some(error) = echo::removing(
                &self.project,
                &self.current,
                std::iter::once(previous),
                Some(&node),
            ) {
                self.error = Some(error);
                return;
            }
        }
        recordings::reconcile(previous, &mut node);
        if let Some(edit) = edit.filter(|_| self.story()["localization"]["translations"].is_object()) {
            let id = previous["id"].as_str().unwrap_or_default().to_owned();
            let old_group = previous["address"].clone();
            if let Some(story) = self.project.stories.get_mut(&self.current) {
                // Keep the localized catalog and its source in a single undo entry.
                edit.apply(story, &id, &old_group, &node["address"]);
                story["nodes"][index] = node;
                self.track();
            }
            return;
        }
        if same_json(previous, &node) {
            return;
        }
        let chapter = self.current.clone();
        self.authoring_lab.remember_edit(&chapter, previous, &node);
        self.prepare_step_change(&chapter, index);
        let Some(previous) = self.swap_step(&chapter, index, node) else {
            return;
        };
        self.begin_step_change(chapter, index, previous);
        self.finish_step_change();
    }

    fn prepare_step_change(&mut self, chapter: &str, index: usize) {
        if matches!(&self.pending_history, Some(Entry::Step { chapter: id, index: i, .. }) if id != chapter || *i != index)
        {
            self.expand_pending_step();
        }
    }

    fn begin_step_change(&mut self, chapter: String, index: usize, node: Value) {
        if self.pending_history.is_none() {
            self.pending_history = Some(Entry::Step {
                chapter,
                index,
                node,
            });
            self.redo.clear();
        }
    }

    fn finish_step_change(&mut self) {
        self.auto = false;
        self.preview_elapsed = None;
        self.document_dirty = self.last != self.saved;
        self.last_edit = Instant::now();
        self.needs_compile = true;
    }

    fn expand_pending_step(&mut self) {
        if let Some(Entry::Step {
            chapter,
            index,
            node,
        }) = &self.pending_history
        {
            let mut original = self.last.clone();
            if original
                .stories
                .get_mut(chapter)
                .and_then(|story| Arc::make_mut(story).replace(*index, node))
                .is_some()
            {
                self.pending_history = Some(Entry::Document(Box::new(original)));
            }
        }
    }

    // Used in both directions. History already contains reconciled recordings,
    // so restoring a displaced node must not re-run the authoring transforms.
    fn swap_step(&mut self, chapter: &str, index: usize, node: Value) -> Option<Value> {
        let story = self.project.stories.get_mut(chapter)?;
        let reuse = step_reuse(story, story["nodes"].get(index)?, &node);
        let snapshot = self.last.stories.get_mut(chapter)?;
        Arc::make_mut(snapshot).replace(index, &node)?;
        let previous = std::mem::replace(&mut story["nodes"][index], node);
        let revision = self.document_revision;
        if reuse.update_step
            && chapter == self.current
            && self.trial_line.is_none()
            && (self.preview_location.0.is_empty() || self.preview_location.0 == chapter)
        {
            self.preview
                .update_line(index, &story["nodes"][index], revision);
        }
        let _ = self.project.stories.take_changes();
        if reuse.same_route {
            self.document_revision = revision.wrapping_add(1);
        } else {
            self.invalidate_document();
        }
        if let Some((saved, view)) = &mut self.chapter_view {
            if *saved == revision && (reuse.same_id || view.chapter != chapter) {
                *saved = self.document_revision;
            }
        }
        self.catalog.invalidate_step_index();
        Some(previous)
    }

    pub(super) fn step_search(&mut self, query: &str) -> Arc<Vec<(String, usize)>> {
        if let Some(search) = &self.step_search {
            if search.query == query && search.revision == self.document_revision {
                return search.results.clone();
            }
        }
        let mut results = Vec::new();
        for (id, story) in &self.project.stories {
            let Some(nodes) = story["nodes"].as_array() else {
                continue;
            };
            let flag_hits: BTreeSet<_> =
                crate::game_flags::find_steps(&self.catalog.data, nodes, query)
                    .into_iter()
                    .map(|(index, _, _, _)| index)
                    .collect();
            results.extend(nodes.iter().enumerate().filter_map(|(index, node)| {
                (flag_hits.contains(&index)
                    || node.to_string().to_lowercase().contains(query)
                    || node["type"] == "native_action"
                        && self.catalog.node_label(node).to_lowercase().contains(query))
                    .then(|| (id.clone(), index))
            }));
        }
        let results = Arc::new(results);
        self.step_search = Some(StepSearch {
            query: query.to_owned(),
            revision: self.document_revision,
            results: results.clone(),
        });
        results
    }
    pub(super) fn chapter_view(&mut self) -> Arc<ChapterView> {
        if let Some((revision, view)) = &mut self.chapter_view {
            if view.chapter == self.current {
                if *revision == self.document_revision {
                    return view.clone();
                }
                let story = self
                    .project
                    .stories
                    .get(&self.current)
                    .unwrap_or(&Value::Null);
                if view.sections == story["_editor"]["sections"]
                    && story["nodes"].as_array().is_some_and(|nodes| {
                        nodes.len() == view.ids.len()
                            && nodes
                                .iter()
                                .zip(&view.ids)
                                .all(|(node, id)| node["id"].as_str() == Some(id.as_str()))
                    })
                {
                    // The live IDs can temporarily match an older view between
                    // two writes. Only promote it for the recorded revision if
                    // the actual snapshot agrees too.
                    if self
                        .last
                        .stories
                        .get(&self.current)
                        .is_some_and(|baseline| {
                            baseline.matches_directory(&view.ids, &view.sections)
                        })
                    {
                        *revision = self.document_revision;
                    }
                    return view.clone();
                }
            }
        }
        let story = self.story();
        let ids: Vec<_> = story["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|n| n["id"].as_str().map(str::to_owned))
            .collect();
        let tracked_ids = story["nodes"]
            .as_array()
            .is_some_and(|nodes| nodes.len() == ids.len())
            && self
                .last
                .stories
                .get(&self.current)
                .is_some_and(|baseline| {
                    baseline.matches_directory(&ids, &story["_editor"]["sections"])
                });
        let view = Arc::new(ChapterView {
            chapter: self.current.clone(),
            sections: story["_editor"]["sections"].clone(),
            ids,
            id_set: Default::default(),
            rows: authoring::section_rows(story),
            sections_error: authoring::validate_sections(story)
                .err()
                .map(crate::error_ui::capture),
        });
        // A caller can request a view between raw writes, then revert them
        // before track() without advancing the revision. Never cache that view.
        if tracked_ids {
            self.chapter_view = Some((self.document_revision, view.clone()));
        }
        view
    }
    pub(super) fn dirty(&self) -> bool {
        self.document_dirty
            || self.asset_dirty
            || self.content_panel.has_pending()
            || self.advanced.has_pending()
            || self.has_dev_draft()
    }
    pub(super) fn mark_saved(&mut self) {
        self.saved = self.last.clone();
        self.document_dirty = false;
    }
    pub(super) fn is_vanilla_patch(&self) -> bool {
        self.project
            .stories
            .get(&self.current)
            .is_some_and(|story| story.get("vanilla_patch").is_some())
    }
    pub(super) fn story(&self) -> &Value {
        static EMPTY: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| json!({"nodes":[]}));
        self.project.stories.get(&self.current).unwrap_or(&EMPTY)
    }
    pub(super) fn flush(&mut self) {
        if let Some(s) = self.pending_history.take() {
            self.undo.push(s);
            if self.undo.len() > 100 {
                self.undo.remove(0);
            }
            // A step delta retains no asset map or media. Only a document
            // transition can change which resident bytes are still pinned.
            if matches!(self.undo.last(), Some(Entry::Step { .. })) {
                return;
            }
            // Count resident payloads retained by undo, not disk references or
            // asset bytes already shared with the live or saved snapshot.
            const MAX_UNDO_ASSET_BYTES: usize = 256 * 1024 * 1024;
            let mut maps = BTreeSet::from([Arc::as_ptr(&self.last.assets), Arc::as_ptr(&self.saved.assets)]);
            let mut seen: BTreeSet<_> = self.last.assets.values().chain(self.saved.assets.values())
                .filter_map(|asset| asset.resident().map(|(key, _)| key)).collect();
            let mut bytes = 0;
            let keep = self.undo.iter().rev()
                .take_while(|entry| {
                    let Entry::Document(snapshot) = entry else {
                        return true;
                    };
                    if maps.insert(Arc::as_ptr(&snapshot.assets)) {
                        bytes += snapshot.assets.values().filter_map(|asset| asset.resident())
                            .filter_map(|(key, bytes)| seen.insert(key).then_some(bytes)).sum::<usize>();
                    }
                    bytes <= MAX_UNDO_ASSET_BYTES
                })
                .count();
            self.undo.drain(..self.undo.len() - keep);
        }
    }
    fn advance_chapter_caches(&mut self, current: &Snapshot, allow_preview: bool) -> Option<Entry> {
        let (before, after) = self
            .last
            .stories
            .get(&self.current)
            .zip(current.stories.get(&self.current))?;
        if let Some((revision, view)) = &mut self.chapter_view {
            if *revision == self.document_revision
                && view.chapter == self.current
                && view.still_valid(before, after)
            {
                *revision = self.document_revision.wrapping_add(1);
            }
        }
        // The preview cache is revisioned by the whole project. A chapter
        // switch or another simultaneous write must use normal synchronization.
        if !allow_preview
            || before.fields["id"] != self.current
            || Arc::ptr_eq(before, after)
            || self.last.stories.len() != current.stories.len()
            || self.last.stories.iter().any(|(id, story)| {
                id != &self.current
                    && current
                        .stories
                        .get(id)
                        .is_none_or(|s| !Arc::ptr_eq(story, s))
            })
        {
            return None;
        }
        let (index, node) = before.only_preview_edit(after)?;
        if self.preview_location.0 == self.current && self.trial_line.is_none() {
            self.preview
                .update_line(index, node, self.document_revision);
        }
        Some(Entry::Step {
            chapter: self.current.clone(),
            index,
            node: before.step(index)?.clone(),
        })
    }
    pub(super) fn track(&mut self) {
        // Asset editors report actual mutations. Comparing every image/audio byte
        // on every UI frame makes even an unchanged large project stall.
        self.asset_dirty = false;
        let assets_changed = !self.last.assets.same_index(&self.project.assets)
            && *self.last.assets != self.project.assets;
        let stories_changed = changed_stories(&self.last.stories, &mut self.project.stories);
        let other_changes = self.last.manifest != self.project.manifest
            || self.last.scenario != self.project.scenario
            || self.last.paths != self.project.paths
            || assets_changed;
        if other_changes || stories_changed.is_some() {
            let current = Snapshot {
                manifest: self.project.manifest.clone(),
                scenario: self.project.scenario.clone(),
                stories: stories_changed.unwrap_or_else(|| self.last.stories.clone()),
                paths: self.project.paths.clone(),
                assets: if assets_changed {
                    std::sync::Arc::new(self.project.assets.clone())
                } else {
                    self.last.assets.clone()
                },
            };
            if let Some(Entry::Step {
                chapter,
                index,
                node,
            }) = self.advance_chapter_caches(&current, !other_changes)
            {
                self.prepare_step_change(&chapter, index);
                self.begin_step_change(chapter, index, node);
                self.document_revision = self.document_revision.wrapping_add(1);
                self.last = current;
                self.catalog.invalidate_step_index();
                self.finish_step_change();
            } else {
                self.invalidate_document();
                self.record_change(current);
            }
        }
        if self.last_edit.elapsed() > Duration::from_millis(650) {
            self.flush();
        }
    }
    /// Called immediately after a known insertion, with earlier writes tracked.
    /// Compound legacy instructions can change multiple rows and use track().
    pub(super) fn track_insertion(&mut self, at: usize, count: usize) {
        let Some(chapter) = self
            .last
            .stories
            .get(&self.current)
            .and_then(|old| old.with_insertion(self.story(), at, count))
        else {
            self.track();
            return;
        };
        let mut current = self.last.clone();
        current
            .stories
            .insert(self.current.clone(), Arc::new(chapter));
        let _ = self.project.stories.take_changes();
        if self.trial_line.is_none() && self.preview_location.0 == self.current {
            self.preview
                .note_insertion(at, count, self.document_revision);
        }
        let previous_revision = self.document_revision;
        let previous_layout = self.graph_layout_revision;
        self.invalidate_document();
        if let Some(inserted) = self.project.stories[&self.current]["nodes"]
            .as_array()
            .and_then(|nodes| nodes.get(at..at + count))
        {
            if let Some((revision, view)) = &mut self.chapter_view {
                if *revision == previous_revision
                    && view.chapter == self.current
                    && Arc::get_mut(view).is_some_and(|v| v.insert_rows(at, inserted))
                {
                    *revision = self.document_revision;
                }
            }
            // The predecessor is only relinked. Ordinary inserted rows cannot
            // change bindings or expressions used by native branch captions.
            if let Some((chapter, revision)) = &mut self.live_branch_labels {
                if chapter == &self.current
                    && *revision == previous_layout
                    && inserted
                        .iter()
                        .all(|n| n["type"] != "native_branch" && n.get("operations").is_none())
                {
                    *revision = self.graph_layout_revision;
                }
            }
        }
        self.record_change(current);
    }

    fn record_change(&mut self, current: Snapshot) {
        self.auto = false;
        self.preview_elapsed = None;
        if current.assets != self.last.assets {
            self.catalog.sync_assets(&self.project.assets);
        }
        self.catalog.development_library = self.project.manifest["development_library"].clone();
        self.catalog.sync_story_titles(&self.project.stories);
        self.expand_pending_step();
        let previous = std::mem::replace(&mut self.last, current);
        if self.pending_history.is_none() {
            self.pending_history = Some(Entry::Document(Box::new(previous)));
            self.redo.clear();
        }
        self.document_dirty = self.last != self.saved;
        self.last_edit = Instant::now();
        self.needs_compile = true;
    }
    pub(super) fn restore(&mut self, s: Snapshot) {
        let _ = self.advance_chapter_caches(&s, false);
        self.invalidate_document();
        self.preview.cancel_layout_drag();
        self.content_panel.reset();
        self.advanced.reset();
        self.project
            .stories
            .retain(|id, _| s.stories.contains_key(id));
        for (id, story) in &s.stories {
            if let Some(previous) = self.last.stories.get(id) {
                if Arc::ptr_eq(previous, story)
                    || self
                        .project
                        .stories
                        .get_mut(id)
                        .is_some_and(|live| story.restore_blocks(previous, live))
                {
                    continue;
                }
            }
            self.project.stories.insert(id.clone(), story.to_value());
        }
        self.project.manifest = s.manifest.clone();
        self.project.scenario = s.scenario.clone();
        self.project.paths = s.paths.clone();
        if !std::sync::Arc::ptr_eq(&self.last.assets, &s.assets) {
            self.project.assets = (*s.assets).clone();
            self.catalog.sync_assets(&self.project.assets);
        }
        self.catalog.development_library = self.project.manifest["development_library"].clone();
        self.catalog.sync_story_titles(&self.project.stories);
        self.asset_dirty = false;
        if !self.project.stories.contains_key(&self.current) {
            self.current = self
                .project
                .stories
                .keys()
                .next()
                .cloned()
                .unwrap_or_default();
        }
        self.selected = self.selected.min(
            self.project
                .stories
                .get(&self.current)
                .and_then(|story| story["nodes"].as_array())
                .map(Vec::len)
                .unwrap_or(1)
                .saturating_sub(1),
        );
        self.last = s;
        // All mutations above came directly from this same history snapshot.
        let _ = self.project.stories.take_changes();
        self.document_dirty = self.last != self.saved;
        self.pending_history = None;
        self.needs_compile = true;
        self.multiselect.clear();
        self.selection_anchor = Some((self.current.clone(), self.selected));
    }
    fn step_label(&self, index: usize, previous: &Value, n: &Value) -> String {
        use crate::i18n::{key, message};
        let actor = || {
            n["character"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(|id| preview::character_display_name(&self.project, id))
                .unwrap_or_default()
        };
        let reordered = previous["id"] != n["id"];
        if !reordered && matches!(n["type"].as_str(), Some("offset" | "move")) {
            let verb = if n["type"] == "offset" && previous["scale"] != n["scale"] {
                "history.scale"
            } else {
                "history.move"
            };
            message(verb, &[("actor", actor())])
        } else {
            let detail = if n["type"] == "say" {
                short(n["text"].as_str().unwrap_or(""), 12)
            } else {
                actor()
            };
            let verb = if reordered {
                "history.reorder"
            } else {
                "history.edit"
            };
            format!(
                "{} {} · {} {}",
                key(verb),
                index + 1,
                self.catalog.label(n["type"].as_str().unwrap_or("")),
                detail
            )
        }
    }
    pub(super) fn history_label(&self, redo: bool) -> String {
        use crate::i18n::{key, message};
        let action = tr(if redo { "重做" } else { "撤销" });
        let entry = if redo {
            self.redo.last()
        } else {
            self.pending_history.as_ref().or_else(|| self.undo.last())
        };
        let (before, after) = match entry {
            None => return action,
            Some(Entry::Step {
                chapter,
                index,
                node,
            }) => {
                let Some(current) = self
                    .project
                    .stories
                    .get(chapter)
                    .and_then(|s| s["nodes"].get(*index))
                else {
                    return action;
                };
                let (old, new) = if redo {
                    (current, node)
                } else {
                    (node, current)
                };
                return format!("{action} · {}", self.step_label(*index, old, new));
            }
            Some(Entry::Document(snapshot)) if redo => (&self.last, snapshot.as_ref()),
            Some(Entry::Document(snapshot)) => (snapshot.as_ref(), &self.last),
        };
        let subject = if !before.assets.same_index(&after.assets) && before.assets != after.assets {
            key("history.media")
        } else if before.scenario != after.scenario {
            key("history.events")
        } else if before.manifest != after.manifest {
            key("history.work")
        } else if before.stories.len() != after.stories.len() {
            key("history.chapter")
        } else if let Some((id, b)) = after
            .stories
            .iter()
            .find(|(id, b)| before.stories.get(*id).is_none_or(|a| !Arc::ptr_eq(a, b)))
        {
            if let Some((a, b)) = before
                .stories
                .get(id)
                .and_then(|a| a.nodes.as_ref())
                .zip(b.nodes.as_ref())
            {
                let old = a.iter().map(|v| v.len()).sum::<usize>();
                let new = b.iter().map(|v| v.len()).sum::<usize>();
                let iter = || b.iter().flat_map(|block| block.iter());
                let first = common_prefix(a, b);
                let old_iter = || a.iter().flat_map(|block| block.iter());
                let actor = |node: &Value| {
                    node["character"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .map(|id| preview::character_display_name(&self.project, id))
                        .unwrap_or_default()
                };
                if old > new {
                    message("history.remove", &[("n", (old - new).to_string())])
                } else if new > old {
                    // A stage drag may also rewire its predecessor. Count the
                    // newly inserted IDs, skipping the edited predecessor.
                    let at = first + old_iter()
                        .skip(first)
                        .zip(iter().skip(first))
                        .take_while(|(left, right)| left["id"] == right["id"])
                        .count();
                    let count = new - old;
                    let mut inserted = iter().skip(at).take(count);
                    if let Some(n) = inserted.clone().next().filter(|n| {
                        count == 1 && matches!(n["type"].as_str(), Some("offset" | "move"))
                    }) {
                        message("history.move", &[("actor", actor(n))])
                    } else {
                        let kind = if inserted.all(|node| node["type"] == "say") {
                            "history.lines"
                        } else {
                            "history.add"
                        };
                        message(kind, &[("n", count.to_string())])
                    }
                } else if let Some((previous, n)) = old_iter().nth(first).zip(iter().nth(first)) {
                    self.step_label(first, previous, n)
                } else {
                    format!("{} {id}", key("history.chapter"))
                }
            } else {
                format!("{} {id}", key("history.chapter"))
            }
        } else {
            key("history.work")
        };
        format!("{action} · {subject}")
    }
    fn exchange(&mut self, entry: Entry) -> Option<Entry> {
        match entry {
            Entry::Document(snapshot) => {
                let current = self.last.clone();
                self.restore(*snapshot);
                Some(Entry::Document(Box::new(current)))
            }
            Entry::Step {
                chapter,
                index,
                node,
            } => {
                let previous = self.swap_step(&chapter, index, node)?;
                self.preview.cancel_layout_drag();
                self.content_panel.reset();
                self.advanced.reset();
                self.document_dirty = self.last != self.saved;
                self.needs_compile = true;
                self.multiselect.clear();
                self.selection_anchor = Some((self.current.clone(), self.selected));
                Some(Entry::Step {
                    chapter,
                    index,
                    node: previous,
                })
            }
        }
    }
    pub(super) fn undo(&mut self) {
        crate::editor_log::operation!("steps.undo");
        if !self.apply_pending_drafts() {
            return;
        }
        self.track();
        self.flush();
        if let Some(inverse) = self.undo.pop().and_then(|entry| self.exchange(entry)) {
            self.redo.push(inverse);
            self.status = "已撤销".into();
        }
    }
    pub(super) fn redo(&mut self) {
        crate::editor_log::operation!("steps.redo");
        if !self.apply_pending_drafts() {
            return;
        }
        self.track();
        self.flush();
        if let Some(inverse) = self.redo.pop().and_then(|entry| self.exchange(entry)) {
            self.undo.push(inverse);
            self.status = "已重做".into();
        }
    }
}
