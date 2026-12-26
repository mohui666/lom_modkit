//! Edit one outgoing field, including when two options share a destination.
use super::*;
use crate::i18n::key;
use anyhow::{ensure, Result};

#[derive(Debug, Clone)]
pub(super) struct Port {
    pub(super) path: String,
    pub(super) label: String,
    pub(super) target: String,
}
pub(super) fn ports(story: &Value, i: usize) -> Vec<Port> {
    let node = &story["nodes"][i];
    let mut ports = vec![];
    let mut add = |path: String, label: String| {
        if let Some(to) = node.pointer(&path).and_then(Value::as_str) {
            ports.push(Port {
                path,
                label,
                target: to.to_owned(),
            });
        }
    };
    for (k, l) in [
        ("goto", "跳转"),
        ("win", "胜利"),
        ("lose", "失败"),
        ("draw", "僵持"),
        ("success", "条件成立"),
        ("failure", "条件不成立"),
        ("resume_node", "下一步"),
    ] {
        if node[k].is_string() {
            add(format!("/{k}"), tr(l));
        }
    }
    for group in ["options", "cases", "bands"] {
        if group == "cases" && node["source"] == "multiple" {
            continue;
        }
        for (row, choice) in node[group].as_array().into_iter().flatten().enumerate() {
            for k in ["goto", "goto_大成功", "goto_成功", "goto_失败"] {
                if !choice[k].is_string() {
                    continue;
                }
                let suffix = k.strip_prefix("goto_").map(tr).unwrap_or_default();
                let title = choice["text"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| {
                        format!(
                            "{} {}",
                            choice["op"].as_str().unwrap_or("≤"),
                            choice["value"]
                                .as_i64()
                                .or_else(|| choice["upper"].as_i64())
                                .unwrap_or((row + 1) as i64)
                        )
                    });
                add(
                    format!("/{group}/{row}/{k}"),
                    format!("{}. {title}  {suffix}", row + 1)
                        .trim_end()
                        .to_owned(),
                );
            }
        }
    }
    if lom_core::analysis::follows_next(node) {
        if let Some(n) = story["nodes"][i + 1]["id"].as_str() {
            ports.push(Port {
                path: String::new(),
                label: key("edge.next"),
                target: n.into(),
            });
        }
    }
    if node["type"] == "end" && node["resume_original"] == true && !node["resume_node"].is_string()
    {
        if let Some(target) = lom_core::analysis::successors(story, i).first() {
            ports.push(Port {
                path: "/resume_node".into(),
                label: key("edge.next"),
                target: target.clone(),
            });
        }
    }
    ports
}
pub(super) fn redirect(story: &mut Value, index: usize, port: &Port, target: &str) -> Result<()> {
    ensure!(
        ports(story, index)
            .iter()
            .any(|p| p.path == port.path && p.target == port.target),
        "去向已改变，请重新选择连线"
    );
    let mut rewired = story["nodes"][index].clone();
    if port.path.is_empty() {
        ensure!(
            rewired["type"] != "branch",
            "未命中条件的默认路线需在原位置插入"
        );
        rewired["goto"] = json!(target);
    } else if port.path == "/resume_node" {
        rewired["resume_node"] = json!(target);
    } else {
        *rewired
            .pointer_mut(&port.path)
            .context("对应的选项已被删除")? = json!(target);
    }
    lom_core::native_flow::preserve_rewired_action(story, index, &rewired);
    story["nodes"][index] = rewired;
    lom_core::native_flow::refresh_branch_labels(story);
    Ok(())
}
pub(super) fn splice(
    story: &Value,
    index: usize,
    port: &Port,
    mut block: Vec<Value>,
) -> Result<(Value, usize)> {
    let mut result = story.clone();
    ensure!(!block.is_empty(), "请先添加至少一个演出步骤");
    ensure!(
        story.get("vanilla_patch").is_none()
            && story.get("vanilla_import").is_none_or(|v| v["schema"] == 2),
        "此章节不支持结构化插入"
    );
    let mut used: BTreeSet<String> = story["nodes"]
        .as_array()
        .context("章节没有步骤")?
        .iter()
        .filter_map(|n| n["id"].as_str().map(str::to_owned))
        .collect();
    ensure!(used.contains(&port.target), "原去向已不存在，请先修复");
    used.extend(lom_core::authoring_lab::parked_ids(story).map(str::to_owned));
    ensure!(
        ports(story, index)
            .iter()
            .any(|p| p.path == port.path && p.target == port.target),
        "连线已改变"
    );
    let mut serial = 1;
    for n in &mut block {
        let kind = n["type"].as_str().context("插入的步骤缺少类型")?;
        ensure!(
            lom_core::analysis::follows_next(n) || n["goto"].is_string(),
            "请选择能自动接回下一步的连续演出"
        );
        ensure!(
            !matches!(
                kind,
                "branch"
                    | "raw"
                    | "native_branch"
                    | "native_action"
                    | "block"
                    | "end"
                    | "choice"
                    | "dice"
                    | "free_trigger"
            ),
            "不能自动接回包含逻辑的片段"
        );
        lom_core::vanilla_import::check_inserted_gameplay(story, kind)?;
        let mut id = n["id"].as_str().unwrap_or("").to_owned();
        if id.is_empty() || !used.insert(id.clone()) {
            loop {
                id = format!("added{serial}");
                serial += 1;
                if used.insert(id.clone()) {
                    break;
                }
            }
        }
        n["id"] = json!(id);
        if let Some(o) = n.get_mut("_editor").and_then(Value::as_object_mut) {
            o.remove("vanilla_origin");
            o.remove("uid");
            o.remove("review_id");
        }
    }
    let mut continuation = json!(port.target);
    for n in block.iter_mut().rev() {
        n["goto"] = continuation;
        continuation = n["id"].clone();
    }
    let mut at = index + 1;
    if !port.path.is_empty() {
        redirect(
            &mut result,
            index,
            port,
            continuation.as_str().context("缺少步骤编号")?,
        )?;
        // Inserting after a conditional arm must preserve the distinct physical fallthrough.
        if lom_core::analysis::follows_next(&story["nodes"][index]) {
            let dest = story["nodes"][index + 1]["id"]
                .as_str()
                .context("缺少默认去向")?;
            let bridge = steps::continuation_step(&mut used, dest);
            block.insert(
                0,
                json!({"type":"wait","id":bridge["id"],"seconds":0,"goto":dest}),
            );
            at += 1;
        }
    }
    result["nodes"]
        .as_array_mut()
        .context("缺少步骤")?
        .splice(index + 1..index + 1, block);
    lom_core::native_flow::refresh_branch_labels(&mut result);
    Ok((result, at))
}

pub(super) struct Draft {
    script: String,
    source: usize,
    ports: Vec<Port>,
    chosen: usize,
    repair: bool,
    query: String,
    insert: Value,
    lines: String,
    multi: bool,
    rev: u64,
}
fn heading(catalog: &Catalog, ns: &[Value], i: usize) -> String {
    let n = &ns[i];
    format!(
        "{} · {}  {}  [{}]",
        i + 1,
        catalog.node_label(n),
        short(n["text"].as_str().unwrap_or(""), 32),
        n["id"].as_str().unwrap_or("")
    )
}
impl App {
    /// Palette and Ctrl+Enter share this decision. A branch cannot acquire
    /// a reachable line through a physical insert alone.
    pub(super) fn route_new_dialogue(&mut self, insert: &Value) -> bool {
        let story = self.story();
        if story.get("vanilla_import").is_some() || story.get("vanilla_patch").is_some() {
            return false;
        }
        let anchor = &story["nodes"][self.selected];
        if lom_core::authoring_lab::is_disabled(anchor) {
            self.error = Some(key("authoring.panel.inactive"));
            return true;
        }
        if lom_core::authoring_lab::simple_step(anchor) {
            return false;
        }
        let outgoing = ports(story, self.selected);
        if outgoing.is_empty()
            || outgoing.len() == 1
                && !matches!(anchor["type"].as_str(), Some("choice" | "dice" | "branch"))
        {
            return false;
        }
        self.begin_port_draft(self.selected, outgoing, false, insert.clone());
        true
    }

    fn begin_port(&mut self, index: usize, target: &str) {
        let ports: Vec<_> = ports(self.story(), index)
            .into_iter()
            .filter(|p| p.target == target)
            .collect();
        if ports.is_empty() {
            self.error = Some(key("edge.unavailable"));
            return;
        }
        let repair = !self.story()["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|n| n["id"] == target);
        let insert = json!({"type":"say","id":self.next_id("say"),"mode":"narrative","text":""});
        self.begin_port_draft(index, ports, repair, insert);
    }
    fn begin_port_draft(&mut self, index: usize, ports: Vec<Port>, repair: bool, insert: Value) {
        self.link_draft = Some(Draft {
            script: self.current.clone(),
            source: index,
            ports,
            chosen: 0,
            repair,
            query: String::new(),
            insert,
            lines: String::new(),
            multi: false,
            rev: self.document_revision,
        });
    }
    pub(super) fn broken_targets(&mut self, ui: &mut egui::Ui) {
        let mut action = None;
        let story = self.story();
        let Some(ns) = story["nodes"].as_array() else {
            return;
        };
        let Some(node) = ns.get(self.selected) else {
            return;
        };
        if !node["options"].is_array()
            && !node["cases"].is_array()
            && !node["bands"].is_array()
            && ![
                "goto",
                "win",
                "lose",
                "draw",
                "success",
                "failure",
                "resume_node",
            ]
            .iter()
            .any(|k| node[*k].is_string())
        {
            return;
        }
        let chapter = &self.current;
        let mut bad = BTreeSet::new();
        for port in ports(story, self.selected) {
            if !ns.iter().any(|n| n["id"] == port.target) && bad.insert(port.target.clone()) {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!(
                        "{chapter} / {} · {} → {}  {}",
                        node["id"].as_str().unwrap_or(""),
                        port.label,
                        port.target,
                        key("edge.missing")
                    ),
                );
                if ui.button(key("edge.repair")).clicked() {
                    action = Some(port.target);
                }
            }
        }
        if let Some(target) = action {
            self.begin_port(self.selected, &target);
        }
    }
    pub(super) fn flow_edit_dialog(&mut self, ctx: &egui::Context) {
        if let Some((from, to)) =
            ctx.data_mut(|d| d.remove_temp::<(String, String)>(egui::Id::new("flow-edit-request")))
        {
            if let Some(i) = self.story()["nodes"]
                .as_array()
                .and_then(|ns| ns.iter().position(|n| n["id"] == from))
            {
                self.begin_port(i, &to);
            }
        }
        let Some(mut draft) = self.link_draft.take() else {
            return;
        };
        if draft.script != self.current || draft.rev != self.document_revision {
            self.error = Some(key("review.changed"));
            return;
        }
        let Some(ns) = self.story()["nodes"].as_array() else {
            return;
        };
        let mut cancel = false;
        let mut fix = None;
        let mut add = None;
        let response = egui::Modal::new(egui::Id::new("edit-link"))
            .frame(crate::shell::dialog_frame_for(ctx))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 60.).clamp(280., 580.));
                cancel = crate::shell::dialog_header(
                    ui,
                    &key(if draft.repair {
                        "edge.repair"
                    } else {
                        "edge.insert"
                    }),
                );
                ui.strong(format!(
                    "{} / {}",
                    self.current,
                    heading(&self.catalog, ns, draft.source)
                ));
                egui::ScrollArea::vertical()
                    .id_salt("insert-ports")
                    .max_height(ctx.content_rect().height() * 0.18)
                    .show(ui, |ui| {
                        for (i, port) in draft.ports.iter().enumerate() {
                            ui.radio_value(
                                &mut draft.chosen,
                                i,
                                format!("{} → {}", port.label, port.target),
                            );
                        }
                    });
                ui.separator();
                if draft.repair {
                    ui.label(key("edge.hint"));
                    ui.text_edit_singleline(&mut draft.query);
                    let found: Vec<_> = ns
                        .iter()
                        .enumerate()
                        .filter_map(|(i, n)| {
                            let s = heading(&self.catalog, ns, i);
                            (s.contains(&draft.query)
                                || n["text"].as_str().is_some_and(|t| t.contains(&draft.query)))
                            .then_some((i, s))
                        })
                        .collect();
                    egui::ScrollArea::vertical()
                        .max_height(ctx.content_rect().height() * 0.45)
                        .show(ui, |ui| {
                            for (i, label) in found {
                                ui.push_id(i, |ui| {
                                    if i > 0 {
                                        ui.small(heading(&self.catalog, ns, i - 1));
                                    }
                                    if ui.link(label).clicked() {
                                        fix = ns[i]["id"].as_str().map(str::to_owned);
                                    }
                                    if i + 1 < ns.len() {
                                        ui.small(heading(&self.catalog, ns, i + 1));
                                    }
                                    ui.separator();
                                });
                            }
                        });
                } else {
                    ui.horizontal_wrapped(|ui| {
                        for kind in [
                            "say",
                            "wait",
                            "shock",
                            "music",
                            "sound",
                            "show",
                            "move",
                            "hide",
                            "camera",
                            "transition",
                            "mood",
                        ] {
                            if self.catalog.schema["NODE_SCHEMAS"][kind].is_null() {
                                continue;
                            }
                            if ui
                                .selectable_label(
                                    !draft.multi && draft.insert["type"] == kind,
                                    key(&format!("node.{kind}")),
                                )
                                .clicked()
                            {
                                draft.multi = false;
                                draft.insert = self.new_story_node(kind);
                            }
                        }
                        ui.selectable_value(&mut draft.multi, true, key("edge.lines"));
                    });
                    egui::ScrollArea::vertical()
                        .max_height(ctx.content_rect().height() * 0.47)
                        .show(ui, |ui| {
                            if draft.multi {
                                ui.text_edit_multiline(&mut draft.lines);
                            } else {
                                let ids = ns
                                    .iter()
                                    .filter_map(|n| n["id"].as_str().map(str::to_string))
                                    .collect::<Vec<_>>();
                                let stories =
                                    self.project.stories.keys().cloned().collect::<Vec<_>>();
                                self.catalog.node_form_in(
                                    ui,
                                    &mut draft.insert,
                                    &ids,
                                    &stories,
                                    self.story(),
                                );
                            }
                        });
                    if ui.button(key("edge.connect")).clicked() {
                        let mut block = if draft.multi {
                            draft
                                .lines
                                .lines()
                                .filter(|l| !l.trim().is_empty())
                                .map(|line| json!({"type":"say","mode":"narrative","text":line}))
                                .collect::<Vec<_>>()
                        } else {
                            vec![draft.insert.clone()]
                        };
                        for n in &mut block {
                            if let Some(o) = n.as_object_mut() {
                                o.remove("goto");
                            }
                        }
                        add = Some(block);
                    }
                }
                cancel |= ui.button(tr("取消")).clicked();
            });
        let port = &draft.ports[draft.chosen];
        if let Some(target) = fix {
            let mut story = self.story().clone();
            match redirect(&mut story, draft.source, port, &target) {
                Ok(()) => {
                    self.track();
                    self.flush();
                    self.project.stories.insert(self.current.clone(), story);
                    self.track();
                    self.flush();
                    self.refresh_full_problems();
                    self.status = key("edge.checked");
                }
                Err(e) => self.error = Some(crate::error_ui::capture(e)),
            }
        } else if let Some(block) = add {
            let result = splice(self.story(), draft.source, port, block).and_then(|(story, at)| {
                self.apply_story_edit(story)?;
                self.select_step(at, false, false);
                Ok(())
            });
            if let Err(e) = result {
                self.error = Some(crate::error_ui::capture(e));
                self.link_draft = Some(draft);
            }
        } else if !cancel && !response.should_close() {
            self.link_draft = Some(draft);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_structured_branch_keeps_its_other_arm() {
        let original=lom_core::vanilla_import::import(
            "setsaydialog(saydialogs.narrative)\nsetcharacter(narrative)\nif original then\nsay(\"真支原文\")\nelse\nsay(\"假支原文\")\nend\nsay(\"汇合原文\")\n",
            "main","原版分支","DEMO",&BTreeMap::new()
        ).unwrap();
        let i = original["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .position(|n| n["type"] == "native_branch")
            .unwrap();
        let branches = ports(&original, i);
        let port = branches.iter().find(|p| p.path == "/success").unwrap();
        let (new, at) = splice(
            &original,
            i,
            port,
            vec![json!({"type":"say","mode":"narrative","text":"答应后"})],
        )
        .unwrap();
        assert_eq!(new["nodes"][at]["goto"], port.target);
        assert_eq!(new["nodes"][i]["failure"], original["nodes"][i]["failure"]);
        let mut p = Project::new_vanilla_patch("DEMO").unwrap();
        p.stories.insert("main".into(), new);
        let temp = lom_core::workdir::create().unwrap();
        p.export(&temp.path().join("branch.lommod")).unwrap();
    }

    #[test]
    fn choose_one_of_two_edges_to_the_same_line() {
        let s = json!({"story_schema":2,"id":"main","start":"q","nodes":[{"type":"choice","id":"q","options":[{"text":"答应","goto":"end1"},{"text":"拒绝","goto":"end1"}]},{"type":"end","id":"end1"}]});
        let p = ports(&s, 0);
        assert_eq!(p.len(), 2);
        let (new, i) = splice(
            &s,
            0,
            &p[0],
            vec![json!({"type":"say","mode":"narrative","text":"加戏"})],
        )
        .unwrap();
        assert_eq!(new["nodes"][0]["options"][1], s["nodes"][0]["options"][1]);
        assert_eq!(new["nodes"][0]["options"][0]["goto"], new["nodes"][i]["id"]);
        assert_eq!(new["nodes"][i]["goto"], "end1");
        lom_core::validate::validate_story(&new).unwrap();
        let mut bad = s.clone();
        bad["nodes"][0]["options"][0]["goto"] = json!("gone");
        let pick = ports(&bad, 0).remove(0);
        redirect(&mut bad, 0, &pick, "end1").unwrap();
        assert_eq!(bad, s);
    }
}
