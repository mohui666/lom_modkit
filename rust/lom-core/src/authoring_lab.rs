//! Checked, reversible chapter transformations shared by the developer tools.
//! Keep executable flow in the existing v3 node vocabulary. Editor metadata never
//! becomes executable without an explicit restore and a fresh whole-story check.
use crate::analysis::{follows_next, successors};
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

mod flow;
pub use flow::*;
mod symbols;
pub use symbols::*;
mod query;
pub use query::*;
mod library;
pub use library::*;
mod dialogue;
pub use dialogue::*;
#[cfg(test)]
mod tests;

fn rows(story: &Value) -> Result<&[Value]> {
    story["nodes"]
        .as_array()
        .map(Vec::as_slice)
        .context("章节缺少步骤")
}
fn rows_mut(story: &mut Value) -> Result<&mut Vec<Value>> {
    story
        .get_mut("nodes")
        .and_then(Value::as_array_mut)
        .context("章节缺少步骤")
}
fn text<'a>(obj: &'a Value, key: &str) -> &'a str {
    obj[key].as_str().unwrap_or_default()
}
fn id(node: &Value) -> &str {
    text(node, "id")
}
fn ensure_editable(story: &Value) -> Result<()> {
    ensure!(
        story.get("vanilla_patch").is_none()
            && story
                .get("vanilla_import")
                .is_none_or(|v| v["schema"] == 2 && v["external"] != true),
        "请先导入结构化整章，或选择普通章节。外部脚本不能自动改线。"
    );
    ensure!(
        story.get("_editor").is_none_or(Value::is_object),
        "请先检查章节编辑信息。"
    );
    Ok(())
}
fn check_range(story: &Value, first: usize, last: usize) -> Result<&[Value]> {
    ensure_editable(story)?;
    let items = rows(story)?;
    ensure!(
        first <= last && last < items.len(),
        "选中范围已失效，请重新选择。"
    );
    ensure!(
        items[first..=last].iter().all(|n| !is_disabled(n)),
        "请先恢复选区中的禁用步骤。"
    );
    Ok(items)
}

/// Active and disabled steps use the same node ID for bookmarks, navigation,
/// feedback and direct F5 entry. In particular this never relies on reachability.
pub fn is_disabled(n: &Value) -> bool {
    (n["type"] == "wait" || (n["type"] == "end" && n["_editor"]["suspended"]["terminal"] == true))
        && n["_editor"]["suspended"]["original"].is_object()
}
pub fn disabled_ranges(story: &Value) -> Vec<(String, String)> {
    let mut out = Vec::<(String, String)>::new();
    let mut prev: Option<&str> = None;
    for n in story["nodes"].as_array().into_iter().flatten() {
        if !is_disabled(n) {
            prev = None;
            continue;
        }
        let batch = text(&n["_editor"]["suspended"], "batch");
        if prev == Some(batch) {
            if let Some(acc) = out.last_mut() {
                acc.1 = id(n).to_owned();
            }
        } else {
            out.push((id(n).to_owned(), id(n).to_owned()));
        }
        prev = Some(batch);
    }
    out
}
