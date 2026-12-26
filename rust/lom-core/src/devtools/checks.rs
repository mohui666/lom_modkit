//! Integer boundaries and conservative branch diagnostics. Execute no Lua.
//! Candidate points partition the supported integer predicates into equivalence
//! classes. An incomplete or unknown search never proves a contradiction.
use super::*;
use serde_json::json;

#[derive(Debug, Clone, Serialize, Default)]
pub struct Plan {
    pub findings: Vec<Finding>,
    pub cases: Vec<Probe>,
}
#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    pub code: &'static str,
    pub story: String,
    pub node: String,
    pub message: String,
    pub witness: Value,
}
#[derive(Debug, Clone, Serialize)]
pub struct Probe {
    pub story: String,
    pub node: String,
    pub input: String,
    pub value: Value,
    pub outcome: Option<bool>,
    pub detail: String,
}
fn field<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}
impl Plan {
    fn report(&mut self, s: &str, n: &str, code: &'static str, message: String, witness: Value) {
        self.findings.push(Finding {
            story: s.into(),
            node: n.into(),
            code,
            message,
            witness,
        });
    }
    fn probe(&mut self, s: &str, n: &str, term: &Term, detail: &str) {
        for value in term.candidates() {
            self.cases.push(Probe {
                story: s.into(),
                node: n.into(),
                input: term.key.clone(),
                outcome: term.evaluate(&value),
                value,
                detail: detail.into(),
            });
        }
    }
}

#[derive(Debug, Clone)]
struct Term {
    key: String,
    op: String,
    threshold: Value,
}
impl Term {
    fn new(key: String, op: &str, threshold: Value) -> Self {
        Self {
            key,
            op: op.into(),
            threshold,
        }
    }
    fn evaluate(&self, v: &Value) -> Option<bool> {
        let op = self.op.as_str();
        Some(match op {
            "eq" | "==" | "=" => v == &self.threshold,
            "ne" | "!=" | "~=" | "≠" => v != &self.threshold,
            "lt" | "<" => v.as_i64()? < self.threshold.as_i64()?,
            "le" | "<=" => v.as_i64()? <= self.threshold.as_i64()?,
            "gt" | ">" => v.as_i64()? > self.threshold.as_i64()?,
            "ge" | ">=" => v.as_i64()? >= self.threshold.as_i64()?,
            _ => return None,
        })
    }
    fn candidates(&self) -> Vec<Value> {
        let (min, max) = match self.key.as_str() {
            k if k.starts_with("flag:") || k.starts_with("condition:") || k.starts_with("mod:") => {
                (0, 1)
            }
            k if k.starts_with("affinity:") => (0, 100),
            k if k.starts_with("item:") || k.starts_with("talent:") => (0, i32::MAX as i64),
            "time:month" => (1, 12),
            "time:stage" => (1, 3),
            "time:year" => (1, i32::MAX as i64),
            _ => (i32::MIN as i64, i32::MAX as i64),
        };
        if let Some(x) = self.threshold.as_i64() {
            let mut points = vec![x.saturating_sub(1), x, x.saturating_add(1)];
            for point in &mut points {
                *point = (*point).clamp(min, max);
            }
            points.dedup();
            return points.into_iter().map(Value::from).collect();
        }
        if self.threshold.is_string() {
            return vec![self.threshold.clone()];
        }
        vec![]
    }
}
fn read_term(v: &Value) -> Option<Term> {
    let typ = field(v, "type");
    let source = field(v, "source");
    let flag = field(v, "flag");
    let key = field(v, "key");
    let op = v["op"].as_str().unwrap_or(">=");
    let check = |name: String| v.get("value").map(|val| Term::new(name, op, val.clone()));
    let boolean = |name: String| {
        Some(Term::new(
            name,
            "==",
            json!(if v["invert"] == true { 0 } else { 1 }),
        ))
    };
    match typ {
        "stat_check" => check(format!("stat:{key}")),
        "activity" => check(format!("stat:{}", field(v, "stat"))),
        "custom_flag_check" => check(format!("custom_flag:{key}")),
        "persistent_check" => check(format!("persistent:{key}")),
        "affinity_check" => check(format!("affinity:{}", field(v, "character"))),
        "talent_check" => check(format!("talent:{}", field(v, "talent"))),
        "item_check" => Some(Term::new(
            format!("item:{}:{}", field(v, "category"), field(v, "item")),
            if v["invert"] == true { "==" } else { ">" },
            json!(0),
        )),
        "quest_check" => Some(Term::new(
            format!("quest:{}", field(v, "quest")),
            "==",
            v["state"].clone(),
        )),
        "flag_check" => match source {
            "mod" => boolean(format!("flag:{flag}")),
            "condition" => boolean(format!("condition:{flag}")),
            "flag_value" => check(format!("game_flag:{flag}")),
            _ => None,
        },
        "" => match source {
            "mod" => boolean(format!("flag:{flag}")),
            "condition" => boolean(format!("condition:{flag}")),
            "game" => Some(Term::new(
                format!("checkpoint:{flag}"),
                v["op"].as_str().unwrap_or("=="),
                v["value"].clone(),
            )),
            "stat" if v["stat"].is_string() => check(format!("stat:{}", field(v, "stat"))),
            "flag_value" => check(format!("game_flag:{flag}")),
            "time" | "task" | "variable" | "flag" | "stat" | "affinity" | "game_flag" => {
                check(format!("{source}:{key}"))
            }
            _ => None,
        },
        _ => None,
    }
}
#[derive(Clone)]
enum Expr {
    Unknown,
    Term(Term),
    Not(Box<Expr>),
    Group(bool, Vec<Expr>),
}
impl Expr {
    fn from(v: &Value) -> Self {
        for (k, any) in [("all", false), ("any", true)] {
            if let Some(rows) = v[k].as_array() {
                return Self::Group(any, rows.iter().map(Self::from).collect());
            }
        }
        if let Some(row) = v.get("not") {
            return Self::Not(Box::new(Self::from(row)));
        }
        if let Some(rows) = v["conditions"].as_array() {
            return Self::Group(v["match"] == "any", rows.iter().map(Self::from).collect());
        }
        read_term(v).map_or(Self::Unknown, Self::Term)
    }
    fn visit(&self, cb: &mut impl FnMut(&Term)) {
        match self {
            Self::Term(t) => cb(t),
            Self::Not(t) => t.visit(cb),
            Self::Group(_, list) => {
                for entry in list {
                    entry.visit(cb);
                }
            }
            Self::Unknown => {}
        }
    }
    fn eval(&self, vars: &BTreeMap<String, Value>) -> Option<bool> {
        match self {
            Self::Term(t) => t.evaluate(vars.get(&t.key)?),
            Self::Not(t) => Some(!t.eval(vars)?),
            Self::Group(any, list) => {
                let mut fallback = Some(!*any);
                for e in list {
                    match e.eval(vars) {
                        Some(value) if value == *any => return Some(*any),
                        None => fallback = None,
                        _ => {}
                    }
                }
                fallback
            }
            Self::Unknown => None,
        }
    }
}
enum Evidence {
    Found(Value),
    Impossible,
    Unknown,
}
fn witness(e: &Expr, aim: bool, states: &BTreeMap<String, Vec<Value>>) -> Evidence {
    let mut map = BTreeMap::<String, Vec<Value>>::new();
    e.visit(&mut |t| {
        let list = map.entry(t.key.clone()).or_default();
        if let Some(options) = states.get(&t.key) {
            if list.is_empty() {
                list.extend(options.iter().cloned());
            }
        } else {
            for value in t.candidates() {
                if !list.contains(&value) {
                    list.push(value);
                }
            }
            if t.threshold.is_string() && !list.contains(&Value::Null) {
                list.push(Value::Null);
            }
        }
    });
    let mut count = 1usize;
    for list in map.values() {
        count = count.saturating_mul(list.len());
    }
    let mut unknown = count == 0 || count > 4096;
    'states: for mut i in 0..count.min(4096) {
        let mut vars = BTreeMap::new();
        for (key, list) in &map {
            let v = &list[i % list.len()];
            i /= list.len();
            vars.insert(key.clone(), v.clone());
        }
        match e.eval(&vars) {
            Some(b) if b == aim => {
                // An unspecified enum state is not a concrete game witness.
                if vars.values().any(Value::is_null) {
                    unknown = true;
                    continue 'states;
                }
                return Evidence::Found(json!(vars));
            }
            None => unknown = true,
            _ => {}
        }
    }
    if unknown {
        Evidence::Unknown
    } else {
        Evidence::Impossible
    }
}
fn check_group(
    plan: &mut Plan,
    s: &str,
    id: &str,
    detail: &str,
    expr: &Expr,
    states: &BTreeMap<String, Vec<Value>>,
) {
    expr.visit(&mut |t| plan.probe(s, id, t, detail));
    match witness(expr, true, states) {
        Evidence::Impossible => plan.report(
            s,
            id,
            "contradiction",
            format!("{detail} 的条件无法同时成立，请核对上下限、任务状态或分组"),
            Value::Null,
        ),
        Evidence::Unknown => plan.report(
            s,
            id,
            "undetermined",
            format!("{detail} 含未知条件或组合过多，需实测"),
            Value::Null,
        ),
        _ => {}
    }
}

fn scan_node(plan: &mut Plan, s: &str, n: &Value) {
    let id = field(n, "id");
    let states = BTreeMap::new();
    match field(n, "type") {
        "choice" => {
            let mut choices = vec![];
            for (i, row) in n["options"].as_array().into_iter().flatten().enumerate() {
                let expr = if field(row, "text").starts_with('~') {
                    Expr::Group(true, Vec::new())
                } else if row.get("conditions").is_none() {
                    Expr::Group(false, Vec::new())
                } else {
                    let e = Expr::from(row);
                    check_group(
                        plan,
                        s,
                        id,
                        &format!("选项 {} · {}", i + 1, field(row, "text")),
                        &e,
                        &states,
                    );
                    e
                };
                choices.push(expr);
            }
            let menu = Expr::Group(true, choices);
            match witness(&menu, false, &states) {
                Evidence::Found(v) => plan.report(
                    s,
                    id,
                    "all_locked",
                    "存在全部选项锁定的输入，建议核对无条件退路和前置状态".into(),
                    v,
                ),
                Evidence::Unknown => plan.report(
                    s,
                    id,
                    "undetermined",
                    "尚不能确认是否存在可选项，请用实际进度验证".into(),
                    Value::Null,
                ),
                Evidence::Impossible => {}
            }
        }
        "dice" => {
            for (i, b) in n["bands"].as_array().into_iter().flatten().enumerate() {
                if b["upper"].is_i64() {
                    plan.probe(
                        s,
                        id,
                        &Term::new("dice:total".into(), "<=", b["upper"].clone()),
                        &format!("第 {} 档上界", i + 1),
                    );
                }
            }
            for m in n["modifiers"].as_array().into_iter().flatten() {
                if m["threshold"].is_i64() {
                    plan.probe(
                        s,
                        id,
                        &Term::new(
                            format!("{}:{}", field(m, "source"), field(m, "key")),
                            field(m, "op"),
                            m["threshold"].clone(),
                        ),
                        "骰子加值条件",
                    );
                }
            }
        }
        "branch" if n["source"] == "multiple" => {
            check_group(plan, s, id, "组合检定", &Expr::from(n), &states)
        }
        "branch" => {
            for (i, row) in n["cases"].as_array().into_iter().flatten().enumerate() {
                let (source, key) = if n["source"] == "stat" {
                    ("stat", field(n, "stat"))
                } else {
                    (n["source"].as_str().unwrap_or("mod"), field(n, "flag"))
                };
                let op = if matches!(source, "stat" | "flag_value") {
                    row["op"].as_str().unwrap_or(">=")
                } else {
                    "=="
                };
                let term = Term::new(format!("{source}:{key}"), op, row["value"].clone());
                let detail = format!("第 {} 个分支条件", i + 1);
                if matches!(source, "mod" | "condition") {
                    // Plain branch cases use the game's result codes. Other
                    // predicates, including a multiple branch, use booleans.
                    for value in [json!(1), json!(2)] {
                        plan.cases.push(Probe {
                            story: s.into(),
                            node: id.into(),
                            input: term.key.clone(),
                            outcome: term.evaluate(&value),
                            value,
                            detail: format!("{detail} · 1 成立，2 不成立"),
                        });
                    }
                } else {
                    plan.probe(s, id, &term, &detail);
                }
            }
        }
        _ => {
            if let Some(t) = read_term(n) {
                check_group(plan, s, id, "检定", &Expr::Term(t), &states);
            }
        }
    }
}
fn awards(n: &Value, follows: impl Fn(&str) -> bool) -> Vec<String> {
    let mut labels = Vec::new();
    let mut multiple = |entries: &Value| {
        for item in entries.as_array().into_iter().flatten() {
            if item["amount"].as_i64().is_some_and(|v| v > 0) {
                labels.push(format!("{}:{}", field(item, "kind"), field(item, "key")));
            }
        }
    };
    match field(n, "type") {
        "reward" | "result_screen" => multiple(&n["entries"]),
        "activity" => {
            // Only the outcome that leads back to the loop can issue
            // repeated rewards. Do not blame a payout on the way out.
            for (outcome, rewards) in [
                ("success", "success_rewards"),
                ("failure", "failure_rewards"),
            ] {
                if follows(field(n, outcome)) {
                    multiple(&n[rewards]);
                }
            }
        }
        "item" if n["remove"] != true => labels.push(format!("item:{}", field(n, "item"))),
        "stat" if n["delta"].as_i64().is_some_and(|v| v > 0) => {
            labels.push(format!("stat:{}", field(n, "key")))
        }
        "affinity" if n["delta"].as_i64().is_some_and(|v| v > 0) => {
            labels.push(format!("affinity:{}", field(n, "character")))
        }
        "talent" if n["level"].as_i64().is_some_and(|v| v > 0) => {
            labels.push(format!("talent:{}", field(n, "talent")))
        }
        _ => {}
    }
    labels
}

fn repeatable_event(event: &Value) -> bool {
    event["once"] == false
        && event["enabled"] != false
        && event["chance"].as_f64().is_none_or(|p| p > 0.0)
}

/// Two iterative DFS passes find *only* members of a cycle, not rewards merely
/// reachable after a loop. Include explicit cross-chapter continuations.
fn repeat_risks(plan: &mut Plan, p: &Project) {
    let mut nodes = Vec::new();
    let mut index = BTreeMap::new();
    for (s, story) in &p.stories {
        for (i, n) in story["nodes"].as_array().into_iter().flatten().enumerate() {
            index.insert((s.as_str(), field(n, "id")), nodes.len());
            nodes.push((s, story, i, n));
        }
    }
    let mut edges = vec![Vec::<usize>::new(); nodes.len()];
    let mut rev = vec![Vec::new(); nodes.len()];
    for (i, &(s, story, j, n)) in nodes.iter().enumerate() {
        for target in crate::analysis::successors(story, j) {
            if let Some(&to) = index.get(&(s, target.as_str())) {
                edges[i].push(to);
            }
        }
        if let Some(next) = n["next_script"].as_str() {
            if let Some(st) = p.stories.get(next) {
                if let Some(&to) = index.get(&(next, field(st, "start"))) {
                    edges[i].push(to);
                }
            }
        }
        for &to in &edges[i] {
            rev[to].push(i);
        }
    }
    // Repeated event entry can award a benefit again even without a cycle.
    // Use one multi-source walk over existing edges, keeping a shortest
    // witness per reward even if many events share a lengthy chapter.
    let mut pending = std::collections::VecDeque::new();
    let mut queued = vec![false; nodes.len()];
    for event in p
        .scenario
        .as_ref()
        .and_then(|sc| sc["events"].as_array())
        .into_iter()
        .flatten()
        .filter(|v| repeatable_event(v))
    {
        let chapter = field(event, "script");
        let Some(story) = p.stories.get(chapter) else {
            continue;
        };
        let Some(&entry) = index.get(&(chapter, field(story, "start"))) else {
            continue;
        };
        if !queued[entry] {
            queued[entry] = true;
            pending.push_back((entry, field(event, "id"), chapter));
        }
    }
    while let Some((i, event, origin)) = pending.pop_front() {
        let (chapter, _, _, node) = nodes[i];
        let grant = awards(node, |_| true);
        if !grant.is_empty() {
            plan.report(
                chapter,
                field(node, "id"),
                "recurring_story_reward",
                format!(
                    "可重复事件 {event} 能到达这里并发放 {}，请核对领取条件",
                    grant.join("、")
                ),
                json!({"event":event,"entry":origin,"rewards":grant}),
            );
        }
        for &to in &edges[i] {
            if !queued[to] {
                queued[to] = true;
                pending.push_back((to, event, origin));
            }
        }
    }
    let mut visited = vec![false; nodes.len()];
    let mut order = Vec::new();
    for root in 0..nodes.len() {
        if visited[root] {
            continue;
        }
        let mut stack = vec![(root, false)];
        while let Some((i, done)) = stack.pop() {
            if done {
                order.push(i);
            } else if !visited[i] {
                visited[i] = true;
                stack.push((i, true));
                stack.extend(edges[i].iter().map(|&next| (next, false)));
            }
        }
    }
    visited.fill(false);
    let mut membership = vec![usize::MAX; nodes.len()];
    for root in order.into_iter().rev() {
        if visited[root] {
            continue;
        }
        let mut stack = vec![root];
        let mut component = vec![];
        while let Some(i) = stack.pop() {
            if visited[i] {
                continue;
            }
            visited[i] = true;
            component.push(i);
            membership[i] = root;
            stack.extend(rev[i].iter().copied());
        }
        if component.len() == 1 && !edges[root].contains(&root) {
            continue;
        }
        for i in component {
            let (s, _, _, n) = nodes[i];
            let grant = awards(n, |next| {
                index
                    .get(&(s.as_str(), next))
                    .is_some_and(|&x| membership[x] == root)
            });
            if !grant.is_empty() {
                plan.report(
                    s,
                    field(n, "id"),
                    "repeat_reward",
                    format!("循环内可能重复发放 {}，请核对领取标记", grant.join("、")),
                    Value::Null,
                );
            }
        }
    }
    // A common reward after a merge may issue what a preceding arm just gave.
    for (i, incoming) in rev.iter().enumerate().filter(|(_, v)| v.len() > 1) {
        let (s, _, _, n) = nodes[i];
        let grant = awards(n, |_| true);
        if grant.is_empty() {
            continue;
        }
        let mut duplicate = BTreeSet::new();
        for &from in incoming {
            let mut cursor = from;
            let mut to = i;
            for _ in 0..32 {
                if cursor == i {
                    break;
                }
                let prev = nodes[cursor].3;
                let previous = awards(prev, |target| field(nodes[to].3, "id") == target);
                for label in &previous {
                    if grant.contains(label) {
                        duplicate.insert(label.clone());
                    }
                }
                if rev[cursor].len() != 1
                    || edges[cursor].len() != 1
                    || !previous.is_empty()
                    || !matches!(
                        field(prev, "type"),
                        "say" | "wait" | "message" | "sound" | "audio"
                    )
                {
                    break;
                }
                to = cursor;
                cursor = rev[cursor][0];
            }
        }
        if !duplicate.is_empty() {
            plan.report(
                s,
                field(n, "id"),
                "merged_reward",
                "汇合前后包含相同奖励，请核对是否重复领取".into(),
                json!(duplicate),
            );
        }
    }
}

pub fn plan(p: &Project) -> Plan {
    let mut result = Plan::default();
    for (s, story) in &p.stories {
        for n in story["nodes"].as_array().into_iter().flatten() {
            scan_node(&mut result, s, n);
        }
    }
    repeat_risks(&mut result, p);
    if let Some(sc) = &p.scenario {
        let states = sc["tasks"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|v| {
                (
                    format!("task:{}", field(v, "id")),
                    v["states"].as_array().cloned().unwrap_or_default(),
                )
            })
            .collect();
        for task in sc["tasks"].as_array().into_iter().flatten() {
            let name = field(task, "id");
            for tr in task["transitions"].as_array().into_iter().flatten() {
                let guard = Expr::Term(Term::new(format!("task:{name}"), "==", tr["from"].clone()));
                let test = Expr::Group(false, vec![guard, Expr::from(&tr["when"])]);
                check_group(
                    &mut result,
                    "",
                    "",
                    &format!("任务 {name} · {} → {}", field(tr, "from"), field(tr, "to")),
                    &test,
                    &states,
                );
            }
        }
        for event in sc["events"].as_array().into_iter().flatten() {
            let s = field(event, "script");
            let id = field(event, "id");
            check_group(
                &mut result,
                s,
                "",
                &format!("事件 {id}"),
                &Expr::from(&event["when"]),
                &states,
            );
            for (i, row) in event["weight_modifiers"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
            {
                let test = Expr::Group(
                    false,
                    vec![Expr::from(&event["when"]), Expr::from(&row["when"])],
                );
                check_group(
                    &mut result,
                    s,
                    "",
                    &format!("事件 {id} · 权重修正 {}", i + 1),
                    &test,
                    &states,
                );
            }
            if repeatable_event(event)
                && event["outcomes"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .any(|(_, v)| {
                        v["actions"].as_array().into_iter().flatten().any(|a| {
                            matches!(field(a, "type"), "item" | "stat" | "affinity" | "talent")
                                && a["op"] != "set"
                                && a["op"] != "remove"
                                && a["value"].as_i64().is_some_and(|v| v > 0)
                        })
                    })
            {
                result.report(
                    s,
                    "",
                    "recurring_event_reward",
                    format!("事件 {id} 可重复并包含奖励，核对判定周期与领取条件"),
                    Value::Null,
                );
            }
        }
    }
    result
}
pub fn node_probes(story: &str, n: &Value) -> Plan {
    let mut plan = Plan::default();
    scan_node(&mut plan, story, n);
    plan
}
