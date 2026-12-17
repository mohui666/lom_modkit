//! Chapter transitions use existing entry points. A jump into a chapter's
//! interior or a local back edge across the cut cannot be silently retargeted.
use super::*;
use crate::i18n::key;
use anyhow::{ensure, Result};

pub(super) struct Plan {
    rev: u64,
    original: String,
    title: String,
    index: usize,
    chapters: Vec<Value>,
    crossings: Vec<String>,
    internal: usize,
    start: String,
    returns: String,
}
pub(super) fn next_ids<const N: usize>(p: &Project) -> [String; N] {
    let mut n = 1;
    std::array::from_fn(|_| loop {
        let id = format!("chapter{n}");
        n += 1;
        if !p.stories.keys().any(|k| k.eq_ignore_ascii_case(&id))
            && !p.paths.values().any(|path| {
                path.to_string_lossy()
                    .eq_ignore_ascii_case(&format!("{id}.json"))
            })
        {
            break id;
        }
    })
}
fn restrict(story: &mut Value) {
    let owned: BTreeSet<_> = story["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v["id"].as_str().map(str::to_owned))
        .collect();
    if let Some(t) = story
        .get_mut("localization")
        .and_then(|v| v.get_mut("translations"))
        .and_then(Value::as_object_mut)
    {
        for locale in t.values_mut() {
            if let Some(map) = locale.as_object_mut() {
                map.retain(|k, _| {
                    k.split_once('.')
                        .is_none_or(|(node, _)| owned.contains(node))
                });
            }
        }
    }
    if let Some(meta) = story.get_mut("_editor") {
        for (field, anchor) in [("review", "node"), ("sections", "start")] {
            if let Some(list) = meta.get_mut(field).and_then(Value::as_array_mut) {
                list.retain(|r| r[anchor].as_str().is_some_and(|id| owned.contains(id)));
            }
        }
    }
}
fn build(p: &Project, current: &str, selection: &[usize], rev: u64) -> Result<Plan> {
    let story = p.stories.get(current).context("找不到所选章节")?;
    ensure!(
        story.get("vanilla_import").is_none() && story.get("vanilla_patch").is_none(),
        "原版章节有专属入口，请先提取普通演出片段"
    );
    let nodes = story["nodes"].as_array().context("章节缺少步骤")?;
    let first = *selection.first().context("请先选择连续步骤")?;
    let end = selection
        .last()
        .copied()
        .context("请先选择连续步骤")?
        .saturating_add(1);
    ensure!(
        end <= nodes.len() && first < end && selection.iter().copied().eq(first..end),
        "请按顺序选择连续的步骤"
    );
    ensure!(first > 0 || end < nodes.len(), "请保留原章的一部分");
    ensure!(
        story["start"] == nodes[0]["id"],
        "请先确认原章入口位于第一步"
    );
    let positions: BTreeMap<_, _> = nodes
        .iter()
        .enumerate()
        .filter_map(|(i, n)| Some((n["id"].as_str()?, i)))
        .collect();
    let group = |i: usize| {
        if i < first {
            0
        } else if i < end {
            1
        } else {
            2
        }
    };
    for sec in story["_editor"]["sections"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if let Some((a, b)) = authoring::bounds(story, sec) {
            ensure!(
                group(a) == group(b),
                "分区 {} 跨过拆分边界，先调整分区范围",
                sec["title"].as_str().unwrap_or_default()
            );
        }
    }
    let [middle, tail] = next_ids(p);
    let ids = [current, middle.as_str(), tail.as_str()];
    let starts = [0, first, end];
    let mut outgoing = [BTreeSet::new(), BTreeSet::new(), BTreeSet::new()];
    let mut internal = 0;
    let mut crossings = vec![];
    let mut conflicts = vec![];
    for (i, n) in nodes.iter().enumerate() {
        ensure!(
            !matches!(
                n["type"].as_str(),
                Some("raw" | "block" | "native_action" | "native_branch")
            ),
            "{} 含原生逻辑，无法确认局部变量与跨章去向",
            n["id"].as_str().unwrap_or_default()
        );
        for to in lom_core::analysis::successors(story, i) {
            let j = *positions
                .get(to.as_str())
                .with_context(|| format!("{} → {to} 无法定位", n["id"].as_str().unwrap_or_default()))?;
            let (a, b) = (group(i), group(j));
            if a == b {
                internal += usize::from(a == 1);
                continue;
            }
            if a > b || j != starts[b] {
                conflicts.push(format!("{} → {to}", n["id"].as_str().unwrap_or_default()));
                continue;
            }
            outgoing[a].insert(b);
            crossings.push(format!(
                "{}/{} → {}/{to}",
                ids[a],
                n["id"].as_str().unwrap_or(""),
                ids[b]
            ));
        }
    }
    ensure!(
        conflicts.is_empty(),
        "跨章只能从章首进入，以下跳转需先调整\n{}",
        conflicts.join("\n")
    );
    if first == 0 {
        outgoing[0].insert(1);
    }
    ensure!(
        outgoing[0].contains(&1),
        "选区没有从原章进入的路线，请先核对上一步"
    );
    let mut chapters = vec![];
    let mut index = 0;
    // Clone the metadata once, not the whole node array for every part.
    let mut metadata = Value::Object(
        story.as_object().context("章节格式无效")?
            .iter()
            .filter(|(key, _)| *key != "nodes")
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
    );
    for (part, range) in [0..first, first..end, end..nodes.len()]
        .into_iter()
        .enumerate()
    {
        if part == 2 && range.is_empty() {
            continue;
        }
        let mut chapter = metadata.clone();
        if part == 0 {
            // Tests retain their original start chapter. Both the CLI and
            // editor collect tests from all chapters and require unique names.
            if let Some(editor) = metadata.get_mut("_editor").and_then(Value::as_object_mut) {
                editor.remove("tests");
            }
        }
        chapter["id"] = json!(ids[part]);
        let mut body = nodes[range.clone()].to_vec();
        let mut mapping = BTreeMap::new();
        let mut exits = vec![];
        for &b in &outgoing[part] {
            let link = (1..)
                .map(|n| format!("next_chapter{b}_{n}"))
                .find(|s| !positions.contains_key(s.as_str()))
                .context("缺少可用的步骤编号")?;
            mapping.insert(
                nodes[starts[b]]["id"]
                    .as_str()
                    .context("步骤缺少编号")?
                    .to_owned(),
                link.clone(),
            );
            exits.push(json!({"id":link,"type":"end","next_script":ids[b]}));
        }
        for n in &mut body {
            retarget(n, &mapping);
        }
        body.extend(exits);
        if part > 0 {
            let target = nodes[range.start]["id"].as_str().context("入口缺少编号")?;
            let mut setup = preview::chapter_prelude(story, target);
            if part == 1 {
                index = setup.len();
            }
            setup.extend(body);
            body = setup;
            chapter["title"] = json!(format!(
                "{} · {}",
                story["title"].as_str().unwrap_or(current),
                key(if part == 1 {
                    "split.part"
                } else {
                    "split.after"
                })
            ));
        }
        chapter["start"] = body.first().context("不能创建空章节")?["id"].clone();
        chapter["nodes"] = Value::Array(body);
        restrict(&mut chapter);
        authoring::validate_sections(&chapter)?;
        compile_with_assets(p, &chapter)?;
        chapters.push(chapter);
    }
    let title = chapters[1]["title"].as_str().unwrap_or("").to_owned();
    Ok(Plan {
        rev,
        original: current.into(),
        title,
        index,
        chapters,
        crossings,
        internal,
        start: nodes[first]["id"].as_str().unwrap_or("").into(),
        returns: nodes
            .get(end)
            .and_then(|n| n["id"].as_str())
            .unwrap_or("—")
            .into(),
    })
}

impl App {
    pub(super) fn split_action(&mut self, ui: &mut egui::Ui) {
        if ui.button(key("split.title")).clicked() {
            ui.close();
            self.track();
            self.flush();
            match build(
                &self.project,
                &self.current,
                &self.selected_indices(),
                self.document_revision,
            ) {
                Ok(plan) => self.split = Some(plan),
                Err(e) => self.error = Some(crate::error_ui::capture(e)),
            }
        }
    }
    pub(super) fn split_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut plan) = self.split.take() else {
            return;
        };
        let mut commit = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::new("chapter-split"))
            .frame(crate::shell::dialog_frame_for(ctx))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 72.).clamp(280., 560.));
                cancel = crate::shell::dialog_header(ui, &key("split.title"));
                ui.text_edit_singleline(&mut plan.title);
                ui.label(format!(
                    "{} → {}   ·   {} {}",
                    plan.start,
                    plan.returns,
                    plan.internal,
                    key("split.inner")
                ));
                ui.small(key("split.rule"));
                for chapter in &plan.chapters {
                    ui.label(format!(
                        "{}  ·  {}  ·  {} {}",
                        chapter["id"],
                        chapter["start"],
                        chapter["nodes"].as_array().map_or(0, Vec::len),
                        key("split.nodes")
                    ));
                }
                egui::ScrollArea::vertical()
                    .max_height(ctx.content_rect().height() * 0.33)
                    .show(ui, |ui| {
                        for route in &plan.crossings {
                            ui.label(route);
                        }
                    });
                ui.horizontal(|ui| {
                    commit = ui
                        .add_enabled(
                            !plan.title.trim().is_empty() && plan.title.chars().count() <= 80,
                            egui::Button::new(key("split.confirm")),
                        )
                        .clicked();
                    cancel |= ui.button(tr("取消")).clicked();
                });
            });
        if commit {
            self.track();
            if self.document_revision != plan.rev || self.current != plan.original {
                self.error = Some(key("review.changed"));
                return;
            }
            plan.chapters[1]["title"] = json!(plan.title.trim());
            self.flush();
            self.current = plan.chapters[1]["id"]
                .as_str()
                .unwrap_or(&self.current)
                .to_owned();
            for c in plan.chapters {
                if let Some(id) = c["id"].as_str() {
                    self.project.stories.insert(id.to_owned(), c);
                }
            }
            self.selected = plan.index;
            self.multiselect.clear();
            self.track();
            self.flush();
            self.refresh_full_problems();
        } else if !cancel && !modal.should_close() {
            self.split = Some(plan);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn split_preserves_custom_flags_on_both_incoming_routes() {
        let mut project = Project::new();
        let story = json!({"id":"main","story_schema":2,"start":"pick","nodes":[
            {"id":"pick","type":"choice","options":[{"text":"左","goto":"left"},{"text":"右","goto":"right"}]},
            {"id":"left","type":"custom_flag","key":"钥匙","op":"set","value":1,"goto":"join"},
            {"id":"right","type":"custom_flag","key":"钥匙","op":"set","value":2,"goto":"join"},
            {"id":"join","type":"say","mode":"narrative","text":"汇合"},
            {"id":"check","type":"custom_flag_check","key":"钥匙","op":"==","value":2,"success":"yes","failure":"no"},
            {"id":"yes","type":"end"},
            {"id":"no","type":"end"}
        ]});
        project.stories.insert("main".into(), story.clone());
        let cases = json!([
            {"name":"left","story":"main","actions":{"choices":[{"node":"pick","option":0}]},"assert":{"reaches_node":"no","custom_flags":{"钥匙":1}}},
            {"name":"right","story":"main","actions":{"choices":[{"node":"pick","option":1}]},"assert":{"reaches_node":"yes","custom_flags":{"钥匙":2}}}
        ]);
        project.stories.get_mut("main").unwrap()["_editor"] = json!({"tests":cases});
        let check = |p: &Project| {
            let all:Vec<_> = p.stories.values()
                .flat_map(|s| s["_editor"]["tests"].as_array().into_iter().flatten().cloned())
                .collect();
            assert_eq!(all.len(), 2);
            let runs = lom_core::analysis::run_story_tests(&p.stories, &Value::Array(all)).unwrap();
            for row in runs.as_array().unwrap() {
                assert_eq!(row["status"], "pass", "{row}");
            }
        };
        check(&project);
        let plan = build(&project, "main", &[3, 4, 5, 6], 0).unwrap();
        for chapter in plan.chapters {
            project.stories.insert(chapter["id"].as_str().unwrap().into(), chapter);
        }
        check(&project);
        let dir = lom_core::workdir::create().unwrap();
        let path = dir.path().join("split.lommod");
        project.export(&path).unwrap();
        check(&Project::open(&path).unwrap());
        assert!(preview::build_playtest_prelude(&story, "join")
            .iter().any(|n| n["type"] == "custom_flag"));
    }

    #[test]
    fn split_two_hundred_and_one_only_allows_intact_incoming_edges() {
        let mut p = Project::new();
        let mut ns:Vec<_>=(1..=501).map(|i|json!({"id":format!("n{i}"),"type":"say","mode":"narrative","text":format!("雨{i}")})).collect();
        ns.push(json!({"type":"end","id":"last"}));
        ns[298] = json!({"id":"n299","type":"choice","options":[{"text":"答应","goto":"n300"},{"text":"拒绝","goto":"n501"}]});
        p.stories.insert(
            "main".into(),
            json!({"id":"main","story_schema":2,"start":"n1","nodes":ns}),
        );
        let selection = (299..500).collect::<Vec<_>>();
        let plan = build(&p, "main", &selection, 0).unwrap();
        assert_eq!(plan.chapters.len(), 3);
        assert_eq!(plan.internal, 200);
        let mut q = p.clone();
        for chapter in plan.chapters {
            q.stories
                .insert(chapter["id"].as_str().unwrap().into(), chapter);
        }
        let dir = lom_core::workdir::create().unwrap();
        let output = dir.path().join("split.lommod");
        q.export(&output).unwrap();
        let reopened = Project::open(&output).unwrap();
        assert_eq!(
            reopened.stories["chapter1"]["nodes"][plan.index + 200]["id"],
            "n500"
        );
        assert_eq!(reopened.stories["chapter2"]["nodes"][0]["id"], "n501");
        p.stories.get_mut("main").unwrap()["nodes"][298]["options"][1]["goto"] = json!("n411");
        let err = build(&p, "main", &selection, 0).err().unwrap().to_string();
        assert!(err.contains("n299") && err.contains("n411"));
        assert!(crate::error_ui::text(&err).contains("n299 → n411"));
        p.stories.get_mut("main").unwrap()["nodes"][0]["type"] = json!("native_action");
        let err = build(&p, "main", &selection, 0).err().unwrap().to_string();
        assert!(crate::error_ui::text(&err).contains("n1"));
    }
}
