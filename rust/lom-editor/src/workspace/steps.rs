//! Step selection, insertion, clipboard and reordering.
use super::*;

fn fresh_id(prefix: &str, taken: impl Fn(&str) -> bool) -> String {
    (1..)
        .map(|n| format!("{prefix}{n}"))
        .find(|id| !taken(id))
        .unwrap()
}

impl App {
    pub(super) fn new_story_node(&self, kind: &str) -> Value {
        self.story_node_with_id(kind, self.next_id(kind))
    }
    fn story_node_with_id(&self, kind: &str, id: String) -> Value {
        let mut node = self.catalog.new_node(kind, id);
        if kind == "say" {
            self.authoring_lab
                .inherit_line(self.story(), self.selected, &mut node);
        }
        if kind == "custom_flag_check" {
            let selected = &self.story()["nodes"][self.selected];
            if matches!(selected["type"].as_str(), Some("custom_flag" | "custom_flag_check")) {
                node["key"] = selected["key"].clone();
            }
            if let [next] = lom_core::analysis::successors(self.story(), self.selected).as_slice() {
                node["failure"] = json!(next);
            }
        }
        if kind == "death" {
            node["death_id"] = json!(self.available_death_ids().next().unwrap());
        }
        node
    }

    fn available_death_ids(&self) -> impl Iterator<Item = String> + '_ {
        let used: BTreeSet<_> = self.project.stories.values()
                .flat_map(|story| story["nodes"].as_array().into_iter().flatten())
                .filter_map(|n| match n["type"].as_str()? {
                    "death" => n["death_id"].as_str(),
                    "goto_scene" if n["scene"] == "GameOver" => n["key"].as_str(),
                    _ => None,
                })
                .map(|id| id.trim_start_matches('0'))
                .collect();
        (900001_u64..).map(|id| id.to_string())
            .filter(move |id| !used.contains(id.as_str()))
    }

    pub(super) fn next_id(&self, kind: &str) -> String {
        let s = self.story();
        let ids: std::collections::HashSet<_> = s["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|n| n["id"].as_str())
            .chain(lom_core::authoring_lab::parked_ids(s))
            .collect();
        fresh_id(kind, |s| ids.contains(s))
    }
    pub(super) fn add_node(&mut self, kind: &str) {
        crate::editor_log::operation!("steps.add_node");
        self.add_authored_node(kind, None);
    }
    pub(super) fn add_native_preset(&mut self, preset: &str) {
        if let Some(mut node) = lom_core::native_instructions::preset(preset) {
            node["_editor"]["native_preset"] = json!(preset);
            self.add_authored_node("native_action", Some(node));
        }
    }
    pub(super) fn add_authored_node(&mut self, kind: &str, preset: Option<Value>) {
        if matches!(kind, "native_action" | "native_branch")
            && self.story().get("vanilla_import").is_some()
            && self.story()["vanilla_import"]["schema"] != 2
        {
            self.error = Some(crate::i18n::key("native.palette.structured_required"));
            return;
        }
        if let Err(error) = lom_core::vanilla_import::check_inserted_gameplay(self.story(), kind) {
            self.error = Some(crate::error_ui::capture(error));
            return;
        }
        self.track();
        self.flush();
        let id = {
            let view = self.chapter_view();
            let parked = lom_core::authoring_lab::parked_ids(self.story())
                .collect::<std::collections::HashSet<_>>();
            fresh_id(kind, |s| view.contains_id(s) || parked.contains(s))
        };
        let mut node = self.story_node_with_id(kind, id);
        if let Some(Value::Object(preset)) = preset {
            let fields = node.as_object_mut().unwrap();
            if kind == "develop" && preset.get("library") == Some(&Value::Bool(true)) {
                fields.retain(|field,_| matches!(field.as_str(), "type" | "id"));
            }
            fields.extend(preset);
            if lom_core::native_instructions::returns(&node) {
                node.as_object_mut().unwrap().remove("wait_after");
            }
        }
        if self.story().get("vanilla_import").is_some() {
            if kind == "end" {
                node["resume_original"] = json!(true);
            }
            if kind == "say" {
                node["inherit_dialog"] = json!(true);
            }
        }
        if kind == "say" && self.route_new_dialogue(&node) {
            return;
        }
        let split = lom_core::native_instructions::needs_split(&node);
        let Some(story) = self.project.stories.get_mut(&self.current) else {
            self.error = Some("章节缺少步骤".into());
            return;
        };
        // A freshly authored linear step belongs on the selected route. A
        // physical insert alone would make it unreachable after an explicit
        // jump. Pasted blocks, branch ports and original chapters have their
        // own routing rules.
        let anchor = &story["nodes"][self.selected];
        if story.get("vanilla_import").is_none()
            && story.get("vanilla_patch").is_none()
            && lom_core::authoring_lab::simple_step(anchor)
            && anchor["goto"].as_str().is_some_and(|id| !id.is_empty())
            && lom_core::authoring_lab::simple_step(&node)
            && node["goto"].is_null()
        {
            node["goto"] = anchor["goto"].clone();
            story["nodes"][self.selected]["goto"] = node["id"].clone();
        }
        let previous_len = story["nodes"].as_array().map_or(0, Vec::len);
        match insert_nodes_after(story, self.selected, vec![node]) {
            Ok(at) => {
                self.authoring_lab
                    .remember_add(&self.current, &story["nodes"][at]);
                let count = story["nodes"].as_array().unwrap().len() - previous_len;
                if !split {
                    self.track_insertion(at, count);
                }
                self.selected = at;
                self.multiselect.clear();
                self.selection_anchor = Some((self.current.clone(), at));
                self.center = Center::Node;
                if self.usability.auto_hide_palette {
                    self.steps_panel_open = false;
                }
            }
            Err(error) => self.error = Some(crate::error_ui::capture(error)),
        }
    }
    pub(super) fn selected_indices(&self) -> Vec<usize> {
        let len = self.story()["nodes"].as_array().map_or(0, Vec::len);
        if self.multiselect.is_empty() {
            (self.selected < len)
                .then_some(self.selected)
                .into_iter()
                .collect()
        } else {
            self.multiselect.range(..len).copied().collect()
        }
    }
    pub(super) fn copy(&mut self) {
        crate::editor_log::operation!("steps.copy");
        let s = self.story();
        self.clipboard = self
            .selected_indices()
            .into_iter()
            .filter_map(|i| s["nodes"].get(i).cloned())
            .collect();
        self.authoring_lab
            .remember_clip(&self.current, &self.clipboard);
        self.status = format!("已复制 {} 个节点，可切换章节后粘贴", self.clipboard.len());
    }
    pub(super) fn paste(&mut self) {
        crate::editor_log::operation!("steps.paste");
        if self.clipboard.is_empty() {
            return;
        }
        self.track();
        self.flush();
        let view = self.chapter_view();
        let mut clones = self.clipboard.clone();
        echo::rekey(&mut clones);
        if clones.iter().any(|n| n["type"] == "death") {
            for (node, id) in clones.iter_mut().filter(|n| n["type"] == "death")
                .zip(self.available_death_ids()) {
                node["death_id"] = json!(id);
            }
        }
        let story = self.story();
        let imported = story.get("vanilla_import").is_some();
        if imported
            && story["vanilla_import"]["schema"] != 2
            && clones.iter().any(|node| {
                matches!(
                    node["type"].as_str(),
                    Some("native_action" | "native_branch")
                )
            })
        {
            self.error = Some(crate::i18n::key("native.palette.structured_required"));
            return;
        }
        if let Err(error) = clones.iter().try_for_each(|node| {
            lom_core::vanilla_import::check_inserted_gameplay(
                story,
                node["type"].as_str().unwrap_or(""),
            )
        }) {
            self.error = Some(crate::error_ui::capture(error));
            return;
        }
        let mut reserved: std::collections::HashSet<std::borrow::Cow<'_, str>> =
            lom_core::authoring_lab::parked_ids(story)
                .map(std::borrow::Cow::Borrowed)
                .collect();
        let mut map = BTreeMap::new();
        for n in &mut clones {
            let old = n["id"].as_str().unwrap_or("node").to_owned();
            let id = fresh_id(&format!("{old}_copy"), |s| {
                view.contains_id(s) || reserved.contains(s)
            });
            reserved.insert(std::borrow::Cow::Owned(id.clone()));
            map.insert(old, id.clone());
            n["id"] = id.into();
            if let Some(editor) = n.get_mut("_editor").and_then(Value::as_object_mut) {
                editor.remove("vanilla_origin");
                editor.remove("review_id");
            }
            if !imported {
                n.as_object_mut().unwrap().remove("inherit_dialog");
                n.as_object_mut().unwrap().remove("resume_original");
            }
        }
        drop(view);
        let mut batches = BTreeMap::<String, String>::new();
        for n in &mut clones {
            retarget(n, &map);
            if lom_core::authoring_lab::is_disabled(n) {
                // Keep the original ID for translation remapping. The batch
                // needs its own identity even when pasted beside the source.
                let batch = n["_editor"]["suspended"]["batch"]
                    .as_str()
                    .unwrap_or_default();
                let first = batches
                    .entry(batch.to_owned())
                    .or_insert_with(|| n["id"].as_str().unwrap_or_default().to_owned());
                n["_editor"]["suspended"]["batch"] = json!(&*first);
            }
        }
        lom_core::native_flow::rebind_copied_locals(&mut clones, story);
        let split = clones
            .iter()
            .any(lom_core::native_instructions::needs_split);
        let previous_len = story["nodes"].as_array().map_or(0, Vec::len);
        let Some(story) = self.project.stories.get_mut(&self.current) else {
            self.error = Some("章节缺少步骤".into());
            return;
        };
        match insert_nodes_after(story, self.selected, clones) {
            Ok(at) => {
                self.selected = at;
                self.selection_anchor = Some((self.current.clone(), at));
                let count = story["nodes"].as_array().unwrap().len() - previous_len;
                self.multiselect = (at..at + count).collect();
                if !split {
                    self.track_insertion(at, count);
                }
            }
            Err(error) => self.error = Some(crate::error_ui::capture(error)),
        }
    }
    pub(super) fn delete(&mut self) {
        crate::editor_log::operation!("steps.delete");
        let selected = self.selected_indices();
        let original = self.story();
        let old_nodes = original["nodes"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        if old_nodes.len() <= selected.len() {
            self.error = Some("每个章节至少需要保留一个节点。".into());
            return;
        }
        let removed: BTreeSet<String> = selected
            .iter()
            .filter_map(|i| old_nodes.get(*i)?.get("id")?.as_str().map(str::to_owned))
            .collect();
        if let Some(error) = echo::removing(
            &self.project,
            &self.current,
            selected.iter().filter_map(|i| old_nodes.get(*i)),
            None,
        ) {
            self.error = Some(error);
            return;
        }
        if original["vanilla_import"]["schema"] == 2 {
            let plan = step_deletion::StepDeletion::plan(original, removed, &self.catalog);
            if plan.needs_confirmation() {
                self.step_delete_dialog = Some(plan);
            } else {
                self.finish_step_deletion(plan);
            }
        } else {
            let mut story = without_steps(original, &removed);
            if let Err(error) = reconnect_deleted_offsets(&mut story, old_nodes, &removed) {
                self.error = Some(crate::error_ui::capture(error));
                return;
            }
            self.apply_step_deletion(story, &removed);
        }
    }
    pub(super) fn confirm_step_deletion(&mut self) {
        if self
            .step_delete_dialog
            .as_ref()
            .is_some_and(step_deletion::StepDeletion::ready)
        {
            let plan = self.step_delete_dialog.take().unwrap();
            self.finish_step_deletion(plan);
        }
    }
    fn finish_step_deletion(&mut self, plan: step_deletion::StepDeletion) {
        let original = self.story();
        let removed = plan.removed.clone();
        let mut story = without_steps(original, &removed);
        plan.apply(original, &mut story);
        self.apply_step_deletion(story, &removed);
    }
    fn apply_step_deletion(&mut self, mut story: Value, removed: &BTreeSet<String>) {
        let old_ids: Vec<String> = self.story()["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|n| n["id"].as_str().map(str::to_owned))
            .collect();
        if removed.contains(story["start"].as_str().unwrap_or("")) {
            story["start"] = story["nodes"][0]["id"].clone();
        }
        repair_deleted_metadata(&mut story, &old_ids, removed);
        self.flush();
        self.project.stories.insert(self.current.clone(), story);
        self.selected = self.selected.min(
            self.story()["nodes"]
                .as_array()
                .map(Vec::len)
                .unwrap_or(0)
                .saturating_sub(1),
        );
        self.multiselect.clear();
        self.selection_anchor = Some((self.current.clone(), self.selected));
    }
    pub(super) fn move_node(&mut self, to: usize) {
        let indices = self.selected_indices();
        let Some(&first) = indices.first() else {
            return;
        };
        let Some(&last) = indices.last() else { return };
        let len = self.story()["nodes"].as_array().map_or(0, Vec::len);
        if to >= len || to == self.selected {
            return;
        }
        let boundary = if indices.len() == 1 {
            to + usize::from(to > first)
        } else if to < self.selected {
            if first == 0 {
                return;
            }
            first - 1
        } else {
            if last + 1 >= len {
                return;
            }
            last + 2
        };
        self.move_steps(&indices, boundary);
    }
    pub(super) fn move_steps(&mut self, indices: &[usize], boundary: usize) {
        crate::editor_log::operation!("steps.move_steps");
        let mut story = self.story().clone();
        let Some(nodes) = story["nodes"].as_array_mut() else {
            return;
        };
        let selected: BTreeSet<_> = indices
            .iter()
            .copied()
            .filter(|i| *i < nodes.len())
            .collect();
        if selected.is_empty() || boundary > nodes.len() {
            return;
        }
        let follow = story["start"] == story["nodes"][0]["id"];
        let primary_index = if selected.contains(&self.selected) {
            self.selected
        } else {
            *selected.first().unwrap()
        };
        let primary = story["nodes"][primary_index]["id"].clone();
        let old_nodes = story["nodes"].as_array().unwrap();
        let at = boundary - selected.range(..boundary).count();
        let mut remaining: Vec<_> = old_nodes
            .iter()
            .enumerate()
            .filter(|(i, _)| !selected.contains(i))
            .map(|(_, n)| n.clone())
            .collect();
        let moving: Vec<_> = selected.iter().map(|i| old_nodes[*i].clone()).collect();
        let count = moving.len();
        remaining.splice(at..at, moving);
        if remaining == *old_nodes {
            return;
        }
        story["nodes"] = json!(remaining);
        if follow {
            story["start"] = story["nodes"][0]["id"].clone();
        }
        self.flush();
        self.selected = story["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .position(|n| n["id"] == primary)
            .unwrap_or(at);
        self.multiselect = (at..at + count).collect();
        self.selection_anchor = Some((self.current.clone(), self.selected));
        self.project.stories.insert(self.current.clone(), story);
        self.status =
            crate::i18n::message("workspace.steps.moved", &[("count", count.to_string())]);
    }
    pub(super) fn select_step(&mut self, index: usize, extend: bool, toggle: bool) {
        crate::editor_log::operation!("steps.select_step");
        let len = self.story()["nodes"].as_array().map_or(0, Vec::len);
        if index >= len {
            return;
        }
        self.selected = self.selected.min(len - 1);
        if extend {
            let anchor = self
                .selection_anchor
                .as_ref()
                .filter(|(chapter, i)| {
                    chapter == &self.current
                        && *i < len
                        && (*i == self.selected || self.multiselect.contains(i))
                })
                .map_or(self.selected, |(_, i)| *i);
            self.selection_anchor = Some((self.current.clone(), anchor));
            self.multiselect = (anchor.min(index)..=anchor.max(index)).collect();
            self.selected = index;
        } else if toggle {
            if self.multiselect.is_empty() {
                self.multiselect.insert(self.selected);
            }
            if !self.multiselect.insert(index) {
                self.multiselect.remove(&index);
                self.selected = self.multiselect.iter().next().copied().unwrap_or(index);
            } else {
                self.selected = index;
            }
            self.selection_anchor = Some((self.current.clone(), self.selected));
        } else {
            self.multiselect.clear();
            self.selected = index;
            self.selection_anchor = Some((self.current.clone(), index));
        }
        self.center = Center::Node;
        self.scroll_selection = (self.current.clone(), self.selected);
    }
}

pub(super) fn primary_insertion_edge(node: &mut Value) -> Option<&mut Value> {
    let kind = node["type"].as_str().unwrap_or("").to_owned();
    if node.get("success").is_some() {
        return node.get_mut("success");
    }
    match kind.as_str() {
        "combat" => node.get_mut("win"),
        "choice" => node
            .get_mut("options")?
            .as_array_mut()?
            .first_mut()?
            .get_mut("goto"),
        "branch" => node
            .get_mut("cases")?
            .as_array_mut()?
            .first_mut()?
            .get_mut("goto"),
        "dice" => {
            if node["bands"].is_array() {
                node.get_mut("bands")?
                    .as_array_mut()?
                    .first_mut()?
                    .get_mut("goto")
            } else {
                node.get_mut("options")?
                    .as_array_mut()?
                    .first_mut()?
                    .get_mut("goto_大成功")
            }
        }
        "end" if node["resume_original"] == true => Some(
            node.as_object_mut()?
                .entry("resume_node")
                .or_insert(Value::Null),
        ),
        _ if lom_core::validate::node_schema()["no_goto_types"]
            .as_array()?
            .iter()
            .any(|value| value == &kind) =>
        {
            None
        }
        _ => Some(node.as_object_mut()?.entry("goto").or_insert(Value::Null)),
    }
}

pub(super) fn insert_nodes_after(
    story: &mut Value,
    selected: usize,
    mut inserted: Vec<Value>,
) -> anyhow::Result<usize> {
    if !inserted.is_empty() && story["vanilla_import"]["schema"] == 2 {
        lom_core::native_flow::normalize_linear_link(story, selected);
    }
    let original = story["nodes"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("章节缺少步骤"))?;
    let at = (selected + 1).min(original.len());
    if story["vanilla_import"]["schema"] == 2 && !inserted.is_empty() && selected < original.len() {
        let mut anchor = original[selected].clone();
        let successors = lom_core::analysis::successors(story, selected);
        let physical_next = original.get(at).and_then(|node| node["id"].as_str());
        let inserted_id = inserted[0]["id"].as_str().expect("inserted step id");
        let continuation = if lom_core::analysis::follows_next(&anchor) {
            physical_next.map(str::to_owned)
        } else {
            let resume = anchor["type"] == "end" && anchor["resume_original"] == true;
            let edge = primary_insertion_edge(&mut anchor).ok_or_else(|| {
                anyhow::anyhow!("这个步骤结束当前流程，请在它之前或分支内部插入。")
            })?;
            let previous = edge
                .as_str()
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
                .or_else(|| resume.then(|| successors.first().cloned()).flatten());
            *edge = json!(inserted_id);
            if successors.is_empty() {
                retarget(
                    &mut anchor,
                    &BTreeMap::from([(String::new(), inserted_id.to_owned())]),
                );
            }
            previous
        };
        if let Some(target) = continuation
            .as_ref()
            .filter(|target| successors.len() == 1 && successors.first() == Some(*target))
        {
            // Both outcomes of a new check often still point to the same
            // continuation. Inserting here keeps the shared path shared.
            retarget(
                &mut anchor,
                &BTreeMap::from([(target.clone(), inserted_id.to_owned())]),
            );
        }
        if let Some(continuation) = continuation {
            let ids: BTreeSet<_> = inserted
                .iter()
                .filter_map(|node| node["id"].as_str().map(str::to_owned))
                .collect();
            let block = json!({"nodes":inserted});
            let mut redirects = BTreeMap::from([(String::new(), continuation.clone())]);
            for index in 0..inserted.len() {
                for target in lom_core::analysis::successors(&block, index) {
                    if !ids.contains(&target) {
                        redirects.insert(target, continuation.clone());
                    }
                }
                if let Some(target) = inserted[index]["resume_node"]
                    .as_str()
                    .filter(|target| !ids.contains(*target))
                {
                    redirects.insert(target.to_owned(), continuation.clone());
                }
            }
            let external_jump = physical_next != Some(continuation.as_str());
            for index in 0..inserted.len() {
                let inner_next = inserted.get(index + 1).map(|node| node["id"].clone());
                let node = &mut inserted[index];
                retarget(node, &redirects);
                if node["type"] == "end"
                    && node["resume_original"] == true
                    && node["resume_node"].is_null()
                {
                    node["resume_node"] = inner_next.unwrap_or_else(|| json!(continuation));
                } else if !lom_core::validate::node_schema()["no_goto_types"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|kind| kind == &node["type"])
                    && node["goto"].is_null()
                {
                    if inner_next.is_none() && external_jump {
                        node["goto"] = json!(continuation);
                    } else {
                        node.as_object_mut().unwrap().remove("goto");
                    }
                }
            }
            if external_jump
                && inserted.last().is_some_and(|node| {
                    node["type"] == "branch" && lom_core::analysis::follows_next(node)
                })
            {
                let mut used = ids;
                used.extend(
                    original
                        .iter()
                        .filter_map(|node| node["id"].as_str().map(str::to_owned)),
                );
                inserted.push(continuation_step(&mut used, &continuation));
            }
        }
        lom_core::native_flow::preserve_rewired_action(story, selected, &anchor);
        story["nodes"][selected] = anchor;
    }
    let legacy = inserted.iter().any(lom_core::native_instructions::needs_split);
    story["nodes"]
        .as_array_mut()
        .unwrap()
        .splice(at..at, inserted);
    if legacy {
        lom_core::native_instructions::split_imported_actions(story);
    }
    Ok(at)
}
pub(super) fn continuation_step(used: &mut BTreeSet<String>, target: &str) -> Value {
    let id = (1..)
        .map(|index| format!("reconnect{index}"))
        .find(|id| used.insert(id.clone()))
        .unwrap();
    json!({"id":id,"type":"native_action","operations":[],"goto":target})
}
fn without_steps(original: &Value, removed: &BTreeSet<String>) -> Value {
    let mut story = original.clone();
    story["nodes"]
        .as_array_mut()
        .unwrap()
        .retain(|node| !removed.contains(node["id"].as_str().unwrap_or("")));
    story
}
pub(super) fn reconnect_deleted_offsets(
    story: &mut Value,
    old_nodes: &[Value],
    removed: &BTreeSet<String>,
) -> anyhow::Result<()> {
    let offsets: BTreeMap<_, _> = old_nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| node["type"] == "offset")
        .filter_map(|(index, node)| {
            let id = node["id"].as_str()?;
            removed.contains(id).then_some((id.to_owned(), index))
        })
        .collect();
    if offsets.is_empty() {
        return Ok(());
    }
    let original = json!({"nodes": old_nodes});
    let mut redirects = BTreeMap::new();
    let mut terminal = BTreeSet::new();
    for (id, &index) in &offsets {
        let mut current = index;
        let mut visited = BTreeSet::new();
        while visited.insert(current) {
            // Follow the original links, including non-adjacent targets and
            // multi-deletions. Never pick an arbitrary arm of a deleted branch.
            let next = lom_core::analysis::successors(&original, current);
            let [next] = next.as_slice() else {
                if next.is_empty() {
                    terminal.insert(id.clone());
                }
                break;
            };
            let Some(index) = old_nodes.iter().position(|node| node["id"] == *next) else {
                break;
            };
            if !removed.contains(next) {
                redirects.insert(id.clone(), next.clone());
                break;
            }
            current = index;
        }
    }
    let forbidden: BTreeMap<_, _> = offsets
        .keys()
        .map(|id| (id.clone(), String::new()))
        .collect();
    let nodes = story["nodes"].as_array_mut().unwrap();
    let last = nodes.len().saturating_sub(1);
    for (index, node) in nodes.iter_mut().enumerate() {
        retarget(node, &redirects);
        // An automatically inserted final offset has no successor. Removing
        // its final incoming jump restores the original end of the sequence.
        if index == last
            && node["goto"]
                .as_str()
                .is_some_and(|id| terminal.contains(id))
        {
            node.as_object_mut().unwrap().remove("goto");
        }
        let mut probe = node.clone();
        retarget(&mut probe, &forbidden);
        anyhow::ensure!(
            probe == *node,
            "步骤“{}”的位移后续不明确，请先修改跳转后再删除。",
            node["id"].as_str().unwrap_or("")
        );
    }
    if let Some(next) = story["start"].as_str().and_then(|id| redirects.get(id)) {
        story["start"] = json!(next);
    }
    Ok(())
}
pub(super) fn repair_deleted_metadata(
    story: &mut Value,
    old_ids: &[String],
    removed: &BTreeSet<String>,
) {
    fn repair(item: &mut Value, old_ids: &[String], removed: &BTreeSet<String>) -> bool {
        let start = old_ids
            .iter()
            .position(|id| item["start"].as_str() == Some(id));
        let end = old_ids
            .iter()
            .position(|id| item["end"].as_str() == Some(id));
        if let (Some(start), Some(end)) = (start, end) {
            let survivors: Vec<_> = old_ids[start.min(end)..=start.max(end)]
                .iter()
                .filter(|id| !removed.contains(*id))
                .collect();
            if survivors.is_empty() {
                return false;
            }
            if removed.contains(item["start"].as_str().unwrap_or("")) {
                item["start"] = json!(if start <= end {
                    survivors[0]
                } else {
                    survivors[survivors.len() - 1]
                });
            }
            if removed.contains(item["end"].as_str().unwrap_or("")) {
                item["end"] = json!(if start <= end {
                    survivors[survivors.len() - 1]
                } else {
                    survivors[0]
                });
            }
        }
        if let Some(groups) = item.get_mut("groups").and_then(Value::as_array_mut) {
            groups.retain_mut(|group| repair(group, old_ids, removed));
        }
        true
    }
    if let Some(sections) = story
        .get_mut("_editor")
        .and_then(|e| e.get_mut("sections"))
        .and_then(Value::as_array_mut)
    {
        sections.retain_mut(|section| repair(section, old_ids, removed));
    }
    if let Some(translations) = story
        .get_mut("localization")
        .and_then(|l| l.get_mut("translations"))
        .and_then(Value::as_object_mut)
    {
        for catalog in translations.values_mut() {
            if let Some(entries) = catalog.as_object_mut() {
                entries.retain(|key, _| !removed.contains(key.split('.').next().unwrap_or("")));
            }
        }
    }
}
