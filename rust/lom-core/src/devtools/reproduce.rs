//! Minimize a chapter around one reachable step. No original files, saves,
//! logs or external plug-ins are copied. Cross-boundary targets remain explicit.
use super::*;
use std::collections::VecDeque;

#[derive(Debug, Serialize)]
pub struct Reproduction {
    pub story: String,
    pub node: String,
    pub route: Vec<String>,
    pub exits: Vec<String>,
    pub assets: usize,
    pub notes: Vec<String>,
    #[serde(skip)]
    pub project: Project,
}
/// Only runtime fields may pull an asset into a shared reproduction. For
/// example, a literal line "user:private.draft" is text, not a request to
/// include a file. Resolve kinds as in the package writer, including cues
/// and original-character extensions that are not named with a user: prefix.
#[derive(Default)]
struct Dependencies {
    users: BTreeSet<(&'static str, String)>,
    characters: BTreeSet<String>,
    images: BTreeSet<String>,
}

impl Dependencies {
    fn add(&mut self, kind: &'static str, raw: &str) {
        if let Some(id) = raw.strip_prefix("user:") {
            self.users.insert((kind, id.to_owned()));
        } else if !raw.is_empty() {
            match kind {
                "character" => {
                    self.characters
                        .insert(crate::content::extension_character_id(raw).to_owned());
                }
                "image" => {
                    self.images.insert(raw.replace('\\', "/"));
                }
                _ => {}
            }
        }
    }

    fn node(&mut self, n: &Value) {
        let field = |key: &str| n[key].as_str().unwrap_or_default();
        let kind = field("type");
        if let Some(key) = crate::content::node_image_field(n) {
            self.add("image", field(key));
        }
        match kind {
            "music" => self.add("audio", field("name")),
            "sound" if n["op"] != "fadeout" => self.add("audio", field("name")),
            "combat" | "battle" => self.add("audio", field("music")),
            "say" => {
                self.add("audio", field("voice"));
                if !field("mood_icon").is_empty() {
                    self.add("character", field("mood_character"));
                }
            }
            "cg" if n["action"] == "show"
                && n["background_only"] != true
                && matches!(field("kind"), "event" | "picture" | "item" | "big") =>
            {
                self.add("picture", field("key"));
            }
            _ => {}
        }
        if matches!(
            kind,
            "show"
                | "portrait"
                | "move"
                | "face"
                | "hide"
                | "focus"
                | "offset"
                | "say"
                | "shock"
                | "dim"
                | "rotate"
                | "intro"
                | "combat"
                | "mood"
                | "character_title"
        ) {
            self.add("character", field("character"));
        }
        for (raw, kind, _) in crate::content::gameplay_references(n) {
            self.add(kind, raw);
        }
    }

    fn copy(mut self, p: &Project, target: &mut Project) -> Result<()> {
        use crate::content;
        if !self.characters.is_empty() {
            for (character, (_, meta)) in content::character_extensions(&p.assets)? {
                if self.characters.contains(&character) {
                    if let Some(id) = meta["id"].as_str() {
                        self.users.insert(("character", id.to_owned()));
                    }
                }
            }
        }
        for path in self.images {
            crate::package::canonical_archive_name(&path)?;
            ensure!(path.starts_with("assets/"), "图片不在作品素材中：{path}");
            let image = p
                .assets
                .get(&path)
                .with_context(|| format!("找不到图片 {path}"))?;
            target.assets.insert(path, image.clone());
        }
        while let Some((kind, id)) = self.users.pop_first() {
            let kind = if kind == "picture" {
                content::project_picture_kind(&p.assets, &id)?
            } else {
                kind
            };
            let root = content::package_content_dir(kind, &id)?;
            let key = format!("{root}/content.json");
            if target.assets.contains_key(&key) {
                continue;
            }
            let meta = content::resolve_project_metadata(&p.assets, kind, &id)
                .with_context(|| format!("无法提取 {key}"))?;
            if kind == "martial" {
                for row in meta["levels"].as_array().into_iter().flatten() {
                    for grant in row["talents"].as_array().into_iter().flatten() {
                        if let Some(talent) = grant["talent"]
                            .as_str()
                            .and_then(|s| s.strip_prefix("user:"))
                        {
                            self.users.insert(("talent", talent.to_owned()));
                        }
                    }
                }
            }
            // Use the package's metadata allowlist. Source filenames, import
            // history and custom notes on the working copy stay private.
            target.assets.insert(
                key,
                crate::stable_json(&content::content_metadata_payload(&meta))?,
            );
            for file in content::listed_content_files(&meta) {
                crate::package::canonical_archive_name(&file)?;
                let path = format!("{root}/{file}");
                let payload = p
                    .assets
                    .get(&path)
                    .with_context(|| format!("缺少素材 {path}"))?;
                target.assets.insert(path, payload.clone());
            }
        }
        Ok(())
    }
}

fn collect_assets(p: &Project, target: &mut Project) -> Result<()> {
    let mut deps = Dependencies::default();
    for story in target.stories.values() {
        for (_, n) in crate::parallel::story_actions(story).chain(crate::cues::actions(story)) {
            deps.node(n);
        }
        for n in crate::activity_menu::content_nodes(story)? {
            deps.node(&n);
        }
    }
    for n in crate::development::library_nodes(&target.manifest) {
        deps.node(&n);
    }
    deps.copy(p, target)
}

/// Keep a transitive prerequisite even when defined by an inline step in
/// another chapter. That definition becomes a library entry; its chapter,
/// dialogue, editor metadata and unrelated development projects stay behind.
fn development_dependencies(p: &Project, nodes: &[Value], target: &mut Project) -> Result<()> {
    let mut inline = BTreeSet::new();
    let mut needed = BTreeSet::new();
    for n in nodes.iter().filter(|n| n["type"] == "develop") {
        let id = n["key"].as_str().context("开发步骤缺少 key")?;
        if n["library"] == true {
            needed.insert(id);
        } else {
            inline.insert(id);
            if let Some(parent) = n["from_project"].as_str().filter(|k| !k.is_empty()) {
                needed.insert(parent);
            }
        }
    }
    if needed.is_empty() {
        return Ok(());
    }
    let defs = crate::development::collect(&p.manifest, &p.stories)?;
    let mut library = serde_json::Map::new();
    while let Some(key) = needed.pop_first() {
        if inline.contains(key) || library.contains_key(key) {
            continue;
        }
        let Some(def) = defs.get(key) else {
            // Valid built-in templates have no authored definition.
            continue;
        };
        if let Some(parent) = def["from_project"].as_str().filter(|k| !k.is_empty()) {
            needed.insert(parent);
        }
        library.insert(key.to_owned(), def.clone());
    }
    if !library.is_empty() {
        target.manifest["development_library"] = Value::Object(library);
    }
    Ok(())
}

fn remove_editor_data(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.remove("_editor");
            for child in map.values_mut() {
                remove_editor_data(child);
            }
        }
        Value::Array(rows) => {
            for row in rows {
                remove_editor_data(row);
            }
        }
        _ => {}
    }
}

fn reduced_node(n: &Value, selected: bool) -> Result<Value> {
    let id = n["id"].as_str().context("无效步骤 ID")?;
    if crate::authoring_lab::is_disabled(n) {
        ensure!(!selected, "步骤 {id} 已禁用，复现该步骤前请先恢复");
        // Do not copy or activate the suspended original, including its
        // translations, voices and nested editor records.
        if n["type"] == "end" {
            return Ok(json!({"id":id,"type":"end"}));
        }
        ensure!(
            n["seconds"].as_f64() == Some(0.0) && n["goto"].is_string(),
            "步骤 {id} 的禁用跳转已修改，请恢复后重新禁用"
        );
        return Ok(json!({"id":id,"type":"wait","seconds":0,"goto":n["goto"]}));
    }
    check_safe(n)?;
    if n["type"] == "free_trigger" {
        ensure!(
            !selected,
            "自由模式触发器 {id} 需要原作品上下文，请选择实际触发的剧情步骤"
        );
        // This declaration has no in-story operation. Avoid registering a
        // second global trigger or copying the author's trigger notes.
        let mut skip = json!({"id":id,"type":"wait","seconds":0});
        if let Some(to) = n.get("goto") {
            skip["goto"] = to.clone();
        }
        return Ok(skip);
    }
    let mut copy = n.clone();
    remove_editor_data(&mut copy);
    Ok(copy)
}

fn retain_localization(original: &Value, reduced: &mut Value) {
    let Some(mut config) = crate::localization::localization_config(original) else {
        return;
    };
    let valid = crate::localization::iter_localizable_texts(reduced);
    if let Some(translations) = config["translations"].as_object_mut() {
        for rows in translations.values_mut().filter_map(Value::as_object_mut) {
            rows.retain(|path, _| path != "story.title" && valid.contains_key(path));
        }
    }
    reduced["localization"] = config;
}
pub fn reproduce(
    p: &Project,
    chapter: &str,
    node: &str,
    observed: &[String],
) -> Result<Reproduction> {
    let story = p.stories.get(chapter).context("找不到章节")?;
    ensure!(
        story.get("vanilla_import").is_none() && story.get("vanilla_patch").is_none(),
        "原版整章与补丁需要原作上下文，请先提取为独立章节"
    );
    let nodes = story["nodes"].as_array().context("找不到步骤")?;
    let mut index = BTreeMap::new();
    for (i, n) in nodes.iter().enumerate() {
        let id = n["id"].as_str().context("步骤没有编号")?;
        ensure!(index.insert(id, i).is_none(), "存在重复步骤 {id}");
    }
    let start = *index
        .get(story["start"].as_str().context("缺少入口")?)
        .context("找不到入口")?;
    let goal = *index.get(node).context("目标不存在")?;
    let edges: Vec<Vec<usize>> = (0..nodes.len())
        .map(|i| {
            crate::analysis::successors(story, i)
                .into_iter()
                .filter_map(|id| index.get(id.as_str()).copied())
                .collect()
        })
        .collect();
    let mut path = Vec::new();
    if observed.is_empty() {
        let mut queue = VecDeque::from([start]);
        let mut prev = vec![None; nodes.len()];
        prev[start] = Some(start);
        while let Some(here) = queue.pop_front() {
            if here == goal {
                break;
            }
            for &next in &edges[here] {
                if prev[next].is_none() {
                    prev[next] = Some(here);
                    queue.push_back(next);
                }
            }
        }
        let mut cursor = goal;
        path.push(cursor);
        while cursor != start {
            cursor = prev[cursor].context("无法从章首到达所选步骤，请选择实际经过的路线")?;
            path.push(cursor);
        }
        path.reverse();
    } else {
        for k in observed {
            let i = *index
                .get(k.as_str())
                .with_context(|| format!("记录中的步骤 {k} 已删除"))?;
            if let Some(&last) = path.last() {
                ensure!(edges[last].contains(&i), "实际连线已改变，请重新试玩");
            }
            path.push(i);
        }
        ensure!(
            path.first() == Some(&start) && path.last() == Some(&goal),
            "记录必须从本章入口到达目标"
        );
    }
    let mut keep: BTreeSet<_> = path.iter().copied().collect();
    // Keep one visible response on each side of a decision.
    keep.extend(edges[goal].iter().copied());
    let cut: BTreeSet<_> = keep
        .iter()
        .flat_map(|&i| edges[i].iter().copied())
        .filter(|i| !keep.contains(i))
        .collect();
    let mut reduced = Vec::new();
    let mut exits = Vec::new();
    let mut notes = Vec::new();
    for (i, n) in nodes.iter().enumerate() {
        if !keep.contains(&i) && !cut.contains(&i) {
            continue;
        }
        let id = n["id"].as_str().context("无效步骤 ID")?;
        if cut.contains(&i)
            || (n["type"] == "end"
                && (n.get("next_script").is_some() || n.get("event_result").is_some()))
        {
            reduced.push(json!({"id":id,"type":"end","_editor":{"note":"复现工程到此结束"}}));
            exits.push(id.to_owned());
        } else {
            reduced.push(
                reduced_node(n, i == goal)
                    .with_context(|| format!("复现工程无法安全提取 {chapter}/{id}"))?,
            );
        }
    }
    let mut project = Project::new();
    project.manifest["name"] = json!(format!(
        "复现 · {}",
        node.chars().take(24).collect::<String>()
    ));
    project.manifest["entry"] = json!(chapter);
    project.manifest["description"] =
        json!(format!("从 {chapter} 章首复查 {node}。外部去向已截断。"));
    development_dependencies(p, &reduced, &mut project)?;
    if p.scenario.is_some() {
        notes.push("事件调度、原版前置和存档状态需要另行准备".to_string());
    }
    if observed.is_empty() {
        notes.push("按章内最短连线提取，分支条件、随机结果与战斗需要实测".into());
    }
    project.stories.clear();
    project.paths.clear();
    let mut copy = json!({"id":chapter,"title":"复现剧情","start":story["start"],"story_schema":2});
    copy["nodes"] = Value::Array(reduced);
    if let Some(mood) = story.get("mood") {
        copy["mood"] = mood.clone();
    }
    retain_localization(story, &mut copy);
    project.stories.insert(chapter.into(), copy);
    collect_assets(p, &mut project)?;
    check_project(&project)?;
    Ok(Reproduction {
        story: chapter.into(),
        node: node.into(),
        assets: project.assets.len(),
        exits,
        notes,
        route: path
            .into_iter()
            .filter_map(|i| nodes[i]["id"].as_str().map(str::to_owned))
            .collect(),
        project,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::authoring_lab::suspend;

    fn project(rows: Value) -> Project {
        let mut p = Project::new();
        let story = p.stories.get_mut("main").unwrap();
        story["start"] = rows[0]["id"].clone();
        story["nodes"] = rows;
        p
    }

    fn metadata(p: &mut Project, data: Value) {
        let id = data["id"].as_str().unwrap();
        let kind = data["type"].as_str().unwrap();
        let root = crate::content::package_content_dir(kind, id).unwrap();
        p.assets.insert(
            format!("{root}/content.json"),
            crate::stable_json(&data).unwrap(),
        );
        if data["files"]["main"].is_string() {
            let name = data["files"]["main"].as_str().unwrap();
            p.assets.insert(format!("{root}/{name}"), vec![1, 2, 3]);
        }
    }

    #[test]
    fn skips_disabled_nodes_without_serializing_originals_or_unrelated_translations() {
        let mut p = project(json!([
            {"type":"say","id":"before","mode":"narrative","text":"秘密对白"},
            {"type":"say","id":"bug","mode":"narrative","text":"这里","_editor":{"note":"秘密备注","dialogue_takes":[{"voice":"user:secret.take"}]}},
            {"type":"wait","id":"after","seconds":0.2},
            {"type":"say","id":"omit","mode":"narrative","text":"秘密结局"},
            {"type":"end","id":"done"}
        ]));
        let s = p.stories.get_mut("main").unwrap();
        s["localization"] = json!({"default_locale":"chs","translations":{"ja":{
            "story.title":"秘密标题","before.text":"秘密原文","bug.text":"ここ","omit.text":"秘密译文"
        }}});
        *s = suspend(s, 0, 0, "").unwrap();
        let original = s.clone();
        let r = reproduce(&p, "main", "bug", &["before".into(), "bug".into()]).unwrap();
        let reduced = &r.project.stories["main"];
        assert_eq!(
            reduced["nodes"][0],
            json!({"type":"wait","id":"before","seconds":0,"goto":"bug"})
        );
        assert_eq!(
            reduced["localization"]["translations"]["ja"],
            json!({"bug.text":"ここ"})
        );
        assert!(!reduced.to_string().contains("秘密"));
        assert!(!reduced.to_string().contains("secret.take"));
        assert_eq!(p.stories["main"], original);
        assert!(reproduce(&p, "main", "before", &[]).is_err());
        p.stories.get_mut("main").unwrap()["nodes"][0]["seconds"] = json!(2);
        assert!(reproduce(&p, "main", "bug", &[]).is_err());
    }

    #[test]
    fn keeps_only_used_library_and_transitive_inline_prerequisites() {
        let mut p = project(json!([
            {"id":"unlock","type":"develop","key":"final","library":true},
            {"id":"done","type":"end"}
        ]));
        p.manifest["development_library"] = json!({
            "start":{"name":"基础","template":"new_Melee","money":1,"points":1,"sect":1,"icon":"user:demo.required"},
            "final":{"name":"进阶","template":"new_Melee","money":1,"points":2,"sect":1,"from_project":"middle"},
            "other":{"name":"未发布","template":"new_Cloth","money":1,"points":3,"sect":1,"icon":"user:demo.private"}
        });
        p.stories.insert("other".into(), json!({"id":"other","start":"mid","title":"未发布","story_schema":2,
            "nodes":[{"id":"mid","type":"develop","key":"middle","name":"过渡","template":"new_Melee",
            "money":1,"points":1,"sect":1,"from_project":"start","_editor":{"note":"未发布"}},{"id":"done","type":"end"}]}));
        for id in ["demo.required", "demo.private"] {
            metadata(
                &mut p,
                json!({"schema":1,"id":id,"type":"image","name":"图","files":{"main":"art.png"},"source":"未发布"}),
            );
        }
        let mut r = reproduce(&p, "main", "unlock", &[]).unwrap();
        let lib = r.project.manifest["development_library"]
            .as_object()
            .unwrap();
        assert_eq!(lib.len(), 3);
        assert!(
            lib.contains_key("start") && lib.contains_key("middle") && lib.contains_key("final")
        );
        assert!(!r.project.manifest.to_string().contains("未发布"));
        assert_eq!(r.project.stories.len(), 1);
        assert_eq!(r.assets, 2);
        assert!(r.project.assets.keys().all(|k| k.contains("demo.required")));
        let meta = r.project.assets["assets/user/image/demo.required/content.json"]
            .json()
            .unwrap();
        assert!(meta.get("source").is_none());
        let tmp = tempfile::tempdir().unwrap();
        save_new(&mut r.project, &tmp.path().join("repro")).unwrap();
        assert_eq!(
            r.project.manifest["development_library"]["middle"]["from_project"],
            "start"
        );
    }

    #[test]
    fn typed_dependencies_keep_cues_manual_talents_and_extensions_not_text_matches() {
        let mut p = project(json!([
            {"type":"item","id":"book","item":"user:demo.manual","kind":"book","count":1},
            {"type":"say","id":"line","mode":"narrative","text":"user:demo.private","cues":[
                {"type":"sound","at":0,"word":"user","name":"user:demo.click"},
                {"type":"shock","at":0,"word":"user","character":"sister1","duration":0.5}]},
            {"type":"end","id":"end"}
        ]));
        metadata(
            &mut p,
            json!({"schema":1,"id":"demo.private","type":"image","name":"未用","files":{"main":"secret.png"}}),
        );
        metadata(
            &mut p,
            json!({"schema":1,"id":"demo.click","type":"audio","name":"音效","audio_kind":"sound","files":{"main":"one.wav"}}),
        );
        metadata(
            &mut p,
            json!({"schema":1,"id":"demo.ext","type":"character","name":"小师妹","extends":"sister1",
            "files":{"main":"art.png"},"portraits":{"newface":"art.png"}}),
        );
        metadata(
            &mut p,
            json!({"schema":1,"id":"demo.manual","type":"martial","name":"功法","files":{"main":"art.png"},
            "levels":[{"points":1,"requirements":[],"bonuses":[],"talents":[{"talent":"user:demo.skill","level":1}]}]}),
        );
        metadata(
            &mut p,
            json!({"schema":1,"id":"demo.skill","type":"talent","name":"武艺"}),
        );
        let r = reproduce(&p, "main", "line", &[]).unwrap();
        for expected in ["demo.ext", "demo.click", "demo.manual", "demo.skill"] {
            assert!(
                r.project.assets.keys().any(|k| k.contains(expected)),
                "{expected}"
            );
        }
        assert!(!r.project.assets.keys().any(|k| k.contains("demo.private")));
        assert_eq!(r.assets, 7);
    }

    #[test]
    fn disabled_terminal_and_global_declarations_carry_no_private_data() {
        let mut p = project(json!([
            {"type":"free_trigger","id":"trigger","position":"Center","script":"elsewhere","note":"私有备注"},
            {"type":"message","id":"goal","text":"目标"},
            {"type":"end","id":"stop","next_script":"elsewhere"}
        ]));
        let story = p.stories.get_mut("main").unwrap();
        *story = suspend(story, 2, 2, "").unwrap();
        let r = reproduce(&p, "main", "goal", &[]).unwrap();
        let nodes = &r.project.stories["main"]["nodes"];
        assert_eq!(nodes[0], json!({"type":"wait","id":"trigger","seconds":0}));
        assert_eq!(nodes[2], json!({"type":"end","id":"stop"}));
        assert!(reproduce(&p, "main", "trigger", &[]).is_err());
        p.stories.get_mut("main").unwrap()["nodes"][0] =
            json!({"type":"raw","id":"trigger","code":"-- raw"});
        assert!(reproduce(&p, "main", "goal", &[]).is_err());
    }
}
