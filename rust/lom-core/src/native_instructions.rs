//! Authoring presets for calls and settings verified in the original story scripts.
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

pub fn inventory() -> &'static Value {
    static INVENTORY: OnceLock<Value> = OnceLock::new();
    INVENTORY.get_or_init(|| {
        serde_json::from_str(include_str!("../data/native-api-inventory.json"))
            .expect("bundled original instruction inventory")
    })
}

fn listed(key: &str, value: &str) -> bool {
    inventory()[key]
        .as_array()
        .is_some_and(|entries| entries.iter().any(|entry| entry == value))
}

pub fn is_value_call(method: &str) -> bool {
    listed("values", method)
}

fn literal(value: impl Into<Value>) -> Value {
    json!({"kind":"literal","value":value.into()})
}

fn member(object: Value, field: &str) -> Value {
    json!({"kind":"member","object":object,"field":field})
}

pub fn reference(path: &str) -> Value {
    let mut parts = path.split('.');
    let head = json!({"kind":"name","name":parts.next().unwrap_or("")});
    parts.fold(head, member)
}

pub fn local(name: &str) -> Value {
    json!({"kind":"local","name":name,"symbol":name})
}

fn call(method: &str, args: Vec<Value>) -> Value {
    json!({"kind":"call","function":reference(method),"args":args})
}

fn named_table(fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    let entries = fields
        .into_iter()
        .map(|(key, value)| json!({"key":literal(key),"value":value}))
        .collect::<Vec<_>>();
    json!({"kind":"table","entries":entries})
}

fn action(expression: Value) -> Value {
    json!({"kind":"call","expression":expression})
}

fn assign(target: Value, value: Value) -> Value {
    json!({"kind":"assign","target":target,"value":value})
}

fn character() -> Value {
    call("characters.Get", vec![literal("player")])
}

fn portrait() -> Value {
    call(
        "characters.GetPortrait",
        vec![literal("player"), literal("normal")],
    )
}

fn stage_options(show: bool) -> Value {
    let mut fields = vec![
        ("character", character()),
        ("fadeDuration", literal(0)),
        ("useDefaultSettings", literal(false)),
    ];
    if show {
        fields.extend([
            ("portrait", portrait()),
            ("fromPosition", literal("M")),
            ("toPosition", literal("M")),
            ("facing", literal("right")),
            ("moveDuration", literal(0)),
        ]);
    }
    named_table(fields)
}

pub fn call_template(method: &str) -> Option<Value> {
    let count = inventory()["calls"][method].as_u64()? as usize;
    let args = match method {
        "choose" => vec![json!({"kind":"table","entries":[
            {"value":literal("")}, {"value":literal("")}
        ]})],
        "runblock" => vec![reference("flowcharts.common"), literal("flash")],
        "runwait" => vec![call("mainui.HidePicture", vec![])],
        "getvar" => vec![reference("flowcharts.common"), literal("FlashDuration")],
        "setsaydialog" => vec![reference("saydialogs.character")],
        "setmenudialog" => vec![reference("menudialogs.Center")],
        "setcharacter" | "stage.showPortrait" => vec![character(), portrait()],
        "stage.show" => vec![stage_options(true)],
        "stage.hide" => vec![stage_options(false)],
        "checkpointmanager.Dice" => vec![literal(""), named_table([])],
        "dicemenudialog.SetRandom" => vec![literal(0), named_table([])],
        "dicemenudialog.ExecuteRoll" => vec![local("result"), literal(0), literal("")],
        "dicemenudialog.Setup" => ["ResultCount", "Result", "Header", "Additions"]
            .into_iter()
            .map(|field| member(local("result"), field))
            .collect(),
        "math.random" => vec![literal(1)],
        "topmaskgradient.Show" => vec![literal(true)],
        _ => (0..count)
            .map(
                |index| match inventory()["arguments"][method][index].as_str() {
                    Some("boolean") => literal(true),
                    Some("string") | Some("call") => literal(""),
                    Some("number" | "unary" | "binary") => literal(0),
                    Some("table") => named_table([]),
                    Some("name" | "member" | "local") => local("result"),
                    _ => literal(Value::Null),
                },
            )
            .collect(),
    };
    Some(call(method, args))
}

fn flowchart_of(variable: &str) -> &str {
    if variable == "ViewName" {
        "view"
    } else {
        "common"
    }
}

fn flow_value(variable: &str) -> Value {
    member(
        call(
            "getvar",
            vec![
                reference(&format!("flowcharts.{}", flowchart_of(variable))),
                literal(variable),
            ],
        ),
        "value",
    )
}

fn flow_default(variable: &str) -> Value {
    match variable {
        "FlashName" => literal("white"),
        "ShockPosition" => literal("M"),
        "ViewName" => literal("black"),
        _ => literal(0.3),
    }
}

pub fn block_table(block: &str) -> &'static str {
    match block {
        "out" | "out_2" | "out_white" | "view" | "view_white" => "view",
        _ => "common",
    }
}

pub fn block_variables(block: &str) -> &'static [&'static str] {
    match block {
        "flash" => &["FlashName", "FlashDuration"],
        "shake" => &["ShakeDuration"],
        "shock" | "vshock" => &["ShockPosition", "ShockDuration"],
        "view" | "view_white" => &["ViewName"],
        _ => &[],
    }
}

pub fn preset(key: &str) -> Option<Value> {
    let operations = if let Some(block) = key.strip_prefix("block:") {
        if !listed("blocks", block) {
            return None;
        }
        let mut operations = block_variables(block)
            .iter()
            // A reveal consumes the scene's current ViewName on each route.
            // Only an explicit background selection should assign a new one.
            .filter(|var| **var != "ViewName")
            .map(|var| assign(flow_value(var), flow_default(var)))
            .collect::<Vec<_>>();
        operations.push(action(call(
            "runblock",
            vec![
                reference(&format!("flowcharts.{}", block_table(block))),
                literal(block),
            ],
        )));
        operations
    } else if let Some(variable) = key.strip_prefix("set:") {
        if listed("flow_variables", variable) {
            vec![assign(flow_value(variable), flow_default(variable))]
        } else if listed("dialog_options", variable) {
            vec![assign(reference(variable), literal(true))]
        } else if listed("global_targets", variable) {
            vec![assign(reference(variable), literal(0))]
        } else {
            return None;
        }
    } else if key == "return" {
        vec![json!({"kind":"return","value":literal(Value::Null)})]
    } else if key == "local" {
        vec![assign(local("result"), literal(0))]
    } else {
        let mut expression = call_template(key)?;
        if listed("wait_only", key) {
            expression = call("runwait", vec![expression]);
        }
        if is_value_call(key) {
            vec![assign(local("result"), expression)]
        } else {
            vec![action(expression)]
        }
    };
    Some(json!({"type":"native_action","operations":operations}))
}

pub fn returns(node: &Value) -> bool {
    node["type"] == "native_action"
        && node["operations"]
            .as_array()
            .is_some_and(|ops| ops.last().is_some_and(|op| op["kind"] == "return"))
}

pub fn block_key(expr: &Value) -> Option<&str> {
    if expr["kind"] != "call" || path_name(&expr["function"]).as_deref() != Some("runblock") {
        return None;
    }
    let key = expr["args"][1]["value"].as_str()?;
    let flowchart = path_name(&expr["args"][0])?;
    (listed("blocks", key) && flowchart == format!("flowcharts.{}", block_table(key)))
        .then_some(key)
}

pub fn display_block(ops: &[Value]) -> Option<&str> {
    let (last, setup) = ops.split_last()?;
    let block = block_key(&last["expression"])?;
    setup
        .iter()
        .all(|op| {
            op["kind"] == "assign"
                && flow_setting(&op["target"])
                    .is_some_and(|var| block_variables(block).contains(&var))
        })
        .then_some(block)
}

fn split_operations(ops: Vec<Value>) -> Vec<Vec<Value>> {
    let mut split: Vec<Vec<Value>> = Vec::new();
    for op in ops {
        if let Some(block) = block_key(&op["expression"]) {
            // A flowchart block and its own immediate settings are one action.
            let first = split
                .iter()
                .rposition(|previous| {
                    previous.len() != 1
                        || previous[0]["kind"] != "assign"
                        || !flow_setting(&previous[0]["target"])
                            .is_some_and(|var| block_variables(block).contains(&var))
                })
                .map_or(0, |index| index + 1);
            let mut group = split.drain(first..).flatten().collect::<Vec<_>>();
            group.push(op);
            split.push(group);
        } else {
            split.push(vec![op]);
        }
    }
    split
}

/// Only literal targets can be replaced without destroying a computed expression.
pub fn chapter_target(node: &Value) -> Option<(&str, bool)> {
    if node["type"] != "native_action" {
        return None;
    }
    let ops = node["operations"].as_array()?;
    let immediate = match ops.as_slice() {
        [_] => false,
        [_, tail] if tail["kind"] == "return" && is_call(&tail["value"], "Init", 0) => true,
        _ => return None,
    };
    let expr = &ops[0]["expression"];
    if ops[0]["kind"] != "call"
        || !is_call(expr, "SetNextScript", 1)
        || expr["args"][0]["kind"] != "literal"
    {
        return None;
    }
    Some((expr["args"][0]["value"].as_str()?, immediate))
}
fn is_call(expr: &Value, method: &str, count: usize) -> bool {
    let f = &expr["function"];
    expr["kind"] == "call"
        && f["kind"] == "member"
        && f["field"] == method
        && f["object"]["kind"] == "name"
        && f["object"]["name"] == "luamanager"
        && expr["args"].as_array().is_some_and(|v| v.len() == count)
}
pub fn loads_chapter(node: &Value) -> bool {
    node["type"] == "native_action"
        && node["operations"].as_array().is_some_and(|ops| {
            ops.iter()
                .any(|op| is_call(&op["expression"], "Init", 0) || is_call(&op["value"], "Init", 0))
        })
}
pub fn chapter_operations(target: &str, immediate: bool) -> Value {
    let mut ops = vec![action(call(
        "luamanager.SetNextScript",
        vec![literal(target)],
    ))];
    if immediate {
        ops.push(json!({"kind":"return","value":call("luamanager.Init",vec![])}));
    }
    Value::Array(ops)
}

/// A named flowchart effect has a single form with its parameter bindings.
/// Other calls, assignments and returns must have their own editable steps.
pub fn needs_split(node: &Value) -> bool {
    node["type"] == "native_action"
        && node["operations"]
            .as_array()
            .is_some_and(|ops| ops.len() > 1 && display_block(ops).is_none())
        && chapter_target(node).is_none()
}

/// Only normalize the editable tree after verifying the original package.
/// Never rewrite vanilla_import.origins, the delta base or the source on disk.
pub fn split_imported_actions(story: &mut Value) -> usize {
    let Some(nodes) = story.get_mut("nodes").and_then(Value::as_array_mut) else {
        return 0;
    };
    if !nodes.iter().any(needs_split) {
        return 0;
    }
    let positions = nodes
        .iter()
        .enumerate()
        .filter_map(|(i, node)| Some((node["id"].as_str()?.to_string(), i)))
        .collect::<BTreeMap<_, _>>();
    let mut used = positions.keys().cloned().collect::<BTreeSet<_>>();
    let mut ends = BTreeMap::new();
    let mut expanded = Vec::with_capacity(nodes.len());
    for mut node in std::mem::take(nodes) {
        if !needs_split(&node) {
            expanded.push(node);
            continue;
        }
        let id = node["id"].as_str().unwrap_or("original").to_owned();
        let original = node.as_object_mut().unwrap();
        let Value::Array(ops) = original.remove("operations").unwrap() else {
            unreachable!("verified native operation array");
        };
        let parts = split_operations(ops);
        let mut parts = parts.into_iter();
        node["operations"] = Value::Array(parts.next().unwrap());
        if parts.len() == 0 {
            expanded.push(node);
            continue;
        }
        let first = node.as_object_mut().unwrap();
        let goto = first.remove("goto");
        let wait = first.remove("wait_after");
        expanded.push(node);
        let mut ordinal = 1;
        for part in parts {
            let next = loop {
                let proposed = format!("{id}_op{ordinal}");
                ordinal += 1;
                if used.insert(proposed.clone()) {
                    break proposed;
                }
            };
            expanded.push(json!({"type":"native_action","id":next,"operations":part}));
        }
        let last = expanded.last_mut().unwrap();
        for (field, value) in [("goto", goto), ("wait_after", wait)] {
            if let Some(value) = value {
                last[field] = value;
            }
        }
        ends.insert(id, last["id"].clone());
    }
    *nodes = expanded;
    if let Some(sections) = story
        .get_mut("_editor")
        .and_then(|editor| editor.get_mut("sections"))
        .and_then(Value::as_array_mut)
    {
        for section in sections {
            extend_range(section, &positions, &ends);
            if let Some(groups) = section.get_mut("groups").and_then(Value::as_array_mut) {
                for group in groups {
                    extend_range(group, &positions, &ends);
                }
            }
        }
    }
    ends.len()
}

fn extend_range(
    item: &mut Value,
    positions: &BTreeMap<String, usize>,
    ends: &BTreeMap<String, Value>,
) {
    let start = item["start"].as_str().and_then(|id| positions.get(id));
    let end = item["end"].as_str().and_then(|id| positions.get(id));
    let key = if start > end { "start" } else { "end" };
    if let Some(tail) = item[key].as_str().and_then(|anchor| ends.get(anchor)) {
        item[key] = tail.clone();
    }
}

fn path_name(value: &Value) -> Option<String> {
    match value["kind"].as_str()? {
        "name" => Some(value["name"].as_str()?.to_owned()),
        "member" => Some(format!(
            "{}.{}",
            path_name(&value["object"])?,
            value["field"].as_str()?
        )),
        _ => None,
    }
}

fn flow_setting(target: &Value) -> Option<&str> {
    let object = &target["object"];
    if target["kind"] != "member"
        || target["field"] != "value"
        || object["kind"] != "call"
        || path_name(&object["function"]).as_deref() != Some("getvar")
    {
        return None;
    }
    let key = object["args"][1]["value"].as_str()?;
    let flowchart = path_name(&object["args"][0])?;
    (listed("flow_variables", key) && flowchart == format!("flowcharts.{}", flowchart_of(key)))
        .then_some(key)
}

fn check_calls(value: &Value) -> Result<()> {
    if let Some(function) = value.get("function").filter(|_| value["kind"] == "call") {
        let name = path_name(function).unwrap_or_default();
        ensure!(
            inventory()["calls"][&name].is_number(),
            "未知原版指令 {name}"
        );
    }
    if let Some(fields) = value.as_object() {
        fields.values().try_for_each(check_calls)?;
    } else if let Some(items) = value.as_array() {
        items.iter().try_for_each(check_calls)?;
    }
    Ok(())
}

pub(crate) fn validate_authored(node: &Value) -> Result<()> {
    if node["type"] == "native_branch" {
        check_calls(&node["condition"])?;
        crate::native_flow::expression(&node["condition"])?;
        return Ok(());
    }
    let ops = node["operations"]
        .as_array()
        .context("原版指令缺少操作列表")?;
    ensure!(!ops.is_empty(), "请添加原版指令");
    for (index, operation) in ops.iter().enumerate() {
        crate::native_flow::operation(operation)?;
        check_calls(operation)?;
        if operation["kind"] == "assign" {
            let target = &operation["target"];
            ensure!(
                target["kind"] == "local"
                    || target["kind"] == "index" && target["object"]["kind"] == "local"
                    || path_name(target).is_some_and(|path| listed("global_targets", &path))
                    || flow_setting(target).is_some(),
                "原版指令写入了未知的游戏设置"
            );
        }
        if operation["kind"] == "return" {
            ensure!(index + 1 == ops.len(), "返回步骤必须放在原版指令末尾");
        }
    }
    ensure!(
        !returns(node)
            || node.get("goto").is_none() && node["wait_after"].as_f64().unwrap_or(0.0) == 0.0,
        "返回步骤没有下一步和动作后停留"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_original_call_and_flow_setting_makes_a_compilable_node() {
        let data = inventory();
        let mut keys = data["calls"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        for (section, prefix) in [
            ("blocks", "block:"),
            ("flow_variables", "set:"),
            ("global_targets", "set:"),
        ] {
            keys.extend(
                data[section]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|key| format!("{prefix}{}", key.as_str().unwrap())),
            );
        }
        keys.extend(["local".into(), "return".into()]);
        for key in keys {
            let mut step = preset(&key).unwrap();
            step["id"] = json!("original_call");
            let story = json!({"id":"main","title":"原版指令","story_schema":2,"start":"original_call",
                "nodes":[step, {"id":"end_step","type":"end"}]});
            crate::validate::validate_story(&story).unwrap_or_else(|err| panic!("{key}: {err:#}"));
            let lua = crate::codegen::compile_story(&story, None, None, None)
                .unwrap_or_else(|err| panic!("{key}: {err:#}"));
            assert!(lua.contains("local __lom_locals = {}"), "{key}");
        }
    }

    #[test]
    fn ordinary_story_can_use_results_and_rejects_unregistered_calls() {
        let mut lookup = preset("math.random").unwrap();
        lookup["id"] = json!("lookup");
        let story = json!({"id":"main","title":"原版查询","story_schema":2,"start":"lookup","nodes":[
            lookup,
            {"id":"check","type":"native_branch","condition":{"kind":"binary","op":"==","left":local("result"),"right":literal(1)},
             "success":"success","failure":"failure"},
            {"id":"success","type":"end"},{"id":"failure","type":"end"}
        ]});
        let lua = crate::codegen::compile_story(&story, None, None, None).unwrap();
        assert!(lua.contains("__lom_locals[\"result\"] = math.random(1)"));
        assert!(lua.contains("if (__lom_locals[\"result\"] == 1) then"));
        let mut invalid = story;
        invalid["nodes"][0]["operations"][0]["value"]["function"] =
            reference("unregistered.method");
        assert!(crate::codegen::compile_story(&invalid, None, None, None).is_err());
    }

    #[test]
    fn old_compound_step_splits_once_without_moving_links_or_losing_range_ends() {
        let ops: Vec<_> = (1..=12)
            .map(|i| {
                json!({"kind":"assign","target":{"kind":"name","name":"x"},
                           "value":{"kind":"literal","value":i}})
            })
            .collect();
        let mut story = json!({
            "start":"entry",
            "nodes":[
                {"id":"entry","goto":"original_741"},
                {"id":"original_741","type":"native_action","operations":ops,
                 "goto":"exit","wait_after":0.5,"_editor":{"note":"keep"}},
                {"id":"original_741_op1"},{"id":"exit"}
            ],
            "_editor":{"sections":[{"start":"entry","end":"original_741",
                "groups":[{"start":"original_741","end":"original_741"}]}]}
        });
        assert_eq!(split_imported_actions(&mut story), 1);
        let nodes = story["nodes"].as_array().unwrap();
        assert_eq!(nodes.len(), 15);
        assert_eq!(nodes[0]["goto"], nodes[1]["id"]);
        assert_eq!(nodes[1]["_editor"]["note"], "keep");
        assert_eq!(nodes[2]["id"], "original_741_op2");
        for (i, node) in nodes[1..=12].iter().enumerate() {
            assert_eq!(node["operations"], json!([ops[i]]));
            if i < 11 {
                assert!(node.get("goto").is_none() && node.get("wait_after").is_none());
            }
        }
        assert_eq!(nodes[12]["goto"], "exit");
        assert_eq!(nodes[12]["wait_after"], 0.5);
        let section = &story["_editor"]["sections"][0];
        assert_eq!(section["end"], nodes[12]["id"]);
        assert_eq!(section["groups"][0]["end"], nodes[12]["id"]);
        assert_eq!(split_imported_actions(&mut story), 0);
    }

    #[test]
    fn splitting_an_import_keeps_its_delta_baseline_and_atomic_flash() {
        let source = r#"topmaskgradient.Show(true)
getvar(flowcharts.common, "FlashName").value = "white"
getvar(flowcharts.common, "FlashDuration").value = 0.3
runblock(flowcharts.common, "flash")
topmaskgradient.Show(false)"#;
        let mut story =
            crate::vanilla_import::import(source, "main", "原版指令", "DEMO", &BTreeMap::new())
                .unwrap();
        let baseline = story["vanilla_import"].clone();
        let first = story["start"].clone();
        story["nodes"][0]["wait_after"] = json!(0.25);
        story["_editor"]["sections"] = json!([{"id":"test","start":first,"end":first}]);
        assert_eq!(split_imported_actions(&mut story), 1);
        assert_eq!(story["vanilla_import"], baseline);
        let nodes = story["nodes"].as_array().unwrap();
        assert_eq!(nodes[0]["id"], first);
        assert_eq!(nodes[0]["operations"].as_array().unwrap().len(), 1);
        assert_eq!(
            display_block(nodes[1]["operations"].as_array().unwrap()),
            Some("flash")
        );
        assert_eq!(nodes[2]["wait_after"], 0.25);
        assert_eq!(story["_editor"]["sections"][0]["end"], nodes[2]["id"]);
        let lua = crate::codegen::compile_story(&story, None, None, None).unwrap();
        let a = lua.find("topmaskgradient.Show(true)").unwrap();
        let b = lua.find("runblock(flowcharts.common, \"flash\")").unwrap();
        let c = lua.find("topmaskgradient.Show(false)").unwrap();
        assert!(a < b && b < c);
        assert_eq!(split_imported_actions(&mut story), 0);
    }
}
