//! Ordered terms of address. Both the preview and generated Lua use a single
//! ordered list. The selected word is evaluated inside the dialogue node.
use crate::codegen::lua_str;
use anyhow::{ensure, Context, Result};
use serde_json::Value;
pub const TOKEN: &str = "【当前称呼】";
pub const MAX_RULES: usize = 24;

fn word(s: &Value) -> bool {
    s.as_str().is_some_and(|v| {
        !v.trim().is_empty()
            && v.chars().count() <= 80
            && !v.chars().any(char::is_control)
            && !v.contains(['{', '}', '<', '>'])
    })
}
fn keys(v: &Value, allowed: &[&str]) -> bool {
    v.as_object()
        .is_some_and(|o| o.keys().all(|k| allowed.contains(&k.as_str())))
}
pub(crate) fn validate(node: &Value, catalog: &Value) -> Result<()> {
    let Some(group) = node.get("address") else {
        return Ok(());
    };
    ensure!(
        node["text"].as_str().unwrap_or_default().contains(TOKEN),
        "请在台词中插入「当前称呼」或移除本句的称呼规则"
    );
    ensure!(
        keys(group, &["name", "character", "fallback", "rules"]),
        "称呼组含未识别字段，请检查规则"
    );
    ensure!(
        word(&group["name"]) && word(&group["fallback"]),
        "请填写称呼组名和默认称呼，各限 80 个字且不含控制符或标签"
    );
    let rows = group["rules"].as_array().context("称呼规则必须是列表")?;
    ensure!(
        (1..=MAX_RULES).contains(&rows.len()),
        "请添加 1 至 {MAX_RULES} 条称呼规则"
    );
    let actor = group["character"].as_str().unwrap_or("");
    if !actor.is_empty() || rows.iter().any(|r| r.get("min").is_some()) {
        if actor.starts_with("user:") {
            crate::validate::user_ref(&group["character"], "称呼人物")?;
        } else {
            let valid = if let Some(id) = actor.strip_prefix(crate::content::STORY_AFFINITY_PREFIX)
            {
                catalog["characters"]
                    .as_array()
                    .is_some_and(|v| v.iter().any(|r| r["id"] == id))
            } else {
                catalog["affinity_characters"]
                    .as_array()
                    .is_some_and(|v| v.iter().any(|r| r == actor || r["id"] == actor))
            };
            ensure!(valid, "找不到称呼所用的好感人物 {actor}，请重新选择");
        }
    }
    for (i, r) in rows.iter().enumerate() {
        let idx = i + 1;
        ensure!(
            keys(r, &["text", "min", "choice", "key", "value"]) && word(&r["text"]),
            "第 {idx} 条称呼的内容不合法，请使用 1 至 80 个字的纯文本"
        );
        ensure!(
            ["min", "choice", "key"].iter().any(|k| r.get(k).is_some()),
            "第 {idx} 条称呼至少要设置一个条件，通用称呼请填在默认值"
        );
        if let Some(min) = r.get("min") {
            ensure!(
                min.as_i64().is_some_and(|n| (0..=100).contains(&n)),
                "第 {idx} 条称呼的好感须为 0 至 100 的整数"
            );
        }
        if let Some(id) = r.get("choice") {
            ensure!(
                id.as_str()
                    .is_some_and(|s| s.starts_with("echo_") && crate::validate::valid_script_id(s)),
                "第 {idx} 条称呼未选择有效的伏笔"
            );
        }
        if r.get("key").is_some() || r.get("value").is_some() {
            ensure!(
                r["key"]
                    .as_str()
                    .is_some_and(crate::validate::valid_script_id)
                    && r["value"]
                        .as_i64()
                        .is_some_and(|n| i32::try_from(n).is_ok()),
                "第 {idx} 条称呼需要存档变量名与整数门槛"
            );
        }
    }
    Ok(())
}
pub fn render(node: &Value, affinity: i64, read: impl Fn(&str) -> i64) -> String {
    let raw = node["text"].as_str().unwrap_or_default();
    let Some(g) = node.get("address") else {
        return raw.to_owned();
    };
    let chosen = g["rules"].as_array().into_iter().flatten().find(|r| {
        r["min"].as_i64().is_none_or(|n| affinity >= n)
            && r["choice"].as_str().is_none_or(|k| read(k) >= 1)
            && r["key"]
                .as_str()
                .is_none_or(|k| read(k) >= r["value"].as_i64().unwrap_or(1))
    });
    let word = chosen
        .and_then(|r| r["text"].as_str())
        .or_else(|| g["fallback"].as_str())
        .unwrap_or_default();
    raw.replace(TOKEN, word)
}
pub(crate) fn expression(group: &Value) -> String {
    let mut words = vec![];
    for r in group["rules"].as_array().into_iter().flatten() {
        let mut conditions = vec![];
        if let Some(n) = r["min"].as_i64() {
            let cid = lua_str(group["character"].as_str().unwrap_or_default());
            conditions.push(format!("mod_affinity_value({cid}) >= {n}"));
        }
        if let Some(id) = r["choice"].as_str() {
            conditions.push(format!("mod_persistent_get({}) >= 1", lua_str(id)));
        }
        if let Some(k) = r["key"].as_str() {
            let limit = r["value"].as_i64().unwrap_or(1);
            conditions.push(format!("mod_persistent_get({}) >= {limit}", lua_str(k)));
        }
        let word = lua_str(r["text"].as_str().unwrap_or_default());
        if !conditions.is_empty() {
            words.push(format!("({} and {word})", conditions.join(" and ")));
        }
    }
    words.push(lua_str(group["fallback"].as_str().unwrap_or_default()));
    words.join(" or ")
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Project;
    use serde_json::json;
    #[test]
    fn priority_is_identical_after_reorder_export_and_reopen() {
        let mut p = Project::new();
        let line = &mut p.stories.get_mut("main").unwrap()["nodes"][0];
        line["text"] = json!("【当前称呼】，等等我！");
        line["address"] = json!({"name":"小师妹称呼赵活","character":"sister1","fallback":"师兄","rules":[
            {"text":"阿活","key":"after_rain","value":1},{"text":"赵师兄","min":60}]});
        assert_eq!(render(line, 59, |_| 0), "师兄，等等我！");
        assert_eq!(render(line, 60, |_| 0), "赵师兄，等等我！");
        assert_eq!(render(line, 60, |_| 1), "阿活，等等我！");
        line["address"]["rules"].as_array_mut().unwrap().swap(0, 1);
        let dir = tempfile::tempdir().unwrap();
        let file = p.export(&dir.path().join("address.lommod")).unwrap();
        let p = Project::open(&file).unwrap();
        let story = &p.stories["main"];
        assert_eq!(render(&story["nodes"][0], 60, |_| 1), "赵师兄，等等我！");
        let lua = crate::codegen::compile_story(story, None, None, None).unwrap();
        assert!(lua.contains("mod_dialogue_address(luamanager.GetStoryText("));
        assert!(
            lua.find("mod_affinity_value(\"sister1\") >= 60").unwrap()
                < lua.find("mod_persistent_get(\"after_rain\") >= 1").unwrap()
        );
    }
}
