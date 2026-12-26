//! Document snapshots, dirty state and undo/redo.
use super::*;
use crate::json::same as same_json;
use std::sync::Arc;

// Share small node blocks between edits. Contiguous values keep large-chapter
// comparisons fast without copying whole chapters into each undo entry.
const SNAPSHOT_BLOCK: usize = 32;
pub(super) struct ChapterView {
    chapter: String,
    sections: Value,
    pub(super) ids: Vec<String>,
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
pub(super) struct StorySnapshot {
    fields: Arc<Value>,
    nodes: Option<SnapshotBlocks>,
    origins: Option<SnapshotBlocks>,
}

fn same_block(old: &[Value], current: &[Value]) -> bool {
    old.len() == current.len() && old.iter().zip(current).all(|(a, b)| same_json(a, b))
}

fn capture_blocks(nodes: &[Value], old: &[Arc<Vec<Value>>]) -> Vec<Arc<Vec<Value>>> {
    let mut start = 0;
    if old.iter().map(|block| block.len()).sum::<usize>() == nodes.len() {
        return old
            .iter()
            .map(|block| {
                let current = &nodes[start..start + block.len()];
                start += block.len();
                if same_block(block, current) {
                    block.clone()
                } else {
                    Arc::new(current.to_vec())
                }
            })
            .collect();
    }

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

fn share_blocks(values: &[Value], old: Option<&SnapshotBlocks>) -> SnapshotBlocks {
    let next = capture_blocks(values, old.map_or(&[], |blocks| blocks.as_slice()));
    if let Some(old) = old.filter(|old| {
        old.len() == next.len() && old.iter().zip(&next).all(|(a, b)| Arc::ptr_eq(a, b))
    }) {
        return old.clone();
    }
    Arc::new(next)
}

fn same_array(blocks: &SnapshotBlocks, values: &[Value]) -> bool {
    blocks.iter().map(|block| block.len()).sum::<usize>() == values.len()
        && blocks
            .iter()
            .flat_map(|block| block.iter())
            .zip(values)
            .all(|(a, b)| same_json(a, b))
}

fn materialize_blocks(blocks: &SnapshotBlocks) -> Value {
    Value::Array(
        blocks
            .iter()
            .flat_map(|block| block.iter().cloned())
            .collect(),
    )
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

impl StorySnapshot {
    fn replacing(&self, mut index: usize, node: &Value) -> Option<Self> {
        // Inserting nodes can leave a partial block in the middle, so the
        // index cannot be obtained by simple division by SNAPSHOT_BLOCK.
        let mut next = self.clone();
        for block in Arc::make_mut(next.nodes.as_mut()?) {
            if index < block.len() {
                Arc::make_mut(block)[index] = node.clone();
                return Some(next);
            }
            index -= block.len();
        }
        None
    }
    pub(super) fn capture(story: &Value, previous: Option<&Self>) -> Self {
        let Some(nodes) = story.get("nodes").and_then(Value::as_array) else {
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

    fn same(&self, story: &Value) -> bool {
        let Some(nodes) = &self.nodes else {
            return same_json(&self.fields, story);
        };
        let Some(current) = story.get("nodes").and_then(Value::as_array) else {
            return false;
        };
        self.same_fields(story)
            && same_array(nodes, current)
            && match (&self.origins, story["vanilla_import"]["origins"].as_array()) {
                (Some(blocks), Some(current)) => same_array(blocks, current),
                (None, None) => true,
                _ => false,
            }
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
    pub(super) fn to_value(&self) -> Value {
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
fn insert_snapshots_share_source_and_unchanged_blocks_across_shifted_indices() {
    let mut story = json!({
        "id":"main","start":"n0","vanilla_import":{"schema":2,"target":"chapter","origins":
            (0..96).map(|n| json!({"code":format!("original source {n}"),"node":{"goto":format!("n{}",n+1)}})).collect::<Vec<_>>()
        },
        "nodes": (0..96).map(|n| json!({"id":format!("n{n}"), "type":"say"})).collect::<Vec<_>>()
    });
    let original = StorySnapshot::capture(&story, None);
    story["nodes"]
        .as_array_mut()
        .unwrap()
        .insert(35, json!({"id":"inserted","type":"say"}));
    story["vanilla_import"]["origins"][34]["node"]["goto"] = json!("inserted");
    let inserted = StorySnapshot::capture(&story, Some(&original));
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

fn changed_stories(
    left: &BTreeMap<String, Arc<StorySnapshot>>,
    right: &mut lom_core::project::Stories,
) -> Option<BTreeMap<String, Arc<StorySnapshot>>> {
    let changes = right.take_changes();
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
        if left.get(id).is_none_or(|old| !old.same(story)) {
            next.get_or_insert_with(|| left.clone()).insert(
                id.clone(),
                Arc::new(StorySnapshot::capture(story, left.get(id).map(Arc::as_ref))),
            );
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

    pub(super) fn replace_authored_step(&mut self, mut node: Value, edit: Option<crate::forms::RowEdit>) {
        // Account for other writes first. Only the assignment below can be
        // pending when we consume the change record for this chapter.
        self.track();
        let index = self.selected;
        let Some(previous) = self.story()["nodes"].get(index) else {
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
        let same_id = previous["id"] == node["id"];
        let same_route = same_id
            && previous["type"] == node["type"]
            && matches!(
                node["type"].as_str(),
                Some("say" | "parallel" | "show" | "move" | "offset" | "face" | "wait")
            )
            && previous["goto"] == node["goto"]
            && previous["operations"] == node["operations"]
            && self.story().get("vanilla_import").is_none();
        // Effects can change the simulation mode for the whole chapter.
        let update_step = same_route
            && ![previous, &node].into_iter().any(|n| {
                lom_core::parallel::actions(n)
                    .iter()
                    .any(|a| matches!(a["type"].as_str(), Some("effect" | "render_priority")))
            });
        let snapshot = self
            .last
            .stories
            .get(&self.current)
            .and_then(|old| old.replacing(index, &node));
        let Some(story) = self.project.stories.get_mut(&self.current) else {
            return;
        };
        self.authoring_lab
            .remember_edit(&self.current, &story["nodes"][index], &node);
        story["nodes"][index] = node;
        let Some(snapshot) = snapshot else {
            self.track();
            return;
        };
        let revision = self.document_revision;
        if update_step {
            self.preview
                .update_line(index, &story["nodes"][index], revision);
        }
        let _ = self.project.stories.take_changes();
        let mut current = self.last.clone();
        current
            .stories
            .insert(self.current.clone(), Arc::new(snapshot));
        if same_route {
            self.document_revision = revision.wrapping_add(1);
        } else {
            self.invalidate_document();
        }
        if same_id {
            if let Some((saved, view)) = &mut self.chapter_view {
                if view.chapter == self.current && *saved == revision {
                    *saved = self.document_revision;
                }
            }
        }
        self.record_change(current);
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
                    // A prose/action edit does not change the sidebar's row
                    // structure. Rebuilding grouped rows scans chapter bounds
                    // repeatedly and used to block every typed character.
                    *revision = self.document_revision;
                    return view.clone();
                }
            }
        }
        let story = self.story();
        let view = Arc::new(ChapterView {
            chapter: self.current.clone(),
            sections: story["_editor"]["sections"].clone(),
            ids: story["nodes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|n| n["id"].as_str().map(str::to_owned))
                .collect(),
            rows: authoring::section_rows(story),
            sections_error: authoring::validate_sections(story)
                .err()
                .map(crate::error_ui::capture),
        });
        self.chapter_view = Some((self.document_revision, view.clone()));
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
            // Count resident payloads retained by undo, not disk references or
            // asset bytes already shared with the live or saved snapshot.
            const MAX_UNDO_ASSET_BYTES: usize = 256 * 1024 * 1024;
            let mut maps = BTreeSet::from([Arc::as_ptr(&self.last.assets), Arc::as_ptr(&self.saved.assets)]);
            let mut seen: BTreeSet<_> = self.last.assets.values().chain(self.saved.assets.values())
                .filter_map(|asset| asset.resident().map(|(key, _)| key)).collect();
            let mut bytes = 0;
            let keep = self.undo.iter().rev()
                .take_while(|snapshot| {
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
    pub(super) fn track(&mut self) {
        // Asset editors report actual mutations. Comparing every image/audio byte
        // on every UI frame makes even an unchanged large project stall.
        self.asset_dirty = false;
        let assets_changed = !self.last.assets.same_index(&self.project.assets)
            && *self.last.assets != self.project.assets;
        let stories_changed = changed_stories(&self.last.stories, &mut self.project.stories);
        if self.last.manifest != self.project.manifest
            || self.last.scenario != self.project.scenario
            || stories_changed.is_some()
            || self.last.paths != self.project.paths
            || assets_changed
        {
            self.invalidate_document();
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
            self.record_change(current);
        }
        if self.last_edit.elapsed() > Duration::from_millis(650) {
            self.flush();
        }
    }
    fn record_change(&mut self, current: Snapshot) {
        self.auto = false;
        self.preview_elapsed = None;
        if current.assets != self.last.assets {
            self.catalog.sync_assets(&self.project.assets);
        }
        self.catalog.development_library = self.project.manifest["development_library"].clone();
        self.catalog.sync_story_titles(&self.project.stories);
        if self.pending_history.is_none() {
            self.pending_history = Some(self.last.clone());
            self.redo.clear();
        }
        self.last = current;
        self.document_dirty = self.last != self.saved;
        self.last_edit = Instant::now();
        self.needs_compile = true;
    }
    pub(super) fn restore(&mut self, s: Snapshot) {
        self.invalidate_document();
        self.preview.cancel_layout_drag();
        self.content_panel.reset();
        self.advanced.reset();
        self.project
            .stories
            .retain(|id, _| s.stories.contains_key(id));
        for (id, story) in &s.stories {
            if self
                .last
                .stories
                .get(id)
                .is_none_or(|previous| !std::sync::Arc::ptr_eq(previous, story))
            {
                self.project.stories.insert(id.clone(), story.to_value());
            }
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
    pub(super) fn history_label(&self, redo: bool) -> String {
        use crate::i18n::{key, message};
        let action = tr(if redo { "重做" } else { "撤销" });
        let (before, after) = if redo {
            let Some(next) = self.redo.last() else {
                return action;
            };
            (&self.last, next)
        } else {
            let Some(prev) = self.pending_history.as_ref().or_else(|| self.undo.last()) else {
                return action;
            };
            (prev, &self.last)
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
                    let reordered = previous["id"] != n["id"];
                    if !reordered && matches!(n["type"].as_str(), Some("offset" | "move")) {
                        let verb = if n["type"] == "offset" && previous["scale"] != n["scale"] {
                            "history.scale"
                        } else {
                            "history.move"
                        };
                        message(verb, &[("actor", actor(n))])
                    } else {
                        let detail = if n["type"] == "say" {
                            short(n["text"].as_str().unwrap_or(""), 12)
                        } else {
                            actor(n)
                        };
                        let verb = if reordered { "history.reorder" } else { "history.edit" };
                        format!(
                            "{} {} · {} {}",
                            key(verb),
                            first + 1,
                            self.catalog.label(n["type"].as_str().unwrap_or("")),
                            detail
                        )
                    }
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
    pub(super) fn undo(&mut self) {
        if !self.apply_pending_drafts() {
            return;
        }
        self.track();
        self.flush();
        if let Some(s) = self.undo.pop() {
            self.redo.push(self.last.clone());
            self.restore(s);
            self.status = "已撤销".into();
        }
    }
    pub(super) fn redo(&mut self) {
        if !self.apply_pending_drafts() {
            return;
        }
        self.track();
        self.flush();
        if let Some(s) = self.redo.pop() {
            self.undo.push(self.last.clone());
            self.restore(s);
            self.status = "已重做".into();
        }
    }
}
