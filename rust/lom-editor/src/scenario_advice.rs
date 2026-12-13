//! Human-readable condition groups. Preview values are distinct from actual Host observations.
use crate::{
    forms::Catalog,
    i18n::{key, tr},
    scenario_quick::Names,
};
use eframe::egui;
use serde_json::{json, Value};

fn symbol(op: &str) -> Option<&'static str> {
    Some(match op {
        "ge" => "≥",
        "gt" => ">",
        "eq" => "=",
        "ne" => "≠",
        "le" => "≤",
        "lt" => "<",
        _ => return None,
    })
}
fn actual<'a>(c: &Value, d: &'a Value) -> Option<&'a Value> {
    if c["source"] == "time" {
        return d.get(c["key"].as_str()?);
    }
    d["values"]
        .as_array()?
        .iter()
        .find(|v| v["source"] == c["source"] && v["key"] == c["key"])?
        .get("value")
}
pub(crate) fn evaluate(c: &Value, d: &Value) -> Option<bool> {
    if let Some(child) = c.get("not") {
        return Some(!evaluate(child, d)?);
    }
    for (name, all) in [("all", true), ("any", false)] {
        if let Some(items) = c[name].as_array() {
            let mut result = Some(all);
            for item in items {
                match evaluate(item, d) {
                    Some(p) if p != all => return Some(!all),
                    None => result = None,
                    _ => {}
                }
            }
            return result;
        }
    }
    let a = actual(c, d)?;
    let v = &c["value"];
    Some(match c["op"].as_str()? {
        "eq" => a == v,
        "ne" => a != v,
        "lt" => a.as_i64()? < v.as_i64()?,
        "le" => a.as_i64()? <= v.as_i64()?,
        "gt" => a.as_i64()? > v.as_i64()?,
        "ge" => a.as_i64()? >= v.as_i64()?,
        _ => return None,
    })
}
fn propose(c: &Value, d: &mut Value, config: &Value, want: bool) -> Option<()> {
    if evaluate(c, d) == Some(want) {
        return Some(());
    }
    if let Some(child) = c.get("not") {
        return propose(child, d, config, !want);
    }
    for (name, all) in [("all", true), ("any", false)] {
        if let Some(children) = c[name].as_array() {
            if want == all {
                for child in children {
                    propose(child, d, config, want)?;
                }
                return (evaluate(c, d) == Some(want)).then_some(());
            }
            for child in children {
                let mut trial = d.clone();
                if propose(child, &mut trial, config, want).is_some()
                    && evaluate(c, &trial) == Some(want)
                {
                    *d = trial;
                    return Some(());
                }
            }
            return None;
        }
    }
    let source = c["source"].as_str()?;
    let id = c["key"].as_str()?;
    let choices = match source {
        "task" => config["tasks"].as_array()?.iter().find(|t| t["id"] == id)?["states"]
            .as_array()?
            .clone(),
        "time" => match id {
            "year" => (1..=9).map(Value::from).collect(),
            "month" => (1..=12).map(Value::from).collect(),
            "stage" => (1..=3).map(Value::from).collect(),
            _ => return None,
        },
        "flag" => vec![json!(0), json!(1)],
        "affinity" | "stat" | "game_flag" | "variable" => {
            let n = c["value"].as_i64()?;
            let bounds = if source == "affinity" {
                0..=100
            } else {
                i32::MIN as i64..=i32::MAX as i64
            };
            [n, n.saturating_sub(1), n.saturating_add(1)]
                .into_iter()
                .filter(|x| bounds.contains(x))
                .map(Value::from)
                .collect()
        }
        _ => return None,
    };
    for v in choices {
        if source == "time" {
            d[id] = v;
        } else {
            d["values"]
                .as_array_mut()?
                .iter_mut()
                .find(|r| r["key"] == id && r["source"] == source)?["value"] = v;
        }
        if evaluate(c, d) == Some(want) {
            return Some(());
        }
    }
    None
}
pub(crate) fn suggestion(c: &Value, d: &Value, config: &Value) -> Option<Value> {
    let mut trial = d.clone();
    propose(c, &mut trial, config, true)?;
    (evaluate(c, &trial) == Some(true)).then_some(trial)
}
fn printable(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => key("schedule.unknown"),
        Value::Bool(b) => {
            if *b {
                "✓".into()
            } else {
                "×".into()
            }
        }
        _ => v.to_string(),
    }
}
fn label(c: &Value, names: &Names, catalog: &Catalog) -> Option<String> {
    let source = c["source"].as_str()?;
    let id = c["key"].as_str()?;
    let label = match source {
        "time" => tr(match id {
            "year" => "年",
            "month" => "月",
            "stage" => "旬",
            "action" => "剩余行动次数",
            _ => return None,
        }),
        "task" => names.task(id),
        "affinity" | "stat" | "game_flag" => {
            let kind = if source == "affinity" {
                "affinity_character"
            } else {
                source
            };
            let display = catalog
                .options(kind, &Value::Null, &[], &[])
                .into_iter()
                .find(|(k, _)| k == id)
                .map(|(_, s)| s)
                .unwrap_or_else(|| id.to_owned());
            if source == "affinity" {
                format!("{display} {}", tr("人物好感"))
            } else {
                display
            }
        }
        "flag" => format!("{} {id}", tr("剧情记录")),
        "variable" => format!("{} {id}", tr("事件变量")),
        _ => return None,
    };
    let wanted = if source == "task" {
        crate::scenario_quick::state_name(c["value"].as_str()?)
    } else {
        printable(&c["value"])
    };
    Some(format!("{label} {} {wanted}", symbol(c["op"].as_str()?)?))
}
pub(crate) fn describe(c: &Value, names: &Names, catalog: &Catalog) -> String {
    for kind in ["all", "any"] {
        if let Some(items) = c[kind].as_array() {
            let body = items
                .iter()
                .map(|v| describe(v, names, catalog))
                .collect::<Vec<_>>()
                .join("、");
            return format!("{}（{body}）", key(&format!("schedule.{kind}")));
        }
    }
    if let Some(v) = c.get("not") {
        return format!("{}（{}）", key("schedule.not"), describe(v, names, catalog));
    }
    label(c, names, catalog).unwrap_or_else(|| format!("{} {c}", key("schedule.review")))
}

pub(crate) fn summary(
    ui: &mut egui::Ui,
    c: &Value,
    names: &Names,
    catalog: &Catalog,
) -> Option<Vec<usize>> {
    fn group(
        ui: &mut egui::Ui,
        c: &Value,
        names: &Names,
        catalog: &Catalog,
        path: &mut Vec<usize>,
        clicked: &mut Option<Vec<usize>>,
    ) {
        let prefix = if c["all"].is_array() {
            Some(("all", "schedule.all"))
        } else if c["any"].is_array() {
            Some(("any", "schedule.any"))
        } else if c.get("not").is_some() {
            Some(("not", "schedule.not"))
        } else {
            None
        };
        if let Some((field, title)) = prefix {
            if ui.link(format!("{}（", key(title))).clicked() {
                *clicked = Some(path.clone());
            }
            let children = c[field]
                .as_array()
                .map(|a| a.as_slice())
                .unwrap_or_else(|| std::slice::from_ref(&c[field]));
            if children.is_empty() {
                ui.label(if field == "all" { "✓" } else { "×" });
            }
            for (i, child) in children.iter().enumerate() {
                if i > 0 {
                    ui.label("、");
                }
                path.push(i);
                group(ui, child, names, catalog, path, clicked);
                path.pop();
            }
            ui.label("）");
        } else {
            let l = label(c, names, catalog)
                .unwrap_or_else(|| format!("{} {c}", key("schedule.review")));
            if ui.link(l).clicked() {
                *clicked = Some(path.clone());
            }
        }
    }
    let mut clicked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 2.;
        group(ui, c, names, catalog, &mut vec![], &mut clicked);
    });
    clicked
}

pub(crate) fn checks(ui: &mut egui::Ui, checks: &Value) {
    let Some(rows) = checks.as_array().filter(|a| !a.is_empty()) else {
        ui.small(key("schedule.unknown"));
        return;
    };
    for row in rows {
        let src = row["source"].as_str().unwrap_or("");
        let label = match src {
            "time" => tr("时间"),
            "stat" => tr("角色数值"),
            "affinity" => tr("人物好感"),
            "flag" => tr("剧情记录"),
            "game_flag" => tr("原版数值旗标"),
            "task" => tr("任务状态"),
            "variable" => tr("事件变量"),
            "chance" => key("common.scenario.chance"),
            "priority" => tr("优先级"),
            "enabled" => tr("启用"),
            _ => key(&format!("schedule.{src}")),
        };
        let badge = match row["pass"].as_bool() {
            Some(true) => "✓",
            Some(false) => "×",
            None => "·",
        };
        let field = row["key"].as_str().unwrap_or("");
        let op = symbol(row["op"].as_str().unwrap_or("")).unwrap_or("=");
        let actual = if src == "chance" && row["actual"].is_null() {
            key("schedule.fixed")
        } else {
            printable(&row["actual"])
        };
        let outcome = if src == "period" {
            if row["pass"] == true {
                key("schedule.unused")
            } else {
                format!("{}  {actual}", key("schedule.used"))
            }
        } else {
            format!(
                "{} {op} {}  ·  {} {actual}",
                key("schedule.wanted"),
                printable(&row["value"]),
                key("schedule.current")
            )
        };
        ui.label(format!("{badge}  {label} {field}  {outcome}"));
    }
    ui.small(key("schedule.short"));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_dates_affinity_and_umbrella_are_grouped() {
        let c = json!({"all":[{"source":"time","key":"month","op":"ge","value":7},{"any":[
            {"source":"affinity","key":"Sister","op":"ge","value":60},
            {"not":{"source":"flag","key":"gave","op":"eq","value":1}}]}]});
        let mut d = json!({"month":6,"stage":3,"values":[{"source":"affinity","key":"Sister","value":59},{"source":"flag","key":"gave","value":1}]});
        assert_eq!(evaluate(&c, &d), Some(false));
        let trial = suggestion(&c, &d, &Value::Null).unwrap();
        assert_eq!(evaluate(&c, &trial), Some(true));
        assert_eq!(d["month"], 6);
        d["month"] = json!(7);
        d["stage"] = json!(1);
        assert_eq!(evaluate(&c, &d), Some(false));
        d["values"][0]["value"] = json!(60);
        assert_eq!(evaluate(&c, &d), Some(true));
        d["values"][0]["value"] = json!(59);
        d["values"][1]["value"] = json!(0);
        assert_eq!(evaluate(&c, &d), Some(true));
        assert_eq!(evaluate(&json!({"not":{"source":"unknown"}}), &d), None);
    }
}
