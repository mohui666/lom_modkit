//! Compile the deliberately small, line-oriented Lua subset for duel support.
//! No Lua interpreter, globals or external files are involved.
use anyhow::{ensure, Context, Result};
use regex::Regex;
use serde_json::{json, Value};
use std::sync::LazyLock;

pub const EXAMPLE: &str = "if self_hp <= 50 then\n    heal(\"self\", 30)\nend\nif round >= 2 then\n    effect(\"enemy\", \"D101\")\nend";

pub fn compile(source: &str) -> Result<Value> {
    static CONDITION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^if\s+(round|self_hp|enemy_hp)\s*(<=|>=|==|~=|<|>)\s*([0-9]{1,6})\s+then$")
            .unwrap()
    });
    static CALL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"^(heal|damage|stamina|effect)\s*\(\s*("(?:self|enemy)"|'(?:self|enemy)')\s*,\s*([0-9]{1,6}|"[A-Za-z0-9_]+"|'[A-Za-z0-9_]+')\s*\)\s*;?$"#).unwrap()
    });
    ensure!(source.len() <= 16384, "援助脚本最多 16 KiB");
    let mut actions = Vec::new();
    let mut guard = None;
    for (index, raw) in source.lines().enumerate() {
        let line = raw.split("--").next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let at = format!("援助脚本第 {} 行", index + 1);
        if line == "end" {
            ensure!(guard.take().is_some(), "{at} 多余的 end，请删除");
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
            guard = Some(json!({"field": &c[1], "op": &c[2], "limit":limit}));
        } else {
            let c = CALL.captures(line).with_context(|| {
                format!("{at} 请按示例逐行填写 if、end、heal、damage、stamina 或 effect 调用")
            })?;
            let unquote = |s: &str| s.trim_matches(['\'', '"']).to_owned();
            let mut action = json!({"type":&c[1], "target":unquote(&c[2])});
            if &c[1] == "effect" {
                let key = unquote(&c[3]);
                ensure!(
                    key.len() < c[3].len()
                        && crate::validate::editor_data()["combat_effects"]
                            .as_array()
                            .is_some_and(|items| items.iter().any(|item| item["id"] == key)),
                    "{at} 请填写带引号的原版决斗效果 ID，例如 \"D101\""
                );
                action["key"] = json!(key);
            } else {
                let n = c[3]
                    .parse::<u32>()
                    .with_context(|| format!("{at} 数值应为 1～999999 的整数"))?;
                ensure!(n > 0, "{at} 数值应为 1～999999 的整数");
                action["value"] = json!(n);
            }
            if let Some(condition) = &guard {
                action["when"] = condition.clone();
            }
            actions.push(action);
            ensure!(actions.len() <= 16, "{at} 每项援助最多 16 个动作");
        }
    }
    ensure!(guard.is_none(), "援助脚本缺少 end，请结束条件段");
    ensure!(!actions.is_empty(), "援助脚本至少需要一个动作");
    Ok(Value::Array(actions))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn support_only_compiles_known_actions() {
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
