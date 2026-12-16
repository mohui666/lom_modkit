//! Compile the deliberately small, line-oriented Lua subset for duel support.
//! No Lua interpreter, globals or external files are involved.
use anyhow::{ensure, Context, Result};
use regex::Regex;
use serde_json::{json, Value};
use std::sync::LazyLock;

pub const EXAMPLE: &str = "if self_hp <= 50 then\n    heal(\"self\", 30)\nend\nif round >= 2 then\n    effect(\"enemy\", \"D101\")\nend";

pub const DANCE: &str =
    "stat(\"self\", \"dodge\", 30)\nif chance(20) then\n    effect(\"enemy\", \"D016\")\nend";
pub const STATS: &[(&str, &str)] = &[
    ("dodge", "迴避"),
    ("hit", "命中"),
    ("defence", "防御"),
    ("strength", "体力"),
    ("dexterity", "轻功"),
    ("sword", "刀剑"),
    ("fist", "拳掌"),
    ("martial_weapon", "暗器"),
    ("talking", "嘴力"),
    ("damage", "所有伤害"),
    ("absorb", "伤害减免"),
    ("weapon_hit", "暗器命中"),
    ("melee_damage", "捅人伤害"),
    ("ultimate_damage", "绝招伤害"),
    ("weapon_damage", "暗器伤害"),
    ("talk_damage", "嘴攻伤害"),
    ("fate", "命运"),
];

pub fn normalize_action(row: &Value) -> Result<Value> {
    let target = row["target"].as_str().unwrap_or("");
    ensure!(
        matches!(target, "self" | "enemy"),
        "援助效果 target 必须是 self / enemy"
    );
    let kind = row["type"].as_str().unwrap_or("");
    let mut action = json!({"type":kind,"target":target});
    match kind {
        "stat" => {
            ensure!(
                STATS.iter().any(|(id, _)| row["stat"] == *id),
                "请选择有效的常驻属性，例如 dodge"
            );
            let value = row["value"].as_i64().context("属性加成必须是整数")?;
            ensure!(
                value != 0 && (-999999..=999999).contains(&value),
                "属性加成须为非零整数，范围 -999999～999999"
            );
            action["stat"] = row["stat"].clone();
            action["value"] = json!(value);
        }
        "effect" | "support" => {
            let key = row["key"].as_str().unwrap_or("");
            ensure!(
                !key.is_empty()
                    && key.len() <= 128
                    && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
                "请填写原版或本作品 DataTable 的决斗效果 ID，例如 D016"
            );
            if kind == "support" {
                ensure!(target == "self", "合并援助只作用于持有方，请使用 self");
                ensure!(
                    !catalog_has("combat_effects", key),
                    "{key} 为增减益，请改用 effect"
                );
            } else {
                ensure!(
                    !catalog_has("combat_supports", key),
                    "{key} 为完整援助，合并时请改用 support('self','{key}')"
                );
            }
            action["key"] = json!(key);
        }
        "damage" | "heal" | "stamina" => {
            let n = row["value"].as_u64().context("数值应为 1～999999 的整数")?;
            ensure!((1..=999999).contains(&n), "数值应为 1～999999 的整数");
            action["value"] = json!(n);
        }
        _ => {
            anyhow::bail!("援助效果 type 必须是 damage / heal / stamina / stat / effect / support")
        }
    }
    if let Some(chance) = row.get("chance") {
        ensure!(
            !matches!(kind, "stat" | "support") && chance.as_u64().is_some_and(|n| n <= 100),
            "动作概率为 0～100 的整数，常驻属性和合并援助无需概率"
        );
        action["chance"] = chance.clone();
    }
    Ok(action)
}

fn catalog_has(catalog: &str, key: &str) -> bool {
    crate::validate::editor_data()[catalog]
        .as_array()
        .is_some_and(|rows| rows.iter().any(|row| row["id"] == key))
}

pub fn validate_keys(meta: &Value, manifest: &Value) -> Result<()> {
    let actions = if meta["support_lua"].is_string() {
        "script_actions"
    } else {
        "effects"
    };
    for (i, row) in meta[actions].as_array().into_iter().flatten().enumerate() {
        if row["type"] != "effect" && row["type"] != "support" {
            continue;
        }
        let key = row["key"].as_str().unwrap_or("");
        if catalog_has(
            if row["type"] == "support" {
                "combat_supports"
            } else {
                "combat_effects"
            },
            key,
        ) {
            continue;
        }
        let matches = manifest["legacy"]["tables"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|t| t["type"] == "CombatStateEffectScriptable" && t["fields"]["_key"] == key)
            .count();
        ensure!(matches == 1, "第 {} 项效果 {key} 找到 {matches} 项定义，请改用对应的原版编号，或在本作品 legacy.tables 中提供唯一的 CombatStateEffectScriptable._key", i+1);
    }
    Ok(())
}

pub fn extended(meta: &Value) -> bool {
    meta["uses"] == 0
        || ["effects", "script_actions"].iter().any(|field| {
            meta[*field].as_array().into_iter().flatten().any(|a| {
                a["type"] == "stat"
                    || a["type"] == "support"
                    || a.get("chance").is_some()
                    || a["type"] == "effect"
                        && (*field == "effects"
                            || !catalog_has("combat_effects", a["key"].as_str().unwrap_or("")))
            })
        })
}

pub fn compile(source: &str) -> Result<Value> {
    static CONDITION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^if\s+(round|self_hp|enemy_hp)\s*(<=|>=|==|~=|<|>)\s*([0-9]{1,6})\s+then$")
            .unwrap()
    });
    static CHANCE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^if\s+chance\s*\(\s*([0-9]{1,3})\s*\)\s+then$").unwrap());
    static CALL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"^(heal|damage|stamina|effect|stat|support)\s*\(\s*("(?:self|enemy)"|'(?:self|enemy)')\s*,\s*([0-9]{1,6}|"[A-Za-z0-9_]+"|'[A-Za-z0-9_]+')(?:\s*,\s*(-?[0-9]{1,6}))?\s*\)\s*;?$"#).unwrap()
    });
    ensure!(source.len() <= 16384, "援助脚本最多 16 KiB");
    let mut actions = Vec::new();
    let mut guard = None;
    let mut group = None;
    let mut blocks = Vec::new();
    for (index, raw) in source.lines().enumerate() {
        let line = raw.split("--").next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let at = format!("援助脚本第 {} 行", index + 1);
        if line == "end" {
            if blocks
                .pop()
                .with_context(|| format!("{at} 多余的 end，请删除"))?
            {
                group = None;
            } else {
                guard = None;
            }
        } else if let Some(c) = CHANCE.captures(line) {
            let percent = c[1].parse::<u32>()?;
            ensure!(
                group.is_none() && percent <= 100,
                "{at} 概率应为 0～100，概率段不能相互嵌套"
            );
            group = Some((index + 1, percent));
            blocks.push(true);
        } else if let Some(c) = CONDITION.captures(line) {
            ensure!(
                guard.is_none(),
                "{at} 不支持嵌套条件，请先用 end 结束上一段"
            );
            let limit = c[3].parse::<u32>()?;
            ensure!(
                &c[1] == "round" || limit <= 100,
                "{at} 血量百分比应为 0～100"
            );
            blocks.push(false);
            guard = Some(json!({"field": &c[1], "op": &c[2], "limit":limit}));
        } else {
            let c = CALL.captures(line).with_context(|| {
                format!("{at} 请按示例逐行填写 if、end、heal、damage、stamina、stat、support 或 effect 调用")
            })?;
            let unquote = |s: &str| s.trim_matches(['\'', '"']).to_owned();
            let kind = &c[1];
            let mut row = json!({"type":kind, "target":unquote(&c[2])});
            if matches!(kind, "effect" | "stat" | "support") {
                let key = unquote(&c[3]);
                ensure!(key.len() < c[3].len(), "{at} 编号或属性名须加引号");
                row[if kind == "stat" { "stat" } else { "key" }] = json!(key);
            } else {
                row["value"] = json!(c[3]
                    .parse::<u32>()
                    .with_context(|| format!("{at} 请填写正整数"))?);
            }
            if kind == "support" {
                ensure!(
                    blocks.is_empty() && c.get(4).is_none(),
                    "{at} 合并援助沿用自身触发条件，请移到条件外并移除单项概率"
                );
            } else if kind == "stat" {
                ensure!(blocks.is_empty(), "{at} 常驻属性在入场时生效，请移到条件外");
                row["value"] = json!(c
                    .get(4)
                    .with_context(|| format!("{at} 请填写属性增减值"))?
                    .as_str()
                    .parse::<i32>()?);
            } else if let Some(n) = c.get(4) {
                ensure!(group.is_none(), "{at} 请只保留概率段或单项概率之一");
                row["chance"] = json!(n.as_str().parse::<i32>()?);
            }
            let mut action = normalize_action(&row).map_err(|e| anyhow::anyhow!("{at} {e}"))?;
            if let Some((id, chance)) = group {
                action["chance"] = json!(chance);
                action["chance_group"] = json!(id);
            }
            if let Some(condition) = &guard {
                action["when"] = condition.clone();
            }
            actions.push(action);
            ensure!(actions.len() <= 16, "{at} 每项援助最多 16 个动作");
        }
    }
    ensure!(blocks.is_empty(), "援助脚本缺少 end，请结束条件段");
    ensure!(!actions.is_empty(), "援助脚本至少需要一个动作");
    Ok(Value::Array(actions))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn support_only_compiles_known_actions() {
        let merged = compile("support('self','C567')").unwrap();
        assert_eq!(merged[0]["type"], "support");
        assert!(compile("support('self','D016')").is_err());
        assert!(compile("support('enemy','C567')").is_err());
        let actions = compile(EXAMPLE).unwrap();
        assert_eq!(actions[0]["when"]["field"], "self_hp");
        assert_eq!(actions[1]["key"], "D101");
        for invalid in [
            "os.exit()",
            "while true do end",
            "heal('self',0)",
            "effect('self','C011_1')",
            "if round > 1 then\nheal('self',2)",
            "damage('enemy',5)\nreturn 2",
        ] {
            assert!(compile(invalid).is_err(), "{invalid}");
        }
    }
}
