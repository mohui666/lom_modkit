//! Keep author-provided names and values separate from translated instructions.
use super::*;
use crate::i18n::{key, message, tr};
use serde_json::Value;
use std::sync::OnceLock;

pub fn project_save_failed(raw: &str) -> bool {
    raw.starts_with("保存失败；修改仍保留在编辑器中。\n")
        || raw.starts_with(
            message(
                "editor.autosave.failed",
                &[("path", String::new()), ("error", String::new())],
            )
            .trim_end(),
        )
}

fn json_position(raw: &str) -> Option<(&str, &str)> {
    let (_, tail) = raw.rsplit_once(" at line ")?;
    let (line, column) = tail.split_once(" column ")?;
    let column = column.trim_end();
    (line.parse::<usize>().is_ok() && column.parse::<usize>().is_ok()).then_some((line, column))
}

pub(super) fn json_hint(raw: &str) -> Option<String> {
    json_position(raw)?;
    Some(key(if raw.contains("EOF while parsing") {
        "editor.error.json_truncated"
    } else if raw.contains("trailing comma at line ") {
        "editor.error.json_comma"
    } else if raw.contains("invalid type:") || raw.contains("missing field ") {
        "common.error.unreadable"
    } else {
        "editor.error.json_syntax"
    }))
}

pub(super) fn field_hint(raw: &str, label: &str) -> Option<String> {
    if raw.contains("(wait): 字段 \"seconds\" 必须是") {
        return Some(message("editor.error.seconds", &[("field", label.into())]));
    }
    if raw.ends_with("必须是正数（秒）") {
        return Some(message(
            "editor.error.duration_positive",
            &[("field", label.into())],
        ));
    }
    static RANGE: OnceLock<regex::Regex> = OnceLock::new();
    let bounds = RANGE
        .get_or_init(|| regex::Regex::new(r"必须是 (-?\d+)~(-?\d+) 的整数$").unwrap())
        .captures(raw)?;
    Some(message(
        "editor.error.int_range",
        &[
            ("field", label.into()),
            ("min", bounds[1].into()),
            ("max", bounds[2].into()),
        ],
    ))
}

fn relevant_file(raw: &str) -> Option<String> {
    if let Some((_, name)) = raw
        .split_once("未删除：")
        .or_else(|| raw.split_once("未覆盖或删除："))
    {
        return Some(name.split("。请").next()?.trim().to_owned());
    }
    // Only show the last path component (and story folder), never the author's home directory.
    static FILE: OnceLock<regex::Regex> = OnceLock::new();
    let file = FILE.get_or_init(|| regex::Regex::new(r#"(?i)(?:^|[\\/\s：:])((?:story[\\/])?[^\\/:："\r\n]+?\.(?:json|lommod|lua|png|jpg|jpeg|ogg|wav))(?:$|[:：\s。])"#).unwrap());
    let name = file.captures(raw)?.get(1)?.as_str().replace('\\', "/");
    (name != "story.json" || !raw.contains("节点 \"")).then_some(name)
}

fn short(value: &str) -> String {
    let mut chars = value.chars();
    let mut s: String = chars.by_ref().take(72).collect();
    if chars.next().is_some() {
        s.push('…');
    }
    s.replace(['\n', '\r', '\t'], " ")
}

fn target_label(node: &Value, target: &str, raw: &str) -> Option<String> {
    if node["goto"] == target {
        return Some(field_label(raw, "goto"));
    }
    for (list, label) in [
        ("options", "editor.error.choice"),
        ("cases", "editor.error.branch"),
        ("bands", "editor.error.band"),
    ] {
        for (index, item) in node[list].as_array().into_iter().flatten().enumerate() {
            for field in ["goto", "goto_大成功", "goto_成功", "goto_失败"] {
                if item[field] != target {
                    continue;
                }
                let mut location = message(label, &[("index", (index + 1).to_string())]);
                if let Some(text) = item["text"].as_str().filter(|s| !s.is_empty()) {
                    location.push_str(&format!("「{}」", short(text)));
                }
                if let Some(result) = field.strip_prefix("goto_") {
                    location.push_str(&format!(" · {}", tr(result)));
                }
                return Some(location);
            }
        }
    }
    ["win", "lose", "draw", "success", "failure", "resume_node"]
        .into_iter()
        .find(|field| node[*field] == target)
        .map(|field| field_label(raw, field))
}

pub(super) fn context(raw: &str, node: Option<&Value>) -> String {
    let mut parts = vec![];
    if let Some((_, tail)) = raw.split_once("指向不存在的节点 \"") {
        if let Some((target, _)) = tail.split_once('"') {
            if let Some(location) = node.and_then(|n| target_label(n, target, raw)) {
                parts.push(location);
            }
            parts.push(message("editor.error.target", &[("target", short(target))]));
        }
    } else if let Some(field) = crate::error_location::field(raw) {
        if raw.contains("未知字段 \"") {
            parts.push(message(
                "editor.error.field_name",
                &[("field", short(&field))],
            ));
        } else if let Some(value) = node.and_then(|n| n.get(&field)) {
            if value.is_number()
                || value.is_boolean()
                || value.is_string() && value != "" && field != "text"
            {
                let display = if let Some(s) = value.as_str() {
                    format!("「{}」", short(s))
                } else {
                    value.to_string()
                };
                parts.push(message("editor.error.current_value", &[("value", display)]));
            }
        }
    }
    if !raw.contains("节点 \"")
        && (raw.contains("保存")
            || raw.contains("打开")
            || raw.contains("在编辑器外修改")
            || raw.contains("无法读取")
            || json_position(raw).is_some())
    {
        if let Some(file) = relevant_file(raw) {
            parts.push(message("editor.error.file", &[("file", short(&file))]));
        }
    }
    if let Some((line, column)) = json_position(raw) {
        parts.push(message(
            "editor.error.json_location",
            &[("line", line.into()), ("column", column.into())],
        ));
    }
    parts.join(" · ")
}

pub fn show_problem(ui: &mut egui::Ui, raw: &str, node: Option<&Value>) {
    let summary = if raw.contains("指向不存在的节点 \"")
        && node.is_some_and(|n| matches!(n["type"].as_str(), Some("choice" | "dice" | "branch")))
    {
        key("editor.error.redirect")
    } else {
        text(raw)
    };
    let extra = context(raw, node);
    if !extra.is_empty() {
        ui.add(
            egui::Label::new(egui::RichText::new(extra).strong())
                .wrap()
                .selectable(true),
        );
    }
    ui.add(egui::Label::new(&summary).wrap().selectable(true));
    if summary != raw {
        egui::CollapsingHeader::new(key("editor.error.details"))
            .id_salt((ui.next_auto_id(), raw))
            .show(ui, |ui| {
                ui.add(egui::Label::new(raw).wrap().selectable(true));
            });
    }
}

pub fn show_for_destination(
    ui: &mut egui::Ui,
    raw: &str,
    project: &lom_core::project::Project,
    destination: &crate::error_location::Destination,
) {
    let node = if let crate::error_location::Destination::Story(id, Some(step)) = destination {
        project.stories.get(id).and_then(|story| {
            ui.strong(crate::error_location::story_label(story, id, step));
            story["nodes"]
                .as_array()?
                .iter()
                .find(|node| node["id"] == *step)
        })
    } else {
        None
    };
    show_problem(ui, raw, node);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn error_context_handles_real_parse_failures_without_exposing_parent_paths() {
        for (file, body, hint) in [
            ("story/main.json", "{\n  \"a\": 1,\n}", "多了逗号"),
            ("manifest.json", "{\n  \"a\": 1", "中断"),
            ("story/main.json", "{\n  \"a\": ?\n}", "引号"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let project = dir.path().join("private-name");
            std::fs::create_dir_all(project.join("story")).unwrap();
            std::fs::write(project.join(file), body).unwrap();
            let err = lom_core::project::Project::open(&project).unwrap_err();
            let raw = format!("打开失败\n{}\n{err:#}", project.display());
            let parse = serde_json::from_str::<Value>(body).unwrap_err();
            let extra = context(&raw, None);
            for required in [
                file,
                &format!("第 {} 行", parse.line()),
                &format!("第 {} 列", parse.column()),
            ] {
                assert!(extra.contains(required), "{extra} / {raw}");
            }
            assert!(!extra.contains("private-name"));
            assert!(text(&raw).contains(hint), "{} / {raw}", text(&raw));
        }
    }

    #[test]
    fn error_context_numeric_limits_unknown_keys_and_missing_targets_keep_their_meaning() {
        let raw = r#"story.json: 节点 "bad"(rotate): 字段 "duration" 必须是正数（秒）"#;
        assert!(text(raw).contains("0.5 秒"));
        assert!(context(raw, Some(&json!({"duration":0}))).contains("当前值　0"));
        let raw = r#"story.json: 节点 "bad"(dice): max 必须是 1~9999 的整数"#;
        assert!(text(raw).contains("1 到 9999"), "{}", text(raw));
        let raw = r#"story.json: 节点 "bad"(mood): 未知字段 "start_delay""#;
        assert!(context(raw, None).contains("start_delay"));
        assert!(text(raw).contains("备份"));
        for (list, label) in [("cases", "分支 2"), ("bands", "结果 2")] {
            let raw = r#"story.json: 节点 "start"(branch): goto 指向不存在的节点 "missing""#;
            let node = json!({(list):[{"goto":"ok"},{"goto":"missing"}]});
            assert!(context(raw, Some(&node)).contains(label));
            assert!(!text(raw).contains("起始步骤"));
        }
        let raw = r#"story.json: start 指向不存在的节点 "missing""#;
        assert!(text(raw).contains("起始步骤"));
        assert!(context(raw, None).contains("missing"));
    }

    #[test]
    fn error_location_never_uses_another_chapters_identically_named_node() {
        let mut project = lom_core::project::Project::new();
        project
            .stories
            .insert("main".into(), json!({"nodes":[{"id":"shared"}]}));
        let raw = r#"story\deleted.json: story.json: 节点 "shared"(wait): 缺少必填字段 "seconds""#;
        assert_eq!(
            crate::error_location::resolve(raw, &project),
            crate::error_location::Destination::Current
        );
        assert!(project_save_failed(&message(
            "editor.autosave.failed",
            &[("path", "D:/作品".into()), ("error", "磁盘空间不足".into())]
        )));
        assert!(!project_save_failed("保存预览截图失败"));
    }
}
