//! Revision-independent batch plans. Only the reviewed rows are modified.
//! No string replacement is performed on prose or translated text.
use super::*;
use crate::project::Project;
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Query {
    pub chapter: String,
    pub kind: String,
    pub actor: String,
    pub portrait: String,
    pub contains: String,
    pub rules: Vec<Predicate>,
}
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Predicate {
    pub field: String,
    pub op: String,
    pub value: Value,
}
impl Predicate {
    pub fn accepts(&self, n: &Value) -> bool {
        let field = n.get(&self.field);
        if self.op == "absent" {
            return field.is_none();
        }
        let Some(raw) = field else {
            return false;
        };
        let nums = raw.as_f64().zip(self.value.as_f64());
        let equal = nums.is_some_and(|(a, b)| a == b) || raw == &self.value;
        match self.op.as_str() {
            "exists" => true,
            "contains" => raw
                .as_str()
                .zip(self.value.as_str())
                .is_some_and(|(a, b)| a.contains(b)),
            "==" => equal,
            "!=" => !equal,
            ">" => nums.is_some_and(|(a, b)| a > b),
            ">=" => nums.is_some_and(|(a, b)| a >= b),
            "<" => nums.is_some_and(|(a, b)| a < b),
            "<=" => nums.is_some_and(|(a, b)| a <= b),
            _ => false,
        }
    }
}
impl Query {
    pub fn accepts(&self, chapter: &str, n: &Value) -> bool {
        (self.chapter.is_empty() || self.chapter == chapter)
            && (self.kind.is_empty() || n["type"] == self.kind)
            && (self.actor.is_empty() || n["character"] == self.actor)
            && (self.portrait.is_empty()
                || n["portrait"] == self.portrait
                || self.portrait == "@inherited" && n.get("portrait").is_none())
            && (self.contains.is_empty() || text(n, "text").contains(&self.contains))
            && !is_disabled(n)
            && self.rules.iter().all(|rule| rule.accepts(n))
    }
}
pub fn editable_scalar(kind: &str, key: &str) -> bool {
    if matches!(kind, "raw" | "block" | "native_action" | "native_branch")
        || matches!(
            key,
            "id" | "type"
                | "goto"
                | "resume_node"
                | "next_script"
                | "success"
                | "failure"
                | "win"
                | "lose"
                | "draw"
                | "code"
                | "death_id"
                | "lua"
                | "operations"
                | "script"
                | "library"
                | "remember"
                | "event_result"
        )
    {
        return false;
    }
    let spec = &crate::validate::node_schema()["nodes"][kind];
    let t = spec["required"]
        .get(key)
        .or_else(|| spec["optional"].get(key));
    t.and_then(Value::as_str)
        .is_some_and(|k| !matches!(k, "list" | "object" | "json" | "dict" | "code"))
}
#[derive(Debug, Clone)]
pub struct Change {
    pub chapter: String,
    pub index: usize,
    pub before: Value,
    pub after: Value,
}
impl Change {
    pub fn key(&self) -> &str {
        id(&self.before)
    }
    pub fn from_pair(s: &str, index: usize, old: &Value, next: Value) -> Self {
        Self {
            chapter: s.to_owned(),
            index,
            before: old.clone(),
            after: next,
        }
    }
}

pub fn batch(project: &Project, q: &Query, field: &str, value: &Value) -> Result<Vec<Change>> {
    ensure!(
        editable_scalar(&q.kind, field),
        "请选择可批量编辑的普通字段。"
    );
    ensure!(!value.is_object() && !value.is_array(), "请选择单个字段。");
    let mut out = vec![];
    for (sid, s) in &project.stories {
        if !q.chapter.is_empty() && q.chapter != *sid {
            continue;
        }
        for (i, n) in rows(s)?.iter().enumerate() {
            if !q.accepts(sid, n) || n[field] == *value {
                continue;
            }
            let mut changed = n.clone();
            if value.is_null() {
                if let Some(map) = changed.as_object_mut() {
                    map.remove(field);
                }
            } else {
                changed[field] = value.clone();
            }
            out.push(Change::from_pair(sid, i, n, changed));
        }
    }
    Ok(out)
}

pub fn apply_changes<'a>(
    p: &Project,
    selected: impl IntoIterator<Item = &'a Change>,
) -> Result<Edits> {
    let mut out = Edits::default();
    for c in selected {
        ensure!(
            id(&c.after) == c.key() && c.after["type"] == c.before["type"],
            "不能在批量修改中更改编号或类型。"
        );
        let s = out.chapter(p, &c.chapter)?;
        let dest = s["nodes"]
            .get_mut(c.index)
            .filter(|v| **v == c.before)
            .with_context(|| format!("{} / {} 已变化，请重新预览。", c.chapter, c.key()))?;
        *dest = c.after.clone();
    }
    ensure!(!out.stories.is_empty(), "请先勾选一处改动。");
    Ok(out)
}

#[derive(Default, Debug, Clone)]
pub struct Casting {
    pub from: String,
    pub to: String,
    pub portraits: BTreeMap<String, String>,
    pub include_affinity: bool,
}
fn match_actor(cid: &Value, from: &str) -> bool {
    cid.as_str().is_some_and(|s| {
        s == from || s.strip_prefix(crate::content::STORY_AFFINITY_PREFIX) == Some(from)
    })
}
fn effective(n: &Value, cast: &Casting) -> bool {
    cast.include_affinity || !matches!(text(n, "type"), "affinity" | "affinity_check")
}
fn inspect_actor(n: &Value, cast: &Casting, mut visit: impl FnMut(&str)) {
    fn recurse(n: &Value, cast: &Casting, f: &mut dyn FnMut(&str)) {
        if effective(n, cast) && match_actor(&n["character"], &cast.from) {
            if let Some(old) = n["portrait"].as_str().filter(|v| !v.is_empty()) {
                f(old);
            }
        }
        for key in [
            "cues",
            "actions",
            "round_dialogues",
            "options",
            "conditions",
        ] {
            for child in n[key].as_array().into_iter().flatten() {
                recurse(child, cast, f);
            }
        }
    }
    recurse(n, cast, &mut visit);
}
fn replace_id(v: &mut Value, c: &Casting) {
    if !match_actor(v, &c.from) {
        return;
    }
    *v = if v
        .as_str()
        .is_some_and(|id| id.starts_with(crate::content::STORY_AFFINITY_PREFIX))
        && !c.to.starts_with("user:")
    {
        json!(format!("{}{}", crate::content::STORY_AFFINITY_PREFIX, c.to))
    } else {
        json!(c.to)
    };
}
fn cast_node(n: &mut Value, c: &Casting) {
    if effective(n, c) && match_actor(&n["character"], &c.from) {
        replace_id(&mut n["character"], c);
        if let Some(to) = n["portrait"].as_str().and_then(|old| c.portraits.get(old)) {
            n["portrait"] = json!(to);
        }
        if n["type"] == "show" && c.from == "player" && c.to != "player" {
            if let Some(m) = n.as_object_mut() {
                m.remove("appearance");
            }
        }
    }
    if let Some(v) = n.get_mut("mood_character") {
        replace_id(v, c);
    }
    for v in n
        .get_mut("highlight_characters")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        replace_id(v, c);
    }
    if c.include_affinity {
        if let Some(v) = n.pointer_mut("/address/character") {
            replace_id(v, c);
        }
        for k in ["entries", "success_rewards", "failure_rewards", "modifiers"] {
            for row in n
                .get_mut(k)
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
            {
                if row["kind"] == "affinity" {
                    if let Some(v) = row.get_mut("key") {
                        replace_id(v, c);
                    }
                }
            }
        }
    }
    for key in [
        "cues",
        "actions",
        "round_dialogues",
        "options",
        "conditions",
    ] {
        for child in n
            .get_mut(key)
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            cast_node(child, c);
        }
    }
}
fn scope<'a>(
    p: &'a Project,
    chapter: &str,
    range: Option<(usize, usize)>,
) -> impl Iterator<Item = (&'a str, usize, &'a Value)> {
    let chapter = chapter.to_owned();
    p.stories
        .iter()
        .filter(move |(id, _)| chapter.is_empty() || **id == chapter)
        .flat_map(move |(sid, s)| {
            s["nodes"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
                .filter(move |(i, n)| {
                    !is_disabled(n)
                        && !matches!(
                            text(n, "type"),
                            "native_action" | "native_branch" | "raw" | "block"
                        )
                        && range.is_none_or(|(a, b)| *i >= a && *i <= b)
                })
                .map(move |(i, n)| (sid.as_str(), i, n))
        })
}
pub fn used_portraits(
    p: &Project,
    chapter: &str,
    range: Option<(usize, usize)>,
    c: &Casting,
) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (_, _, n) in scope(p, chapter, range) {
        inspect_actor(n, c, |v| {
            out.insert(v.to_owned());
        });
    }
    out
}
pub fn recast(
    p: &Project,
    chapter: &str,
    range: Option<(usize, usize)>,
    c: &Casting,
) -> Result<Vec<Change>> {
    ensure!(
        !c.from.is_empty() && !c.to.is_empty() && c.from != c.to,
        "请指定不同的原人物和新人物。"
    );
    ensure!(
        range.is_none() || !chapter.is_empty(),
        "选段范围需要指定章节。"
    );
    let mut out = vec![];
    for (sid, i, n) in scope(p, chapter, range) {
        if !match_actor(&n["character"], &c.from)
            && !match_actor(&n["mood_character"], &c.from)
            && ![
                "actions",
                "cues",
                "round_dialogues",
                "options",
                "conditions",
                "address",
                "highlight_characters",
                "entries",
                "success_rewards",
                "failure_rewards",
                "modifiers",
            ]
            .iter()
            .any(|key| n.get(*key).is_some())
        {
            continue;
        }
        let mut changed = n.clone();
        cast_node(&mut changed, c);
        if *n != changed {
            out.push(Change::from_pair(sid, i, n, changed));
        }
    }
    Ok(out)
}

/// Build all chapters off-document. Detect collisions case-insensitively,
/// including a custom existing path such as story/episode0002.json.
pub fn chapters(
    p: &Project,
    titles: &str,
    prefix: &str,
    start: usize,
    padding: usize,
    group: &str,
    chain: bool,
) -> Result<Vec<(String, Value)>> {
    let titles = titles
        .lines()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>();
    ensure!(!titles.is_empty(), "每行填写一个章节名。");
    ensure!(padding <= 16, "编号位数最多 16。");
    ensure!(
        group.chars().count() <= 80 && !group.chars().any(char::is_control),
        "请填写不超过 80 字的分组名。"
    );
    let mut reserved: BTreeSet<_> = p
        .stories
        .keys()
        .map(|s| s.to_ascii_lowercase())
        .chain(
            p.paths
                .values()
                .filter_map(|q| q.file_stem()?.to_str())
                .map(str::to_ascii_lowercase),
        )
        .collect();
    let mut out = Vec::<(String, Value)>::new();
    for (i, title) in titles.iter().enumerate() {
        let number = start.checked_add(i).context("章节编号过大。")?;
        let key = format!("{prefix}{number:0padding$}");
        ensure!(
            crate::editing::valid_id(&key),
            "章节编号 {key} 需要 1 到 64 位英文字母、数字、短横线或下划线。"
        );
        ensure!(
            reserved.insert(key.to_ascii_lowercase()),
            "编号或文件名 {key} 已存在，请修改起始值或前缀。"
        );
        ensure!(
            title.chars().count() <= 80 && !title.chars().any(char::is_control),
            "第 {} 章标题最多 80 字。",
            i + 1
        );
        let mut s = json!({"id":key,"story_schema":2,"title":title,"start":"say1","nodes":[
            {"type":"say","id":"say1","mode":"narrative","text":title},{"type":"end","id":"end1"}
        ]});
        if !group.trim().is_empty() {
            s["_editor"]["chapter_group"] = json!(group.trim());
        }
        if chain {
            if let Some((_, prev)) = out.last_mut() {
                prev["nodes"][1]["next_script"] = json!(key);
            }
        }
        out.push((key, s));
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub start: usize,
    pub end: usize,
    pub title: String,
    pub branches: Vec<(String, usize)>,
}
pub fn outline(story: &Value) -> Result<Vec<Section>> {
    let ns = rows(story)?;
    let lookup: BTreeMap<_, _> = ns.iter().enumerate().map(|(i, n)| (id(n), i)).collect();
    let mut starts = BTreeSet::from([0]);
    let mut titles = BTreeMap::new();
    for section in story["_editor"]["sections"]
        .as_array()
        .into_iter()
        .flatten()
    {
        for span in
            std::iter::once(section).chain(section["groups"].as_array().into_iter().flatten())
        {
            if let Some((&a, &b)) = lookup
                .get(text(span, "start"))
                .zip(lookup.get(text(span, "end")))
            {
                let first = a.min(b);
                let last = a.max(b);
                starts.insert(first);
                if last + 1 < ns.len() {
                    starts.insert(last + 1);
                }
                if let Some(title) = span["title"].as_str().filter(|t| !t.trim().is_empty()) {
                    titles.insert(first, title);
                }
            }
        }
    }
    let mut incoming = vec![0usize; ns.len()];
    for (i, n) in ns.iter().enumerate() {
        let targets = successors(story, i);
        for t in &targets {
            if let Some(&idx) = lookup.get(t.as_str()) {
                incoming[idx] += 1;
            }
        }
        if matches!(
            text(n, "type"),
            "scene"
                | "background"
                | "branch"
                | "choice"
                | "dice"
                | "combat"
                | "battle"
                | "battle_result"
        ) || targets.len() > 1
            || n["_editor"]["outline_title"].is_string()
            || story["start"] == id(n)
        {
            starts.insert(i);
        }
        if targets.len() > 1
            || matches!(
                text(n, "type"),
                "choice" | "branch" | "dice" | "combat" | "battle" | "battle_result"
            )
        {
            for t in targets {
                if let Some(&idx) = lookup.get(t.as_str()) {
                    starts.insert(idx);
                }
            }
        }
    }
    starts.extend(
        incoming
            .iter()
            .enumerate()
            .filter_map(|(i, &count)| (count > 1).then_some(i)),
    );
    let mut out = vec![];
    let mut anchors = starts.into_iter().peekable();
    while let Some(i) = anchors.next() {
        let Some(n) = ns.get(i) else { continue };
        let label = n["_editor"]["outline_title"]
            .as_str()
            .or_else(|| titles.get(&i).copied())
            .or_else(|| n["_editor"]["note"].as_str())
            .or_else(|| {
                ["text", "title", "image", "view", "menu_title"]
                    .iter()
                    .find_map(|key| n[key].as_str().filter(|s| !s.trim().is_empty()))
            })
            .unwrap_or("");
        let mut branches = vec![];
        if n["type"] == "choice" {
            for o in n["options"].as_array().into_iter().flatten() {
                if let Some(&at) = lookup.get(text(o, "goto")) {
                    branches.push((text(o, "text").into(), at));
                }
            }
        } else {
            let targets = successors(story, i);
            if targets.len() > 1 {
                for t in targets {
                    if let Some(&at) = lookup.get(t.as_str()) {
                        branches.push((t, at));
                    }
                }
            }
        }
        out.push(Section {
            start: i,
            end: anchors.peek().copied().unwrap_or(ns.len()) - 1,
            title: label.chars().take(80).collect(),
            branches,
        });
    }
    Ok(out)
}
