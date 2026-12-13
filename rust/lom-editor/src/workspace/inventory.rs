//! Explicit media inventory. Size and duplicate checks never mutate assets.
use super::*;
use crate::i18n::{key, message};
use anyhow::{ensure, Result};
use lom_core::{content, project::Assets};
use sha2::{Digest, Sha256};

#[derive(Default)]
pub(super) struct Panel {
    result: Option<Report>,
    pending: Option<(u64, std::sync::mpsc::Receiver<Result<Report>>)>,
    selected: Option<(String, String)>,
}
struct Report {
    revision: u64,
    items: Vec<Entry>,
    dynamic: Vec<(String, String)>,
}
struct Entry {
    id: String,
    kind: String,
    name: String,
    bytes: u64,
    digest: Vec<u8>,
    refs: Vec<(String, String)>,
    metadata: Value,
}

fn digest(assets: &Assets, meta: &Value) -> Result<(u64, Vec<u8>)> {
    let mut sum = Sha256::new();
    let mut bytes = 0;
    let root = content::package_content_dir(
        meta["type"].as_str().unwrap_or(""),
        meta["id"].as_str().unwrap_or(""),
    )?;
    let mut files = content::listed_content_files(meta);
    files.sort();
    for file in files {
        let path = format!("{root}/{file}");
        let b = assets
            .get(&path)
            .with_context(|| format!("缺少素材 {path}"))?;
        sum.update(b.len().to_le_bytes());
        sum.update(b.read()?);
        bytes += b.len();
    }
    Ok((bytes, sum.finalize().to_vec()))
}

fn inspect(project: &Project, revision: u64) -> Result<Report> {
    let mut refs = BTreeMap::<String, Vec<(String, String)>>::new();
    let mut lover_refs = BTreeMap::<i64, Vec<(String, String)>>::new();
    let mut dynamic = vec![];
    for (chapter, story) in &project.stories {
        for n in story["nodes"].as_array().into_iter().flatten() {
            let loc = (chapter.clone(), n["id"].as_str().unwrap_or("").to_owned());
            if matches!(
                n["type"].as_str(),
                Some("raw" | "native_action" | "native_branch")
            ) {
                dynamic.push(loc.clone());
            }
            if let Some(number) = clipboard_assets::lover_reference(n) {
                lover_refs.entry(number).or_default().push(loc.clone());
            }
            let mut node = n.clone();
            clipboard_assets::visit(&mut node, &mut |s| {
                refs.entry(s[5..].to_owned()).or_default().push(loc.clone());
            });
        }
    }
    let mut items = vec![];
    for (_, data) in project
        .assets
        .iter()
        .filter(|(path, _)| path.starts_with("assets/user/") && path.ends_with("/content.json"))
    {
        let meta = data.json()?;
        let id = meta["id"].as_str().context("素材缺少编号")?.to_owned();
        let kind = meta["type"].as_str().context("素材缺少类别")?.to_owned();
        let name = meta["name"].as_str().unwrap_or(&id).to_owned();
        let (bytes, digest) = digest(&project.assets, &meta)?;
        if let Some(locations) = meta["lover_id"]
            .as_i64()
            .and_then(|number| lover_refs.get(&number))
        {
            refs.entry(id.clone())
                .or_default()
                .extend(locations.iter().cloned());
        }
        items.push(Entry {
            refs: refs.remove(&id).unwrap_or_default(),
            id,
            kind,
            name,
            bytes,
            digest,
            metadata: meta,
        });
    }
    items.sort_by_key(|r| std::cmp::Reverse(r.bytes));
    Ok(Report {
        revision,
        items,
        dynamic,
    })
}

fn compatible(a: &Entry, b: &Entry) -> bool {
    if a.id == b.id
        || a.bytes == 0
        || a.kind != b.kind
        || a.digest != b.digest
        || !matches!(a.kind.as_str(), "image" | "audio")
    {
        return false;
    }
    let mut left = a.metadata.clone();
    left["id"] = b.id.clone().into();
    left["name"] = b.name.clone().into();
    if content::listed_content_files(&a.metadata).len() == 1 {
        left["files"]["main"] = b.metadata["files"]["main"].clone();
    }
    left == b.metadata
}

fn merge(project: &mut Project, report: &Report, from: &str, to: &str) -> Result<()> {
    let entry = |id: &str| {
        report
            .items
            .iter()
            .find(|e| e.id == id)
            .context("找不到素材")
    };
    let (a, b) = (entry(from)?, entry(to)?);
    ensure!(
        compatible(a, b) && report.dynamic.is_empty(),
        "{}",
        key("media.review")
    );
    for item in [a, b] {
        ensure!(
            digest(&project.assets, &item.metadata)?.1 == item.digest,
            "{}",
            key("media.changed")
        );
    }
    let source = format!("user:{from}");
    let target = format!("user:{to}");
    let mut updated = project.clone();
    let mut replace = |s: &mut String| {
        if *s == source {
            *s = target.clone();
        }
    };
    for story in updated.stories.values_mut() {
        if let Some(nodes) = story.get_mut("nodes") {
            clipboard_assets::visit(nodes, &mut replace);
        }
    }
    let root = format!("{}/", content::package_content_dir(&a.kind, from)?);
    // Block unresolved script, scenario, metadata, or manifest references.
    fn contains(v: &Value, key: &str) -> bool {
        match v {
            Value::String(s) => s.contains(key),
            Value::Object(o) => o.iter().any(|(k, v)| k.contains(key) || contains(v, key)),
            Value::Array(xs) => xs.iter().any(|v| contains(v, key)),
            _ => false,
        }
    }
    ensure!(
        !contains(&updated.manifest, &source)
            && updated
                .scenario
                .as_ref()
                .is_none_or(|v| !contains(v, &source))
            && updated.stories.values().all(|v| !contains(v, &source)),
        "{}",
        key("media.review")
    );
    for (path, file) in updated
        .assets
        .iter()
        .filter(|(k, _)| k.ends_with("/content.json") && !k.starts_with(&root))
    {
        ensure!(
            !contains(&file.json()?, &source),
            "{} {path}",
            key("media.review")
        );
    }
    let listed = content::listed_content_files(&a.metadata);
    ensure!(
        updated
            .assets
            .keys()
            .filter_map(|p| p.strip_prefix(&root))
            .all(|f| f == "content.json" || listed.iter().any(|n| n == f)),
        "{}",
        key("media.review")
    );
    updated.assets.retain(|p, _| !p.starts_with(&root));
    *project = updated;
    Ok(())
}

impl App {
    pub(super) fn inventory_ui(&mut self, ui: &mut egui::Ui) {
        let mut jump = None;
        let mut apply = false;
        ui.collapsing(key("media.heading"), |ui| {
            if ui
                .add_enabled(
                    self.inventory.pending.is_none(),
                    egui::Button::new(key("media.scan")),
                )
                .clicked()
                && self.apply_pending_drafts()
            {
                self.track();
                let (tx, rx) = std::sync::mpsc::channel();
                let rev = self.document_revision;
                let data = self.last.clone();
                let metadata = background_save::ProjectMetadata::capture(&self.project);
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let project = background_save::project_from_snapshot(&data, metadata);
                    let _ = tx.send(inspect(&project, rev));
                    ctx.request_repaint();
                });
                self.inventory = Panel {
                    pending: Some((rev, rx)),
                    ..Default::default()
                };
            }
            if let Some((rev, rx)) = self.inventory.pending.take() {
                match rx.try_recv() {
                    Ok(Ok(report)) => self.inventory.result = Some(report),
                    Ok(Err(e)) => self.error = Some(crate::error_ui::capture(e)),
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        ui.spinner();
                        self.inventory.pending = Some((rev, rx));
                    }
                    Err(_) => self.error = Some(key("media.changed")),
                }
            }
            let Some(report) = &self.inventory.result else {
                return;
            };
            if report.revision != self.document_revision {
                ui.label(key("media.changed"));
                return;
            }
            if !report.dynamic.is_empty() {
                ui.collapsing(key("media.review"), |ui| {
                    for (c, n) in &report.dynamic {
                        if ui.link(format!("{c} / {n}")).clicked() {
                            jump = Some((c.clone(), n.clone()));
                        }
                    }
                });
            }
            let mut groups = BTreeMap::<&[u8], Vec<&Entry>>::new();
            for item in &report.items {
                if item.bytes > 0 {
                    groups.entry(&item.digest).or_default().push(item);
                }
            }
            egui::ScrollArea::vertical()
                .id_salt("media-report")
                .max_height(265.)
                .show(ui, |ui| {
                    for item in &report.items {
                        ui.push_id(&item.id, |ui| {
                            let matches =
                                groups.get(item.digest.as_slice()).filter(|g| g.len() > 1);
                            let mark = if matches.is_some() {
                                key("media.duplicate")
                            } else {
                                String::new()
                            };
                            ui.collapsing(
                                format!(
                                    "{} · {} B · {} · {}  {mark}",
                                    item.name,
                                    item.bytes,
                                    message("media.refs", &[("n", item.refs.len().to_string())]),
                                    item.id
                                ),
                                |ui| {
                                    for loc in &item.refs {
                                        if ui.link(format!("{} / {}", loc.0, loc.1)).clicked() {
                                            jump = Some(loc.clone());
                                        }
                                    }
                                    if let Some(group) = matches {
                                        for other in group.iter().filter(|o| o.id != item.id) {
                                            if ui
                                                .add_enabled(
                                                    report.dynamic.is_empty()
                                                        && compatible(item, other),
                                                    egui::Button::new(format!(
                                                        "{} → {}",
                                                        item.id, other.id
                                                    )),
                                                )
                                                .on_hover_text(key("media.merge"))
                                                .clicked()
                                            {
                                                self.inventory.selected =
                                                    Some((item.id.clone(), other.id.clone()));
                                            }
                                        }
                                    }
                                },
                            );
                        });
                    }
                });
            if let Some((from, to)) = &self.inventory.selected {
                ui.label(format!("{from} → {to}"));
                ui.small(key("media.merge"));
                apply = ui.button(key("media.confirm")).clicked();
                if ui.small_button(tr("取消")).clicked() {
                    self.inventory.selected = None;
                }
            }
        });
        if let Some((chapter, node)) = jump {
            self.go_to_problem(
                ui.ctx(),
                crate::error_location::Destination::Story(chapter, Some(node)),
            );
        }
        if apply {
            self.track();
            self.flush();
            if let (Some(report), Some((a, b))) = (&self.inventory.result, &self.inventory.selected)
            {
                if report.revision != self.document_revision || self.content_panel.has_pending() {
                    self.error = Some(key("media.changed"));
                    return;
                }
                match merge(&mut self.project, report, a, b) {
                    Ok(()) => {
                        self.inventory = Default::default();
                        self.track();
                        self.flush();
                    }
                    Err(e) => self.error = Some(crate::error_ui::capture(e)),
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_bytes_are_candidates_and_dynamic_code_blocks_removal() {
        let mut project = Project::new();
        for (id, bytes) in [
            ("a.one", vec![1, 2]),
            ("a.two", vec![1, 2]),
            ("a.three", vec![3, 4]),
        ] {
            let base = format!("assets/user/image/{id}");
            project.assets.insert(
                format!("{base}/content.json"),
                serde_json::to_vec(
                    &json!({"id":id,"type":"image","name":"雨","files":{"main":"a.png"}}),
                )
                .unwrap(),
            );
            project.assets.insert(format!("{base}/a.png"), bytes);
        }
        project.stories.insert(
            "s".into(),
            json!({"nodes":[{"type":"background","id":"n","image":"user:a.two"}]}),
        );
        let original = project.clone();
        let report = inspect(&project, 0).unwrap();
        assert!(project == original);
        assert!(merge(&mut project, &report, "a.three", "a.one").is_err());
        merge(&mut project, &report, "a.two", "a.one").unwrap();
        assert_eq!(project.stories["s"]["nodes"][0]["image"], "user:a.one");
        assert_eq!(project.assets.len(), 4);
        let mut project = original;
        project.stories.get_mut("s").unwrap()["nodes"][0]["type"] = "raw".into();
        let report = inspect(&project, 1).unwrap();
        assert!(merge(&mut project, &report, "a.two", "a.one").is_err());
        assert_eq!(project.assets.len(), 6);
    }
}
