//! Native validation of the v3 package and story node contracts.
//! The declarative field table is shared with the native editor. Semantic rules
//! are implemented here; no Python interpreter or subprocess is involved.
use anyhow::{ensure, Context, Result};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{LazyLock, OnceLock};

pub const EFFECT_CONTROL_FIELDS: &[&str] = &[
    "space",
    "rotation",
    "speed",
    "stop_after",
    "clear",
    "restart",
    "tag",
];

/// Directed ShowMap calls observed in the installed Story scripts, Build 27232455.
pub fn march_routes() -> &'static [[String; 2]] {
    static ROUTES: OnceLock<Vec<[String; 2]>> = OnceLock::new();
    ROUTES.get_or_init(|| {
        serde_json::from_str(include_str!("../../../data/ref/march_routes.json"))
            .unwrap_or_default()
    })
}

pub fn march_points() -> &'static BTreeSet<&'static str> {
    static POINTS: LazyLock<BTreeSet<&str>> = LazyLock::new(|| {
        // StoryMap.Points also contains three stops unused by the stock scripts.
        march_routes().iter().flatten().map(String::as_str).chain(["C", "J1", "K3"]).collect()
    });
    &POINTS
}

pub fn march_path(node: &Value) -> Vec<&str> {
    std::iter::once(s(node, "key"))
        .chain(node["waypoints"].as_array().into_iter().flatten().map(|p| p.as_str().unwrap_or_default()))
        .chain(std::iter::once(s(node, "key2")))
        .collect()
}

/// StoryMap accepts either direction. A script may only demonstrate one of them.
pub fn march_graph() -> &'static BTreeMap<&'static str, BTreeSet<&'static str>> {
    static GRAPH: LazyLock<BTreeMap<&str, BTreeSet<&str>>> = LazyLock::new(|| {
        let mut graph = BTreeMap::<&str, BTreeSet<&str>>::new();
        for [a, b] in march_routes() {
            graph.entry(a).or_default().insert(b);
            graph.entry(b).or_default().insert(a);
        }
        // Visible extensions of J_A1_Path and J3_K_Path. C has no confirmed road.
        for (a,b) in [("J1","J2"),("K2","K3")] {
            graph.entry(a).or_default().insert(b);
            graph.entry(b).or_default().insert(a);
        }
        graph.entry("C").or_default();
        graph
    });
    &GRAPH
}

/// Expand each pair independently so required stops and intentional returns survive.
pub fn resolved_march_path(node: &Value) -> Result<Vec<&str>> {
    let path = march_path(node);
    for (i, point) in path.iter().enumerate() {
        ensure!(march_points().contains(point),
            "行军路线第 {} 个点「{}」无效，请从大地图点位中重新选择", i + 1, point);
        ensure!(i == 0 || path[i - 1] != *point,
            "行军路线第 {} 个点与前一点重复，请更换或删除重复点", i + 1);
    }
    if node["auto_route"] != true {
        return Ok(path);
    }
    let graph = march_graph();
    let mut result = vec![path[0]];
    for pair in path.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        let mut queue = VecDeque::from([start]);
        let mut parent = BTreeMap::from([(start, start)]);
        while let Some(point) = queue.pop_front() {
            if point == end {
                break;
            }
            for &next in &graph[point] {
                if let std::collections::btree_map::Entry::Vacant(entry) = parent.entry(next) {
                    entry.insert(point);
                    queue.push_back(next);
                }
            }
        }
        ensure!(parent.contains_key(end), "无法从 {start} 到达 {end}，请调整点位或关闭自动寻路");
        let offset = result.len();
        let mut point = end;
        while point != start {
            result.push(point);
            point = parent[point];
        }
        result[offset..].reverse();
    }
    Ok(result)
}

pub fn node_schema() -> &'static Value {
    static SCHEMA: OnceLock<Value> = OnceLock::new();
    SCHEMA.get_or_init(|| {
        serde_json::from_str(include_str!("../data/schema.json")).expect("embedded node schema")
    })
}
pub fn editor_data() -> &'static Value {
    static DATA: OnceLock<Value> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut data: Value = serde_json::from_str(include_str!("../../../data/editor_data.json"))
            .expect("embedded official catalog");
        data["combat_effects"] = serde_json::from_str(include_str!("../../../data/ref/combat_effects.json"))
            .expect("embedded official duel effect catalog");
        data["combat_supports"] = serde_json::from_str(include_str!("../../../data/ref/combat_supports.json"))
            .expect("embedded official support catalog");
        data
    })
}
pub(crate) fn extend_portrait_catalog(
    extensions: &BTreeMap<String, (String, Value)>,
) -> Cow<'static, Value> {
    if extensions.is_empty() {
        return Cow::Borrowed(editor_data());
    }
    let mut catalog = editor_data().clone();
    for (target, (_, meta)) in extensions {
        if let Some(character) = catalog["characters"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|c| c["id"] == *target)
        {
            let portraits = character["portraits"].as_array_mut().unwrap();
            for portrait in meta["portraits"].as_object().unwrap().keys() {
                if !portraits.iter().any(|p| p == portrait) {
                    portraits.push(json!(portrait));
                }
            }
        }
    }
    Cow::Owned(catalog)
}

/// Validation and compilation only read the catalog. Most projects add no
/// official-character expressions, so they can share the built-in data.
pub fn catalog_view(assets: &crate::project::Assets) -> Result<Cow<'static, Value>> {
    Ok(extend_portrait_catalog(
        &crate::content::character_extensions(assets)?,
    ))
}

/// Mutable catalog for forms that add project-specific lists.
pub fn catalog_with_assets(assets: &crate::project::Assets) -> Result<Value> {
    Ok(catalog_view(assets)?.into_owned())
}

pub fn validate_story_with_content_root(
    story: &Value,
    root: &std::path::Path,
) -> Result<Vec<String>> {
    let extensions = crate::content::character_extensions_at(root)?;
    validate_story_with_catalog(story, &extend_portrait_catalog(&extensions))
}
static SCRIPT_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-zA-Z0-9_\-]{1,64}$").expect("script ID pattern"));

pub(crate) fn valid_script_id(id: &str) -> bool {
    SCRIPT_ID.is_match(id)
}
static MOD_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9_\-]{1,64}$").expect("MOD ID pattern"));
static NODE_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-zA-Z0-9_]+$").expect("node ID pattern"));
static USER_ID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[a-z][a-z0-9_]{0,31}\.[a-z0-9][a-z0-9_]{0,47}$").expect("user content ID pattern")
});
static CHARACTER_LABEL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^.+（[a-zA-Z0-9_\-]+）$").expect("character display label"));
static PORTRAIT_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z][A-Za-z0-9_]{0,31}$").expect("portrait ID pattern"));
const DICE_GOTOS: [&str; 3] = ["goto_大成功", "goto_成功", "goto_失败"];
fn matches(pattern: &str, s: &str) -> bool {
    Regex::new(pattern).expect("constant regex").is_match(s)
}
fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}
fn string(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
fn has(v: &Value, key: &str) -> bool {
    v.get(key).is_some()
}
fn array(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}
fn text<'a>(v: &'a Value, key: &str, default: &'a str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or(default)
}
fn member(table: &str, value: &str) -> bool {
    array(&node_schema()[table])
        .iter()
        .any(|x| x.as_str() == Some(value))
}
fn enumeration(tag: &str, value: &Value) -> bool {
    array(&node_schema()["enums"][tag]).contains(value)
}
fn integer(v: &Value) -> bool {
    v.as_number()
        .is_some_and(|n| !n.to_string().contains(['.', 'e', 'E']))
}
fn positive_integer(v: &Value, allow_zero: bool) -> bool {
    integer(v) && !v.to_string().starts_with('-') && (allow_zero || v.to_string() != "0")
}
fn int_range(v: &Value, low: i64, high: i64) -> bool {
    v.as_i64().is_some_and(|n| n >= low && n <= high)
}
pub(crate) fn finite(v: &Value) -> bool {
    integer(v) || v.as_f64().is_some_and(f64::is_finite)
}
fn nonempty(v: &Value) -> bool {
    v.as_str().is_some_and(|s| !s.is_empty())
}
fn nonblank(v: &Value) -> bool {
    v.as_str().is_some_and(|s| !s.trim().is_empty())
}
fn object<'a>(v: &'a Value, label: &str) -> Result<&'a Map<String, Value>> {
    v.as_object()
        .with_context(|| format!("{label}: 必须是对象"))
}
fn allowed(v: &Value, keys: &[&str], label: &str) -> Result<()> {
    for key in object(v, label)?.keys() {
        ensure!(
            keys.contains(&key.as_str()),
            "{label}: 未知字段 \"{key}\"（允许：{}）",
            keys.join("、")
        );
    }
    Ok(())
}
fn require(v: &Value, keys: &[&str], label: &str) -> Result<()> {
    for key in keys {
        ensure!(has(v, key), "{label}: 缺少必填字段 \"{key}\"");
    }
    Ok(())
}
fn user(v: &Value) -> bool {
    v.as_str().is_some_and(|x| x.starts_with("user:"))
}
pub(crate) fn user_ref(v: &Value, label: &str) -> Result<()> {
    ensure!(user(v), "{label}: 必须是 user: 用户内容引用");
    ensure!(
        USER_ID.is_match(&string(v)[5..]),
        "{label}: 用户内容引用不合法，必须是小写命名空间.名称，不能含路径字符"
    );
    Ok(())
}
fn type_valid(tag: &str, v: &Value) -> bool {
    match tag {
        "str" => v.is_string(),
        "idstr" => nonempty(v),
        "num" => finite(v),
        "say_font_size" => {
            int_range(v, 0, 200) || matches!(v.as_str(), Some("normal" | "small" | "large"))
        }
        "say_text_speed" => int_range(v, 0, 200),
        "bool" => v.is_boolean(),
        "list" => v.is_array(),
        "expr" | "object" => v.is_object(),
        "talent_level" => v.as_f64().is_some_and(|n| n == 1.0 || n == -1.0),
        "save_button" => v.as_f64().is_some_and(|n| n == 0.0 || n == 1.0),
        "script_id" => v.as_str().is_some_and(|x| SCRIPT_ID.is_match(x)),
        "dialogue_mood_icon" => v.is_null() || v.as_str() == Some("") || enumeration(tag, v),
        _ => enumeration(tag, v),
    }
}
fn range(node: &Value, field: &str, low: f64, high: f64) -> Result<()> {
    if let Some(v) = node.get(field) {
        ensure!(
            v.as_f64().is_some_and(|n| n >= low && n <= high)
                || (high == f64::INFINITY && positive_integer(v, true) && v.as_f64().is_none()),
            "{field} 必须在 {low}~{high} 之间"
        );
    }
    Ok(())
}
fn int_field(node: &Value, field: &str, low: i64, high: i64) -> Result<()> {
    if let Some(v) = node.get(field) {
        ensure!(
            int_range(v, low, high),
            "{field} 必须是 {low}~{high} 的整数"
        );
    }
    Ok(())
}
fn asset_image(v: &Value, strict_prefix: bool) -> Result<()> {
    ensure!(nonblank(v), "image 必须是非空字符串（包内图片路径）");
    let image = string(v);
    let normalized = image.replace('\\', "/");
    ensure!(
        [".png", ".jpg", ".jpeg", ".gif"]
            .iter()
            .any(|ext| image.to_lowercase().ends_with(ext)),
        "image 必须是包内 assets/ 下的 PNG/JPEG/GIF 图片"
    );
    let prefix = if strict_prefix { image } else { &normalized };
    ensure!(
        prefix.starts_with("assets/")
            && prefix != "assets/"
            && !normalized.split('/').any(|p| p == ".."),
        "image 必须是包内 assets/ 相对路径（不得指向包外）"
    );
    Ok(())
}
fn version(v: &Value, field: &str) -> Result<(Vec<u32>, Option<Vec<String>>)> {
    let pattern = Regex::new(
        r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$",
    )?;
    let cap = pattern
        .captures(string(v))
        .with_context(|| format!("字段 \"{field}\" 必须是 SemVer（如 0.6.0 或 0.7.0-beta.1）"))?;
    let mut core = Vec::new();
    for index in 1..=3 {
        let value: u32 = cap[index].parse().context("版本数字不能超过 2147483647")?;
        ensure!(
            value <= i32::MAX as u32,
            "字段 \"{field}\" 的版本数字不能超过 2147483647"
        );
        core.push(value);
    }
    let pre = cap
        .get(4)
        .map(|m| m.as_str().split('.').map(str::to_owned).collect::<Vec<_>>());
    if let Some(parts) = &pre {
        for p in parts {
            if p.bytes().all(|x| x.is_ascii_digit()) {
                ensure!(
                    !(p.len() > 1 && p.starts_with('0')) && p.parse::<i32>().is_ok(),
                    "字段 \"{field}\" 的预发布数字必须无前导零且不超过 2147483647"
                );
            }
        }
    }
    Ok((core, pre))
}
fn version_greater(
    left: &(Vec<u32>, Option<Vec<String>>),
    right: &(Vec<u32>, Option<Vec<String>>),
) -> bool {
    if left.0 != right.0 {
        return left.0 > right.0;
    }
    match (&left.1, &right.1) {
        (None, Some(_)) => true,
        (Some(_), None) | (None, None) => false,
        (Some(l), Some(r)) => {
            for (a, b) in l.iter().zip(r) {
                if a == b {
                    continue;
                }
                return match (a.parse::<u32>(), b.parse::<u32>()) {
                    (Ok(x), Ok(y)) => x > y,
                    (Ok(_), Err(_)) => false,
                    (Err(_), Ok(_)) => true,
                    _ => a > b,
                };
            }
            l.len() > r.len()
        }
    }
}

pub(crate) fn host_below(manifest: &Value, field: &str, required: &str) -> Result<bool> {
    let Some(value) = manifest.get(field) else { return Ok(true) };
    Ok(version_greater(&version(&json!(required), field)?, &version(value, field)?))
}
pub fn validate_manifest(manifest: &Value) -> Result<()> {
    manifest_inner(manifest).map_err(|error| anyhow::anyhow!("manifest.json: {error:#}"))
}
fn manifest_inner(m: &Value) -> Result<()> {
    object(m, "顶层必须是 JSON 对象")?;
    let fmt = m.get("package_format").unwrap_or(&m["format"]);
    ensure!(fmt.as_f64()==Some(3.0),"字段 \"package_format\" 必须是 3；v1/v2 包缺少稳定 campaign_id，与 v3 不兼容，请用 1.0.1 或更高版本 Editor 重新导出");
    if has(m, "package_format") && has(m, "format") {
        ensure!(
            m["format"].as_f64() == Some(3.0),
            "字段 \"package_format\" 与旧字段 \"format\" 的声明不一致"
        );
    }
    for (field, value) in [("story_schema", 2.0), ("content_schema", 1.0)] {
        if has(m, field) {
            ensure!(
                m[field].as_f64() == Some(value),
                "字段 \"{field}\" 必须固定为 {value}"
            );
        }
    }
    for field in ["id", "campaign_id"] {
        let label = if field == "campaign_id" {
            "存档身份"
        } else {
            "作品 ID"
        };
        ensure!(
            nonempty(&m[field]),
            "{label}未填写。请在作品设置中填写，例如 my_story_01"
        );
        ensure!(
            MOD_ID.is_match(s(m, field)),
            "{label}格式不合法。只能使用小写英文字母、数字、下划线（_）或短横线（-），长度为 1～64 个字符"
        );
    }
    for (field, limit) in [
        ("name", 80),
        ("version", 32),
        ("author", 80),
        ("description", 500),
    ] {
        ensure!(
            nonempty(&m[field]),
            "缺少必填字段 \"{field}\"（非空字符串）"
        );
        ensure!(
            s(m, field).chars().count() <= limit,
            "字段 \"{field}\" 不能超过 {limit} 个字符"
        );
        ensure!(
            !matches(r"[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]", s(m, field)),
            "字段 \"{field}\" 必须是单行可见文本，不能含控制、零宽或双向格式字符"
        );
    }
    let mut versions = BTreeMap::new();
    for field in ["min_host_version", "tested_host_version"] {
        if has(m, field) {
            versions.insert(field, version(&m[field], field)?);
        }
    }
    if let (Some(low), Some(high)) = (
        versions.get("min_host_version"),
        versions.get("tested_host_version"),
    ) {
        ensure!(
            !version_greater(low, high),
            "min_host_version 不能高于 tested_host_version"
        );
    }
    if let Some(overrides) = m.get("vanilla_overrides") {
        let overrides = overrides
            .as_object()
            .context("vanilla_overrides 必须是章节映射")?;
        ensure!(overrides.len() <= 4096, "原版章节补丁过多");
        for (target, id) in overrides {
            ensure!(
                crate::vanilla_patch::valid_target(target)
                    && id.as_str().is_some_and(|id| SCRIPT_ID.is_match(id)),
                "原版章节补丁编号无效"
            );
        }
        if !overrides.is_empty() {
            ensure!(
                versions
                    .get("min_host_version")
                    .is_some_and(|(core, pre)| core.as_slice() > [1, 4, 9].as_slice()
                        || (core.as_slice() == [1, 4, 9].as_slice() && pre.is_none())),
                "原版剧情补丁要求 min_host_version 至少 1.4.9"
            );
        }
    }
    for field in ["game_version", "tested_game_version"] {
        if has(m, field) {
            ensure!(
                matches(r"^[0-9A-Za-z][0-9A-Za-z._+\-]{0,63}$", s(m, field)),
                "字段 \"{field}\" 必须是 1~64 位版本标识（字母、数字、.-_+）"
            );
        }
    }
    if has(m, "game_version") && has(m, "tested_game_version") {
        ensure!(
            s(m, "game_version").to_lowercase() == s(m, "tested_game_version").to_lowercase(),
            "game_version 与 tested_game_version 不能互相矛盾"
        );
    }
    ensure!(
        SCRIPT_ID.is_match(s(m, "entry")),
        "缺少必填字段 \"entry\"（入口剧情脚本 id）"
    );
    let campaign = &m["campaign"];
    object(campaign, "缺少必填字段 campaign")?;
    let addon = m["play_mode"] == "addon";
    if crate::scenario::enabled(m) {
        ensure!(
            addon || m["play_mode"] == "sandbox",
            "play_mode 必须为 addon 或 sandbox"
        );
        let min = version(&m["min_host_version"], "min_host_version")?;
        ensure!(
            !version_greater(
                &version(&json!(crate::scenario::MIN_HOST), "minimum")?,
                &min
            ),
            "事件任务作品要求 min_host_version 至少 {}",
            crate::scenario::MIN_HOST
        );
        ensure!(
            array(&campaign["triggers"]).is_empty(),
            "事件任务作品请在 scenario.json 配置事件，不能混用 campaign.triggers"
        );
        ensure!(
            !addon || campaign["disable_official_events"] != true,
            "附加剧情必须保留原版事件"
        );
    }
    ensure!(
        campaign["new_game"] == !addon,
        "campaign.new_game 在附加剧情中必须为 false，独立作品必须为 true"
    );
    if has(campaign, "disable_official_events") {
        ensure!(
            campaign["disable_official_events"].is_boolean(),
            "字段 \"campaign.disable_official_events\" 必须是布尔值"
        );
    }
    if has(campaign, "triggers") {
        ensure!(
            campaign["triggers"].is_array(),
            "字段 \"campaign.triggers\" 必须是数组"
        );
    }
    for (index, trig) in array(&campaign["triggers"]).iter().enumerate() {
        let label = format!("campaign.triggers 第 {} 项", index + 1);
        allowed(
            trig,
            &[
                "type",
                "position",
                "script",
                "when_flag_set",
                "when_flag_clear",
                "when_month",
                "when_stage",
                "when_affinity",
            ],
            &label,
        )?;
        ensure!(
            s(trig, "type") == "position",
            "{label}: 字段 \"type\" 目前只支持 \"position\""
        );
        ensure!(
            member("campaign_positions", s(trig, "position")),
            "{label}: 字段 \"position\" 必须是合法位置 id"
        );
        ensure!(
            SCRIPT_ID.is_match(s(trig, "script")),
            "{label}: 字段 \"script\" 必须是合法的同包脚本 id"
        );
        for field in ["when_flag_set", "when_flag_clear"] {
            if has(trig, field) {
                ensure!(
                    trig[field].is_string(),
                    "{label}: 字段 \"{field}\" 必须是字符串"
                );
            }
        }
        for (field, max) in [("when_month", 12), ("when_stage", 3)] {
            if !trig[field].is_null() {
                int_field(trig, field, 1, max).with_context(|| label.clone())?;
            }
        }
        let affinity = &trig["when_affinity"];
        if !affinity.is_null() {
            allowed(
                affinity,
                &["character", "min"],
                &format!("{label}: when_affinity"),
            )?;
            ensure!(
                nonempty(&affinity["character"]),
                "{label}: when_affinity.character 必须是非空字符串（人物 id）"
            );
            ensure!(
                int_range(&affinity["min"], i32::MIN as i64, i32::MAX as i64),
                "{label}: when_affinity.min 必须是 Int32 范围内的整数"
            );
        }
    }
    Ok(())
}
pub(crate) fn validate_development_entry(node: &Value) -> Result<()> {
    let kind = fields(node)?;
    extra(node, kind, editor_data(), true)
}
fn fields(node: &Value) -> Result<&str> {
    fields_in_context(node, false)
}
fn fields_in_context(node: &Value, parallel_action: bool) -> Result<&str> {
    let ntype = node["type"]
        .as_str()
        .context("缺少必填字段 \"type\"（字符串）")?;
    let spec = &node_schema()["nodes"][ntype];
    ensure!(!spec.is_null(), "未知节点类型 \"{ntype}\"");
    let required = spec["required"].as_object().expect("required table");
    let optional = spec["optional"].as_object().expect("optional table");
    for key in object(node, "节点")?.keys() {
        ensure!(
            member("common_fields", key)
                || parallel_action && key == "start_delay"
                || required.contains_key(key)
                || optional.contains_key(key),
            "未知字段 \"{key}\""
        );
    }
    if has(node, "_editor") {
        object(&node["_editor"], "步骤编辑器元数据")?;
    }
    for (name, tag) in required {
        ensure!(has(node, name), "缺少必填字段 \"{name}\"");
        ensure!(
            type_valid(string(tag), &node[name]),
            "字段 \"{name}\" 必须是{}，实际为 {}",
            node_schema()["type_names"][string(tag)],
            node[name]
        );
    }
    for (name, tag) in optional {
        if has(node, name) {
            ensure!(
                type_valid(string(tag), &node[name]),
                "可选字段 \"{name}\" 必须是{}，实际为 {}",
                node_schema()["type_names"][string(tag)],
                node[name]
            );
        }
    }
    if ntype == "dim" {
        ensure!(
            (node["all"] == true) != has(node, "character"),
            "压暗需选择单个人物（character）或所有已登场人物（all=true）"
        );
    }
    if ntype == "free_trigger" {
        int_field(node, "when_affinity_min", i32::MIN as i64, i32::MAX as i64)?;
    }
    Ok(ntype)
}
/// Option predicates share the check nodes' input schema, never their control flow.
pub const CHOICE_CHECKS: &[&str] = &[
    "stat_check", "affinity_check", "custom_flag_check", "flag_check",
    "item_check", "talent_check", "persistent_check", "quest_check",
];

pub(crate) fn choice_unlocks(node: &Value, catalog: &Value) -> Result<()> {
    let options = array(&node["options"]);
    if !options.iter().any(|row| has(row, "conditions") || has(row, "match")) {
        return Ok(());
    }
    ensure!(!crate::activity_menu::is_activity(node),
        "解锁条件适用于普通选项。请切回普通选项或移除条件，再使用休憩议题面板");
    let mut fallback = false;
    for (i, row) in options.iter().enumerate() {
        let slot = i + 1;
        ensure!(nonblank(&row["text"]) && !s(row, "text").starts_with('~'),
            "第 {slot} 个选项请填写文字，开头不要用原版禁用符号 ~");
        if !has(row, "conditions") {
            ensure!(!has(row, "match"), "第 {slot} 个选项缺少解锁条件，请删除 match 或添加条件");
            fallback = true;
            continue;
        }
        let rows = array(&row["conditions"]);
        ensure!((1..=16).contains(&rows.len()), "第 {slot} 个选项请设置 1～16 条解锁条件，或移除 conditions");
        ensure!(row.get("match").is_none_or(|m| m == "all" || m == "any"),
            "第 {slot} 个选项的 match 请选择 all（全部满足）或 any（满足任一）");
        for (index, rule) in rows.iter().enumerate() {
            let label = format!("第 {slot} 个选项 · 解锁条件 {}", index + 1);
            let kind = s(rule, "type");
            ensure!(CHOICE_CHECKS.contains(&kind), "{label} 不支持 {kind}，请重新选择判定类型");
            let spec = &node_schema()["nodes"][kind];
            let keys = ["required", "optional"].iter()
                .flat_map(|field| spec[*field].as_object().unwrap().keys())
                .map(String::as_str)
                .filter(|k| !matches!(*k, "success" | "failure"))
                .chain(["type"]).collect::<Vec<_>>();
            allowed(rule, &keys, &label)?;
            for field in &keys {
                let required = spec["required"].get(*field);
                if let Some(tag) = required.or_else(|| spec["optional"].get(*field)) {
                    ensure!((required.is_none() && !has(rule, field))
                        || type_valid(string(tag), &rule[*field]),
                        "{label} 请填写有效的 {field}（{}）", node_schema()["type_names"][string(tag)]);
                }
            }
            if kind == "stat_check" {
                ensure!(array(&catalog["stats"]).iter().any(|entry| entry["id"] == rule["key"]),
                    "{label} 找不到属性 {}，请从属性列表重新选择", rule["key"]);
            }
            if kind == "stat_check" && rule["key"] == "lover" {
                ensure!(rule["op"] == "==" && int_range(&rule["value"], 0, 99),
                    "{label} 请从心上人列表选择人物，使用 == 和 0～99 的心系编号");
            }
            extra(rule, kind, catalog, true).with_context(|| label)?;
        }
    }
    ensure!(fallback, "所有选项都有解锁条件，可能无人能选。请至少留一项始终可选（例如「离开」）");
    Ok(())
}

fn options(
    node: &Value,
    min: usize,
    max: usize,
    required: &[&str],
    optional: &[&str],
) -> Result<()> {
    let opts = array(&node["options"]);
    ensure!(
        (min..=max).contains(&opts.len()),
        "选项数必须在 {min}~{max} 之间，实际为 {}",
        opts.len()
    );
    let keys = required.iter().chain(optional).copied().collect::<Vec<_>>();
    for (index, opt) in opts.iter().enumerate() {
        let label = format!("第 {} 个选项", index + 1);
        allowed(opt, &keys, &label)?;
        require(opt, required, &label)?;
        for key in required {
            ensure!(
                opt[*key].is_string(),
                "{label}: 字段 \"{key}\" 必须是字符串"
            );
        }
    }
    Ok(())
}
fn talents(node: &Value, field: &str, catalog: &Value) -> Result<()> {
    let values = array(&node[field]);
    ensure!(values.len() <= 32, "{field} 最多 32 条");
    let mut seen = BTreeSet::new();
    for (index, talent) in values.iter().enumerate() {
        let label = format!("第 {} 条 {field}", index + 1);
        allowed(talent, &["key", "level"], &label)?;
        let key = s(talent, "key");
        ensure!(SCRIPT_ID.is_match(key), "{label} key 无效");
        ensure!(seen.insert(key), "{field} {key} 不得重复");
        let absent = json!({});
        let meta = if catalog["combat_talents"].is_null() {
            &absent
        } else {
            array(&catalog["combat_talents"])
                .iter()
                .find(|x| s(x, "id") == key)
                .with_context(|| format!("{field} {key} 不是原版 CombatSkill"))?
        };
        let default = json!(1);
        let level = talent.get("level").unwrap_or(&default);
        let maximum = meta["max_level"].as_i64().unwrap_or(999);
        ensure!(
            int_range(level, 1, maximum),
            "{field} {key} level 必须在 1~{maximum} 之间"
        );
        if !catalog["combat_talents"].is_null() {
            ensure!(
                array(&meta["effects"])
                    .iter()
                    .any(|x| x["level"] == *level && nonempty(&x["key"])),
                "{field} {key} level {level} 没有已验证的 Combat Effect"
            );
        }
    }
    Ok(())
}
pub(crate) fn uses_combat_rounds(node: &Value) -> bool {
    node["type"] == "combat"
        && (node.get("round_limit").is_some() || !array(&node["round_dialogues"]).is_empty())
}

pub(crate) const AUTHORING_MIN_HOST: &str = "1.7.0";
const COMBAT_LAYOUT: &[&str] = &[
    "enemy_width",
    "enemy_height",
    "enemy_scale",
    "enemy_x",
    "enemy_y",
    "background_width",
    "background_height",
    "background_x",
    "background_y",
];

pub(crate) fn needs_authoring_host(story: &Value) -> bool {
    array(&story["nodes"])
        .iter()
        .any(|node| match s(node, "type") {
            "combat" => COMBAT_LAYOUT.iter().any(|field| has(node, field)),
            "dice" => has(node, "modifiers"),
            "choice" => array(&node["options"]).iter().any(|o| has(o, "remember")),
            "say" => has(node, "address") || has(node, "cues"),
            _ => false,
        })
}

pub(crate) const COMBAT_DRAW_MIN_HOST: &str = "1.6.27";
pub(crate) const COMBAT_PLAYER_MIN_HOST: &str = "1.9.1";

pub(crate) fn uses_combat_player(story: &Value) -> bool {
    array(&story["nodes"]).iter().any(|node| {
        node["type"] == "combat" && !matches!(s(node, "player_character"), "" | "player")
    })
}

pub(crate) fn uses_combat_draw(story: &Value) -> bool {
    array(&story["nodes"]).iter().any(|node| {
        matches!(s(node, "type"), "combat" | "battle_result") && has(node, "draw")
    })
}

pub(crate) fn combat_round_script(node: &Value) -> Result<Option<String>> {
    if !uses_combat_rounds(node) {
        return Ok(None);
    }
    let mut payload = json!({
        "limit": node["round_limit"].as_i64().unwrap_or(0),
        "dialogues": array(&node["round_dialogues"]),
    });
    if let Some(draw) = node.get("draw") {
        payload["draw"] = draw.clone();
    }
    let payload = serde_json::to_string(&payload)?;
    ensure!(payload.len() <= 64 * 1024, "回合对白合计超过 64 KiB");
    Ok(Some(payload))
}

pub(crate) fn uses_extended_combat(node: &Value) -> bool {
    node["type"] == "combat"
        && (array(&node["round_dialogues"])
            .iter()
            .any(|row| matches!(s(row, "speaker"), "player_guest" | "enemy_guest"))
            || ["player_supports", "enemy_supports"].iter().any(|field| {
                array(&node[*field]).iter().any(|entry| !user(entry))
            }))
}

fn combat(n: &Value, catalog: &Value) -> Result<()> {
    if let Some(actor) = n.get("player_character") {
        if user(actor) {
            user_ref(actor, "player_character")?;
        } else {
            ensure!(
                actor == ""
                    || actor == "player"
                    || (SCRIPT_ID.is_match(string(actor))
                        && array(&catalog["characters"])
                            .iter()
                            .any(|entry| entry["id"] == *actor)),
                "player_character 请为我方选择有效的官方人物或作品角色，留空使用赵活"
            );
        }
    }
    for &field in COMBAT_LAYOUT {
        if !has(n, field) {
            continue;
        }
        ensure!(
            !field.starts_with("enemy_") || user(&n["character"]),
            "{field} 仅适用于自定义对手，请重置人物布局或选择自定义人物"
        );
        if field.ends_with("_x") || field.ends_with("_y") {
            int_field(n, field, -200, 200)?;
        } else {
            int_field(n, field, 10, 400)?;
        }
    }
    int_field(n, "round_limit", 1, i32::MAX as i64)?;
    ensure!(
        !has(n, "draw") || has(n, "round_limit"),
        "僵持分支 draw 需要指定结束回合 round_limit"
    );
    let limit = n["round_limit"].as_i64().unwrap_or(i32::MAX as i64);
    for (index, row) in array(&n["round_dialogues"]).iter().enumerate() {
        let label = format!("第 {} 条回合对白", index + 1);
        allowed(row, &["round", "speaker", "text", "character"], &label)?;
        ensure!(
            int_range(&row["round"], 1, i32::MAX as i64),
            "{label}的 round 必须是正整数"
        );
        ensure!(
            row["round"].as_i64().unwrap() <= limit,
            "{label}晚于结束回合 {limit}"
        );
        match s(row, "speaker") {
            "player" | "enemy" => ensure!(!has(row, "character"), "{label}的交战方不需要指定人物"),
            "player_guest" | "enemy_guest" => {
                let character = &row["character"];
                if user(character) {
                    user_ref(character, &label)?;
                } else {
                    ensure!(
                        nonblank(character)
                            && array(&catalog["characters"]).iter().any(|entry| entry["id"] == *character),
                        "{label}需要选择已知人物（character）"
                    );
                }
            }
            _ => anyhow::bail!("{label}的发言方无效"),
        }
        ensure!(nonblank(&row["text"]), "{label}的台词不能为空");
    }
    combat_round_script(n)?;
    for field in [
        "player_effects",
        "enemy_effects",
        "player_supports",
        "enemy_supports",
        "player_skills",
        "enemy_skills",
    ] {
        if let Some(value) = n.get(field) {
            let rows = value
                .as_array()
                .with_context(|| format!("{field} 必须是列表"))?;
            let maximum = if field.ends_with("skills") { 8 } else { 16 };
            ensure!(rows.len() <= maximum, "{field} 最多 {maximum} 项");
            let mut seen = BTreeSet::new();
            for raw in rows {
                if field.ends_with("effects") {
                    ensure!(
                        raw.is_string() && array(&editor_data()["combat_effects"])
                            .iter().any(|entry| entry["id"] == *raw),
                        "{field} 找不到决斗效果 {raw}，请从原版决斗效果中重新选择，支援请填入援助栏"
                    );
                } else if field.ends_with("skills") || user(raw) {
                    user_ref(raw, field)?;
                } else {
                    ensure!(
                        raw.is_string()
                            && array(&editor_data()["combat_supports"]).iter().any(|entry| entry["id"] == *raw),
                        "{field} 找不到原版支援 {raw}"
                    );
                }
                ensure!(seen.insert(string(raw)), "{field} 中同一内容不能重复");
            }
        }
    }
    let character = &n["character"];
    if user(character) {
        user_ref(character, "character")?;
    } else {
        ensure!(
            SCRIPT_ID.is_match(string(character)),
            "character 必须是官方人物 id 或合法 user: 引用"
        );
    }
    ensure!(
        !has(n, "display_name"),
        "display_name 已删除；决斗名称始终由所选人物名称决定"
    );
    for field in [
        "confucianism",
        "buddhism",
        "taoism",
        "xingyi",
        "strategy_level",
    ] {
        ensure!(
            !has(n, field),
            "{field} 已删除；儒学/佛学/道学/形意/战术由「对手决斗技能」的等级写入"
        );
    }
    let background = text(n, "background", "center");
    let dedicated = background.strip_prefix("combat:");
    ensure!(
        matches(r"^[a-zA-Z0-9_\- ]{1,64}$", dedicated.unwrap_or(background)),
        "background 必须是安全的官方场景背景 id"
    );
    let group = if dedicated.is_some() {
        "combat_backgrounds"
    } else {
        "views"
    };
    if dedicated.is_some() || !catalog[group].is_null() {
        ensure!(
            array(&catalog[group])
                .iter()
                .any(|v| s(v, "id") == background || v.as_str() == Some(background)),
            "background {background:?} 不在 editor_data.{group} 官方背景清单中"
        );
    }
    for (field, lo, hi) in [
        ("max_health", 1, 10_000_000),
        ("health", 0, 10_000_000),
        ("max_stamina", 0, 100_000),
        ("stamina", 0, 100_000),
        ("weapon_hit_addition", 0, 10_000),
        ("attack_damage_addition", -100_000, 100_000),
        ("defence_addition", -100_000, 100_000),
        ("weapon_damage_addition", -100_000, 100_000),
        ("attack_dice_addition", -1000, 1000),
        ("weapon_dice_addition", -1000, 1000),
        ("player_max_health", 1, 10_000_000),
        ("player_health", 0, 10_000_000),
        ("player_max_stamina", 0, 100_000),
        ("player_stamina", 0, 100_000),
    ] {
        int_field(n, field, lo, hi)?;
    }
    for field in [
        "stamina_power",
        "strength",
        "internal",
        "dexterity",
        "talking",
        "defence",
        "sword",
        "fist",
        "martial_weapon",
        "mental",
        "weapon_poison_value",
        "weapon_paralyzed_value",
        "poison_resist",
        "paralyzed_resist",
        "disposition",
        "behaviour",
        "karma",
        "training",
        "player_stamina_power",
        "player_strength",
        "player_internal",
        "player_dexterity",
        "player_talking",
        "player_defence",
        "player_sword",
        "player_fist",
        "player_martial_weapon",
        "player_mental",
        "player_poison_resist",
        "player_paralyzed_resist",
        "player_disposition",
        "player_behaviour",
        "player_karma",
        "player_training",
    ] {
        int_field(n, field, 0, 10_000)?;
    }
    for field in [
        "attack_parry_addition",
        "block_dodge_addition",
        "block_parry_addition",
    ] {
        range(n, field, -1.0, 1.0)?;
    }
    range(n, "ultimate_damage_rate", 0.0, 100.0)?;
    for field in [
        "talk_rate",
        "attack_rate",
        "weapon_rate",
        "ultimate_rate",
        "block_rate",
    ] {
        range(n, field, 0.0, 1.0)?;
    }
    talents(n, "talents", catalog)?;
    talents(n, "player_talents", catalog)?;
    Ok(())
}
fn battle(n: &Value) -> Result<()> {
    for field in ["friend_faction", "enemy_faction"] {
        ensure!(!has(n, field), "{field} 已改为可附加列表 {field}s");
    }
    for field in ["friend_people", "enemy_people"] {
        ensure!(
            !has(n, field),
            "{field} 已取消；各方总人数由各阵营 people 与具名角色相加"
        );
    }
    for side in ["friend", "enemy"] {
        let field = format!("{side}_factions");
        let mut seen = BTreeSet::new();
        let mut total: u128 = 0;
        for (index, faction) in array(&n[&field]).iter().enumerate() {
            let label = format!("{field} 第 {} 项", index + 1);
            allowed(faction, &["id", "people"], &label)?;
            let id = s(faction, "id");
            ensure!(SCRIPT_ID.is_match(id), "{label} id 必须是安全的原版阵营 id");
            ensure!(
                member("battle_factions", id),
                "{label} {id:?} 没有对应的原版 BattleLevel"
            );
            ensure!(seen.insert(id), "{field} 不得重复 {id}");
            ensure!(
                positive_integer(&faction["people"], false),
                "{label} people 必须是至少 1 的整数"
            );
            total += 1;
        }
        let field = format!("{side}_characters");
        let mut seen = BTreeSet::new();
        for (index, c) in array(&n[&field]).iter().enumerate() {
            ensure!(
                member("battle_characters", string(c)),
                "{field} 第 {} 项不是已验证的官方 Battle 人物",
                index + 1
            );
            ensure!(
                seen.insert(string(c).to_lowercase()),
                "{field} 不得重复添加人物 {c}"
            );
            total += 1;
        }
        ensure!(
            total >= 1,
            "{side} 总人数必须至少 1（各阵营 people 与具名角色相加）"
        );
        int_field(n, &format!("{side}_health"), 1, 10_000_000)?;
    }
    if has(n, "title") {
        ensure!(nonblank(&n["title"]), "title 不能为空或纯空白");
        ensure!(
            !s(n, "title").contains([';', '=', ',', '\n', '\r']),
            "title 不能包含分隔符 ; = , 或换行"
        );
    }
    Ok(())
}
fn rewards(entries: &Value) -> Result<()> {
    let entries = entries.as_array().context("entries 必须是数组")?;
    ensure!((1..=32).contains(&entries.len()), "entries 必须有 1~32 条");
    for (index, entry) in entries.iter().enumerate() {
        let label = format!("第 {} 条奖励", index + 1);
        let kind = s(entry, "kind");
        ensure!(
            enumeration("reward_kind", &entry["kind"]),
            "{label}: kind 必须是 stat/affinity/talent/item/flag"
        );
        let mut keys = vec!["kind", "key"];
        if kind != "flag" {
            keys.push("amount");
        }
        if kind == "item" {
            keys.push("category");
        }
        allowed(entry, &keys, &label)?;
        ensure!(nonempty(&entry["key"]), "{label}: key 必须是非空 id");
        if kind == "flag" {
            continue;
        }
        ensure!(finite(&entry["amount"]), "{label}: amount 必须是有限数值");
        if kind == "talent" {
            ensure!(
                type_valid("talent_level", &entry["amount"]),
                "{label}: talent amount 只能是 1 或 -1"
            );
        }
        if kind == "item" {
            ensure!(
                positive_integer(&entry["amount"], false),
                "{label}: item amount 必须是正整数"
            );
            ensure!(
                enumeration("item_kind", &entry["category"]),
                "{label}: item category 必须是 book/misc/special"
            );
        }
    }
    Ok(())
}
fn custom_shop(n: &Value) -> Result<()> {
    let items = array(&n["items"]);
    ensure!((1..=64).contains(&items.len()), "items 必须有 1~64 条");
    let default = json!(0);
    ensure!(
        int_range(n.get("discount").unwrap_or(&default), 0, 1),
        "discount 只能是 0（原价）或 1（原版统一折扣）"
    );
    let mut seen = BTreeSet::new();
    for (index, item) in items.iter().enumerate() {
        let label = format!("第 {} 件商品", index + 1);
        allowed(item, &["category", "item", "count", "condition"], &label)
            .context("原版没有公开的逐商品自定义价格接口")?;
        ensure!(
            enumeration("shop_item_kind", &item["category"]),
            "{label}: category 必须是 book/misc/special"
        );
        ensure!(
            nonempty(&item["item"]),
            "{label}: item 必须是非空原版物品 id"
        );
        int_field(item, "count", 1, 9999)?;
        ensure!(
            seen.insert((s(item, "category"), s(item, "item"))),
            "{label}: 同一类别和 item id 不能重复"
        );
        let c = &item["condition"];
        if c.is_null() {
            continue;
        }
        allowed(
            c,
            &["source", "key", "invert"],
            &format!("{label}: condition"),
        )?;
        ensure!(
            enumeration("shop_condition_source", &c["source"]),
            "{label}: condition.source 必须是 mod/condition"
        );
        ensure!(nonempty(&c["key"]), "{label}: condition.key 必须是非空 id");
        if has(c, "invert") {
            ensure!(
                c["invert"].is_boolean(),
                "{label}: condition.invert 必须是布尔值"
            );
        }
    }
    Ok(())
}
pub(crate) fn dice_modifiers(n: &Value, catalog: &Value) -> Result<()> {
    let Some(rows) = n.get("modifiers") else {
        return Ok(());
    };
    let rows = rows.as_array().context("加减明细 modifiers 必须是列表")?;
    ensure!(
        !has(n, "check"),
        "旧检查点不能添加明细，请先改用直接参数检定"
    );
    ensure!(
        rows.len() <= crate::dice::MAX_ROWS,
        "骰子最多配置 8 项加减值"
    );
    for (i, row) in rows.iter().enumerate() {
        let label = format!("第 {} 项骰子加减值", i + 1);
        ensure!(
            nonblank(&row["name"]) && s(row, "name").encode_utf16().count() <= 24,
            "{label}：请填写 1~24 字的名称"
        );
        ensure!(
            !has(row, "status")
                || row["status"].is_string() && s(row, "status").encode_utf16().count() <= 32,
            "{label}：说明最长 32 字"
        );
        let source = s(row, "source");
        if row.get("multiplier").is_some() {
            ensure!(
                source != "fixed"
                    && row.get("value").is_none()
                    && crate::dice::hundredths(row).is_some(),
                "{label}：请选择属性、天赋或好感度，倍率限 -9999~9999，最多两位小数，不能同时填写固定加减值"
            );
        } else {
            ensure!(
                int_range(&row["value"], -9999, 9999),
                "{label}：加减值必须为 -9999~9999 的整数"
            );
        }
        if source == "fixed" {
            allowed(row, &["source", "value", "name", "status"], &label)?;
            continue;
        }
        allowed(
            row,
            &[
                "source",
                "key",
                "op",
                "threshold",
                "value",
                "multiplier",
                "name",
                "status",
            ],
            &label,
        )?;
        ensure!(
            matches!(s(row, "op"), ">=" | ">" | "<=" | "<" | "==" | "~="),
            "{label}：请选择比较条件"
        );
        ensure!(
            int_range(&row["threshold"], i32::MIN as i64, i32::MAX as i64),
            "{label}：条件门槛必须是整数"
        );
        let id = s(row, "key");
        let valid = match source {
            "stat" => array(&catalog["stats"])
                .iter()
                .any(|entry| entry["id"] == id),
            "talent" | "affinity" if user(&row["key"]) => {
                user_ref(&row["key"], &label)?;
                true
            }
            "talent" => array(&catalog["talents"])
                .iter()
                .any(|entry| entry["id"] == id),
            "affinity" => id
                .strip_prefix(crate::content::STORY_AFFINITY_PREFIX)
                .map_or_else(
                    || {
                        array(&catalog["affinity_characters"])
                            .iter()
                            .any(|entry| entry == id || entry["id"] == id)
                    },
                    |actor| {
                        array(&catalog["characters"])
                            .iter()
                            .any(|entry| entry["id"] == actor)
                    },
                ),
            _ => anyhow::bail!("{label}：来源必须为 fixed、stat、talent 或 affinity"),
        };
        ensure!(valid, "{label}：找不到 {source} 的对象“{id}”，请重新选择");
    }
    Ok(())
}

fn dice(n: &Value, catalog: &Value) -> Result<()> {
    dice_modifiers(n, catalog)?;
    let legacy = has(n, "check") || has(n, "options");
    let direct = has(n, "max") || has(n, "header") || has(n, "bands");
    ensure!(legacy!=direct,"必须使用直接参数 max/header/bands；旧 check/options 只作为导入兼容格式，不能与直接参数混用");
    if legacy {
        require(n, &["check", "options"], "旧格式必须同时包含 check/options")?;
        options(n, 1, 1, &DICE_GOTOS, &["band_texts"])?;
        let check = s(n, "check");
        let meta = &catalog["dice_meta"][check];
        ensure!(!meta.is_null(),"骰子检查点 \"{check}\" 缺少官方元数据（骰子范围与结果带未知，游戏内骰子菜单会因此崩溃）。请改用编辑器直接参数。");
        let count = array(&meta["bands"]).len();
        ensure!(count > 0, "骰子检查点 \"{check}\" 的官方元数据没有结果带");
        let opt = &n["options"][0];
        let band_texts = &opt["band_texts"];
        if !band_texts.is_null() {
            ensure!(band_texts.is_array(), "可选字段 \"band_texts\" 必须是数组");
            ensure!(
                array(band_texts).len() == count,
                "\"band_texts\" 条数必须等于检查点结果带数"
            );
            for value in array(band_texts) {
                ensure!(nonempty(value), "\"band_texts\" 每条必须是非空字符串");
            }
        }
        if count < 3 {
            ensure!(nonempty(&opt["goto_成功"]), "必填字段 \"goto_成功\"");
        } else {
            ensure!(nonempty(&opt["goto_大成功"]), "必填字段 \"goto_大成功\"");
        }
        ensure!(nonempty(&opt["goto_失败"]), "必填字段 \"goto_失败\"");
        return Ok(());
    }
    require(n, &["max", "header", "bands"], "直接参数")?;
    ensure!(int_range(&n["max"], 1, 9999), "max 必须是 1~9999 的整数");
    int_field(n, "bonus", -9999, 9999)?;
    ensure!(
        nonblank(&n["header"]) && s(n, "header").chars().count() <= 80,
        "header 必须是 1~80 字符的检定标题"
    );
    let bands = array(&n["bands"]);
    ensure!(
        (2..=4).contains(&bands.len()),
        "bands 必须有 2~4 个结果分段"
    );
    let (bonus, highest_bonus) = crate::dice::range(n);
    let maximum = n["max"].as_i64().unwrap();
    let mut previous = None;
    for (index, band) in bands.iter().enumerate() {
        let label = format!("第 {} 个结果分段", index + 1);
        let final_band = index + 1 == bands.len();
        let keys: &[&str] = if final_band {
            &["text", "goto"]
        } else {
            &["upper", "text", "goto"]
        };
        allowed(band, keys, &label)?;
        ensure!(nonblank(&band["text"]), "{label}: text 必须是非空结果文字");
        ensure!(nonempty(&band["goto"]), "{label}: goto 必须是节点 id");
        if !final_band {
            let upper = band["upper"]
                .as_i64()
                .with_context(|| format!("{label}: upper 必须是整数"))?;
            ensure!(
                upper >= bonus && upper < maximum + highest_bonus,
                "{label}: upper 必须在可投出的总点数 {bonus}~{} 之间，且要给后一档留出点数",
                maximum + highest_bonus
            );
            if let Some(old) = previous {
                ensure!(upper > old, "{label}: upper 必须严格递增");
            }
            previous = Some(upper);
        }
    }
    Ok(())
}
fn branch(n: &Value) -> Result<()> {
    let source = text(n, "source", "mod");
    if source == "multiple" {
        return multiple_branch(n);
    }
    let cases = array(&n["cases"]);
    ensure!(!cases.is_empty(), "cases 至少需要 1 个分支");
    let (required, forbidden) = if source == "stat" {
        ("stat", "flag")
    } else {
        ("flag", "stat")
    };
    ensure!(
        nonempty(&n[required]),
        "source=\"{source}\" 时必填字段 \"{required}\""
    );
    ensure!(
        !has(n, forbidden),
        "source=\"{source}\" 时不支持字段 \"{forbidden}\""
    );
    let mut seen = BTreeSet::new();
    let numeric = ["stat", "flag_value"].contains(&source);
    for (index, case) in cases.iter().enumerate() {
        let label = format!("第 {} 个 case", index + 1);
        let keys: &[&str] = if numeric {
            &["op", "value", "goto"]
        } else {
            &["value", "goto"]
        };
        allowed(case, keys, &label)?;
        ensure!(
            integer(&case["value"]),
            "{label}: 字段 \"value\" 必须是整数"
        );
        if ["mod", "condition"].contains(&source) {
            ensure!(
                int_range(&case["value"], 1, 2),
                "{label}: source=\"{source}\" 时 value 只能是 1 或 2"
            );
        }
        let op = if numeric { text(case, "op", ">=") } else { "" };
        if numeric {
            ensure!(
                enumeration("check_op", &json!(op)),
                "{label}: 字段 \"op\" 必须是 >=/>/<=/</== 之一"
            );
        }
        ensure!(
            seen.insert((op, case["value"].to_string())),
            "{label}: op={op} value={} 与其他 case 重复",
            case["value"]
        );
        ensure!(
            case["goto"].is_string(),
            "{label}: 缺少必填字段 \"goto\"（节点 id 字符串）"
        );
    }
    Ok(())
}

fn multiple_branch(node: &Value) -> Result<()> {
    require(node, &["success", "failure"], "多条件判定")?;
    ensure!(
        matches!(text(node, "match", "all"), "all" | "any"),
        "多条件判定的 match 必须是 all 或 any"
    );
    let conditions = array(&node["conditions"]);
    ensure!(!conditions.is_empty(), "多条件判定至少需要一条条件");
    for (index, condition) in conditions.iter().enumerate() {
        let label = format!("第 {} 条条件", index + 1);
        let source = s(condition, "source");
        match source {
            "mod" | "condition" => {
                allowed(condition, &["source", "flag", "invert"], &label)?;
                ensure!(nonblank(&condition["flag"]), "{label}需要填写旗标或条件名");
                ensure!(
                    !has(condition, "invert") || condition["invert"].is_boolean(),
                    "{label}的 invert 必须是布尔值"
                );
            }
            "stat" | "flag_value" | "game" => {
                let subject = if source == "stat" { "stat" } else { "flag" };
                allowed(condition, &["source", subject, "op", "value"], &label)?;
                ensure!(nonblank(&condition[subject]), "{label}缺少 {subject}");
                ensure!(integer(&condition["value"]), "{label}的 value 必须是整数");
                ensure!(
                    !has(condition, "op") || enumeration("check_op", &condition["op"]),
                    "{label}的比较方式无效"
                );
            }
            _ => anyhow::bail!("{label}的来源无效"),
        }
    }
    Ok(())
}
fn mod_death_id(key: &str) -> bool {
    if key.is_empty() || !key.bytes().all(|x| x.is_ascii_digit()) {
        return false;
    }
    let n = key.trim_start_matches('0');
    n.len() > 6 || (n.len() == 6 && n >= "900000")
}
pub const PERFORMANCE_HOST: &str = "1.8.0";

pub fn motion_path(n: &Value) -> bool {
    matches!(s(n, "type"), "move" | "offset")
        && ["curve", "arc_x", "arc_y"].iter().any(|key| has(n, key))
}
pub fn needs_performance_host(story: &Value) -> bool {
    crate::parallel::story_actions(story).any(|(_, n)| {
        motion_path(n) || n["type"] == "music" && n["crossfade"].as_f64().is_some_and(|x| x > 0.)
    })
}

fn extra(n: &Value, ntype: &str, catalog: &Value, check_effect_names: bool) -> Result<()> {
    if motion_path(n) {
        ensure!(
            matches!(
                text(n, "curve", "linear"),
                "linear" | "ease_in" | "ease_out" | "smooth" | "brake"
            ),
            "curve 请选择 linear、ease_in、ease_out、smooth 或 brake"
        );
        range(n, "arc_x", -3840., 3840.)?;
        range(n, "arc_y", -2160., 2160.)?;
        range(n, "duration", 0., 3600.)?;
    }
    if ntype == "music" && has(n, "crossfade") {
        ensure!(
            text(n, "op", "play") == "play" && nonblank(&n["name"]),
            "交叉淡化需要选择下一首播放的音乐"
        );
        range(n, "crossfade", 0., 60.)?;
    }
    if ntype == "render_priority" {
        crate::render_priority::validate(n)?;
    }
    if ntype == "battle_result" {
        ensure!(
            !has(n, "draw") || n["kind"] != "battle",
            "战役结果类型不支持僵持分支 draw"
        );
    }
    for (raw, _, category) in crate::content::gameplay_references(n) {
        ensure!(
            category != "consumable" || raw.starts_with("user:"),
            "消耗品当前只支持本包 user: 引用"
        );
        if raw.starts_with("user:") {
            crate::content::parse_content_ref(raw)?;
        }
    }
    range(n, "wait_after", 0.0, f64::INFINITY)?;
    if ntype == "hide_all" {
        range(n, "fadeDuration", 0.0, f64::INFINITY)?;
    }
    if ntype == "parallel" {
        crate::parallel::validate_group(n)?;
        for (i, action) in crate::parallel::actions(n).iter().enumerate() {
            let label = format!("第 {} 个同时动作", i + 1);
            let kind = fields_in_context(action, true).with_context(|| label.clone())?;
            extra(action, kind, catalog, check_effect_names).with_context(|| label)?;
        }
        return Ok(());
    }
    if has(n, "appearance") {
        ensure!(
            s(n, "character") == "player"
                && ["game", "original", "beautified"].contains(&s(n, "appearance")),
            "appearance 仅支持赵活 player 的 game/original/beautified 外观"
        );
    }
    let c = &n["character"];
    let c_used = !(ntype == "intro" && text(n, "intro_source", "official") == "custom");
    if c_used {
        ensure!(
            !CHARACTER_LABEL.is_match(string(c).trim()),
            "人物必须保存内部 ID，不能使用下拉显示文字 {c}；请重新选择该人物（例如 chicken1）"
        );
    }
    if ["show", "say", "portrait"].contains(&ntype) && nonempty(c) && nonempty(&n["portrait"]) {
        let portrait = s(n, "portrait");
        if user(c) {
            user_ref(c, "character")?;
            ensure!(PORTRAIT_ID.is_match(portrait), "portrait 必须是合法表情 id");
        } else if let Some(meta) = array(&catalog["characters"])
            .iter()
            .find(|v| s(v, "id") == string(c))
        {
            {
                ensure!(array(&meta["portraits"]).iter().any(|v|v.as_str()==Some(portrait)),"角色 {c} 没有表情 \"{portrait}\"（该角色表情：{}）。请在「素材管理 → 为原版人物添加立绘」中导入该表情；preview_map.json 只负责预览，不会把新增图片注册进 MOD。",meta["portraits"]);
            }
        }
    }
    if user(c)
        && [
            "show",
            "say",
            "portrait",
            "hide",
            "move",
            "face",
            "focus",
            "offset",
            "shock",
            "dim",
            "rotate",
            "character_title",
            "affinity",
            "affinity_check",
        ]
        .contains(&ntype)
    {
        user_ref(c, "character")?;
    }
    match ntype {
        "develop" => {
            let key = s(n, "key");
            ensure!(crate::development::valid_key(key), "项目编号请使用 1～48 位英文字母、数字或下划线");
            if n["library"] == true {
                for field in node_schema()["nodes"]["develop"]["optional"].as_object().unwrap().keys() {
                    ensure!(field == "library" || !has(n, field), "开发项目 {key} 已引用用户内容，请在项目库设置 {field}");
                }
                return Ok(());
            }
            for field in array(&node_schema()["nodes"]["develop"]["inline_required"]) {
                let field = field.as_str().unwrap();
                ensure!(has(n,field), "开发项目 {key} 缺少 {field}，引用用户内容时请设 library=true");
            }
            ensure!(nonblank(&n["name"]), "开发项目名称不能为空");
            for k in ["points","money","sect"] {
                ensure!(n[k].as_i64().is_some_and(|x| x >= if k=="money" {0} else {1} && x <= i32::MAX as i64), "开发项目 {k} 需为有效整数，点数和门派规模至少为 1，花费不能为负");
            }
            if nonempty(&n["icon"]) {
                user_ref(&n["icon"], "开发图标")?;
            }
            if has(n, "required_level") {
                ensure!(n["required_level"].as_u64().is_some_and(|x| x <= i32::MAX as u64), "前置等级须为非负整数");
            }
            if has(n, "refund_percent") {
                ensure!(n["refund_percent"].as_u64().is_some_and(|x| x <= 100), "返还比例须为 0～100 的整数");
            }
            let extension = s(n, "extension");
            ensure!(extension.is_empty() || crate::development::extension_id(extension), "C# 扩展编号请使用字母、数字、下划线和点，例如 mymod.blade");
            ensure!(!extension.is_empty() || !nonempty(&n["args"]), "填写扩展参数前请指定 C# 扩展编号");
            let mut total = 0_i64;
            for (index, level) in array(&n["levels"]).iter().enumerate() {
                let label = format!("开发项目 {key} 第 {} 级", index + 1);
                allowed(level, &["points", "stats"], &label)?;
                let points = level["points"].as_i64().filter(|p| (1..=i32::MAX as i64).contains(p))
                    .with_context(|| format!("{label} 的点数须为正整数"))?;
                total += points;
                ensure!(total <= i32::MAX as i64 && total * n["money"].as_i64().unwrap() <= i32::MAX as i64,
                    "{label} 累计点数或花费超过游戏整数范围，请降低点数或花费");
                ensure!(!has(level, "stats") || level["stats"].is_array(), "{label} 的属性必须是列表");
                for stat in array(&level["stats"]) {
                    allowed(stat, &["key","delta"], &label)?;
                    ensure!(array(&catalog["stats"]).iter().any(|entry| entry["id"] == stat["key"]),
                        "{label} 属性不存在，请重新选择属性");
                    ensure!(stat["delta"].as_i64().is_some_and(|x| i32::try_from(x).is_ok()),
                        "{label} 属性增减须为整数");
                }
            }
        }
        "character_profile" => crate::character_profile::validate_node(n)?,
        "character_title" => {
            ensure!(nonblank(&n["character"]), "称号人物不能为空");
            if n["name_action"] == "set" {
                let name = s(n, "name");
                ensure!(
                    !name.trim().is_empty()
                        && name.encode_utf16().count() <= 80
                        && !name.contains(['\r', '\n']),
                    "新姓名需要1～80字的单行文字；恢复原名请选择恢复操作"
                );
            }
            if n["action"] == "set" {
                let title = s(n, "title");
                ensure!(
                    !title.trim().is_empty()
                        && title.encode_utf16().count() <= 80
                        && !title.contains(['\r', '\n']),
                    "新称号需要1～80字的单行文字；隐藏称号请选择隐藏操作"
                );
            }
        }
        "effect" => {
            let playing = n["play"]
                .as_bool()
                .unwrap_or_else(|| n.get("d").is_none_or(|value| value.as_f64() == Some(1.0)));
            ensure!(
                !check_effect_names || nonblank(&n["name"]) || (!playing && nonblank(&n["tag"])),
                "特效名称不能为空：请选择要播放的特效；停止特效时可填写名称或实例标记"
            );
            for key in ["x", "y", "a", "b", "c", "rotation", "speed", "stop_after"] {
                if let Some(value) = n.get(key) {
                    ensure!(
                        value.as_f64().is_some_and(|number| number.is_finite() && (number as f32).is_finite()),
                        "{key} 必须是游戏可表示的有限数值"
                    );
                }
            }
            range(n, "speed", 0.0, f64::INFINITY)?;
            range(n, "stop_after", 0.0, f64::INFINITY)?;
        }
        "camera" => {
            range(n, "duration", 0.0, f64::INFINITY)?;
            if let Some(duration) = n["duration"].as_f64() {
                ensure!(
                    (duration as f32).is_finite(),
                    "滤镜 duration 必须是游戏可表示的有限秒数"
                );
            }
            if let Some(characters) = n.get("exclude_characters") {
                let mut unique = BTreeSet::new();
                for raw in characters.as_array().unwrap() {
                    let id = raw
                        .as_str()
                        .filter(|id| !id.trim().is_empty())
                        .ok_or_else(|| anyhow::anyhow!("保持原彩的人物必须是非空人物 ID"))?;
                    ensure!(unique.insert(id), "保持原彩的人物重复：{id}");
                    if id.starts_with("user:") {
                        user_ref(raw, "exclude_characters")?;
                    } else {
                        ensure!(
                            array(&catalog["characters"])
                                .iter()
                                .any(|row| row["id"] == id),
                            "保持原彩的人物不在原版清单中：{id}"
                        );
                    }
                }
            }
        }
        "mood" => {
            range(n, "offset_x", -1920.0, 1920.0)?;
            range(n, "offset_y", -1080.0, 1080.0)?;
            if has(n, "character") {
                ensure!(nonblank(c), "指定气泡需要人物 ID");
                if user(c) {
                    user_ref(c, "character")?;
                }
                ensure!(
                    user(c)
                        || array(&catalog["characters"])
                            .iter()
                            .any(|row| row["id"] == *c),
                    "指定气泡的人物不在原版清单中：{c}"
                );
            } else {
                ensure!(!has(n, "icon"), "选择气泡样式前请先指定人物");
                ensure!(
                    !has(n, "offset_x") && !has(n, "offset_y"),
                    "调整气泡位置前请先指定人物"
                );
            }
        }
        "show" => {
            if has(n, "scale") {
                crate::content::positive_scale(&n["scale"], "scale")?;
            }
            let limit = f64::from(f32::MAX);
            range(n, "initial_x", -limit, limit)?;
            range(n, "initial_y", -limit, limit)?;
        }
        "portrait" => {
            ensure!(nonblank(&n["character"]), "换表情的 character 不能为空");
            ensure!(nonblank(&n["portrait"]), "换表情的 portrait 不能为空");
            range(n, "fade_out", 0.0, f64::INFINITY)?;
            range(n, "fade_in", 0.0, f64::INFINITY)?;
        }
        "background" => {
            range(n, "fade", 0.0, f64::INFINITY)?;
            if ["set", "show", "replace", "fadein"].contains(&s(n, "action")) {
                user_ref(&n["image"], "image")?;
            } else {
                ensure!(
                    n["image"].is_null() || n["image"] == "",
                    "action=\"{}\" 时不能填写 \"image\"",
                    s(n, "action")
                );
            }
        }
        "custom_cg" => {
            range(n, "fade", 0.0, f64::INFINITY)?;
            if has(n, "scale") {
                crate::content::positive_scale(&n["scale"], "scale")?;
            }
            range(n, "x", -100.0, 100.0)?;
            range(n, "y", -100.0, 100.0)?;
            if s(n, "action") == "show" {
                user_ref(&n["image"], "image")?;
            }
        }
        "overlay" => {
            ensure!(
                SCRIPT_ID.is_match(s(n, "slot")),
                "slot 必须是 [A-Za-z0-9_-]+ 的非空槽位 id"
            );
            range(n, "fade", 0.0, f64::INFINITY)?;
            if has(n, "scale") {
                crate::content::positive_scale(&n["scale"], "scale")?;
            }
            range(n, "opacity", 0.0, 100.0)?;
            range(n, "x", -100.0, 100.0)?;
            range(n, "y", -100.0, 100.0)?;
            if s(n, "action") == "show" {
                user_ref(&n["image"], "image")?;
            }
        }
        "offset" => {
            if has(n, "scale") {
                crate::content::positive_scale(&n["scale"], "scale")?;
            }
            if has(n, "scale") || has(n, "absolute") {
                range(n, "duration", 0.0, f64::INFINITY)?;
            }
        }
        "say" => {
            ensure!(nonblank(&n["text"]), "必填字段 \"text\" 不能为空或仅含空白");
            crate::address::validate(n, catalog)?;
            crate::cues::validate(n,catalog)?;
            for (i,row) in array(&n["cues"]).iter().enumerate(){
                let kind=s(row,"type");
                if kind!="pause"{
                    extra(row,kind,catalog,check_effect_names).with_context(||format!("第 {} 个演出点",i+1))?;
                }
            }
            range(n, "auto_wait_seconds", 0.0, 60.0)?;
            if let Some(characters) = n.get("highlight_characters") {
                let mut unique = BTreeSet::new();
                for raw in characters.as_array().unwrap() {
                    let id = raw
                        .as_str()
                        .filter(|id| !id.trim().is_empty())
                        .ok_or_else(|| anyhow::anyhow!("旁白高亮人物必须是非空人物 ID"))?;
                    ensure!(unique.insert(id), "旁白高亮人物重复：{id}");
                    if id.starts_with("user:") {
                        user_ref(raw, "highlight_characters")?;
                    } else {
                        ensure!(
                            array(&catalog["characters"])
                                .iter()
                                .any(|row| row["id"] == id),
                            "未知旁白高亮人物 {id}"
                        );
                    }
                }
            }
            if nonempty(&n["mood_icon"]) {
                let target = if nonblank(&n["mood_character"]) {
                    &n["mood_character"]
                } else {
                    &n["character"]
                };
                ensure!(nonblank(target), "本句表情气泡需要指定气泡人物或发言人");
                if user(target) {
                    user_ref(target, "mood_character")?;
                } else {
                    ensure!(
                        array(&catalog["characters"])
                            .iter()
                            .any(|row| &row["id"] == target),
                        "未知气泡人物 {target}"
                    );
                }
            }
            if n["mode"] == "offscreen" {
                ensure!(
                    n["inherit_dialog"] != true,
                    "画外音请关闭沿用原版发言人与对白设置"
                );
            }
            if n["inherit_dialog"] != true
                && ["character", "think"].contains(&text(n, "mode", "character"))
            {
                require(n, &["character"], "character/think 模式")?;
            }
            if has(n, "voice") {
                user_ref(&n["voice"], "voice")?;
            }
        }
        "intro" => match text(n, "intro_source", "official") {
            "official" => ensure!(
                nonblank(&n["character"]),
                "使用原版人物资料时必填字段 \"character\""
            ),
            "character" => user_ref(&n["character"], "自定义角色介绍卡 character")?,
            _ => {
                ensure!(nonblank(&n["name"]), "使用自定义人物资料时人物姓名不能为空");
                ensure!(nonblank(&n["text"]), "使用自定义人物资料时人物介绍不能为空");
                if user(&n["image"]) {
                    user_ref(&n["image"], "人物介绍卡 image")?;
                } else if nonempty(&n["image"]) {
                    asset_image(&n["image"], false)?;
                }
                if has(n, "image_scale") {
                    crate::content::positive_scale(&n["image_scale"], "image_scale")?;
                }
                range(n, "image_x", -30.0, 30.0)?;
                range(n, "image_y", -30.0, 30.0)?;
            }
        },
        "end" => {
            ensure!(
                n["resume_original"] != true || (!has(n, "next_script") && !has(n, "event_result")),
                "返回原版流程不能同时指定下一章节或事件结果"
            );
            ensure!(
                !(has(n, "event_result") && has(n, "next_script")),
                "event_result 只能在最终返回自由模式时报告，不能与 next_script 同时设置"
            );
        }
        "choice" => {
            let dialog = text(n, "dialog", "Options");
            ensure!(
                matches!(dialog, "Options" | "Talk"),
                "菜单样式只支持普通选项（Options）或休憩议题面板（Talk）"
            );
            let (min, max) = if dialog == "Talk" {
                (1, crate::activity_menu::MAX_ROWS)
            } else {
                (2, 4)
            };
            options(n, min, max, &["text", "goto"], &["kind", "action", "contribution", "remember", "conditions", "match"])?;
            choice_unlocks(n, catalog)?;
            for (i,option) in array(&n["options"]).iter().enumerate(){
                if let Some(value)=option.get("remember"){
                    ensure!(value.as_str().is_some_and(|v|v.starts_with("echo_")&&v.len()>5&&SCRIPT_ID.is_match(v)),
                        "第 {} 个选项的伏笔编号无效，请重新标记该选项",i+1);
                }
            }
            crate::activity_menu::validate_choice(n, catalog)?;
        }
        "dice" => dice(n, catalog)?,
        "music" | "sound" => {
            if user(&n["name"]) {
                user_ref(&n["name"], "name")?;
            }
            if ntype == "sound" && text(n, "op", "play") == "fadeout" {
                ensure!(
                    matches!(n["kind"].as_str(), Some("env" | "sound")),
                    "淡出时请选择音效或环境音声道"
                );
                ensure!(n["seconds"].as_f64().unwrap_or(1.0) >= 0.0,"淡出秒数不能为负");
            }
        }
        "message" => ensure!(nonblank(&n["text"]), "字段 \"text\" 不能为空"),
        "legend_text" => {
            ensure!(nonblank(&n["text"]), "传奇正文不能为空");
            let body = s(n, "text");
            ensure!(!body.contains('\0'), "传奇正文含有空字符");
            ensure!(
                body.encode_utf16().count() <= 5000,
                "单条传奇正文最多 5000 个 UTF-16 字符单位，可拆为多个步骤"
            );
        }
        "rotate" => {
            ensure!(
                integer(&n["angle"]),
                "字段 \"angle\" 必须是整数（官方调用点均整数角度）"
            );
            ensure!(
                n["duration"].as_f64().is_some_and(|x| x > 0.0)
                    || positive_integer(&n["duration"], false),
                "字段 \"duration\" 必须是正数（秒）"
            );
        }
        "dayenv" => ensure!(
            int_range(&n["day_type"], 1, 2),
            "字段 \"day_type\" 必须是 1（白天）或 2（晚上）"
        ),
        "cg" => {
            int_field(n, "color", 0, 2)?;
            if s(n, "kind") == "march" {
                ensure!(n["action"] == "show", "行军结束后地图会自动收起，请将操作改为显示");
                resolved_march_path(n)?;
            } else {
                ensure!(!has(n, "waypoints") && !has(n, "auto_route"),
                    "途经点和自动寻路仅用于大地图行军，请移除 waypoints 和 auto_route");
            }
            if crate::content::is_custom_event_picture(n) {
                range(n, "image_x", -100.0, 100.0)?;
                range(n, "image_y", -100.0, 100.0)?;
            }
            if has(n, "scale") {
                ensure!(
                    s(n, "action") == "show"
                        && n["background_only"] != true
                        && matches!(s(n, "kind"), "picture" | "item" | "event" | "big"),
                    "图片大小仅用于显示物品图、普通图、事件图或大图"
                );
                crate::content::positive_scale(&n["scale"], "scale")?;
            }
            if matches!(s(n, "kind"), "event" | "big") && s(n, "action") == "show" {
                range(n, "fade_in", 0.0, f32::MAX as f64)?;
            }
            if matches!(s(n, "kind"), "event" | "big") && s(n, "action") == "hide" {
                range(n, "fade_out", 0.0, f32::MAX as f64)?;
            }
            ensure!(
                n["background_only"] != true || s(n, "kind") == "big",
                "只显示底色仅支持大图"
            );
            if s(n, "action") == "show" {
                let keys: &[&str] = match s(n, "kind") {
                    "map" | "march" => &["key", "key2"],
                    "family" => &["key", "key2", "n1", "n2"],
                    _ => &["key"],
                };
                if !(s(n, "kind") == "big" && n["background_only"] == true) {
                    require(n, keys, "action=show")?;
                }
                if matches!(s(n, "kind"), "event" | "big")
                    && n["background_only"] != true
                    && user(&n["key"])
                {
                    user_ref(&n["key"], "key")?;
                }
            } else {
                ensure!(
                    s(n, "kind") != "title",
                    "action=\"hide\" 不支持 kind=\"title\"（官方无对应 API）"
                );
            }
        }
        "item" => {
            if user(&n["item"]) {
                int_field(n, "count", 1, 999999)?;
            } else {
                ensure!(
                    !(n["remove"] == true && s(n, "kind") == "special"),
                    "remove 仅支持 kind=\"book\"/\"misc\"（special 无 Remove API）"
                )
            }
        }
        "use_item" => user_ref(&n["item"], "item")?,
        "enemy" => {
            if s(n, "op") != "id" {
                require(n, &["value"], "op 非 id")?;
            }
            if has(n, "display") {
                ensure!(
                    type_valid("save_button", &n["display"]),
                    "字段 \"display\" 必须是 0 或 1"
                );
            }
        }
        "battle_skill" => {
            if ["set", "active", "level"].contains(&s(n, "op")) {
                require(n, &["key"], "op 非 reset")?;
            }
            if s(n, "op") == "active" && has(n, "active") {
                ensure!(
                    type_valid("save_button", &n["active"]),
                    "字段 \"active\" 必须是 0 或 1"
                );
            }
            if s(n, "op") == "level" && has(n, "level") {
                ensure!(
                    positive_integer(&n["level"], true),
                    "字段 \"level\" 必须是非负整数"
                );
            }
        }
        "combat" | "battle" => {
            let music = &n["music"];
            if user(music) {
                user_ref(music, "music")?;
            } else if nonempty(music) {
                ensure!(
                    array(&catalog["music"]).iter().any(|row| row["id"] == *music),
                    "music {music} 不在官方音乐清单中"
                );
            }
            if ntype == "combat" {
                combat(n, catalog)?;
            } else {
                battle(n)?;
            }
        }
        "reward" | "result_screen" => {
            if ntype == "result_screen" {
                ensure!(nonblank(&n["title"]), "title 不能为空或纯空白");
            }
            rewards(&n["entries"])?;
        }
        "custom_shop" => custom_shop(n)?,
        "stat_check" | "affinity_check" | "talent_check" => {
            ensure!(integer(&n["value"]), "value 必须是整数")
        }
        "flag_check" => {
            if s(n, "source") == "flag_value" {
                require(n, &["op", "value"], "source=flag_value")?;
                ensure!(integer(&n["value"]), "value 必须是整数");
                ensure!(!has(n, "invert"), "flag_value 不使用 invert");
            } else {
                ensure!(
                    !has(n, "op") && !has(n, "value"),
                    "source=\"{}\" 只使用 invert，不接受 op/value",
                    s(n, "source")
                );
            }
        }
        "activity" => {
            ensure!(integer(&n["value"]), "value 必须是整数");
            for field in ["success_rewards", "failure_rewards"] {
                let items = array(&n[field]);
                ensure!(items.len() <= 16, "{field} 最多 16 项");
                if !items.is_empty() {
                    rewards(&n[field]).with_context(|| field.to_owned())?;
                }
            }
        }
        "mod_quest" | "quest_check" => ensure!(
            SCRIPT_ID.is_match(s(n, "quest")),
            "quest 必须符合 [A-Za-z0-9_-]{{1,64}}"
        ),
        "custom_flag" | "custom_flag_check" => {
            let key = s(n, "key");
            ensure!(
                key.trim() == key
                    && !key.chars().any(char::is_control)
                    && (1..=64).contains(&key.chars().count()),
                "自定义旗标名称须为 1 至 64 个字符，不能有首尾空白、换行或控制字符"
            );
            ensure!(
                int_range(&n["value"], i32::MIN as i64, i32::MAX as i64),
                "自定义旗标数值须为 -2147483648 至 2147483647 之间的整数"
            );
        }
        "persistent_var" | "persistent_check" => {
            ensure!(
                SCRIPT_ID.is_match(s(n, "key")),
                "key 必须符合 [A-Za-z0-9_-]{{1,64}}"
            );
            ensure!(
                int_range(&n["value"], i32::MIN as i64, i32::MAX as i64),
                "value 必须是 Int32 范围内的整数"
            );
        }
        "time" => match s(n, "op") {
            "set" => require(n, &["year", "month", "stage"], "op=set")?,
            "mission" => require(n, &["name", "year", "month", "stage"], "op=mission")?,
            _ => {}
        },
        "panel" => {
            if ["cg", "cgvideo", "endgame"].contains(&s(n, "panel")) {
                require(n, &["key"], "panel=cg/cgvideo/endgame")?;
            }
        }
        "goto_scene" => {
            let key = s(n, "key");
            let scene = s(n, "scene");
            let has_text = nonblank(&n["title"]) || nonblank(&n["desc"]);
            if scene == "GameOver" && mod_death_id(key) {
                ensure!(has_text,"scene=\"GameOver\" 使用 mod 专属 key=\"{key}\" 时必须提供 title/desc，否则官方死亡画面没有文字；建议改用 death 节点");
            }
            if scene == "End" && (key.is_empty() || mod_death_id(key)) {
                ensure!(has_text||nonblank(&n["image"]),"scene=\"End\" 使用空 key 或 mod 专属 key=\"{key}\" 时必须提供 title/desc/image，否则汗青书结局卡没有内容");
            }
            if has(n, "image") {
                ensure!(scene == "End", "字段 \"image\" 仅 scene=\"End\" 支持");
                if user(&n["image"]) {
                    user_ref(&n["image"], "结局左图 image")?;
                } else {
                    asset_image(&n["image"], true)?;
                    crate::package::canonical_archive_name(s(n, "image"))?;
                }
            }
        }
        "block" => {
            for (index, var) in array(&n["vars"]).iter().enumerate() {
                let label = format!("第 {} 个 var", index + 1);
                allowed(var, &["name", "value"], &label)?;
                ensure!(
                    nonempty(&var["name"]),
                    "{label}: 缺少必填字段 \"name\"（非空字符串）"
                );
                ensure!(
                    var["value"].is_string() || finite(&var["value"]),
                    "{label}: 字段 \"value\" 必须是字符串或数值"
                );
            }
        }
        "raw" => ensure!(nonblank(&n["code"]), "字段 \"code\" 不能为空"),
        "death" => {
            ensure!(nonblank(&n["text"]), "字段 \"text\" 不能为空");
            ensure!(mod_death_id(s(n,"death_id")),"字段 \"death_id\" 必须是 ≥900000 的 mod 专属数字 id（官方死亡画面 id 会触发官方结局解锁与记录）");
        }
        "branch" => branch(n)?,
        _ => {}
    }
    Ok(())
}
fn targets(node: &Value) -> Vec<&str> {
    let mut result = Vec::new();
    if let Some(target) = node["resume_node"].as_str() {
        result.push(target);
    }
    if let Some(v) = node.get("goto").and_then(Value::as_str) {
        result.push(v);
    }
    for opt in array(&node["options"]) {
        for field in ["goto", "goto_大成功", "goto_成功", "goto_失败"] {
            if let Some(v) = opt.get(field).and_then(Value::as_str) {
                if !v.is_empty() || field == "goto" {
                    result.push(v);
                }
            }
        }
    }
    let kind = s(node, "type");
    let multiple = kind == "branch" && node["source"] == "multiple";
    if !multiple {
        for case in array(&node["cases"]) {
            if let Some(v) = case.get("goto").and_then(Value::as_str) {
                result.push(v);
            }
        }
    }
    if kind == "dice" {
        for band in array(&node["bands"]) {
            result.push(s(band, "goto"));
        }
    }
    if ["combat", "battle", "battle_result"].contains(&kind) {
        result.extend([s(node, "win"), s(node, "lose")]);
    }
    if matches!(kind, "combat" | "battle_result") && has(node, "draw") {
        result.push(s(node, "draw"));
    }
    if member("check_types", kind) || multiple {
        result.extend([s(node, "success"), s(node, "failure")]);
    }
    result
}
pub(crate) fn branch_covered(node: &Value) -> bool {
    node["source"] == "multiple"
        || ["mod", "condition"].contains(&text(node, "source", "mod"))
        && array(&node["cases"])
            .iter()
            .filter_map(|v| v["value"].as_i64())
            .collect::<BTreeSet<_>>()
            == BTreeSet::from([1, 2])
}
fn successors(nodes: &[Value], index: usize) -> Vec<&str> {
    let node = &nodes[index];
    let kind = s(node, "type");
    let next = nodes.get(index + 1).map(|v| s(v, "id"));
    if ["end", "goto_scene", "death"].contains(&kind) {
        return vec![];
    }
    if ["choice", "dice", "combat", "battle", "battle_result"].contains(&kind)
        || member("check_types", kind)
    {
        return targets(node);
    }
    if kind == "branch" {
        let mut result = targets(node);
        if !branch_covered(node) {
            if let Some(next) = next {
                result.push(next);
            }
        }
        return result;
    }
    node.get("goto")
        .and_then(Value::as_str)
        .or(next)
        .into_iter()
        .collect()
}
fn cg_lifecycle(story: &Value) -> Result<()> {
    let nodes = array(&story["nodes"]);
    // The data-flow check can only report a hide without a preceding show.
    if !nodes.iter().any(|node| {
        s(node, "type") == "cg" && s(node, "kind") != "event" && s(node, "action") == "hide"
    }) {
        return Ok(());
    }
    let by_id: BTreeMap<&str, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (s(n, "id"), i))
        .collect();
    let start = s(story, "start");
    let mut incoming: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::from([(start, BTreeSet::new())]);
    let mut queue = VecDeque::from([start]);
    while let Some(id) = queue.pop_front() {
        let index = by_id[id];
        let node = &nodes[index];
        let mut state = incoming[id].clone();
        match s(node, "type") {
            "cg" => {
                if s(node, "action") == "show" {
                    state.insert(s(node, "kind"));
                } else {
                    state.remove(s(node, "kind"));
                }
            }
            "combat" | "battle" => state.clear(),
            _ => {}
        }
        for next in successors(nodes, index) {
            let merged = if let Some(old) = incoming.get(next) {
                old.intersection(&state).copied().collect()
            } else {
                state.clone()
            };
            if incoming.get(next) != Some(&merged) {
                incoming.insert(next, merged);
                queue.push_back(next);
            }
        }
    }
    for (id, state) in incoming {
        let node = &nodes[by_id[id]];
        let kind = s(node, "kind");
        ensure!(!(s(node,"type")=="cg"&&kind!="event"&&s(node,"action")=="hide"&&!state.contains(kind)),"节点 \"{id}\"(cg): action=\"hide\" kind=\"{kind}\" 前没有在每条可达路径上成功执行同类 show；原版 Hide 会释放无效的 Addressables handle 并导致演出异常。请先添加同 kind 的 cg show，或删除这个 hide 节点。");
    }
    Ok(())
}
fn collect_warnings(story: &Value, catalog: &Value) -> Vec<String> {
    let nodes = array(&story["nodes"]);
    let mut warnings = Vec::new();
    // A later out clears all preceding in warnings. Only outs before the
    // very first in are unmatched. Preserve the source order and parent IDs.
    let mut saw_in = false;
    let mut pending = Vec::new();
    for (parent, node) in crate::parallel::story_actions(story) {
        if s(node, "type") != "transition" {
            continue;
        }
        let id = s(parent, "id");
        if s(node, "phase") == "in" {
            saw_in = true;
            pending.push(id);
        } else {
            if !saw_in {
                warnings.push(format!("节点 \"{id}\"(transition, phase=out) 之前没有 phase=in：无黑幕可撤（官方用法永远是先 in 后 out），该节点不会产生任何视觉效果，可删除。"));
            }
            if s(node, "phase") == "out" {
                pending.clear();
            }
        }
    }
    for id in pending {
        warnings.push(format!("节点 \"{id}\"(transition, phase=in) 之后没有 phase=out 解除：TransitionIn 会隐藏剧情 UI 并盖满黑幕（官方脚本必须成对使用，ch1_1 里相距仅十几行），黑幕将一直覆盖到脚本结尾（含链式脚本）。请在其后补一个 phase=out 节点，或改用 scene 节点做转场。"));
    }
    for node in nodes {
        if s(node, "type") != "dice" || !has(node, "check") {
            continue;
        }
        let check = s(node, "check");
        let opt = &node["options"][0];
        if array(&catalog["dice_meta"][check]["bands"]).len() == 2
            && nonempty(&opt["goto_大成功"])
            && opt["goto_大成功"] != opt["goto_成功"]
        {
            warnings.push(format!("节点 \"{}\"(dice): 检查点 \"{check}\" 只有 2 个结果带（无独立大成功档），goto_大成功 会被忽略（最优带按 goto_成功 分支）。",s(node,"id")));
        }
    }
    let official = LazyLock::new(|| {
        ["death_ids", "ending_ids"]
            .iter()
            .flat_map(|field| array(&catalog[*field]))
            .map(|v| v.as_str().unwrap_or_else(|| s(v, "id")))
            .collect::<BTreeSet<_>>()
    });
    for node in nodes {
        if s(node, "type") != "goto_scene" {
            continue;
        }
        let id = s(node, "id");
        let scene = s(node, "scene");
        let key = s(node, "key");
        let custom = scene == "End"
            && ["title", "desc", "image"]
                .iter()
                .any(|field| nonblank(&node[*field]));
        if ["GameOver", "End"].contains(&scene)
            && !key.is_empty()
            && official.contains(key)
            && !custom
        {
            warnings.push(format!("节点 \"{id}\"(goto_scene): scene=\"{scene}\" 的 key=\"{key}\" 与官方结局 id 重复，会触发官方结局解锁与记录（LibraryItemData.Add，污染玩家存档）；建议改用 ≥900000 的 mod 专属 id（查不到官方条目，仅展示对应画面，无副作用）。"));
        }
        if scene == "End" && nonempty(&node["title"]) && !nonblank(&node["desc"]) {
            warnings.push(format!("节点 \"{id}\"(goto_scene): scene=\"End\" 给了 title 但未给 desc，结局画面的描述区将显示空白；建议补一个非空 desc。"));
        }
        let next = s(node, "next");
        if scene == "End" && !["", "Title", "Story"].contains(&next) {
            warnings.push(format!("节点 \"{id}\"(goto_scene): 汗青书结局的 next='{}' 不会生效；原版 EndGamePanel 确认后固定返回标题画面，编译器已按 Title 处理。",next));
        }
        if scene == "GameOver" && !["", "Title"].contains(&next) {
            warnings.push(format!("节点 \"{id}\"(goto_scene): 死亡画面的 next='{}' 不会生效；原版按钮固定为读档或标题画面，编译器已按 Title 处理。",next));
        }
    }
    for node in nodes {
        let next = s(node, "next");
        if s(node, "type") == "death" && !["", "Title"].contains(&next) {
            warnings.push(format!("节点 \"{}\"(death): next='{}' 不会生效；原版 GameOverController 只提供读档和返回标题按钮，编译器已按 Title 处理。",s(node,"id"),next));
        }
    }
    warnings
}
pub fn validate_story(story: &Value) -> Result<Vec<String>> {
    validate_story_with_catalog(story, editor_data())
}

/// True for a new, self-contained row on a known linear edge. Restrict
/// the fields as well as the kind: even a narrative can request portraits
/// or carry a jump, an imported origin or localized cues.
pub fn neutral_insertion(node: &Value, following: &Value, catalog: &Value) -> bool {
    let kind = s(node, "type");
    let allowed: &[&str] = match kind {
        "say" if node["mode"] == "narrative" => &["mode", "text", "font_size", "auto_wait_seconds"],
        "wait" => &["seconds"],
        _ => return false,
    };
    !member("declaration_types", s(following, "type"))
        && NODE_ID.is_match(s(node, "id"))
        && node["_editor"].get("vanilla_origin").is_none()
        && node.as_object().is_some_and(|fields| {
            fields.keys().all(|key| {
                matches!(key.as_str(), "type" | "id" | "_editor") || allowed.contains(&key.as_str())
            })
        })
        && fields(node)
            .and_then(|kind| extra(node, kind, catalog, true))
            .is_ok()
}

/// Editor fast path for a non-localized chapter. The caller proves
/// that the header, order, catalog and all other nodes are unchanged. Only
/// allow fields absent from control flow, stage data flow and warning rules.
/// Check BOTH versions: fixing an earlier error may expose a later one.
pub fn preserves_live_diagnostics(before: &Value, after: &Value, catalog: &Value) -> bool {
    let local: &[&str] = match s(before, "type") {
        "say" => &["text", "font_size", "auto_wait_seconds"],
        "wait" => &["seconds"],
        "move" | "offset" | "rotate" | "show" | "face" => &[
            "x", "y", "scale", "duration", "angle", "wait", "position", "facing",
        ],
        _ => return false,
    };
    let (Some(a), Some(b)) = (before.as_object(), after.as_object()) else {
        return false;
    };
    if a.iter()
        .any(|(k, v)| !local.contains(&k.as_str()) && b.get(k) != Some(v))
        || b.keys()
            .any(|k| !local.contains(&k.as_str()) && !a.contains_key(k))
    {
        return false;
    }
    [before, after].into_iter().all(|node| {
        fields(node)
            .and_then(|kind| extra(node, kind, catalog, true))
            .is_ok()
    })
}

/// Explicit catalog injection supports offline authoring and migration parity tests.
/// Normal editor and CLI validation always uses the embedded official catalog.
pub fn validate_story_with_catalog(story: &Value, catalog: &Value) -> Result<Vec<String>> {
    story_inner(story, catalog, true).map_err(|error| anyhow::anyhow!("story.json: {error:#}"))?;
    Ok(collect_warnings(story, catalog))
}
// Only package verification reproduces the released empty-effect-name rule.
pub(crate) fn validate_story_before_1_4_17(
    story: &Value,
    catalog: &Value,
) -> Result<Vec<String>> {
    story_inner(story, catalog, false)
        .map_err(|error| anyhow::anyhow!("story.json: {error:#}"))?;
    Ok(collect_warnings(story, catalog))
}
fn story_inner(story: &Value, catalog: &Value, check_effect_names: bool) -> Result<()> {
    object(story, "顶层必须是 JSON 对象")?;
    if let Some(patch) = crate::vanilla_patch::parse(story)? {
        for (index, menu) in patch.menus.iter().enumerate() {
            menu.appearance.validate(catalog)
                .with_context(|| format!("原版章节 {} 的第 {} 处议题面板", patch.target, index + 1))?;
        }
    }
    let imported = crate::vanilla_import::parse(story)?;
    ensure!(
        !has(story, "battle_presets"),
        "字段 \"battle_presets\" 已废弃；请把模板和数值直接写入每个 combat/battle 节点"
    );
    if has(story, "story_schema") {
        ensure!(
            story["story_schema"].as_f64() == Some(2.0),
            "字段 \"story_schema\" 必须固定为 2"
        );
    }
    ensure!(
        SCRIPT_ID.is_match(s(story, "id")),
        "缺少必填字段 \"id\"（剧情脚本 id，规则 [a-zA-Z0-9_-]{{1,64}}）"
    );
    if has(story, "title") {
        ensure!(story["title"].is_string(), "字段 \"title\" 必须是字符串");
    }
    if has(story, "mood") {
        ensure!(
            story["mood"].is_boolean(),
            "字段 \"mood\" 必须是布尔值（true=保留官方心情气泡，false=自动隐藏）"
        );
    }
    ensure!(
        story["start"].is_string(),
        "缺少必填字段 \"start\"（起始节点 id）"
    );
    let nodes = story["nodes"]
        .as_array()
        .filter(|v| !v.is_empty())
        .context("缺少必填字段 \"nodes\"（非空节点数组）")?;
    let mut ids = BTreeSet::new();
    for (index, node) in nodes.iter().enumerate() {
        object(node, &format!("第 {} 个节点", index + 1))?;
        let id = s(node, "id");
        ensure!(
            NODE_ID.is_match(id),
            "第 {} 个节点: 节点 id 必须是 [a-zA-Z0-9_]+（会拼进 Lua 函数名 node_<id>）",
            index + 1
        );
        ensure!(ids.insert(id), "节点 id \"{id}\" 重复");
    }
    ensure!(
        ids.contains(s(story, "start")),
        "start 指向不存在的节点 \"{}\"",
        s(story, "start")
    );
    let last = nodes
        .iter()
        .rposition(|n| !member("declaration_types", s(n, "type")));
    for (index, node) in nodes.iter().enumerate() {
        let id = s(node, "id");
        let label = format!("节点 \"{id}\"({})", s(node, "type"));
        let kind = fields(node).with_context(|| label.clone())?;
        extra(node, kind, catalog, check_effect_names).with_context(|| label.clone())?;
        if has(node, "resume_node") {
            ensure!(
                kind == "end"
                    && node["resume_original"] == true
                    && imported.as_ref().is_some_and(|i| i.schema == 2),
                "resume_node 仅用于结构化原版章节的返回步骤"
            );
        }
        if matches!(kind, "native_action" | "native_branch") {
            if let Some(imported) = &imported {
                ensure!(imported.schema == 2, "原版指令需要结构化的原版章节");
            } else {
                crate::native_instructions::validate_authored(node)
                    .with_context(|| label.clone())?;
            }
        }
        ensure!(
            !node["resume_original"].as_bool().unwrap_or(false) || imported.is_some(),
            "{label}: 返回原版流程仅用于整章导入的原版章节"
        );
        ensure!(
            node["inherit_dialog"] != true || imported.is_some(),
            "{label}: 沿用原版对白设置仅用于整章导入的原版章节"
        );
        if has(node, "goto") {
            ensure!(
                node["goto"].is_string(),
                "{label}: 字段 \"goto\" 必须是节点 id 字符串"
            );
        }
        for target in targets(node) {
            ensure!(
                ids.contains(target),
                "{label}: {} 指向不存在的节点 \"{target}\"",
                if node["draw"] == target { "字段 \"draw\" 的僵持分支" } else { "goto" }
            );
        }
        ensure!(
            !(member("no_goto_types", kind) && has(node, "goto")),
            "{label}: 该类型节点不允许显式 \"goto\"（流转由分支/跳转决定）"
        );
        ensure!(
            Some(index) != last
                || member("terminal_types", kind)
                || crate::native_instructions::returns(node)
                || has(node, "goto")
                || crate::analysis::implicit_original_ending(story, index),
            "{label}: 是最后一个节点且没有显式 goto，脚本无法正常结束（请改用 end/goto_scene/raw 节点或显式 goto）"
        );
        if kind == "branch" && Some(index) == last {
            ensure!(branch_covered(node),"{label}: 是最后一个节点且存在未覆盖的返回值，else 没有落点（请把它移到最后之前，或补齐 value 1 和 2 两个 case）");
        }
    }
    cg_lifecycle(story)?;
    crate::localization::validate_story_localization(story)?;
    if let Some(imported) = imported {
        imported.validate_flow(story)?;
    }
    Ok(())
}
