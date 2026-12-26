use super::*;
use sha2::{Digest, Sha256};

const DIRECT_EDGES: [&str; 7] = [
    "goto",
    "success",
    "failure",
    "win",
    "lose",
    "draw",
    "resume_node",
];
const GROUPS: [&str; 3] = ["options", "cases", "bands"];
const ROW_EDGES: [&str; 4] = ["goto", "goto_大成功", "goto_成功", "goto_失败"];

/// Never traverse an arbitrary object for ID replacement. A string like "start"
/// in a note, comparison or official expression is a literal, not a graph edge.
pub fn update_edges(n: &mut Value, mut f: impl FnMut(&str) -> Option<String>) {
    let mut change = |v: &mut Value| {
        if let Some(new) = v.as_str().and_then(&mut f) {
            *v = json!(new);
        }
    };
    for key in DIRECT_EDGES {
        if let Some(v) = n.get_mut(key) {
            change(v);
        }
    }
    for key in GROUPS {
        for row in n
            .get_mut(key)
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            for k in ROW_EDGES {
                if let Some(v) = row.get_mut(k) {
                    change(v);
                }
            }
        }
    }
}

pub fn exits(story: &Value, first: usize, last: usize) -> Result<Vec<String>> {
    let ns = check_range(story, first, last)?;
    let selected: BTreeSet<_> = ns[first..=last].iter().map(id).collect();
    let mut exits: BTreeSet<_> = (first..=last)
        .flat_map(|i| successors(story, i))
        .filter(|v| !selected.contains(v.as_str()))
        .collect();
    if exits.is_empty() {
        if let Some(n) = ns.get(last + 1) {
            exits.insert(id(n).to_owned());
        }
    }
    Ok(exits.into_iter().collect())
}

fn choose_exit<'a>(story: &'a Value, first: usize, last: usize, choice: &str) -> Result<&'a str> {
    let targets = exits(story, first, last)?;
    let go = if !choice.is_empty() {
        choice
    } else {
        ensure!(
            targets.len() == 1,
            "选区有 {} 个外部去向，请先指定跳过后接到哪一步。",
            targets.len()
        );
        &targets[0]
    };
    rows(story)?
        .iter()
        .enumerate()
        .find_map(|(i, n)| (!(first..=last).contains(&i) && id(n) == go).then_some(id(n)))
        .context("请在选区外选择已有的接回步骤。")
}
fn check_entries(story: &Value, begin: usize, end: usize) -> Result<BTreeSet<&str>> {
    let ns = rows(story)?;
    let interior: BTreeSet<_> = ns[begin + 1..=end].iter().map(id).collect();
    ensure!(
        !interior.contains(text(story, "start")),
        "章节入口在选区中间，请把入口移到选区开头。"
    );
    if !interior.is_empty() {
        for (i, n) in ns.iter().enumerate() {
            if !(begin..=end).contains(&i) {
                for next in successors(story, i) {
                    ensure!(
                        !interior.contains(next.as_str()),
                        "第 {} 步 {} 直接进入选段内部 {}，请先调整这条连线。",
                        i + 1,
                        id(n),
                        next
                    );
                }
            }
        }
    }
    Ok(interior)
}
fn retarget_external(
    story: &mut Value,
    begin: usize,
    end: usize,
    from: &str,
    to: &str,
    interior: &BTreeSet<&str>,
) -> Result<()> {
    if story["start"] == from {
        story["start"] = json!(to);
    }
    for i in 0..rows(story)?.len() {
        if (begin..=end).contains(&i) {
            continue;
        }
        let n = &story["nodes"][i];
        if n["type"] == "end"
            && n["resume_original"] == true
            && n.get("resume_node").is_none()
            && crate::vanilla_import::resume_index(story, i)
                .is_some_and(|idx| story["nodes"][idx]["id"] == from)
        {
            story["nodes"][i]["resume_node"] = json!(to);
        } else if !follows_next(n) || n["type"] == "branch" || is_disabled(n) {
            let mut changed = n.clone();
            // A disabled step has two sets of outgoing edges: the live
            // bypass, and the original edges it will regain on restore.
            // A batch can point at several different original destinations.
            if is_disabled(n) {
                let original = &mut changed["_editor"]["suspended"]["original"];
                let mut inside = None;
                let mut rewired = false;
                update_edges(original, |target| {
                    if interior.contains(target) {
                        inside = Some(target.to_owned());
                    }
                    if target == from {
                        rewired = true;
                        Some(to.to_owned())
                    } else {
                        None
                    }
                });
                if let Some(target) = inside {
                    bail!("禁用步骤 {} 恢复后会直接进入选段内部 {target}。请先恢复该步骤，调整连线后再添加条件。", id(n));
                }
                // Structured imports also maintain origin records and can
                // infer their return destination from a hidden origin.
                if story.get("vanilla_import").is_some()
                    && (rewired
                        || original["resume_original"] == true
                            && !original["resume_node"].is_string())
                {
                    bail!(
                        "禁用步骤 {} 关联原版连线，请先恢复该步骤，再给选段添加条件。",
                        id(n)
                    );
                }
            }
            update_edges(&mut changed, |target| {
                (target == from).then(|| to.to_owned())
            });
            if &changed != n {
                crate::native_flow::preserve_rewired_action(story, i, &changed);
                story["nodes"][i] = changed;
            }
        }
    }
    Ok(())
}

/// Parked entries retain their original IDs until explicitly restored or
/// discarded. Reserve these for allocation only, never as live jump targets.
pub fn parked_ids(story: &Value) -> impl Iterator<Item = &str> {
    story["_editor"]["parked"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|entry| entry["nodes"].as_array().into_iter().flatten())
        .filter_map(|node| node["id"].as_str())
}

pub(super) fn next_id(
    used: &mut BTreeSet<String>,
    prefix: &str,
    serial: &mut usize,
) -> Result<String> {
    loop {
        let candidate = format!("{prefix}{serial}");
        *serial = serial.checked_add(1).context("编号已用完")?;
        if used.insert(candidate.clone()) {
            return Ok(candidate);
        }
    }
}

pub fn simple_step(n: &Value) -> bool {
    n.is_object()
        && !text(n, "type").is_empty()
        && !is_disabled(n)
        && !matches!(
            text(n, "type"),
            "raw"
                | "block"
                | "free_trigger"
                | "native_branch"
                | "native_action"
                | "branch"
                | "death"
        )
        && (follows_next(n) || n["goto"].is_string())
}

/// Manufacture an independent linear block. Existing alternatives that point at
/// its continuation keep their identity. Nothing changes the original branch.
pub fn linear_block(
    story: &Value,
    mut block: Vec<Value>,
    target: &str,
    prefix: &str,
) -> Result<Vec<Value>> {
    ensure_editable(story)?;
    ensure!(!block.is_empty(), "至少需要一个步骤。");
    let mut used: BTreeSet<_> = rows(story)?.iter().map(|n| id(n).to_owned()).collect();
    ensure!(used.contains(target), "请输入已有的接回步骤。");
    used.extend(parked_ids(story).map(str::to_owned));
    let mut serial = 1;
    let last = block.len() - 1;
    for (i, n) in block.iter_mut().enumerate() {
        ensure!(
            simple_step(n),
            "第 {} 个步骤不是可自动接回的线性步骤。",
            i + 1
        );
        n["id"] = json!(next_id(&mut used, prefix, &mut serial)?);
        if let Some(fields) = n.as_object_mut() {
            fields.remove("goto");
            if story.get("vanilla_import").is_none() {
                fields.remove("inherit_dialog");
            }
        }
        if let Some(ed) = n.get_mut("_editor").and_then(Value::as_object_mut) {
            for key in ["review_id", "vanilla_origin", "snippet_link"] {
                ed.remove(key);
            }
        }
        if i == last {
            n["goto"] = json!(target);
        }
    }
    Ok(block)
}

/// Wrap a single-entry region. Rewire incoming edges but leave the block's
/// internal back-edges untouched, so repeating a line won't re-run the check.
pub fn wrap(
    story: &Value,
    first: usize,
    last: usize,
    mut gate: Value,
    alternative: Vec<Value>,
    skip: &str,
) -> Result<Value> {
    let ns = check_range(story, first, last)?;
    if skip.is_empty() && last + 1 == ns.len() && exits(story, first, last)?.is_empty() {
        let mut with_end = story.clone();
        let mut used = ns
            .iter()
            .map(id)
            .chain(parked_ids(story))
            .map(str::to_owned)
            .collect();
        let key = next_id(&mut used, "fallback_end", &mut 1)?;
        rows_mut(&mut with_end)?.push(json!({"id":key,"type":"end"}));
        return wrap(&with_end, first, last, gate, alternative, &key);
    }
    let interior = check_entries(story, first, last)?;
    let original = id(&ns[first]);
    let continuation = choose_exit(story, first, last, skip)?;
    let mut used: BTreeSet<_> = ns.iter().map(|n| id(n).to_owned()).collect();
    used.extend(parked_ids(story).map(str::to_owned));
    let gate_id = next_id(&mut used, "condition", &mut 1)?;
    let alternative = if alternative.is_empty() {
        vec![]
    } else {
        linear_block(story, alternative, continuation, "fallback")?
    };
    let no = alternative.first().map(id).unwrap_or(continuation);
    ensure!(gate.is_object(), "请选择条件类型。");
    gate["id"] = json!(gate_id);
    match text(&gate, "type") {
        "choice" => {
            ensure!(
                gate["options"]
                    .as_array()
                    .is_some_and(|rows| rows.len() == 2 && rows.iter().all(Value::is_object)),
                "需要两个选项。"
            );
            gate["options"][0]["goto"] = json!(original);
            gate["options"][1]["goto"] = json!(no);
        }
        "affinity_check" | "stat_check" | "custom_flag_check" | "flag_check" | "item_check"
        | "talent_check" | "quest_check" | "persistent_check" | "branch" => {
            ensure!(
                gate["type"] != "branch" || gate["source"] == "multiple",
                "请选择组合条件。"
            );
            gate["success"] = json!(original);
            gate["failure"] = json!(no);
        }
        _ => bail!("请选择一个检定或双选项分支。"),
    }
    let mut out = story.clone();
    retarget_external(&mut out, first, last, original, &gate_id, &interior)?;
    // An existing section that began at the old entry includes its condition
    // and alternate path. Keep interior headings and reversed spans intact.
    for section in out
        .pointer_mut("/_editor/sections")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let include = |span: &mut Value| {
            let endpoint = if span["start"] == original {
                Some("end")
            } else if span["end"] == original {
                Some("start")
            } else {
                None
            };
            if let Some(other) = endpoint {
                if ns[first..].iter().any(|n| n["id"] == span[other]) {
                    span[if other == "end" { "start" } else { "end" }] = json!(gate_id);
                }
            }
        };
        include(section);
        for group in section
            .get_mut("groups")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            include(group);
        }
    }
    rows_mut(&mut out)?.splice(first..first, std::iter::once(gate).chain(alternative));
    crate::native_flow::refresh_branch_labels(&mut out);
    Ok(out)
}

fn take_translations(story: &mut Value, keys: &BTreeSet<String>) -> BTreeMap<String, Value> {
    let mut moved = BTreeMap::<String, Value>::new();
    let Some(catalogs) = story
        .pointer_mut("/localization/translations")
        .and_then(Value::as_object_mut)
    else {
        return moved;
    };
    for (locale, entries) in catalogs.iter_mut() {
        if let Some(entries) = entries.as_object_mut() {
            entries.retain(|path, value| {
                let Some((nid, _)) = path.split_once('.') else {
                    return true;
                };
                if !keys.contains(nid) {
                    return true;
                }
                let map = moved.entry(nid.to_owned()).or_insert_with(|| json!({}));
                map[locale][path] = value.clone();
                false
            });
        }
    }
    moved
}
fn put_translations(story: &mut Value, original: &str, nid: &str, moved: &Value) -> Result<()> {
    for (locale, entries) in moved.as_object().into_iter().flatten() {
        let map = story
            .pointer_mut("/localization/translations")
            .and_then(|v| v.get_mut(locale))
            .and_then(Value::as_object_mut)
            .with_context(|| format!("原有的 {locale} 翻译栏已移除，请先恢复该语言。"))?;
        for (path, text) in entries.as_object().context("暂存的译文格式有误")? {
            let suffix = path
                .strip_prefix(original)
                .filter(|v| v.starts_with('.'))
                .context("译文归属已变化")?;
            let to = format!("{nid}{suffix}");
            ensure!(!map.contains_key(&to), "译文路径 {to} 已被占用，未覆盖。");
            map.insert(to, text.clone());
        }
    }
    Ok(())
}
fn protected(n: &Value) -> bool {
    matches!(text(n, "type"), "raw" | "block" | "free_trigger") || n.get("code").is_some()
}

/// Keep the original document on the same row. Redirecting just the first edge
/// is insufficient: a choice may jump into the middle and F5 may start there.
pub fn suspend(story: &Value, first: usize, last: usize, skip: &str) -> Result<Value> {
    let ns = check_range(story, first, last)?;
    // No surviving step follows the selection. Keep its final ID as a plain
    // end, never as a self-jump and never inheriting an old next_script.
    let terminal = skip.is_empty() && last + 1 == ns.len() && exits(story, first, last)?.is_empty();
    let go = if terminal {
        id(&ns[last])
    } else {
        choose_exit(story, first, last, skip)?
    };
    let mut out = story.clone();
    let keys = ns[first..=last].iter().map(|n| id(n).to_owned()).collect();
    let mut moved = take_translations(&mut out, &keys);
    for (old, new) in ns[first..=last]
        .iter()
        .zip(&mut rows_mut(&mut out)?[first..=last])
    {
        ensure!(
            !protected(old),
            "步骤 {} 包含脚本或全局触发定义，请直接编辑原定义。",
            id(old)
        );
        *new = json!({
            "type":"wait","seconds":0,"id":id(old),"goto":go,
            "_editor":{"suspended":{"batch":id(&ns[first]),"original":old,
                "translations":moved.remove(id(old))}}
        });
        if terminal && id(old) == go {
            *new = json!({"type":"end","id":go,"_editor":{"suspended":{
                "batch":id(&ns[first]),"terminal":true,"original":old,
                "translations":new["_editor"]["suspended"]["translations"]
            }}});
        }
    }
    Ok(out)
}

pub fn restore(story: &Value, at: usize) -> Result<Value> {
    ensure_editable(story)?;
    let ns = rows(story)?;
    let batch = ns
        .get(at)
        .filter(|n| is_disabled(n))
        .context("请先选中一个灰色的禁用步骤。")?["_editor"]["suspended"]["batch"]
        .as_str()
        .context("该步骤缺少禁用记录")?;
    let belongs = |n: &Value| is_disabled(n) && n["_editor"]["suspended"]["batch"] == batch;
    let left = ns[..at]
        .iter()
        .rposition(|n| !belongs(n))
        .map_or(0, |i| i + 1);
    let right = at + ns[at + 1..].iter().take_while(|n| belongs(n)).count();
    restore_range(story, left, right)
}

/// Restore exactly the selected group. Adjacent groups can share a batch, and
/// a single group may contain many batches. Use one atomic document copy.
pub fn restore_range(story: &Value, first: usize, last: usize) -> Result<Value> {
    ensure_editable(story)?;
    let ns = rows(story)?;
    ensure!(
        first <= last && last < ns.len(),
        "选中范围已失效，请重新选择。"
    );
    let mut out = story.clone();
    for (offset, n) in ns[first..=last].iter().enumerate() {
        let i = first + offset;
        let meta = &n["_editor"]["suspended"];
        ensure!(
            is_disabled(n) && meta["batch"].is_string(),
            "第 {} 步缺少禁用记录，请检查选段。",
            i + 1
        );
        let mut original = meta["original"].clone();
        ensure!(
            !protected(&original) && !is_disabled(&original),
            "不可恢复嵌套禁用或外部脚本。"
        );
        ensure!(
            n["seconds"].as_f64() == Some(0.) || (n["type"] == "end" && meta["terminal"] == true),
            "第 {} 步的暂停时间已被修改，恢复前请改回 0。",
            i + 1
        );
        put_translations(&mut out, id(&original), id(n), &meta["translations"])?;
        original["id"] = n["id"].clone();
        out["nodes"][i] = original;
    }
    Ok(out)
}

fn trim_sections(
    items: &mut Vec<Value>,
    ns: &[Value],
    selected: &BTreeSet<String>,
    bounds: (usize, usize),
) -> Result<()> {
    let (a, b) = bounds;
    let mut kept = Vec::with_capacity(items.len());
    for mut item in std::mem::take(items) {
        ensure!(item.is_object(), "分区信息无效，请先修正。");
        let start = selected.contains(text(&item, "start"));
        let end = selected.contains(text(&item, "end"));
        if start && end {
            continue;
        }
        if start || end {
            let survivor = if start { "end" } else { "start" };
            let pos = ns
                .iter()
                .position(|n| n["id"] == item[survivor])
                .context("分区起止位置已失效。")?;
            let nearest = if pos < a { a - 1 } else { b + 1 };
            item[if start { "start" } else { "end" }] = ns[nearest]["id"].clone();
        }
        if let Some(groups) = item.get_mut("groups").and_then(Value::as_array_mut) {
            trim_sections(groups, ns, selected, bounds)?;
        }
        kept.push(item);
    }
    *items = kept;
    Ok(())
}

/// Moving an entire section (or a boundary of one) must not leave broken
/// references. Snapshot the changed layout, preserving fold toggles separately.
fn layout_flags(items: &mut [Value], values: &mut BTreeMap<(String, String), Value>, read: bool) {
    for item in items {
        let section = id(item).to_owned();
        let mut process = |row: &mut Value, group: String| {
            let Some(fields) = row.as_object_mut() else {
                return;
            };
            let key = (section.clone(), group);
            if read {
                if let Some(flag) = fields.remove("collapsed") {
                    values.insert(key, flag);
                }
            } else if let Some(flag) = values.get(&key) {
                fields.insert("collapsed".into(), flag.clone());
            }
        };
        process(item, String::new());
        for group in item
            .get_mut("groups")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            process(group, id(group).to_owned());
        }
    }
}

/// Match the order of update_edges. Destination values can change while
/// parked. Identify each answer or threshold by its other fields, keeping
/// distinct success and failure ports even on the same row.
fn edge_keys(n: &Value) -> Result<Vec<String>> {
    let kind = text(n, "type");
    let mut keys = Vec::new();
    for field in DIRECT_EDGES {
        if n[field].is_string() {
            keys.push(format!("{kind}/{field}"));
        }
    }
    for group in GROUPS {
        for row in n[group].as_array().into_iter().flatten() {
            let mut identity = row.clone();
            let Some(fields) = identity.as_object_mut() else {
                continue;
            };
            for field in ROW_EDGES {
                fields.remove(field);
            }
            let hash = Sha256::digest(crate::compact_json(&identity)?);
            for field in ROW_EDGES {
                if row[field].is_string() {
                    keys.push(format!("{kind}/{group}/{field}/{hash:x}"));
                }
            }
        }
    }
    Ok(keys)
}

fn unique_slots(keys: &[String]) -> BTreeMap<&str, Option<u64>> {
    let mut slots = BTreeMap::new();
    for (i, key) in keys.iter().enumerate() {
        slots
            .entry(key.as_str())
            .and_modify(|v| *v = None)
            .or_insert(Some(i as u64 + 1));
    }
    slots
}

fn relocate_slots(n: &Value, saved: &Value, slots: &mut BTreeMap<u64, &str>) -> Result<()> {
    let from = id(n);
    let previous: Vec<String> = serde_json::from_value(saved[from].clone())
        .with_context(|| format!("存放区缺少步骤 {from} 的原连线记录，请核对工程备份。"))?;
    let current = edge_keys(n)?;
    if previous == current {
        return Ok(());
    }
    let before = unique_slots(&previous);
    let now = unique_slots(&current);
    for (slot, to) in std::mem::take(slots) {
        let position = slot.checked_sub(1).and_then(|s| usize::try_from(s).ok());
        let relocated = position.and_then(|i| previous.get(i))
            .filter(|key| before.get(key.as_str()) == Some(&Some(slot)))
            .and_then(|key| now.get(key.as_str()).copied().flatten())
            .with_context(|| format!("步骤 {from} 的原第 {slot} 条连线已无法唯一匹配。请恢复暂存前的选项文字、条件、分档及顺序，再放回选段。"))?;
        slots.insert(relocated, to);
    }
    Ok(())
}

/// Remove a block from the running graph. Keep ordinals for existing
/// projects and record the layout of each rewired source for safe reordering.
pub fn park(story: &Value, first: usize, last: usize, name: &str) -> Result<Value> {
    let ns = check_range(story, first, last)?;
    if last + 1 == ns.len() {
        let mut temporary = story.clone();
        let mut used = ns
            .iter()
            .map(id)
            .chain(parked_ids(story))
            .map(str::to_owned)
            .collect();
        let key = next_id(&mut used, "parked_end", &mut 1)?;
        rows_mut(&mut temporary)?
            .push(json!({"id":key,"type":"end","_editor":{"parking_anchor":true}}));
        let mut result = park(&temporary, first, last, name)?;
        let parked = result["_editor"]["parked"]
            .as_array_mut()
            .and_then(|v| v.last_mut())
            .context("存放区无效。")?;
        parked["temporary_end"] = json!(true);
        return Ok(result);
    }
    let end = ns.get(last + 1).context("请保留一个接回步骤。")?;
    let target = id(end);
    let selected: BTreeSet<_> = ns[first..=last].iter().map(|n| id(n).to_owned()).collect();
    ensure!(
        story.get("vanilla_import").is_none(),
        "涉及原版来源记录，请使用临时禁用保留原位。"
    );
    ensure!(
        ns[first..=last].iter().all(|n| !protected(n)),
        "存放区不能收起脚本或触发定义。"
    );
    let mut out = story.clone();
    let mut changed = Vec::new();
    let mut sources = BTreeMap::new();
    for (i, n) in rows_mut(&mut out)?.iter_mut().enumerate() {
        if (first..=last).contains(&i) {
            continue;
        }
        let who = id(n).to_owned();
        let previous = changed.len();
        let mut slot = 0;
        update_edges(n, |to| {
            slot += 1;
            if !selected.contains(to) {
                return None;
            }
            changed.push(json!({"from":who,"slot":slot,"to":to}));
            Some(target.to_owned())
        });
        if changed.len() != previous {
            sources.insert(who, edge_keys(&ns[i])?);
        }
    }
    let orig = selected
        .contains(text(story, "start"))
        .then(|| story["start"].clone());
    if orig.is_some() {
        out["start"] = json!(target);
    }
    let moved = take_translations(&mut out, &selected);
    let parked = rows_mut(&mut out)?.drain(first..=last).collect::<Vec<_>>();
    let mut item = json!({
        "name":name.trim(),"after":target,"had_editor":story.get("_editor").is_some(),
        "before":first.checked_sub(1).map(|i|id(&ns[i])),
        "nodes":parked,"start":orig,"changed":changed,"translations":moved,"edge_keys":sources,
    });
    if let Some(sections) = out
        .pointer_mut("/_editor/sections")
        .and_then(Value::as_array_mut)
    {
        trim_sections(sections, ns, &selected, (first, last))?;
        if story["_editor"]["sections"].as_array() != Some(sections) {
            let mut shape = sections.clone();
            layout_flags(&mut shape, &mut BTreeMap::new(), true);
            item["original_sections"] = story["_editor"]["sections"].clone();
            item["trimmed_sections"] = json!(shape);
        }
    }
    if out["_editor"].get("parked").is_none() {
        out["_editor"]["parked"] = json!([]);
    }
    out["_editor"]["parked"]
        .as_array_mut()
        .context("存放区元数据无效。")?
        .push(item);
    Ok(out)
}

pub fn unpark(story: &Value, slot: usize) -> Result<(Value, usize)> {
    ensure_editable(story)?;
    let ns = rows(story)?;
    let stash = &story["_editor"]["parked"][slot];
    let block = rows(stash)?;
    let target = text(stash, "after");
    let index = ns
        .iter()
        .position(|n| id(n) == target)
        .context("原来接回的步骤已被移除，请先恢复它或将选段复制到其他位置。")?;
    ensure!(
        index.checked_sub(1).map(|i| id(&ns[i])) == stash["before"].as_str(),
        "原位置已加入新步骤，可先恢复原有相邻关系或复制存放区内容。"
    );
    let used: BTreeSet<_> = ns.iter().map(id).collect();
    let mut out = story.clone();
    let mut restoring = BTreeSet::new();
    ensure!(!block.is_empty(), "存放区没有步骤。");
    for n in block {
        ensure!(
            n.is_object() && !id(n).is_empty() && !protected(n) && !is_disabled(n),
            "只能恢复结构化步骤。"
        );
        ensure!(
            restoring.insert(id(n)) && !used.contains(id(n)),
            "编号 {} 已被占用，请先处理重名。",
            id(n)
        );
        put_translations(&mut out, id(n), id(n), &stash["translations"][id(n)])?;
    }
    if let Some(key) = stash["start"].as_str() {
        ensure!(
            story["start"] == target && restoring.contains(key),
            "章节入口已改变，请先核对原入口。"
        );
        out["start"] = json!(key);
    }
    let mut changes = BTreeMap::<String, BTreeMap<u64, &str>>::new();
    for ch in stash["changed"].as_array().context("存放记录缺少来路。")? {
        let key = (
            text(ch, "from"),
            ch["slot"].as_u64().context("无法定位原连线。")?,
        );
        let to = text(ch, "to");
        ensure!(
            restoring.contains(to)
                && changes
                    .entry(key.0.to_owned())
                    .or_default()
                    .insert(key.1, to)
                    .is_none(),
            "存放记录含无效的连接。"
        );
    }
    for n in rows_mut(&mut out)? {
        let Some(slots) = changes.get_mut(id(n)) else {
            continue;
        };
        // Older projects only recorded the outgoing slot and temporary
        // destination. Retain their existing restore contract.
        if let Some(saved) = stash.get("edge_keys") {
            relocate_slots(n, saved, slots)?;
        }
        let mut counter = 0u64;
        update_edges(n, |edge| {
            counter += 1;
            if edge != target {
                return None;
            }
            slots.remove(&counter).map(str::to_owned)
        });
        ensure!(
            slots.is_empty(),
            "步骤 {} 原来进入选段的连线已改变。请将该出口接回 {target} 后再放回选段。",
            id(n)
        );
    }
    ensure!(
        changes.values().all(BTreeMap::is_empty),
        "原来进入选段的连线已改变，请核对后再恢复。"
    );
    rows_mut(&mut out)?.splice(index..index, block.iter().cloned());
    if stash["temporary_end"] == true {
        ensure!(
            index + 1 == ns.len()
                && ns[index] == json!({"id":target,"type":"end","_editor":{"parking_anchor":true}}),
            "暂存时建立的章节结尾已变更，未覆盖。"
        );
        rows_mut(&mut out)?.pop();
        ensure!(
            text(&out, "start") != target
                && !(0..rows(&out)?.len()).any(|i| successors(&out, i).iter().any(|v| v == target)),
            "有新步骤指向暂时的章节结尾，请先调整。"
        );
    }
    if let Some(saved) = stash.get("original_sections") {
        let mut sections = saved.as_array().context("暂存分区格式无效。")?.clone();
        let mut current = story["_editor"]["sections"]
            .as_array()
            .context("原分区已移除。")?
            .clone();
        let mut flags = BTreeMap::new();
        layout_flags(&mut current, &mut flags, true);
        ensure!(
            stash["trimmed_sections"].as_array() == Some(&current),
            "分区内容已改变，恢复前请核对分组。"
        );
        layout_flags(&mut sections, &mut flags, false);
        out["_editor"]["sections"] = json!(sections);
    }
    let saved = out["_editor"]["parked"]
        .as_array_mut()
        .context("存放记录缺少列表。")?;
    saved.remove(slot);
    if saved.is_empty() {
        if let Some(o) = out["_editor"].as_object_mut() {
            o.remove("parked");
        }
    }
    if out["_editor"].as_object().is_some_and(|m| m.is_empty()) && stash["had_editor"] != true {
        if let Some(o) = out.as_object_mut() {
            o.remove("_editor");
        }
    }
    Ok((out, index))
}

/// Conservative suggestions. Never erase a row with an annotation, translation,
/// explicit destination, outside reference, or bookmarked test expectation.
#[derive(Debug, Clone, PartialEq)]
pub struct Simplification {
    pub keep: usize,
    pub remove: usize,
    pub reason: String,
    pub seconds: Option<f64>,
}
pub(super) fn protect_strings<'a>(v: &'a Value, keys: &mut BTreeSet<&'a str>) {
    match v {
        Value::Object(o) => {
            for (k, v) in o {
                keys.insert(k);
                protect_strings(v, keys);
            }
        }
        Value::Array(a) => {
            for v in a {
                protect_strings(v, keys);
            }
        }
        Value::String(s) => {
            keys.insert(s);
        }
        _ => {}
    }
}
pub fn simplifications(story: &Value) -> Result<Vec<Simplification>> {
    let ns = rows(story)?;
    ensure!(
        story.get("vanilla_import").is_none() && story.get("vanilla_patch").is_none(),
        "原版来源步骤需要保留编号。"
    );
    let mut protected = BTreeSet::from([text(story, "start")]);
    protect_strings(&story["_editor"], &mut protected);
    for entries in story["localization"]["translations"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
    {
        for path in entries.as_object().into_iter().flat_map(|m| m.keys()) {
            if let Some((key, _)) = path.split_once('.') {
                protected.insert(key);
            }
        }
    }
    for n in ns {
        if n.get("_editor").is_some() {
            protect_strings(&n["_editor"], &mut protected);
        }
    }
    let mut destinations = BTreeSet::new();
    for (i, n) in ns.iter().enumerate() {
        if !follows_next(n) || n["type"] == "branch" {
            destinations.extend(successors(story, i));
        }
    }
    let mut list = Vec::new();
    let mut current = 0;
    while current + 1 < ns.len() {
        let a = &ns[current];
        let b = &ns[current + 1];
        let mut plan = None;
        if a["type"] == b["type"]
            && !protected.contains(id(b))
            && !destinations.contains(id(b))
            && a.get("goto").is_none()
            && b.get("goto").is_none()
            && a.get("_editor").is_none()
            && b.get("_editor").is_none()
        {
            let clean = |keys: &[&str]| {
                [a, b].iter().all(|n| {
                    n.as_object().is_some_and(|o| {
                        o.keys().all(|k| {
                            matches!(k.as_str(), "id" | "type") || keys.contains(&k.as_str())
                        })
                    })
                })
            };
            if a["type"] == "wait" && clean(&["seconds"]) {
                if let (Some(x), Some(y)) = (a["seconds"].as_f64(), b["seconds"].as_f64()) {
                    if x >= 0. && y >= 0. && (x + y).is_finite() {
                        plan = Some((format!("合并相邻等待 {x} 秒 + {y} 秒"), Some(x + y)));
                    }
                }
            } else if a["type"] == "mask" && a["show"] == b["show"] && clean(&["show"]) {
                plan = Some(("两次连续设置相同的遮罩".to_owned(), None));
            } else if a["type"] == "mood" && a["enabled"] == b["enabled"] && clean(&["enabled"]) {
                plan = Some(("两次连续设置相同的气泡模式".to_owned(), None));
            } else if a["type"] == "face"
                && a["character"] == b["character"]
                && a["facing"] == b["facing"]
                && clean(&["character", "facing"])
            {
                plan = Some(("人物与朝向均未变化".to_owned(), None));
            } else if a["type"] == "render_priority" {
                let keys = [
                    "target",
                    "character",
                    "slot",
                    "name",
                    "tag",
                    "order",
                    "enabled",
                ];
                if clean(&keys) && keys.iter().all(|key| a[*key] == b[*key]) {
                    plan = Some(("渲染对象和优先级均未变化".to_owned(), None));
                }
            }
        }
        if let Some((reason, seconds)) = plan {
            list.push(Simplification {
                keep: current,
                remove: current + 1,
                reason,
                seconds,
            });
            current += 2;
        } else {
            current += 1;
        }
    }
    Ok(list)
}

pub fn simplify(story: &Value, checked: &BTreeSet<usize>) -> Result<Value> {
    let mut out = story.clone();
    let plan = simplifications(story)?;
    let mut removed = BTreeSet::new();
    for p in plan.iter().filter(|p| checked.contains(&p.remove)) {
        if let Some(total) = p.seconds {
            out["nodes"][p.keep]["seconds"] = json!(total);
        }
        removed.insert(p.remove);
    }
    ensure!(&removed == checked, "候选步骤已变化，请重新扫描。");
    let mut index = 0;
    rows_mut(&mut out)?.retain(|_| {
        index += 1;
        !removed.contains(&(index - 1))
    });
    Ok(out)
}
