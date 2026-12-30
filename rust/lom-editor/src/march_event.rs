//! Split a march at an occurrence, including stops filled by automatic routing.
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};

pub fn insert(
    story: &mut Value,
    index: usize,
    stop: usize,
    mut dice: Value,
    resume_id: String,
    end_id: String,
) -> Result<()> {
    lom_core::vanilla_import::check_inserted_gameplay(story, "dice")?;
    let nodes = story["nodes"].as_array_mut().context("章节缺少步骤")?;
    let mut first = nodes.get(index).context("行军步骤不存在")?.clone();
    ensure!(
        first["type"] == "cg" && first["kind"] == "march",
        "请选择行军步骤"
    );
    let path = lom_core::validate::resolved_march_path(&first)?;
    ensure!(stop > 0 && stop < path.len(), "请选择到达点");
    let point = path[stop].to_owned();
    let at_end = stop + 1 == path.len();
    // Keep only authored waypoints. Generated road points stay automatic on both halves.
    let mut before = vec![];
    let mut after = vec![];
    let mut cursor = 0;
    for via in first["waypoints"].as_array().into_iter().flatten() {
        cursor += 1 + path[cursor + 1..]
            .iter()
            .position(|p| via == *p)
            .context("路线缺少途经点")?;
        if cursor < stop {
            before.push(via.clone());
        }
        if cursor > stop {
            after.push(via.clone());
        }
    }
    let mut tail = Vec::new();
    let target = if at_end {
        first["goto"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| nodes.get(index + 1)?.get("id")?.as_str())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                tail.push(json!({"id":end_id,"type":"end"}));
                end_id
            })
    } else {
        let mut resume = json!({"id":resume_id,"type":"cg","kind":"march","action":"show",
            "key":point,"key2":first["key2"]});
        for field in ["auto_route", "goto", "wait_after"] {
            if let Some(value) = first.get(field) {
                resume[field] = value.clone();
            }
        }
        let fields = first.as_object_mut().unwrap();
        fields.remove("wait_after");
        fields.remove("waypoints");
        if !before.is_empty() {
            first["waypoints"] = json!(before);
        }
        if !after.is_empty() {
            resume["waypoints"] = json!(after);
        }
        first["key2"] = json!(point);
        tail.push(resume);
        resume_id
    };
    let bands = dice["bands"].as_array_mut().context("请使用分段骰子检定")?;
    for band in bands {
        band["goto"] = json!(target);
    }
    first["goto"] = dice["id"].clone();
    nodes[index] = first;
    nodes.splice(index + 1..index + 1, std::iter::once(dice).chain(tail));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn march_dice_splits_at_generated_stop_and_keeps_branch_and_wait() {
        let mut story = json!({"id":"main","start":"go","nodes":[
            {"id":"go","type":"cg","kind":"march","action":"show","key":"Home","key2":"K2",
             "auto_route":true,"waypoints":["D1","Home","K1"],"goto":"done","wait_after":2},
            {"id":"skip","type":"end"},{"id":"done","type":"end"}]});
        let dice = json!({"type":"dice","id":"roll","max":99,"header":"行军",
            "bands":[{"text":"失败","upper":49},{"text":"成功"}]});
        insert(
            &mut story,
            0,
            4,
            dice.clone(),
            "resume".into(),
            "end".into(),
        )
        .unwrap();
        let n = &story["nodes"];
        assert_eq!(n[0]["key2"], "J3");
        assert_eq!(n[0]["waypoints"], json!(["D1", "Home"]));
        assert!(n[0]["wait_after"].is_null());
        assert_eq!(n[1]["bands"][1]["goto"], "resume");
        assert_eq!(n[2]["waypoints"], json!(["K1"]));
        assert_eq!(n[2]["goto"], "done");
        assert_eq!(n[2]["wait_after"], 2);
        let mut second = dice;
        second["id"] = json!("second");
        insert(&mut story, 2, 2, second, "unused".into(), "end".into()).unwrap();
        assert_eq!(story["nodes"][3]["bands"][0]["goto"], "done");
        lom_core::validate::validate_story(&story).unwrap();
    }
}
