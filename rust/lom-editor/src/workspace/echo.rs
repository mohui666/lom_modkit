//! A remembered option owns one save key. Editing titles or changing the order
//! of options never changes identity. Copying a whole group forks only its own links.
use super::*;
use crate::i18n::key;

#[derive(Clone, Debug)]
pub(super) struct Source {
    pub(super) id: String,
    pub(super) caption: String,
    chapter: String,
    node: String,
}
pub(super) fn sources(project: &Project) -> Vec<Source> {
    let mut out = Vec::new();
    for (chapter, story) in &project.stories {
        for node in story["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|n| n["type"] == "choice")
        {
            let step = node["id"].as_str().unwrap_or("");
            for (i, row) in node["options"].as_array().into_iter().flatten().enumerate() {
                if let Some(id) = row["remember"].as_str() {
                    let text = row["text"].as_str().unwrap_or("");
                    let title = story["title"].as_str().unwrap_or("");
                    out.push(Source {
                        id: id.into(),
                        chapter: chapter.clone(),
                        node: step.into(),
                        caption: format!("{title} · {chapter}/{step}  #{}  {text}", i + 1),
                    });
                }
            }
        }
    }
    out
}
fn references<'a>(project: &'a Project, id: &str) -> Vec<(&'a str, &'a str)> {
    let mut links = vec![];
    for (chapter, story) in &project.stories {
        for node in story["nodes"].as_array().into_iter().flatten() {
            let condition = node["type"] == "persistent_check"
                && node["_editor"]["echo"] == true
                && node["key"] == id;
            let address = node["address"]["rules"]
                .as_array()
                .is_some_and(|rows| rows.iter().any(|r| r["choice"] == id));
            if condition || address {
                links.push((chapter.as_str(), node["id"].as_str().unwrap_or("")));
            }
        }
    }
    links
}
fn selected(n: &Value) -> impl Iterator<Item = &str> {
    n["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| r["remember"].as_str())
}
pub(super) fn removing<'a>(
    project: &Project,
    chapter: &str,
    nodes: impl Iterator<Item = &'a Value>,
    kept: Option<&Value>,
) -> Option<String> {
    let mut removed = BTreeSet::new();
    let mut keys = BTreeSet::new();
    for n in nodes {
        if kept.is_none() {
            removed.insert(n["id"].as_str().unwrap_or(""));
        }
        if n["type"] == "choice" {
            keys.extend(
                selected(n).filter(|id| !kept.is_some_and(|v| selected(v).any(|k| k == *id))),
            );
        }
    }
    if keys.is_empty() {
        return None;
    }
    let mut broken = BTreeSet::new();
    for id in keys {
        for (c, n) in references(project, id) {
            if c != chapter || !removed.contains(n) {
                broken.insert(format!("{c}/{n}"));
            }
        }
    }
    (!broken.is_empty()).then(|| {
        format!(
            "{}\n{}",
            key("echo.needed"),
            broken.into_iter().collect::<Vec<_>>().join("\n")
        )
    })
}
pub(super) fn rekey(nodes: &mut [Value]) {
    let mut keys = BTreeMap::new();
    for n in nodes.iter_mut().filter(|n| n["type"] == "choice") {
        for row in n
            .get_mut("options")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            if let Some(old) = row["remember"].as_str() {
                let new = format!("echo_{}", uuid::Uuid::new_v4().simple());
                keys.insert(old.to_owned(), new.clone());
                row["remember"] = new.into();
            }
        }
    }
    if keys.is_empty() {
        return;
    }
    for n in nodes {
        if n["type"] == "persistent_check" && n["_editor"]["echo"] == true {
            if let Some(k) = n["key"].as_str().and_then(|v| keys.get(v)) {
                n["key"] = json!(k);
            }
        }
        for row in n
            .pointer_mut("/address/rules")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            if let Some(k) = row["choice"].as_str().and_then(|v| keys.get(v)) {
                row["choice"] = json!(k);
            }
        }
    }
}
fn bind(node: &mut Value, id: &str) {
    node["key"] = json!(id);
    node["op"] = json!(">=");
    node["value"] = json!(1);
    node["_editor"]["echo"] = json!(true);
}
fn jump_id() -> egui::Id {
    egui::Id::new("goto-choice-owner")
}
fn link(ui: &mut egui::Ui, caption: String, chapter: &str, id: &str) {
    if ui.link(caption).clicked() {
        ui.data_mut(|d| d.insert_temp(jump_id(), (chapter.to_owned(), id.to_owned())));
    }
}
pub(super) fn controls(ui: &mut egui::Ui, project: &Project, node: &mut Value) -> bool {
    let mut changed = false;
    if node["type"] == "choice" {
        for o in node["options"].as_array().into_iter().flatten() {
            let Some(id) = o["remember"].as_str() else {
                continue;
            };
            let refs = references(project, id);
            ui.label(format!(
                "{} · {}  ({})",
                key("echo.refs"),
                o["text"].as_str().unwrap_or_default(),
                refs.len()
            ));
            for (c, n) in refs {
                link(ui, format!("{c}/{n}"), c, n);
            }
        }
    } else if node["type"] == "persistent_check" {
        let choices = sources(project);
        let linked = node["_editor"]["echo"] == true;
        let src = choices.iter().find(|s| linked && node["key"] == s.id);
        ui.label(key("echo.when"));
        egui::ComboBox::from_id_salt("echo-source")
            .width(ui.available_width())
            .selected_text(src.map(|s| s.caption.clone()).unwrap_or_else(|| {
                key(if linked {
                    "echo.missing"
                } else {
                    "echo.custom"
                })
            }))
            .show_ui(ui, |ui| {
                if ui.selectable_label(!linked, key("echo.custom")).clicked() && linked {
                    if let Some(e) = node["_editor"].as_object_mut() {
                        e.remove("echo");
                    }
                    node["key"] = json!("");
                    changed = true;
                }
                for opt in &choices {
                    if ui
                        .selectable_label(linked && node["key"] == opt.id, &opt.caption)
                        .clicked()
                    {
                        bind(node, &opt.id);
                        changed = true;
                    }
                }
            });
        if let Some(s) = src {
            link(ui, key("echo.origin"), &s.chapter, &s.node);
        } else if choices.is_empty() {
            ui.weak(key("echo.help"));
        }
    }
    changed
}
pub(super) fn take_link(ctx: &egui::Context) -> Option<(String, String)> {
    ctx.data_mut(|d| d.remove_temp(jump_id()))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> Project {
        let mut p = Project::new();
        p.stories.insert("main".into(),json!({"story_schema":2,"id":"main","title":"第一章","start":"c","nodes":[
            {"id":"c","type":"choice","dialog":"Options","options":[{"text":"把伞送给小师妹","goto":"end1","remember":"echo_umbrella"},{"text":"自己撑伞","goto":"end1"}]},
            {"id":"end1","type":"end"}]}));
        let mut check =
            json!({"id":"rain","type":"persistent_check","success":"gift","failure":"end1"});
        bind(&mut check, "echo_umbrella");
        p.stories.insert("five".into(),json!({"story_schema":2,"id":"five","title":"第五章","start":"rain","nodes":[
            check,{"id":"gift","type":"say","mode":"narrative","text":"伞还在。"},{"id":"end1","type":"end"}]}));
        p
    }
    #[test]
    fn translated_rows_follow_the_recorded_choice_through_undo_and_reopen() {
        use crate::forms::RowEdit;
        let mut p = setup();
        let story = p.stories.get_mut("main").unwrap();
        let options = story["nodes"][0]["options"].as_array_mut().unwrap();
        options.push(options[1].clone());
        story["localization"] = json!({"default_locale":"chs","translations":{
            "ja":{"c.options.0.text":"渡す","c.options.1.text":"使う","c.options.2.text":"持っておく"},
            "ko":{"c.options.0.text":"우산 주기","c.options.2.text":"가져가기"}
        }});
        let before = story.clone();
        let root = tempfile::tempdir().unwrap();
        p.save_to(&root.path().join("before")).unwrap();
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = App::new(&cc, None, None);
        app.install(Project::open(&root.path().join("before")).unwrap());
        app.current = "main".into();
        app.selected = 0;
        let mut n = app.story()["nodes"][0].clone();
        n["options"].as_array_mut().unwrap().swap(0, 1);
        app.replace_authored_step(n, Some(RowEdit::Swap("options", 0, 1)));
        let changed = app.story().clone();
        assert_eq!(
            changed["nodes"][0]["options"][1]["remember"],
            "echo_umbrella"
        );
        let t = &changed["localization"]["translations"];
        assert_eq!(t["ja"]["c.options.1.text"], "渡す");
        assert_eq!(t["ko"]["c.options.1.text"], "우산 주기");
        assert!(t["ko"].get("c.options.0.text").is_none());
        app.undo();
        assert_eq!(app.story(), &before);
        app.redo();
        assert_eq!(app.story(), &changed);
        let mut n = app.story()["nodes"][0].clone();
        n["options"].as_array_mut().unwrap().remove(0);
        app.replace_authored_step(n, Some(RowEdit::Remove("options", 0)));
        let package = app
            .project
            .export(&root.path().join("sent.lommod"))
            .unwrap();
        let reopened = Project::open(&package).unwrap();
        let story = &reopened.stories["main"];
        assert_eq!(story["nodes"][0]["options"][0]["remember"], "echo_umbrella");
        let t = &story["localization"]["translations"];
        assert_eq!(
            t["ja"],
            json!({"c.options.0.text":"渡す","c.options.1.text":"持っておく"})
        );
        assert_eq!(
            t["ko"],
            json!({"c.options.0.text":"우산 주기","c.options.1.text":"가져가기"})
        );
    }

    #[test]
    fn selected_route_only_roundtrip_rename_and_reorder() {
        let p = setup();
        let dir = tempfile::tempdir().unwrap();
        let first = p.export(&dir.path().join("gift.lommod")).unwrap();
        let mut p = Project::open(&first).unwrap();
        let lua = lom_core::codegen::compile_story(&p.stories["main"], None, None, None).unwrap();
        let before = lua.split("elseif choice1 == 2 then").next().unwrap();
        assert_eq!(lua.matches("mod_persistent_set(").count(), 1);
        assert!(before
            .split("if choice1 == 1 then")
            .nth(1)
            .unwrap()
            .contains("mod_persistent_set(\"echo_umbrella\", 1)"));
        let n = &mut p.stories.get_mut("main").unwrap()["nodes"][0];
        n["options"][0]["text"] = json!("伞留给你。");
        n["options"].as_array_mut().unwrap().swap(0, 1);
        p.save_to(&dir.path().join("work")).unwrap();
        let p = Project::open(&dir.path().join("work")).unwrap();
        let dst = p.export(&dir.path().join("reordered.lommod")).unwrap();
        let p = Project::open(&dst).unwrap();
        assert_eq!(references(&p, "echo_umbrella"), [("five", "rain")]);
        assert!(sources(&p)[0].caption.contains("伞留给你。"));
        let lua = lom_core::codegen::compile_story(&p.stories["main"], None, None, None).unwrap();
        assert!(lua
            .split("elseif choice1 == 2 then")
            .nth(1)
            .unwrap()
            .contains("mod_persistent_set("));
        assert!(
            lom_core::codegen::compile_story(&p.stories["five"], None, None, None)
                .unwrap()
                .contains("mod_persistent_get(\"echo_umbrella\") >= 1")
        );
    }
    #[test]
    fn deleting_or_copying_the_owner_protects_both_ends() {
        let mut p = setup();
        let before = p.stories["main"]["nodes"][0].clone();
        let mut copy = vec![before.clone(), p.stories["five"]["nodes"][0].clone()];
        rekey(&mut copy);
        assert_ne!(copy[0]["options"][0]["remember"], "echo_umbrella");
        assert_eq!(copy[0]["options"][0]["remember"], copy[1]["key"]);
        assert!(removing(&p, "main", std::iter::once(&before), None)
            .unwrap()
            .contains("five/rain"));
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("bad.lommod");
        p.stories.get_mut("main").unwrap()["nodes"][0]["options"][1]["remember"] =
            json!("echo_umbrella");
        assert!(p.export(&file).unwrap_err().to_string().contains("重复"));
        let n = &mut p.stories.get_mut("main").unwrap()["nodes"][0];
        for o in n["options"].as_array_mut().unwrap() {
            o.as_object_mut().unwrap().remove("remember");
        }
        assert!(removing(
            &p,
            "main",
            std::iter::once(&before),
            Some(&p.stories["main"]["nodes"][0])
        )
        .unwrap()
        .contains("five/rain"));
        assert!(p
            .export(&file)
            .unwrap_err()
            .to_string()
            .contains("five/rain"));
    }
}
