//! Non-interactive counterparts of the project and route tools.
use crate::{devtools, project::Project};
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::path::Path;

fn arg<'a>(r: &'a Value, k: &str) -> Result<&'a str> {
    r[k].as_str()
        .filter(|s| !s.trim().is_empty())
        .with_context(|| format!("需要 {k}"))
}
pub fn execute(r: &Value, base: &Path) -> Result<Value> {
    let action = arg(r, "action")?;
    let write = r.get("output").is_some();
    let allowed: &[&str] = match action {
        "revision" | "checks" => &[],
        "diff" => &["other"],
        "merge" => &[
            "base",
            "other",
            "resolve",
            "expected_revision",
            "candidate_revision",
            "output",
        ],
        "patch" => &["edits", "expected_revision", "output"],
        "reproduce" => &["script", "node", "route", "output", "expected_revision"],
        _ => bail!("未知 dev-project 操作 {action}"),
    };
    for name in r.as_object().context("请求需要对象")?.keys() {
        ensure!(
            matches!(name.as_str(), "action" | "project") || allowed.contains(&name.as_str()),
            "{action} 不支持字段 {name}"
        );
    }
    let project =
        |key| -> Result<Project> { Project::open_read_only_for_editing(&base.join(arg(r, key)?)) };
    let p = project("project")?;
    let digest = devtools::revision(&p)?;
    if r.get("expected_revision").is_some() || write {
        ensure!(
            arg(r, "expected_revision")? == digest,
            "工程已变化，请重新查询 revision 并检查差异"
        );
    }
    let mut result = json!({"ok":true,"revision":digest,"action":action,"written":false});
    let mut candidate = None;
    match action {
        "revision" => {}
        "checks" => result["plan"] = serde_json::to_value(devtools::plan(&p))?,
        "diff" => {
            result["comparison"] = serde_json::to_value(devtools::compare(&p, &project("other")?)?)?
        }
        "patch" => {
            let edits: Vec<devtools::Edit> = serde_json::from_value(r["edits"].clone())?;
            let next = devtools::apply_edits(&p, &edits)?;
            result["comparison"] = json!({
                "changes": devtools::story_changes(&p, &next)?,
                "risks": devtools::save_risks(&p, &next)?,
                "conflicts": []
            });
            candidate = Some(next);
        }
        "merge" => {
            let choices = r
                .get("resolve")
                .cloned()
                .map(serde_json::from_value)
                .transpose()?
                .unwrap_or_default();
            let mut comparison =
                devtools::merge(&project("base")?, &p, &project("other")?, &choices)?;
            candidate = comparison.candidate.take();
            result["comparison"] = serde_json::to_value(comparison)?;
        }
        "reproduce" => {
            let observed: Vec<String> = r
                .get("route")
                .cloned()
                .map(serde_json::from_value)
                .transpose()?
                .unwrap_or_default();
            let repro = devtools::reproduce(&p, arg(r, "script")?, arg(r, "node")?, &observed)?;
            result["reproduction"] = serde_json::to_value(&repro)?;
            candidate = Some(repro.project);
        }
        _ => bail!("未知的工程操作"),
    }
    if let Some(next) = candidate.as_ref() {
        devtools::check_project(next)?;
        result["candidate_revision"] = json!(devtools::revision(next)?);
    }
    if write {
        let mut next = candidate.context("存在未解决的合并冲突。移除 output，查看冲突列表。")?;
        if action == "merge" {
            ensure!(
                arg(r, "candidate_revision")? == result["candidate_revision"],
                "合并结果与预览不同。请移除 output，重新确认冲突和 candidate_revision"
            );
        }
        let destination = base.join(arg(r, "output")?);
        ensure!(
            devtools::revision(&project("project")?)? == digest,
            "读取后工程已被修改，请重新预览"
        );
        devtools::save_new(&mut next, &destination)?;
        result["written"] = json!(true);
        result["output"] = json!(destination);
        result["output_revision"] = json!(devtools::revision(&next)?);
    }
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn developer_cli_preview_then_write_rejects_stale_and_existing_targets() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut p = Project::new();
        p.save_to(&dir.join("first")).unwrap();
        let r = execute(&json!({"project":"first","action":"revision"}), dir).unwrap();
        let mut q = json!({"action":"patch","project":"first","expected_revision":r["revision"],
            "edits":[{"story":"main","node":"say1","path":"/text","value":"同一工程"}]});
        let preview = execute(&q, dir).unwrap();
        assert_eq!(preview["written"], false);
        q["output"] = json!("second");
        let written = execute(&q, dir).unwrap();
        assert_eq!(written["written"], true);
        assert_eq!(written["output_revision"], preview["candidate_revision"]);
        assert!(execute(&q, dir).is_err());
        q["expected_revision"] = json!("outdated");
        q["output"] = json!("third");
        assert!(execute(&q, dir).is_err());
        assert!(!dir.join("third").exists());
        assert_eq!(
            devtools::revision(&Project::open(&dir.join("first")).unwrap()).unwrap(),
            r["revision"]
        );
    }
}
