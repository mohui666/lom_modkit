//! Rebase only changes whose old and new dialogue anchors are explicit.
//! Raw native edits, competing return edges and deletions must be resolved by
//! the author. They cannot be silently lost by rebuilding the updated chapter.
use super::*;
use crate::i18n::key;
use anyhow::{ensure, Result};
use lom_core::{
    patch_context::{self as context, Anchor, Candidate},
    vanilla_import as original, vanilla_patch,
};
use std::sync::mpsc;

#[derive(Clone)]
enum Change {
    Patch(usize),
    Remap(String),
    Fields {
        set: BTreeMap<String, Value>,
        remove: Vec<String>,
    },
    Block {
        before: bool,
        steps: Vec<Value>,
        old_return: String,
    },
}
struct Row {
    old: Anchor,
    changes: Vec<Change>,
    summary: Vec<String>,
    options: Vec<Candidate>,
    selected: Option<usize>,
}
struct Plan {
    chapter: String,
    source: String,
    sites: Vec<Anchor>,
    rows: Vec<Row>,
    base: Value,
}
fn as_id(n: &Value) -> Result<&str> {
    n["id"].as_str().context("章节步骤缺少 ID")
}
fn list(s: &Value) -> Result<&Vec<Value>> {
    s["nodes"].as_array().context("章节没有步骤")
}
fn say_positions(s: &Value, sites: &[Anchor]) -> BTreeMap<usize, usize> {
    let mut byte = 0;
    let mut result = BTreeMap::new();
    let mut cursor = 0;
    for (i, o) in s["vanilla_import"]["origins"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        byte += o["code"].as_str().unwrap_or("").len();
        while cursor < sites.len() && sites[cursor].start < byte {
            if o["node"]["type"] == "say" && sites[cursor].kind == "say" {
                result.insert(i, cursor);
            }
            cursor += 1;
        }
    }
    result
}
fn old_base(s: &Value) -> Result<(Value, Vec<Anchor>, BTreeMap<usize, usize>)> {
    let imported = original::parse(s)?.context("缺少旧版原文")?;
    ensure!(
        imported.schema == 2,
        "旧脚本未记录结构化分支，请先用旧版原文转换为可编辑章节"
    );
    let mut original = s.clone();
    let mut sites = context::catalog(&imported.source(), &BTreeMap::new());
    let positions = say_positions(s, &sites);
    original["nodes"] = json!(imported
        .origins
        .iter()
        .enumerate()
        .map(|(i, origin)| {
            let mut n = origin.node.clone();
            n["_editor"]["vanilla_origin"] = json!(i);
            if let Some(&j) = positions.get(&i) {
                if let Some(line) = n["text"].as_str() {
                    sites[j].line = line.to_owned();
                }
                if let Some(speaker) = n["character"].as_str() {
                    sites[j].speaker = speaker.to_owned();
                }
            }
            n
        })
        .collect::<Vec<_>>());
    for i in 0..sites.len() {
        if i > 0 {
            sites[i].before = sites[i - 1].line.clone();
        }
        if let Some(next) = sites.get(i + 1).map(|s| s.line.clone()) {
            sites[i].after = next;
        }
    }
    // Rewiring the last action of a branch deliberately updates origin.node.goto
    // to keep native playback intact. Only the stored source still carries the
    // original edge. Keep the recorded localized payloads and restore its edges.
    // VanillaRecognizer needs the localized values to classify GetStoryText
    // calls as say nodes. Reuse only keys that were resolved in the old import.
    let old_text: BTreeMap<_, _> = positions
        .values()
        .filter_map(|&i| {
            let a = sites.get(i)?;
            Some((a.key.clone()?, a.line.clone()))
        })
        .collect();
    let pristine = original::import(
        &imported.source(),
        as_id(s)?,
        s["title"].as_str().unwrap_or(""),
        &imported.target,
        &old_text,
    )
    .context("无法重建旧版分支，请检查原脚本")?;
    ensure!(
        list(&pristine)?.len() == list(&original)?.len(),
        "旧版节点结构已改变，无法安全映射原分支"
    );
    original["start"] = pristine["start"].clone();
    for (saved, parsed) in original["nodes"]
        .as_array_mut()
        .context("缺少旧版步骤")?
        .iter_mut()
        .zip(list(&pristine)?)
    {
        ensure!(
            saved["id"] == parsed["id"] && saved["type"] == parsed["type"],
            "旧版步骤 {} 无法与原脚本匹配，请先核对原版导入",
            saved["id"]
        );
        let obj = saved.as_object_mut().context("旧版步骤无效")?;
        for name in ["goto", "success", "failure"] {
            if let Some(v) = parsed.get(name) {
                obj.insert(name.to_owned(), v.clone());
            } else {
                obj.remove(name);
            }
        }
    }
    if list(s)?.iter().any(|n| {
        n["type"] == "native_action"
            && original::origin_index(n).is_none()
            && n["id"].as_str().is_some_and(|s| s.contains("_op"))
    }) {
        lom_core::native_instructions::split_imported_actions(&mut original);
    }
    Ok((original, sites, positions))
}
fn imported_edits(story: &Value) -> Result<Vec<(Anchor, Change, String)>> {
    let (base, sites, positions) = old_base(story)?;
    let old = list(&base)?;
    let nodes = list(story)?;
    let by_id = old
        .iter()
        .enumerate()
        .map(|(i, n)| Ok((as_id(n)?, i)))
        .collect::<Result<BTreeMap<_, _>>>()?;
    let mut at = 0;
    let mut index = 0;
    let mut changes = vec![];
    let mut redirects = BTreeMap::new();
    let mut originals = vec![];
    let localized: BTreeSet<_> = story["localization"]["translations"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .filter_map(|v| v.as_object())
        .flat_map(|o| o.keys())
        .filter_map(|k| {
            by_id.keys().copied().find(|id| {
                k.strip_prefix(id)
                    .is_some_and(|suffix| suffix.starts_with('.'))
            })
        })
        .collect();
    let anchor = |n: &Value| -> Result<Anchor> {
        let where_ = original::origin_index(n)
            .and_then(|i| positions.get(&i))
            .and_then(|&j| sites.get(j));
        where_.cloned().with_context(|| {
            format!(
                "步骤 {} 不对应可定位的原版对白，请先处理该处原生指令或分支",
                n["id"]
            )
        })
    };
    while at < nodes.len() {
        let n = &nodes[at];
        let id = as_id(n)?;
        if let Some(&which) = by_id.get(id) {
            ensure!(
                which == index,
                "原版步骤 {id} 前的顺序或节点数量已改变，请手动迁移结构修改"
            );
            originals.push((at, index));
            index += 1;
            at += 1;
            continue;
        }
        let start = at;
        while at < nodes.len() && !by_id.contains_key(as_id(&nodes[at])?) {
            at += 1;
        }
        let block = &nodes[start..at];
        let first = &nodes[start];
        let explicit = first["_editor"]["segment"]["before"].as_bool();
        let before = explicit.unwrap_or_else(|| {
            id.contains("_before")
                || start == 0
                || nodes[start - 1]["type"] != "say"
                    && nodes.get(at).is_some_and(|n| n["type"] == "say")
        });
        let host = if before {
            old.get(index)
        } else {
            index.checked_sub(1).and_then(|i| old.get(i))
        }
        .context("新增段落没有可用的原版落点")?;
        let owner = anchor(host)?;
        let local = block
            .iter()
            .filter_map(|r| r["id"].as_str())
            .collect::<BTreeSet<_>>();
        let mut exits = BTreeSet::new();
        for (offset, r) in block.iter().enumerate() {
            ensure!(
                !matches!(
                    r["type"].as_str(),
                    Some("raw" | "native_branch" | "native_action")
                ),
                "新增步骤 {} 依赖原生指令，请先核对局部变量与分支",
                r["id"]
            );
            exits.extend(
                lom_core::analysis::successors(story, start + offset)
                    .into_iter()
                    .filter(|k| !local.contains(k.as_str())),
            );
        }
        ensure!(
            exits.len() == 1,
            "新增段落 {id} 的返回位置不唯一，请核对所有出口 {exits:?}"
        );
        let old_return = exits.into_iter().next().context("没有段落出口")?;
        ensure!(
            by_id.contains_key(old_return.as_str()),
            "新增段落 {id} 的返回位置 {old_return} 不是原版步骤"
        );
        redirects.insert(id.to_owned(), old_return.clone());
        let description = block
            .iter()
            .map(|n| {
                n["text"]
                    .as_str()
                    .or_else(|| n["type"].as_str())
                    .unwrap_or("")
            })
            .collect::<Vec<_>>()
            .join(" → ");
        changes.push((
            owner,
            Change::Block {
                before,
                steps: block.to_vec(),
                old_return,
            },
            description,
        ));
    }
    ensure!(index == old.len(), "原版末尾有删除项，请先核对删除范围");
    let entry = story["start"].as_str().unwrap_or_default();
    ensure!(
        base["start"] == redirects.get(entry).map(String::as_str).unwrap_or(entry),
        "章节入口已被改写，无法自动迁移"
    );
    for (at, which) in originals {
        let n = &nodes[at];
        let original = &old[which];
        let id = as_id(n)?;
        let after = lom_core::analysis::successors(story, at)
            .into_iter()
            .map(|s| redirects.get(&s).cloned().unwrap_or(s))
            .collect::<BTreeSet<_>>();
        let expected = lom_core::analysis::successors(&base, which)
            .into_iter()
            .collect::<BTreeSet<_>>();
        ensure!(
            expected == after,
            "{id} 跳转已由 {expected:?} 改为 {after:?}，不能自动覆盖原版分支"
        );
        let mut left = original::comparable(original);
        let mut right = original::comparable(n);
        retarget(&mut right, &redirects);
        for step in [&mut left, &mut right] {
            if let Some(fields) = step.as_object_mut() {
                fields.remove("goto");
            }
        }
        if localized.contains(id) {
            changes.push((
                anchor(original)?,
                Change::Remap(id.to_owned()),
                key("migrate.translations"),
            ));
        }
        if left == right {
            continue;
        }
        let place = anchor(original)?;
        ensure!(n["type"] == "say", "原版步骤 {id} 的类型已改变，请手动确认");
        let set = right
            .as_object()
            .context("原版步骤无效")?
            .iter()
            .filter(|(k, v)| left.get(*k) != Some(*v))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect::<BTreeMap<_, _>>();
        let remove = left
            .as_object()
            .context("原版步骤无效")?
            .keys()
            .filter(|k| right.get(*k).is_none())
            .cloned()
            .collect::<Vec<_>>();
        let summary = serde_json::to_string(&set)?;
        changes.push((place, Change::Fields { set, remove }, summary));
    }
    Ok(changes)
}

fn splice_import(
    s: &mut Value,
    anchor: &str,
    before: bool,
    mut rows: Vec<Value>,
    old_return: &str,
) -> Result<()> {
    let nodes = list(s)?;
    let at = nodes
        .iter()
        .position(|n| n["id"] == anchor)
        .context("新落点不是可编辑的原版对白")?;
    let taken = nodes
        .iter()
        .filter_map(|r| r["id"].as_str())
        .collect::<BTreeSet<_>>();
    for r in &rows {
        ensure!(
            !taken.contains(as_id(r)?),
            "新原版已有相同步骤编号 {}，请先重命名新增段落",
            r["id"]
        );
    }
    let target = if before {
        anchor.to_owned()
    } else {
        let next = lom_core::analysis::successors(s, at);
        ensure!(next.len() == 1, "新位置没有唯一后续，请重新选择");
        next[0].clone()
    };
    let mapping = BTreeMap::from([(old_return.to_owned(), target.clone())]);
    for r in &mut rows {
        retarget(r, &mapping);
    }
    if let Some(first) = rows.first_mut() {
        if first["_editor"]["segment"].is_object() {
            first["_editor"]["segment"]["anchor"] = json!(anchor);
            first["_editor"]["segment"]["return_to"] = json!(target);
        }
    }
    if before {
        let start = as_id(rows.first().context("空段落")?)?.to_owned();
        let redirects = BTreeMap::from([(anchor.to_owned(), start.clone())]);
        if s["start"] == anchor {
            s["start"] = json!(start);
        }
        super::original_context::redirect_all(s, &redirects, None)?;
        s["nodes"]
            .as_array_mut()
            .context("无原版步骤")?
            .splice(at..at, rows);
    } else {
        steps::insert_nodes_after(s, at, rows)?;
    }
    Ok(())
}

impl Plan {
    fn from_source(
        story: &Value,
        source: String,
        translations: &BTreeMap<String, String>,
    ) -> Result<Self> {
        let sites = context::catalog(&source, translations);
        let chapter = as_id(story)?.to_owned();
        let mut rows: Vec<Row> = vec![];
        let mut add = |old: Anchor, change: Change, summary: String| {
            if let Some(row) = rows.iter_mut().find(|row| row.old == old) {
                row.changes.push(change);
                row.summary.push(summary);
            } else {
                let options = context::rank(&old, &sites);
                rows.push(Row {
                    old,
                    changes: vec![change],
                    summary: vec![summary],
                    options,
                    selected: None,
                });
            }
        };
        let base = if let Some(patch) = vanilla_patch::parse(story)? {
            let snapshots = context::saved(story);
            for (i, e) in patch.edits.iter().enumerate() {
                let old = snapshots
                    .iter()
                    .find(|a| a.matches(e))
                    .cloned()
                    .unwrap_or_else(|| Anchor::legacy(e));
                let summary = [
                    e.before.as_str(),
                    e.text.as_deref().unwrap_or(""),
                    e.after.as_str(),
                ]
                .into_iter()
                .filter(|x| !x.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
                add(old, Change::Patch(i), summary);
            }
            for menu in &patch.menus {
                ensure!(
                    source
                        .match_indices(&menu.find)
                        .nth(menu.occurrence.saturating_sub(1))
                        .is_some(),
                    "原版议题菜单已变化，请在议题面板中重选菜单"
                );
            }
            story.clone()
        } else {
            for (old, change, summary) in imported_edits(story)? {
                add(old, change, summary);
            }
            let target = original::target(story).context("找不到原版章节")?;
            let mut base = original::import(
                &source,
                &chapter,
                story["title"].as_str().unwrap_or(""),
                target,
                translations,
            )?;
            lom_core::native_instructions::split_imported_actions(&mut base);
            for (k, v) in story.as_object().context("原章节无效")? {
                if !matches!(
                    k.as_str(),
                    "start" | "nodes" | "vanilla_import" | "vanilla_patch"
                ) {
                    base[k] = v.clone();
                }
            }
            base
        };
        ensure!(!rows.is_empty(), "当前章节没有待迁移的原句或插入段落");
        Ok(Self {
            chapter,
            source,
            sites,
            rows,
            base,
        })
    }
    fn confirm_unique(&mut self) {
        let mut counts = BTreeMap::<usize, usize>::new();
        for row in &self.rows {
            if let Some(i) = row.selected {
                *counts.entry(i).or_default() += 1;
            } else if let [c] = row.options.as_slice() {
                *counts.entry(c.index).or_default() += 1;
            }
        }
        for row in &mut self.rows {
            if let [c] = row.options.as_slice() {
                if row.selected.is_none() && c.strong && counts.get(&c.index) == Some(&1) {
                    row.selected = Some(c.index);
                }
            }
        }
    }
    fn complete(&self) -> bool {
        let mut used = BTreeSet::new();
        self.rows.iter().all(|row| {
            row.selected.is_some_and(|i| {
                i < self.sites.len() && self.sites[i].kind == row.old.kind && used.insert(i)
            })
        })
    }
    fn apply(&self) -> Result<Value> {
        ensure!(
            self.complete(),
            "请为每处改动选择一个不同的位置，包括未找到原句的项目"
        );
        let mut output = self.base.clone();
        let mut patch = vanilla_patch::parse(&output)?;
        let mut remap = BTreeMap::new();
        let positions = say_positions(&self.base, &self.sites);
        for row in &self.rows {
            let index = row.selected.context("未选落点")?;
            for change in &row.changes {
                if let Change::Patch(i) = change {
                    let edit = patch
                        .as_mut()
                        .and_then(|p| p.edits.get_mut(*i))
                        .context("补丁已变化")?;
                    self.sites[index].retarget(edit);
                    continue;
                }
                let step = positions
                    .iter()
                    .find_map(|(k, v)| (*v == index).then_some(*k))
                    .context("该原句不能独立编辑，请选择其他位置")?;
                let target = list(&output)?
                    .iter()
                    .position(|n| original::origin_index(n) == Some(step) && n["type"] == "say")
                    .context("新原句没有可编辑的落点")?;
                let id = as_id(&output["nodes"][target])?.to_owned();
                if output["_editor"]["source_view"].is_object() {
                    let v = &mut output["_editor"]["source_view"];
                    let anchored = matches!(change,Change::Block{steps,..} if steps.first().is_some_and(|n|n["_editor"]["segment"]["anchor"].is_string()&&n["_editor"]["segment"]["anchor"]==v["anchor"]));
                    if anchored
                        || v["find"] == row.old.find && v["occurrence"] == row.old.occurrence
                    {
                        v["anchor"] = json!(id);
                        v["selected"] = json!(index);
                        v["find"] = json!(self.sites[index].find);
                        v["occurrence"] = json!(self.sites[index].occurrence);
                    }
                }
                match change {
                    Change::Block {
                        before,
                        steps,
                        old_return,
                    } => splice_import(&mut output, &id, *before, steps.clone(), old_return)?,
                    Change::Fields { set, remove } => {
                        let o = output["nodes"][target]
                            .as_object_mut()
                            .context("目标步骤不可编辑")?;
                        for k in remove {
                            o.remove(k);
                        }
                        o.extend(set.clone());
                    }
                    Change::Remap(old) => {
                        remap.insert(old.as_str(), id);
                    }
                    Change::Patch(_) => {}
                }
            }
        }
        if let Some(p) = patch {
            vanilla_patch::apply(&self.source, &p.edits)?;
            output["vanilla_patch"] = json!(p);
            context::remember(&mut output, &p.edits, &self.sites, true);
        } else {
            if let Some(translations) = output
                .get_mut("localization")
                .and_then(|l| l.get_mut("translations"))
                .and_then(Value::as_object_mut)
            {
                for catalog in translations.values_mut().filter_map(Value::as_object_mut) {
                    let entries = std::mem::take(catalog);
                    for (k, v) in entries {
                        let new = remap
                            .iter()
                            .find_map(|(&old, id)| {
                                k.strip_prefix(old)
                                    .filter(|suffix| suffix.starts_with('.'))
                                    .map(|suffix| format!("{id}{suffix}"))
                            })
                            .unwrap_or(k);
                        ensure!(
                            catalog.insert(new.clone(), v).is_none(),
                            "译文键冲突 {new}，请先核对本地化内容"
                        );
                    }
                }
            }
            lom_core::native_flow::refresh_branch_labels(&mut output);
        }
        lom_core::validate::validate_story(&output)?;
        Ok(output)
    }
    fn save(&self, p: &Project, folder: &Path) -> Result<PathBuf> {
        // Always create a fresh directory, including when the old document is
        // an unsaved project, a standalone JSON or an archive opened in place.
        ensure!(
            !folder.try_exists()?,
            "目标已存在。请选择一个新的工程目录，原工程将保持不变"
        );
        let parent = folder
            .parent()
            .context("请选择新工程所在的目录")?
            .canonicalize()?;
        if let Some(src) = p.source.as_ref().filter(|s| s.is_dir()) {
            ensure!(
                !parent.starts_with(src.canonicalize()?),
                "新工程不能放在原工程内"
            );
        }
        let mut copy = p.clone();
        copy.stories.insert(self.chapter.clone(), self.apply()?);
        let dir = lom_core::workdir::create()?;
        let verify = dir.path().join("check.lommod");
        let probe = copy.export(&verify)?;
        Project::open(&probe).context("迁移检查包无法重开")?;
        std::fs::create_dir(folder)?;
        copy.save_to(folder)?;
        let reopened = Project::open(folder)?;
        ensure!(
            reopened.stories == copy.stories,
            "迁移副本重新打开后章节不一致"
        );
        std::fs::create_dir_all(folder.join("build"))?;
        let packaged = reopened.export(&folder.join("build").join(format!(
            "{}.lommod",
            reopened.manifest["id"].as_str().unwrap_or("mod")
        )))?;
        let checked = Project::open(&packaged)?;
        ensure!(
            checked.manifest["campaign_id"] == p.manifest["campaign_id"]
                && checked.stories.contains_key(&self.chapter),
            "迁移后工程身份或章节异常"
        );
        Ok(packaged)
    }
}
fn read_current(game: &Path, story: &Value) -> Result<Plan> {
    let target = original::target(story).context("请选择原版补丁或整章导入")?;
    let data = lom_core::game_story::Stories::open(game, true)?;
    let source = data
        .sources
        .into_iter()
        .find_map(|(k, v)| k.eq_ignore_ascii_case(target).then_some(v))
        .with_context(|| format!("当前游戏已没有章节 {target}"))?;
    let translations = lom_core::game_story::translations(game, &source)?;
    Plan::from_source(story, source, &translations)
}
fn display(ui: &mut egui::Ui, a: &Anchor) {
    ui.weak(&a.before);
    ui.strong(&a.line);
    ui.weak(&a.after);
    ui.small(format!(
        "{}  #{}  {}  {}",
        a.key.as_deref().unwrap_or(""),
        a.occurrence,
        a.speaker,
        a.branch
    ));
}
pub(super) struct Dialog {
    rev: u64,
    receiver: Option<mpsc::Receiver<Result<Plan, String>>>,
    plan: Option<Plan>,
    error: Option<String>,
}
impl App {
    pub(super) fn begin_migration(&mut self, ctx: &egui::Context) {
        self.track();
        self.flush();
        let story = self.story().clone();
        let game = self.tools_panel.game_directory();
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = read_current(&game, &story).map_err(crate::error_ui::capture);
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        self.migration = Some(Dialog {
            rev: self.document_revision,
            receiver: Some(rx),
            plan: None,
            error: None,
        });
    }
    pub(super) fn migration_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.migration.take() else {
            return;
        };
        if let Some(rx) = d.receiver.as_ref() {
            match rx.try_recv() {
                Ok(value) => {
                    d.receiver = None;
                    match value {
                        Ok(plan) => d.plan = Some(plan),
                        Err(e) => d.error = Some(e),
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100))
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    d.receiver = None;
                    d.error = Some(key("migrate.disconnected"));
                }
            }
        }
        let mut saved = None;
        let mut close = false;
        let modal = egui::Modal::new(egui::Id::new("original-rebase")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 80.).clamp(320., 1080.));
            ui.heading(key("migrate.title"));
            ui.label(key("migrate.hint"));
            if d.receiver.is_some() {
                ui.spinner();
            }
            if let Some(message) = d.error.as_ref() {
                ui.colored_label(ui.visuals().error_fg_color, message);
            }
            if let Some(plan) = d.plan.as_mut() {
                ui.horizontal_wrapped(|ui| {
                    if ui.button(key("migrate.batch")).clicked() {
                        plan.confirm_unique();
                    }
                    ui.label(format!(
                        "{} / {}",
                        plan.rows.iter().filter(|r| r.selected.is_some()).count(),
                        plan.rows.len()
                    ));
                });
                egui::ScrollArea::vertical()
                    .max_height(ctx.content_rect().height() * 0.58)
                    .show(ui, |ui| {
                        for (i, row) in plan.rows.iter_mut().enumerate() {
                            ui.push_id(i, |ui| {
                                ui.separator();
                                ui.columns(3, |cols| {
                                    cols[0].strong(key("migrate.before"));
                                    display(&mut cols[0], &row.old);
                                    let ui = &mut cols[1];
                                    ui.strong(key("migrate.after"));
                                    if row.options.is_empty() {
                                        ui.colored_label(
                                            ui.visuals().warn_fg_color,
                                            key("migrate.missing"),
                                        );
                                    } else if row.options.len() > 1 {
                                        ui.weak(key("migrate.ambiguous"));
                                    }
                                    for c in row.options.iter().take(6) {
                                        let a = &plan.sites[c.index];
                                        let label =
                                            format!("#{}  {}  {}", c.index + 1, a.speaker, a.line);
                                        ui.selectable_value(
                                            &mut row.selected,
                                            Some(c.index),
                                            label,
                                        );
                                    }
                                    crate::forms::SearchCombo::from_id_salt("new-landing")
                                        .width(ui.available_width())
                                        .selected_text(key("migrate.select"))
                                        .show_ui(ui, |ui, query| {
                                            for (j, a) in plan
                                                .sites
                                                .iter()
                                                .enumerate()
                                                .filter(|(_, a)| a.kind == row.old.kind)
                                            {
                                                let label = format!(
                                                    "#{}  {}  {}  {}",
                                                    j + 1,
                                                    a.speaker,
                                                    a.branch,
                                                    a.line
                                                );
                                                if crate::forms::resource_matches(
                                                    a.key.as_deref().unwrap_or(""),
                                                    &label,
                                                    query,
                                                ) && ui
                                                    .selectable_value(
                                                        &mut row.selected,
                                                        Some(j),
                                                        label,
                                                    )
                                                    .clicked()
                                                {
                                                    ui.close();
                                                }
                                            }
                                        });
                                    if let Some(idx) = row
                                        .selected
                                        .or_else(|| row.options.first().map(|x| x.index))
                                    {
                                        display(ui, &plan.sites[idx]);
                                    }
                                    cols[2].strong(key("migrate.changes"));
                                    for item in &row.summary {
                                        cols[2].label(item);
                                    }
                                });
                            });
                        }
                    });
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            plan.complete() && d.rev == self.document_revision,
                            egui::Button::new(key("migrate.save")),
                        )
                        .clicked()
                    {
                        if let Some(path) = self
                            .project_dialog()
                            .set_title(key("migrate.target"))
                            .save_file()
                        {
                            match plan.save(&self.project, &path) {
                                Ok(_) => saved = Some(path),
                                Err(error) => d.error = Some(crate::error_ui::capture(error)),
                            }
                        }
                    }
                    if !plan.complete() {
                        ui.weak(key("migrate.pending"));
                    }
                });
            }
            if ui.button(tr("取消")).clicked() {
                close = true;
            }
        });
        if let Some(path) = saved {
            self.status = format!("{}  {}", key("migrate.done"), path.display());
            self.request(Pending::Open(path), ctx);
        } else if !close && !modal.should_close() {
            self.migration = Some(d);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cue_fixture() -> (Project, String) {
        let source = r#"runwait(flowcharts.LoadView("temple_day"))
getvar(flowcharts.view, "ViewName").value="temple_day"
runblock(flowcharts.view, "view")
luamanager.PlayMusic("主題_001")
runwait(characters.LoadCharacterAsset("player"))
runwait(characters.LoadCharacterAsset("sister1"))
stage.show{character=characters.Get("player"),fromPosition="L1",toPosition="L1",facing="right",useDefaultSettings=false}
stage.show{character=characters.Get("sister1"),fromPosition="R1",toPosition="R1",facing="left",useDefaultSettings=false}
setsaydialog(saydialogs.character)
setcharacter(characters.Get("player"))
say("山雨未停。")
say("伞还你。")
say("难得天凉。")
setcharacter(characters.Get("sister1"))
say("你慢些。")
say("等等。")
say("再走几步。")
if true then
say("伞还你。")
say("从这里回去。")
else
say("另一条路。")
end
say("到了。")
"#;
        let mut s = original::import(source, "main", "接回", "DEMO", &BTreeMap::new()).unwrap();
        lom_core::native_instructions::split_imported_actions(&mut s);
        let label = as_id(
            list(&s)
                .unwrap()
                .iter()
                .filter(|n| n["text"] == "伞还你。")
                .nth(1)
                .unwrap(),
        )
        .unwrap()
        .to_string();
        let segment = json!({"story_schema":2,"id":"extra","start":"show","nodes":[
            {"id":"show","type":"show","character":"girl5","position":"M","portrait":"normal","facing":"left","fadeDuration":0},
            {"id":"night","type":"scene","view":"temple_night"},
            {"id":"music","type":"music","name":"傳奇_001"},
            {"id":"line","type":"say","mode":"character","character":"girl5","portrait":"normal","text":"有伞就借我。","auto_continue":true,"auto_wait_seconds":0.4},
            {"id":"plus","type":"affinity","character":"sister1","delta":2,"show_message":false},
            {"id":"gift","type":"flag","flag":"RAIN_HANDOFF"},
            {"id":"hide","type":"hide","character":"girl5","fadeDuration":0},
            {"id":"return","type":"end"}
        ]});
        let (mut inserted, at, _) =
            segment_insertion::insert_segment(s, &segment, &label, false).unwrap();
        inserted["_editor"]["source_view"] =
            json!({"target":"DEMO","filter":"伞还你","hit":1,"anchor":label,"scroll":133.0});
        let (ready, count) = original_context::with_restoration(&inserted, at).unwrap();
        assert!(count >= 2);
        let mut p = Project::new_vanilla_patch("DEMO").unwrap();
        p.stories.insert("main".into(), ready);
        (
            p,
            source.replacen(
                "say(\"山雨未停。\")",
                "say(\"窗外起了风。\")\nsay(\"山雨未停。\")",
                1,
            ),
        )
    }
    #[test]
    fn inserted_branch_survives_rebase_restores_only_the_stage_and_can_be_bypassed() {
        let (mut p, new) = cue_fixture();
        let temp = tempfile::tempdir().unwrap();
        let root = std::env::var_os("LOM_CONTEXT_OUT")
            .map(PathBuf::from)
            .unwrap_or_else(|| temp.path().to_owned());
        if root != temp.path() {
            std::fs::create_dir(&root).unwrap();
        }
        p.save_to(&root.join("before")).unwrap();
        let old = std::fs::read(root.join("before/story/main.json")).unwrap();
        let mut plan = Plan::from_source(&p.stories["main"], new, &BTreeMap::new()).unwrap();
        plan.confirm_unique();
        assert!(!plan.complete());
        assert_eq!(plan.rows.len(), 1);
        let best = plan.rows[0].options[0].index;
        assert_eq!(plan.sites[best].branch, "1");
        plan.rows[0].selected = Some(best);
        let pkg = plan.save(&p, &root.join("enabled")).unwrap();
        let enabled = Project::open(&root.join("enabled")).unwrap();
        let s = &enabled.stories["main"];
        let rows = list(s).unwrap();
        let i = rows
            .iter()
            .position(|n| n["_editor"]["segment"].is_object())
            .unwrap();
        let anchor = rows
            .iter()
            .enumerate()
            .filter(|(_, n)| n["text"] == "伞还你。")
            .nth(1)
            .unwrap()
            .0;
        assert_eq!(s["_editor"]["source_view"]["anchor"], rows[anchor]["id"]);
        assert_eq!(anchor + 1, i);
        let join = rows
            .iter()
            .position(|n| n["text"] == "从这里回去。")
            .unwrap();
        let start = original_context::previous_five(s, anchor).unwrap();
        assert_eq!(rows[start]["text"], "伞还你。");
        let mut disabled = enabled.clone();
        let off = original_context::toggle(s, i).unwrap();
        disabled.stories.insert("main".into(), off.clone());
        disabled.save_to(&root.join("disabled")).unwrap();
        disabled.export(&root.join("disabled.lommod")).unwrap();
        let pack = Project::open(&pkg).unwrap();
        let revived = original_context::toggle(&off, i).unwrap();
        for (story, count) in [(s, 1), (&pack.stories["main"], 1), (&off, 0), (&revived, 1)] {
            let target = as_id(&rows[join]).unwrap();
            let state = preview::simulate(story, target);
            assert_eq!(state["music"]["name"], "主題_001");
            assert_eq!(state["view"], "temple_day");
            assert!(state["actors"].get("girl5").is_none());
            for actor in ["player", "sister1"] {
                assert!(state["actors"].get(actor).is_some());
            }
            let walked = preview::route(story, target).unwrap();
            let used: Vec<_> = list(story)
                .unwrap()
                .iter()
                .filter(|n| walked.iter().any(|id| id == as_id(n).unwrap()))
                .collect();
            for k in ["affinity", "flag"] {
                assert_eq!(used.iter().filter(|n| n["type"] == k).count(), count);
            }
            assert_eq!(
                used.iter().filter(|n| n["text"] == "有伞就借我。").count(),
                count
            );
            assert!(!used.iter().any(|n| n["text"] == "另一条路。"));
        }
        assert_eq!(
            std::fs::read(root.join("before/story/main.json")).unwrap(),
            old
        );
        println!(
            "preview start {} anchor {} back {}",
            as_id(&rows[start]).unwrap(),
            as_id(&rows[anchor]).unwrap(),
            as_id(&rows[join]).unwrap()
        );
    }
    #[test]
    fn rebase_original_localization_keys_not_raw_native_actions() {
        let source="setsaydialog(saydialogs.narrative)\nsetcharacter(narrative)\nsay(luamanager.GetStoryText(\"K_001\"))\nsay(luamanager.GetStoryText(\"K_002\"))";
        let table = BTreeMap::from([
            ("K_001".into(), "山路难行".into()),
            ("K_002".into(), "第二句".into()),
        ]);
        let mut story = original::import(source, "main", "Test", "DEMO", &table).unwrap();
        let n = story["nodes"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|n| n["text"] == "第二句")
            .unwrap();
        n["text"] = json!("作者的改写");
        let new = format!("wait(0)\n{source}");
        let mut plan = Plan::from_source(&story, new, &table).unwrap();
        plan.confirm_unique();
        let result = plan.apply().unwrap();
        assert_eq!(
            result["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|n| n["text"] == "作者的改写")
                .count(),
            1
        );
    }

    #[test]
    #[ignore = "Local installation only. LOM_GAME_DIR and LOM_MIGRATION_OUT must point to a game and a new evidence directory."]
    fn installed_chapter_rebase() {
        let game = PathBuf::from(std::env::var_os("LOM_GAME_DIR").unwrap());
        let root = PathBuf::from(std::env::var_os("LOM_MIGRATION_OUT").unwrap());
        let data = lom_core::game_story::Stories::open(&game, true).unwrap();
        let mut chosen = None;
        let mut chapters: Vec<_> = data
            .sources
            .iter()
            .filter(|(_, s)| {
                s.contains("\"sister1\"")
                    && s.contains("\"player\"")
                    && s.contains("setcharacter")
                    && s.contains("stage.show")
                    && s.len() < 64000
            })
            .collect();
        chapters.sort_by_key(|(_, s)| (!s.contains("PlayMusic"), s.len()));
        let texts = chapters
            .iter()
            .map(|(_, s)| s.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let translations = lom_core::game_story::translations(&game, &texts).unwrap();
        for (target, source) in chapters {
            // A previous edition with a shifted native step, then the genuine
            // installed source. No game files or import digests are modified.
            let old = format!("wait(0)\n{source}");
            let mut story =
                original::import(&old, "main", "定位测试", target, &translations).unwrap();
            lom_core::native_instructions::split_imported_actions(&mut story);
            let nodes = list(&story).unwrap();
            let ids = nodes
                .iter()
                .enumerate()
                .filter(|(_, n)| n["type"] == "say")
                .map(|(i, _)| i)
                .collect::<Vec<_>>();
            let mut selection = None;
            for pair in ids.windows(2) {
                let i = pair[0];
                let j = pair[1];
                if !(nodes[i]["character"] == "player" || nodes[i]["character"] == "sister1")
                    || j - i > 13
                    || nodes[i + 1..j].iter().any(|n| n["type"] == "native_branch")
                {
                    continue;
                }
                let ops = nodes[i + 1..j]
                    .iter()
                    .flat_map(|n| n["operations"].as_array().into_iter().flatten())
                    .map(|op| crate::native_forms::call_name(&op["expression"]))
                    .collect::<Vec<_>>();
                if !ops.iter().all(|s| {
                    matches!(
                        s.as_str(),
                        "" | "characters.RestoreRotation"
                            | "characters.LoadCharacterPortrait"
                            | "setsaydialog"
                            | "setcharacter"
                    )
                }) || nodes[j]["character"].as_str().is_none()
                {
                    continue;
                }
                let id = as_id(&nodes[i]).unwrap();
                let state = preview::simulate(&story, id);
                if !state["actors"]["player"].is_object()
                    || !state["actors"]["sister1"].is_object()
                    || state["actors"]["girl5"].is_object()
                    || !state["view"].is_string()
                    || !state["music"]["name"].is_string()
                {
                    continue;
                }
                selection = Some(id.to_owned());
                break;
            }
            if let Some(anchor) = selection {
                chosen = Some((target.clone(), story, anchor));
                break;
            }
        }
        let (target, story, anchor) = chosen.expect("no pair of original lines");
        println!("Original chapter {target} simulated old version anchor {anchor}");
        let segment = json!({"story_schema":2,"id":"extra","start":"show","nodes":[
            {"id":"show","type":"show","character":"girl5","position":"M","portrait":"normal","facing":"left","fadeDuration":0},
            {"id":"line","type":"say","mode":"character","character":"girl5","portrait":"normal","text":"有伞就借我。","auto_continue":true,"auto_wait_seconds":0.5},
            {"id":"hide","type":"hide","character":"girl5","fadeDuration":0},
            {"id":"back","type":"end"}
        ]});
        let (inserted, _, _) =
            segment_insertion::insert_segment(story, &segment, &anchor, false).unwrap();
        let mut p = Project::new_vanilla_patch(&target).unwrap();
        p.stories.insert("main".into(), inserted);
        std::fs::create_dir(&root).unwrap();
        p.save_to(&root.join("previous")).unwrap();
        let old = std::fs::read(root.join("previous/story/main.json")).unwrap();
        let mut plan = read_current(&game, &p.stories["main"]).unwrap();
        plan.confirm_unique();
        if !plan.complete() {
            let rows = &mut plan.rows;
            let best = rows[0].options[0].index;
            assert_eq!(rows[0].old.key, plan.sites[best].key);
            assert_eq!(rows[0].old.line, plan.sites[best].line);
            rows[0].selected = Some(best);
        }
        let package = plan.save(&p, &root.join("migrated")).unwrap();
        let pkg = Project::open(&package).unwrap();
        let rows = list(&pkg.stories["main"]).unwrap();
        let i = rows
            .iter()
            .position(|n| n["_editor"]["segment"].is_object())
            .unwrap();
        let next = rows
            .iter()
            .skip(i + 4)
            .find(|n| n["type"] == "say")
            .unwrap();
        let m = &rows[i]["_editor"]["segment"];
        assert_ne!(m["anchor"], anchor);
        assert_eq!(
            rows.iter().filter(|v| v["text"] == "有伞就借我。").count(),
            1
        );
        let info = json!({"target":target,"anchor":m["anchor"],"back":m["return_to"],"next":next["id"],"speaker":next["character"],"package":package});
        println!("{info}");
        std::fs::write(root.join("target.json"), info.to_string()).unwrap();
        assert_eq!(
            old,
            std::fs::read(root.join("previous/story/main.json")).unwrap()
        );
    }
    #[test]
    fn older_patch_matching_twice_needs_manual_selection_and_the_source_never_changes() {
        let mut p = Project::new_vanilla_patch("DEMO").unwrap();
        let s = p.stories.get_mut("main").unwrap();
        s["vanilla_patch"]["edits"] =
            json!([{"kind":"say","find":"say(\"还伞\")","occurrence":1,"after":"再会。"}]);
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old");
        p.save_to(&old).unwrap();
        let before = std::fs::read(old.join("story/main.json")).unwrap();
        let source = "say(\"还伞\")\nsay(\"其他\")\nsay(\"还伞\")\nsay(\"明天见\")";
        let mut plan =
            Plan::from_source(&p.stories["main"], source.into(), &BTreeMap::new()).unwrap();
        plan.confirm_unique();
        assert!(!plan.complete());
        plan.rows[0].selected = Some(2);
        assert!(plan.save(&p, &old).is_err());
        let package = plan.save(&p, &dir.path().join("copy")).unwrap();
        let reopened = Project::open(&package).unwrap();
        let patch = vanilla_patch::parse(&reopened.stories["main"])
            .unwrap()
            .unwrap();
        let lua = vanilla_patch::apply(source, &patch.edits).unwrap();
        assert_eq!(lua.matches("再会。").count(), 1);
        assert!(lua.find("再会。").unwrap() > lua.find("其他").unwrap());
        assert_eq!(patch.edits[0].occurrence, 2);
        assert_eq!(std::fs::read(old.join("story/main.json")).unwrap(), before);
    }
    #[test]
    fn moved_lines_keep_translations_even_when_ids_shift_over_one_another() {
        let old = "setsaydialog(saydialogs.narrative)\nsetcharacter(narrative)\nsay(\"初夏\")\nsay(\"记得带伞\")\nsay(\"别等了\")\n";
        let mut s = original::import(old, "main", "Test", "DEMO", &BTreeMap::new()).unwrap();
        let pair = [("初夏", "Summer"), ("记得带伞", "Rain")];
        for (line, translated) in pair {
            let id = as_id(
                list(&s)
                    .unwrap()
                    .iter()
                    .find(|r| r["text"] == line)
                    .unwrap(),
            )
            .unwrap()
            .to_owned();
            s["localization"]["default_locale"] = json!("chs");
            s["localization"]["translations"]["ja"][format!("{id}.text")] = json!(translated);
        }
        let new = old.replacen("say(\"初夏\")", "say(\"序言\")\nsay(\"初夏\")", 1);
        let mut plan = Plan::from_source(&s, new, &BTreeMap::new()).unwrap();
        plan.confirm_unique();
        assert!(plan.complete());
        let updated = plan.apply().unwrap();
        for (line, translated) in pair {
            let id = as_id(
                list(&updated)
                    .unwrap()
                    .iter()
                    .find(|r| r["text"] == line)
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(
                updated["localization"]["translations"]["ja"][format!("{id}.text")],
                translated
            );
        }
    }
    #[test]
    fn new_edition_reuses_only_the_targeted_branch_and_its_continuation() {
        let old="setsaydialog(saydialogs.narrative)\nsetcharacter(narrative)\nif checkpointmanager.Condition(\"OUTER\") then\nsay(\"左支原句\")\nelse\nsay(\"右支原句\")\nend\nsay(\"汇合\")\n";
        let new = old.replace(
            "if checkpointmanager",
            "say(\"序言\")\nif checkpointmanager",
        );
        let segment = json!({"id":"extra","story_schema":2,"start":"line","nodes":[
            {"id":"line","type":"say","text":"只在左支播放一次","mode":"narrative"},{"id":"back","type":"end"}]});
        for before in [false, true] {
            let mut original =
                original::import(old, "main", "Test", "DEMO", &BTreeMap::new()).unwrap();
            lom_core::native_instructions::split_imported_actions(&mut original);
            let anchor = list(&original)
                .unwrap()
                .iter()
                .find(|n| n["text"] == "左支原句")
                .unwrap()["id"]
                .as_str()
                .unwrap()
                .to_string();
            let (s, _, _) =
                segment_insertion::insert_segment(original, &segment, &anchor, before).unwrap();
            let mut plan = Plan::from_source(&s, new.clone(), &BTreeMap::new()).unwrap();
            // 左支原句 and 右支原句 differ by one character. Even when the correct
            // branch ranks first, a second plausible line needs author approval.
            plan.confirm_unique();
            assert_eq!(plan.rows.len(), 1);
            assert_eq!(plan.rows[0].options.len(), 2);
            assert!(!plan.complete());
            let best = plan.rows[0].options[0].index;
            assert_eq!(plan.sites[best].line, "左支原句");
            plan.rows[0].selected = Some(best);
            assert!(plan.complete());
            let updated = plan.apply().unwrap();
            let nodes = list(&updated).unwrap();
            let inserted = nodes
                .iter()
                .position(|n| n["text"] == "只在左支播放一次")
                .unwrap();
            assert_eq!(
                nodes
                    .iter()
                    .filter(|n| n["text"] == "只在左支播放一次")
                    .count(),
                1
            );
            let left = nodes.iter().position(|n| n["text"] == "左支原句").unwrap();
            let right = nodes.iter().position(|n| n["text"] == "右支原句").unwrap();
            let merge = nodes.iter().position(|n| n["text"] == "汇合").unwrap();
            let exits = |i| lom_core::analysis::successors(&updated, i);
            let join = merge - 1;
            assert_eq!(nodes[join]["type"], "native_action");
            assert_eq!(nodes[join]["operations"], json!([]));
            assert_eq!(exits(join), [as_id(&nodes[merge]).unwrap()]);
            assert_eq!(exits(right), [as_id(&nodes[join]).unwrap()]);
            assert_eq!(
                exits(inserted + 1),
                [as_id(&nodes[if before { left } else { join }]).unwrap()]
            );
            if !before {
                assert_eq!(exits(left), [as_id(&nodes[inserted]).unwrap()]);
            }
            let mut p = Project::new_vanilla_patch("DEMO").unwrap();
            p.stories.insert("main".into(), updated.clone());
            let temp = tempfile::tempdir().unwrap();
            let path = p.export(&temp.path().join("updated.lommod")).unwrap();
            let reopened = Project::open(&path).unwrap();
            assert_eq!(reopened.stories["main"]["nodes"], updated["nodes"]);
        }
    }
}
