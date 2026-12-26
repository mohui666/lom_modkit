//! Walk only known input fields. Several independent namespaces accept identical
//! strings (for instance a local numeric flag and an original game flag).
use super::*;
use crate::project::Project;
use std::collections::VecDeque;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Domain {
    Custom,
    Flag,
    Persistent,
    Quest,
    EventVar,
    Task,
    Affinity,
    Attribute,
    OfficialFlag,
    Checkpoint,
    EventFlag,
    Item,
    Talent,
    Mission,
}
use Domain::*;
impl Domain {
    pub fn label(self) -> &'static str {
        match self {
            Custom => "自定义旗标",
            Flag => "MOD 旗标",
            Persistent => "存档变量与选择",
            Quest => "战役任务",
            EventVar => "事件变量",
            Task => "事件任务",
            Affinity => "好感",
            Attribute => "属性",
            OfficialFlag => "原版数值旗标",
            Checkpoint => "检查点",
            EventFlag => "剧情记录",
            Item => "物品",
            Talent => "天赋",
            Mission => "原版任务",
        }
    }
    pub fn lifetime(self) -> &'static str {
        match self {
            Custom | Flag => "连续剧情",
            Quest => "战役会话",
            Persistent | EventVar | Task => "作品存档",
            _ => "玩家状态",
        }
    }
    pub fn renameable(self) -> bool {
        matches!(self, Custom | Flag | Persistent | Quest | EventVar | Task)
    }
    pub fn code(self) -> &'static str {
        match self {
            Custom => "custom",
            Flag => "flag",
            Persistent => "persistent",
            Quest => "quest",
            EventVar => "var",
            Task => "task",
            Affinity => "affinity",
            Attribute => "stat",
            OfficialFlag => "game_flag",
            Checkpoint => "condition",
            EventFlag => "story",
            Item => "item",
            Talent => "talent",
            Mission => "mission",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Symbol {
    pub domain: Domain,
    pub name: String,
}
impl Symbol {
    pub fn new(domain: Domain, name: &str) -> Self {
        Self {
            domain,
            name: name.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Document {
    Chapter(String),
    Scenario,
    Manifest,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    pub doc: Document,
    pub node: String,
    pub path: String,
    pub write: bool,
    pub map_key: bool,
    pub dormant: bool,
}

#[derive(Debug, Clone, Default)]
pub struct VariableIndex {
    pub all: BTreeMap<Symbol, Vec<Site>>,
    pub has_script: bool,
    // A structured flag award writes both modflags and AddStory. A check or a
    // test fixture alone never couples two otherwise independent namespaces.
    story_writers: BTreeSet<String>,
}
const TRIGGER_FLAGS: [&str; 2] = ["when_flag_set", "when_flag_clear"];
fn escape(s: &str) -> String {
    s.replace('~', "~0").replace('/', "~1")
}
struct Reader<'a> {
    output: &'a mut VariableIndex,
    doc: Document,
    node: String,
    dormant: bool,
}
impl Reader<'_> {
    fn push(&mut self, d: Domain, name: &str, path: &str, write: bool, map_key: bool) {
        if !name.is_empty() {
            if d == Flag && write && !map_key {
                self.output.story_writers.insert(name.into());
            }
            self.output
                .all
                .entry(Symbol::new(d, name))
                .or_default()
                .push(Site {
                    doc: self.doc.clone(),
                    node: self.node.clone(),
                    path: path.into(),
                    write,
                    map_key,
                    dormant: self.dormant,
                });
        }
    }
    fn field(&mut self, n: &Value, base: &str, key: &str, d: Domain, write: bool) {
        if let Some(name) = n[key].as_str() {
            self.push(d, name, &format!("{base}/{key}"), write, false);
        }
    }
    fn map(&mut self, n: &Value, base: &str, key: &str, d: Domain, write: bool) {
        if let Some(obj) = n[key].as_object() {
            for name in obj.keys() {
                self.push(d, name, &format!("{base}/{key}"), write, true);
            }
        }
    }
    fn typed(&mut self, n: &Value, base: &str) {
        let kind = text(n, "type");
        let fields = match kind {
            "custom_flag" | "custom_flag_check" => Some((Custom, "key")),
            "persistent_var" | "persistent_check" => Some((Persistent, "key")),
            "mod_quest" | "quest_check" => Some((Quest, "quest")),
            "stat" | "stat_set" | "stat_check" => Some((Attribute, "key")),
            "affinity" | "affinity_check" => Some((Affinity, "character")),
            "item" | "item_check" | "use_item" => Some((Item, "item")),
            "talent" | "talent_check" => Some((Talent, "talent")),
            "flag" => Some((Flag, "flag")),
            "game_flag" => Some((OfficialFlag, "flag")),
            "mission" => Some((Mission, "key")),
            "raw" | "block" | "native_action" | "native_branch" => {
                self.output.has_script = true;
                None
            }
            _ => None,
        };
        if let Some((d, key)) = fields {
            self.field(n, base, key, d, !kind.ends_with("_check"));
        }
        if kind == "free_trigger" {
            // The exporter trims these fields when assembling campaign.triggers.
            for (key, domain) in [
                ("when_flag_set", EventFlag),
                ("when_flag_clear", EventFlag),
                ("when_affinity", Affinity),
            ] {
                self.push(
                    domain,
                    text(n, key).trim(),
                    &format!("{base}/{key}"),
                    false,
                    false,
                );
            }
        }
        if kind == "custom_shop" {
            for (i, item) in n["items"].as_array().into_iter().flatten().enumerate() {
                let path = format!("{base}/items/{i}");
                self.field(item, &path, "item", Item, false);
                let condition = &item["condition"];
                let domain = match text(condition, "source") {
                    "mod" => Flag,
                    "condition" => Checkpoint,
                    _ => continue,
                };
                self.field(
                    condition,
                    &format!("{path}/condition"),
                    "key",
                    domain,
                    false,
                );
            }
        }
        if matches!(kind, "branch" | "flag_check") {
            let (d, key) = match text(n, "source") {
                "condition" | "game" => (Checkpoint, "flag"),
                "stat" => (Attribute, "stat"),
                "flag_value" => (OfficialFlag, "flag"),
                _ => (Flag, "flag"),
            };
            if n["source"] != "multiple" {
                self.field(n, base, key, d, false);
            }
            for (i, c) in n["conditions"].as_array().into_iter().flatten().enumerate() {
                let d = match text(c, "source") {
                    "condition" | "game" => Checkpoint,
                    "stat" => Attribute,
                    "flag_value" => OfficialFlag,
                    _ => Flag,
                };
                self.field(
                    c,
                    &format!("{base}/conditions/{i}"),
                    if d == Attribute { "stat" } else { "flag" },
                    d,
                    false,
                );
            }
        }
        if kind == "choice" {
            for (i, option) in n["options"].as_array().into_iter().flatten().enumerate() {
                let p = format!("{base}/options/{i}");
                self.field(option, &p, "remember", Persistent, true);
                for (j, c) in option["conditions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                {
                    self.typed(c, &format!("{p}/conditions/{j}"));
                }
            }
        }
        if let Some(group) = n.get("address") {
            self.field(
                group,
                &format!("{base}/address"),
                "character",
                Affinity,
                false,
            );
            for (i, rule) in group["rules"].as_array().into_iter().flatten().enumerate() {
                for k in ["key", "choice"] {
                    self.field(
                        rule,
                        &format!("{base}/address/rules/{i}"),
                        k,
                        Persistent,
                        false,
                    );
                }
            }
        }
        for bucket in ["entries", "success_rewards", "failure_rewards", "modifiers"] {
            for (i, row) in n[bucket].as_array().into_iter().flatten().enumerate() {
                let field = if bucket == "modifiers" {
                    "source"
                } else {
                    "kind"
                };
                if let Some(d) = effect_domain(text(row, field)) {
                    self.field(
                        row,
                        &format!("{base}/{bucket}/{i}"),
                        "key",
                        d,
                        bucket != "modifiers",
                    );
                }
            }
        }
        if kind == "parallel" {
            for (i, act) in n["actions"].as_array().into_iter().flatten().enumerate() {
                self.typed(act, &format!("{base}/actions/{i}"));
            }
        }
        if is_disabled(n) && !self.dormant {
            self.dormant = true;
            self.typed(
                &n["_editor"]["suspended"]["original"],
                &format!("{base}/_editor/suspended/original"),
            );
            self.dormant = false;
        }
    }
    fn chapter(&mut self, v: &Value) {
        for (i, n) in v["nodes"].as_array().into_iter().flatten().enumerate() {
            self.node = id(n).into();
            self.typed(n, &format!("/nodes/{i}"));
        }
        self.dormant = true;
        for (i, list) in v["_editor"]["parked"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            for (j, n) in list["nodes"].as_array().into_iter().flatten().enumerate() {
                self.node = id(n).into();
                self.typed(n, &format!("/_editor/parked/{i}/nodes/{j}"));
            }
        }
        self.dormant = false;
        self.node.clear();
        for (i, case) in v["_editor"]["tests"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let initial = &case["initial"];
            let path = format!("/_editor/tests/{i}/initial");
            self.map(initial, &path, "variables", Attribute, true);
            self.map(initial, &path, "game_flags", OfficialFlag, true);
            // Recorded predicates use typed dictionary keys. Never replace
            // unqualified substrings in test descriptions or unrelated IDs.
            for key in initial["observed"]
                .as_object()
                .into_iter()
                .flat_map(|m| m.keys())
            {
                let Some((family, name)) = key.split_once(':') else {
                    continue;
                };
                let (domain, name) = match family {
                    "persistent" => (Persistent, name),
                    "quest" => (Quest, name),
                    "affinity" => (Affinity, name),
                    "talent" => (Talent, name),
                    "item" => {
                        let Some((_, id)) = name.split_once(':') else {
                            continue;
                        };
                        (Item, id)
                    }
                    _ => continue,
                };
                self.push(domain, name, &format!("{path}/observed"), true, true);
            }
            for side in ["initial", "assert"] {
                for (k, d) in [("custom_flags", Custom), ("flags", Flag)] {
                    self.map(
                        &case[side],
                        &format!("/_editor/tests/{i}/{side}"),
                        k,
                        d,
                        side == "initial",
                    );
                }
            }
        }
    }
    fn predicate(&mut self, v: &Value, path: &str) {
        let d = match text(v, "source") {
            "task" => Some(Task),
            "variable" => Some(EventVar),
            "affinity" => Some(Affinity),
            "stat" => Some(Attribute),
            "game_flag" => Some(OfficialFlag),
            "flag" => Some(EventFlag),
            _ => None,
        };
        if let Some(d) = d {
            self.field(v, path, "key", d, false);
        }
        for group in ["all", "any"] {
            for (i, item) in v[group].as_array().into_iter().flatten().enumerate() {
                self.predicate(item, &format!("{path}/{group}/{i}"));
            }
        }
        if let Some(not) = v.get("not") {
            self.predicate(not, &format!("{path}/not"));
        }
    }
    fn scenario(&mut self, v: &Value) {
        for (i, t) in v["tasks"].as_array().into_iter().flatten().enumerate() {
            self.node = id(t).into();
            let path = format!("/tasks/{i}");
            self.field(t, &path, "id", Task, true);
            for (j, step) in t["transitions"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
            {
                self.predicate(&step["when"], &format!("{path}/transitions/{j}/when"));
            }
        }
        for (i, e) in v["events"].as_array().into_iter().flatten().enumerate() {
            self.node = id(e).into();
            self.predicate(&e["when"], &format!("/events/{i}/when"));
            for (j, modifier) in e["weight_modifiers"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
            {
                self.predicate(
                    &modifier["when"],
                    &format!("/events/{i}/weight_modifiers/{j}/when"),
                );
            }
            for (result, row) in e["outcomes"].as_object().into_iter().flatten() {
                let path = format!("/events/{i}/outcomes/{}", escape(result));
                self.map(row, &path, "tasks", Task, true);
                self.map(row, &path, "variables", EventVar, true);
                for (j, a) in row["actions"].as_array().into_iter().flatten().enumerate() {
                    if let Some(d) = effect_domain(text(a, "type")) {
                        self.field(
                            a,
                            &format!("{path}/actions/{j}"),
                            "key",
                            if d == Flag { EventFlag } else { d },
                            true,
                        );
                    }
                }
            }
        }
    }
}
fn effect_domain(s: &str) -> Option<Domain> {
    match s {
        "stat" => Some(Attribute),
        "affinity" => Some(Affinity),
        "flag" => Some(Flag),
        "game_flag" => Some(OfficialFlag),
        "item" => Some(Item),
        "talent" => Some(Talent),
        _ => None,
    }
}
impl VariableIndex {
    pub fn shares_story_key(&self, symbol: &Symbol) -> bool {
        symbol.domain == Flag && self.story_writers.contains(&symbol.name)
    }

    pub fn scan(project: &Project) -> Self {
        let mut output = Self::default();
        let mut reader = Reader {
            output: &mut output,
            doc: Document::Manifest,
            node: String::new(),
            dormant: false,
        };
        for (i, t) in project.manifest["campaign"]["triggers"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            reader.node = text(t, "script").to_owned();
            for field in TRIGGER_FLAGS {
                reader.field(
                    t,
                    &format!("/campaign/triggers/{i}"),
                    field,
                    EventFlag,
                    false,
                );
            }
            reader.field(
                &t["when_affinity"],
                &format!("/campaign/triggers/{i}/when_affinity"),
                "character",
                Affinity,
                false,
            );
        }
        if let Some(s) = project.scenario.as_ref() {
            reader.doc = Document::Scenario;
            reader.scenario(s);
        }
        for (sid, story) in &project.stories {
            reader.doc = Document::Chapter(sid.clone());
            reader.chapter(story);
        }
        // Collapse only the actual dual writers. The list presented for review
        // is also the entire rename plan, including parked and suspended rows.
        for name in &output.story_writers {
            if let Some(sites) = output.all.remove(&Symbol::new(EventFlag, name)) {
                output
                    .all
                    .entry(Symbol::new(Flag, name))
                    .or_default()
                    .extend(sites);
            }
        }
        output
    }
}

#[derive(Debug, Clone, Default)]
pub struct Edits {
    pub stories: BTreeMap<String, Value>,
    pub scenario: Option<Value>,
    pub manifest: Option<Value>,
}
impl Edits {
    pub fn chapter<'a>(&'a mut self, project: &Project, chapter: &str) -> Result<&'a mut Value> {
        let original = project
            .stories
            .get(chapter)
            .context("原章节已不存在，请重新预览。")?;
        Ok(self
            .stories
            .entry(chapter.to_owned())
            .or_insert_with(|| original.clone()))
    }
    pub fn check(&self, p: &Project, catalog: &Value) -> Result<()> {
        for (key, story) in &self.stories {
            ensure_editable(story).with_context(|| format!("章节 {key} 不支持自动修改"))?;
            crate::validate::validate_story_with_catalog(story, catalog)
                .with_context(|| format!("章节 {key}，所有修改均未应用"))?;
        }
        let manifest = self.manifest.as_ref().unwrap_or(&p.manifest);
        if self.manifest.is_some() {
            crate::validate::validate_manifest(manifest)?;
        }
        if let Some(s) = self.scenario.as_ref() {
            let mut stories = p.stories.clone();
            for (sid, v) in &self.stories {
                stories.insert(sid.clone(), v.clone());
            }
            crate::scenario::validate(s, manifest, &stories)?;
        }
        Ok(())
    }
    pub fn apply(self, p: &mut Project) {
        for (k, v) in self.stories {
            p.stories.insert(k, v);
        }
        if let Some(v) = self.scenario {
            p.scenario = Some(v);
        }
        if let Some(v) = self.manifest {
            p.manifest = v;
        }
    }
}

// A reopened package contains both the generated trigger and its ownership
// snapshot. Keep the pair identical so the exporter can remove it again when
// the author later edits or deletes the declaration. Never adopt an orphan.
fn rename_trigger_snapshots(original: &Value, changed: &mut Value, from: &str, to: &str) {
    let Some(triggers) = original["campaign"]["triggers"].as_array() else {
        return;
    };
    for snapshot in changed
        .get_mut("node_free_triggers")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        if TRIGGER_FLAGS.iter().any(|key| snapshot[*key] == from) && triggers.contains(snapshot) {
            for key in TRIGGER_FLAGS {
                if snapshot[key] == from {
                    snapshot[key] = json!(to);
                }
            }
        }
    }
}

pub fn rename_symbol(p: &Project, symbol: &Symbol, new_name: &str) -> Result<Edits> {
    let new_name = new_name.trim();
    ensure!(
        symbol.domain.renameable(),
        "原版编号与玩家状态不支持自动改名。"
    );
    ensure!(
        !new_name.is_empty()
            && new_name != symbol.name
            && new_name.chars().count() <= 64
            && !new_name.chars().any(char::is_control),
        "请输入新的名称，最多 64 字。"
    );
    if matches!(symbol.domain, Quest | EventVar | Task | Persistent) {
        ensure!(
            crate::editing::valid_id(new_name),
            "此类变量请用英文字母、数字、短横线或下划线。"
        );
    }
    if symbol.domain == Persistent {
        ensure!(
            symbol.name.starts_with("echo_") == new_name.starts_with("echo_"),
            "记住的选择需保留 echo_ 前缀，其他存档变量不能占用此前缀。"
        );
    }
    let index = VariableIndex::scan(p);
    let linked = index.shares_story_key(symbol);
    ensure!(
        !(index
            .all
            .contains_key(&Symbol::new(symbol.domain, new_name))
            || linked && index.all.contains_key(&Symbol::new(EventFlag, new_name))),
        "同类名称已存在，请避免合并两个变量。"
    );
    let sites = index.all.get(symbol).context("原名称已不存在。")?;
    if linked && sites.iter().any(|site| site.doc == Document::Scenario) {
        ensure!(
            crate::editing::valid_id(new_name),
            "事件剧情记录需用英文字母、数字、短横线或下划线。"
        );
    }
    let mut edits = Edits::default();
    for site in sites {
        let doc = match &site.doc {
            Document::Chapter(sid) => edits.chapter(p, sid)?,
            Document::Manifest => edits.manifest.get_or_insert_with(|| p.manifest.clone()),
            Document::Scenario => edits
                .scenario
                .get_or_insert_with(|| p.scenario.clone().unwrap_or_default()),
        };
        let at = doc
            .pointer_mut(&site.path)
            .context("字段位置发生变化，请重新扫描。")?;
        if site.map_key {
            let values = at.as_object_mut().context("变量表无效。")?;
            let map_name = |name: &str| {
                if site.path.ends_with("/initial/observed") {
                    format!("{}:{name}", symbol.domain.code())
                } else {
                    name.to_owned()
                }
            };
            let to = map_name(new_name);
            ensure!(!values.contains_key(&to), "目标名称已被占用。");
            let value = values
                .remove(&map_name(&symbol.name))
                .context("源变量不存在。")?;
            values.insert(to, value);
        } else {
            let mut current = at.as_str();
            if linked
                && matches!(site.doc, Document::Chapter(_))
                && site
                    .path
                    .rsplit('/')
                    .next()
                    .is_some_and(|key| TRIGGER_FLAGS.contains(&key))
            {
                current = current.map(str::trim);
            }
            ensure!(
                current == Some(symbol.name.as_str()),
                "引用已变化，请重新扫描。"
            );
            *at = json!(new_name);
        }
    }
    if linked {
        if let Some(manifest) = edits.manifest.as_mut() {
            rename_trigger_snapshots(&p.manifest, manifest, &symbol.name, new_name);
        }
    }
    for domain in std::iter::once(symbol.domain).chain(linked.then_some(EventFlag)) {
        for (sid, story) in &p.stories {
            let notes = &story["_editor"]["variable_notes"][domain.code()];
            ensure!(notes.get(new_name).is_none(), "新名称已有备注，未覆盖。");
            if notes.get(&symbol.name).is_none() {
                continue;
            }
            let target = edits.chapter(p, sid)?;
            if let Some(map) = target["_editor"]["variable_notes"][domain.code()].as_object_mut() {
                if let Some(note) = map.remove(&symbol.name) {
                    map.insert(new_name.to_owned(), note);
                }
            }
        }
    }
    Ok(edits)
}

#[derive(Default, Debug)]
pub struct Impact {
    pub affected: BTreeSet<(String, String)>,
    pub outputs: Vec<(String, String)>,
    pub decisions: Vec<(String, String)>,
    pub users: BTreeMap<Symbol, Vec<Site>>,
    pub tests: Vec<(String, String)>,
    pub events: BTreeSet<String>,
    pub tasks: BTreeSet<String>,
    pub uncertain: bool,
}
/// A conservative reachability walk from the actual selection. Downstream
/// operations and independent readers are listed separately from recorded tests.
pub fn impact(
    p: &Project,
    index: &VariableIndex,
    chapter: &str,
    selected: &BTreeSet<String>,
) -> Impact {
    let mut out = Impact::default();
    let mut queue: VecDeque<_> = selected
        .iter()
        .map(|k| (chapter.to_owned(), k.clone()))
        .collect();
    let mut lookups = BTreeMap::<&str, BTreeMap<&str, usize>>::new();
    while let Some((sid, nid)) = queue.pop_front() {
        let Some(s) = p.stories.get(&sid) else {
            out.uncertain = true;
            continue;
        };
        if !out.affected.insert((sid.clone(), nid.clone())) {
            continue;
        }
        let Some(&i) = lookups
            .entry(text(s, "id"))
            .or_insert_with(|| {
                s["nodes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                    .map(|(i, n)| (id(n), i))
                    .collect()
            })
            .get(nid.as_str())
        else {
            out.uncertain = true;
            continue;
        };
        let node = &s["nodes"][i];
        let kind = text(node, "type");
        let next = successors(s, i);
        if next.len() > 1 || matches!(kind, "choice" | "dice" | "branch" | "combat" | "battle") {
            out.decisions.push((sid.clone(), nid.clone()));
        }
        if matches!(kind, "raw" | "block" | "native_action" | "native_branch") {
            out.uncertain = true;
        }
        if kind == "end" && !text(node, "next_script").is_empty() {
            let to = text(node, "next_script");
            if let Some(story) = p.stories.get(to) {
                queue.push_back((to.into(), text(story, "start").to_owned()));
            } else {
                out.uncertain = true;
            }
        } else if next.is_empty() {
            out.outputs.push((sid.clone(), nid.clone()));
        }
        queue.extend(next.into_iter().map(|key| (sid.clone(), key)));
    }
    for (symbol, sites) in &index.all {
        if sites.iter().any(|s|matches!(&s.doc,Document::Chapter(sid) if sid==chapter && s.write && !s.dormant && selected.contains(&s.node))) {
            let readers=sites.iter().filter(|s|!s.write&&!s.dormant).cloned().collect::<Vec<_>>();
            for s in &readers{
                if s.doc==Document::Scenario {
                    if s.path.starts_with("/tasks/"){out.tasks.insert(s.node.clone());}
                    if s.path.starts_with("/events/"){out.events.insert(s.node.clone());}
                }
            }
            out.users.insert(symbol.clone(),readers);
        }
    }
    let affected_chapters = out
        .affected
        .iter()
        .map(|(sid, _)| sid.as_str())
        .collect::<BTreeSet<_>>();
    for e in p
        .scenario
        .as_ref()
        .into_iter()
        .flat_map(|s| s["events"].as_array())
        .flatten()
    {
        if affected_chapters.contains(text(e, "script")) {
            out.events.insert(id(e).to_owned());
            for (_, row) in e["outcomes"].as_object().into_iter().flatten() {
                out.tasks.extend(
                    row["tasks"]
                        .as_object()
                        .into_iter()
                        .flat_map(|tasks| tasks.keys())
                        .cloned(),
                );
            }
        }
    }
    // A test can enter this chapter through an earlier chapter's ending.
    // Walk the reverse chapter links once, including independently indexed
    // readers of a changed state. This is a conservative rerun suggestion.
    let mut concerned = affected_chapters.clone();
    for site in out.users.values().flatten() {
        if let Document::Chapter(sid) = &site.doc {
            concerned.insert(sid.as_str());
        }
    }
    let mut callers = BTreeMap::<&str, Vec<&str>>::new();
    for (sid, s) in &p.stories {
        for n in s["nodes"].as_array().into_iter().flatten() {
            if n["type"] == "end" {
                if let Some(next) = n["next_script"].as_str() {
                    callers.entry(next).or_default().push(sid);
                }
            }
        }
    }
    let mut pending: Vec<&str> = concerned.iter().copied().collect();
    while let Some(sid) = pending.pop() {
        for &caller in callers.get(sid).into_iter().flatten() {
            if concerned.insert(caller) {
                pending.push(caller);
            }
        }
    }
    for (sid, s) in &p.stories {
        for case in s["_editor"]["tests"].as_array().into_iter().flatten() {
            let start = case["story"].as_str().unwrap_or(sid);
            let mut rerun = start == chapter || concerned.contains(start);
            if !rerun {
                let required = &case["assert"]["reaches_node"];
                rerun = selected.contains(required.as_str().unwrap_or(""))
                    || required
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|v| selected.contains(v.as_str().unwrap_or("")));
            }
            if rerun {
                out.tests.push((sid.clone(), text(case, "name").to_owned()));
            }
        }
    }
    out
}
