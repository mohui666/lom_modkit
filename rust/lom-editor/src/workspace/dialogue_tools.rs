//! Revisions to existing lines are explicit, one-step undo operations.
use super::*;
use crate::{
    i18n::{key, message},
    preview::dialogue,
};

pub(super) fn split_controls(
    ui: &mut egui::Ui,
    story: &Value,
    node: &Value,
    res: [u32; 2],
) -> Option<Vec<String>> {
    if node["type"] != "say" {
        return None;
    }
    let layout = dialogue::Layout::new(node, res);
    if !layout.overflows() {
        return None;
    }
    let mut proposal = None;
    ui.colored_label(
        ui.visuals().warn_fg_color,
        message(
            "line.overflow",
            &[
                ("size", format!("{}×{}", res[0], res[1])),
                ("count", layout.rows.len().to_string()),
                ("max", layout.capacity.to_string()),
            ],
        ),
    );
    let id = node["id"].as_str()?;
    let translated = story["localization"]["translations"]
        .as_object()
        .is_some_and(|catalogs| {
            catalogs
                .values()
                .any(|catalog| catalog.get(format!("{id}.text")).is_some())
        });
    if translated
        || node.get("address").is_some()
        || node["cues"].as_array().is_some_and(|v| !v.is_empty())
    {
        ui.small(key("line.linked"));
        return None;
    }
    ui.collapsing(key("line.review"), |ui| {
        if let Some(parts) = dialogue::propose(node, res) {
            ui.small(key("line.explain"));
            for (i, part) in parts.iter().enumerate() {
                ui.label(format!("{}. {part}", i + 1));
            }
            if ui.button(key("line.apply")).clicked() {
                proposal = Some(parts);
            }
        } else {
            ui.small(key("line.manual"));
        }
    });
    proposal
}

pub(super) fn new_id(ids: &mut BTreeSet<String>, prefix: &str) -> String {
    let mut i = 1;
    loop {
        let id = format!("{prefix}{i}");
        if ids.insert(id.clone()) {
            return id;
        }
        i += 1;
    }
}

pub(super) fn split_nodes(story: &mut Value, at: usize, parts: Vec<String>) -> anyhow::Result<()> {
    anyhow::ensure!(
        parts.len() > 1 && story["nodes"][at]["type"] == "say",
        "{}",
        key("line.manual")
    );
    if story["vanilla_import"]["schema"] == 2 {
        lom_core::native_flow::normalize_linear_link(story, at);
    }
    let original = &story["nodes"][at];
    let mut ids: BTreeSet<String> = story["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|n| n["id"].as_str().map(str::to_owned))
        .collect();
    let mut lines = Vec::<Value>::with_capacity(parts.len());
    for (i, part) in parts.into_iter().enumerate() {
        let mut node = original.clone();
        node["text"] = part.into();
        if i > 0 {
            node["id"] = new_id(&mut ids, "say").into();
            if let Some(fields) = node.as_object_mut() {
                for k in ["voice", "_editor", "_origin", "auto_wait_seconds"] {
                    fields.remove(k);
                }
            }
        }
        if let Some(last) = lines.last_mut() {
            last["goto"] = node["id"].clone();
            last.as_object_mut()
                .context("缺少对白")?
                .remove("auto_wait_seconds");
        }
        lines.push(node);
    }
    if let Some(wait) = original.get("auto_wait_seconds") {
        if let Some(last) = lines.last_mut() {
            last["auto_wait_seconds"] = wait.clone();
        }
    }
    let first = lines.first().context("没有可拆分的对白")?;
    let last = lines.last().context("没有可拆分的对白")?;
    if story["vanilla_import"]["schema"] == 2 {
        lom_core::native_flow::preserve_rewired_action(story, at, first);
    }
    if let Some(groups) = story
        .get_mut("_editor")
        .and_then(|editor| editor.get_mut("sections"))
        .and_then(Value::as_array_mut)
    {
        for group in groups {
            if group["end"] == first["id"] {
                group["end"] = last["id"].clone();
            }
        }
    }
    story["nodes"]
        .as_array_mut()
        .context("章节缺少步骤")?
        .splice(at..=at, lines);
    Ok(())
}

impl App {
    pub(super) fn apply_split(&mut self, parts: Vec<String>) {
        let mut story = self.story().clone();
        let count = parts.len();
        match split_nodes(&mut story, self.selected, parts) {
            Ok(()) => {
                self.track();
                self.flush();
                self.project.stories.insert(self.current.clone(), story);
                self.multiselect = (self.selected..self.selected + count).collect();
                self.track();
                self.flush();
                self.status = message("line.done", &[("count", count.to_string())]);
            }
            Err(e) => self.error = Some(crate::error_ui::capture(e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn split_rich_dialogue_preserves_voice_and_reaches_choice_only_from_the_last_page() {
        let text = concat!(
            "「伞骨我已经修好了。<color=#F6D695>昨晚下山，过了石桥，风一吹，整把伞就翻了过来。",
            "好在桥头有个补伞的老伯，借了我半截竹篾。他说，绑的时候要留点余地，",
            "不然下次再碰上这么大的风，断的可就不止一根了。</color>」",
            "她把伞递得近了些。「你瞧，结打在里头，握着也不硌手。」"
        );
        for res in [[1920, 1080], [1024, 768]] {
            let mut story = json!({"story_schema":2,"id":"main","start":"rain","nodes":[
                {"type":"say","mode":"character","id":"rain","character":"sister1","portrait":"laugh1",
                    "voice":"user:showcase.lin_greeting","font_size":40,"text_speed":120,
                    "auto_wait_seconds":1.7,"text":text,"goto":"ask"},
                {"type":"choice","id":"ask","dialog":"Options","options":[
                    {"text":"收下","goto":"accept"},{"text":"让她留着","goto":"keep"}]},
                {"type":"say","mode":"character","character":"player","id":"accept","text":"好。明日若还有雨，我去接你。","goto":"finished"},
                {"type":"say","mode":"character","character":"player","id":"keep","text":"先留在你那儿吧，我从廊下走。","goto":"finished"},
                {"type":"end","id":"finished"}]});
            let parts = dialogue::propose(&story["nodes"][0], res).unwrap();
            let count = parts.len();
            assert!(count > 1);
            split_nodes(&mut story, 0, parts).unwrap();
            lom_core::validate::validate_story(&story).unwrap();
            let nodes = story["nodes"].as_array().unwrap();
            for (i, page) in nodes[..count].iter().enumerate() {
                let part = page["text"].as_str().unwrap();
                assert_eq!(
                    part.matches("<color").count(),
                    part.matches("</color>").count()
                );
                assert!(!dialogue::Layout::new(page, res).overflows());
                assert_eq!(page.get("voice").is_some(), i == 0);
                assert_eq!(page.get("auto_wait_seconds").is_some(), i + 1 == count);
                assert_eq!(page["goto"], nodes[i + 1]["id"]);
            }
            assert_eq!(nodes[count - 1]["goto"], "ask");
            assert!(story.get("_editor").is_none());
            let first = nodes[0]["text"]
                .as_str()
                .unwrap()
                .trim_end_matches("</color>");
            assert!(first.ends_with(['。', '，', '」']), "{first}");
        }
    }

    #[test]
    fn original_voice_and_identity_are_unique_branch_follows_last_line() {
        let mut story = json!({"start":"say1","nodes":[{"type":"say","id":"say1","voice":"user:rain","character":"player","auto_wait_seconds":2.5,"text":"雨。伞。","goto":"q"},{"type":"end","id":"z"},{"type":"choice","id":"q"}]});
        split_nodes(&mut story, 0, vec!["雨。".into(), "伞。".into()]).unwrap();
        let ns = &story["nodes"];
        assert_eq!(ns[0]["id"], "say1");
        assert_eq!(ns[0]["voice"], "user:rain");
        assert!(ns[1].get("voice").is_none());
        assert_eq!(ns[0]["goto"], ns[1]["id"]);
        assert_eq!(ns[1]["goto"], "q");
        assert!(ns[0].get("auto_wait_seconds").is_none());
        assert_eq!(ns[1]["auto_wait_seconds"], 2.5);
    }
}
