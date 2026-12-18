//! Portable, self-contained content bundles. Clipboard paths are untrusted:
//! derive destinations from validated metadata and never open pasted paths.
use super::*;
use crate::i18n::key;
use anyhow::{ensure, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use lom_core::{
    content, package,
    project::{self, Asset, Assets},
};

pub(super) fn visit(v: &mut Value, map: &mut impl FnMut(&mut String)) {
    match v {
        Value::String(s) if s.starts_with("user:") => map(s),
        Value::Object(o) => {
            for (k, v) in o.iter_mut() {
                if !matches!(
                    k.as_str(),
                    "text"
                        | "description"
                        | "code"
                        | "lua"
                        | "speaker_name"
                        | "title"
                        | "comment"
                        | "label"
                        | "id"
                        | "goto"
                        | "next_script"
                        | "localization"
                        | "_editor"
                        | "script"
                        | "flag"
                        | "resume_node"
                        | "win"
                        | "lose"
                        | "success"
                        | "failure"
                        | "draw"
                        | "header"
                ) {
                    visit(v, map);
                }
            }
        }
        Value::Array(a) => {
            for x in a {
                visit(x, map)
            }
        }
        _ => {}
    }
}

// Setting or testing a specific lover uses a game number, not a user: string.
pub(super) fn lover_references(node: &Value) -> impl Iterator<Item = i64> + '_ {
    std::iter::once(node).chain(lom_core::analysis::choice_conditions(node)).filter_map(lover_reference)
}

fn lover_reference(node: &Value) -> Option<i64> {
    if node["key"] != "lover"
        || !(node["type"] == "stat_set" || node["type"] == "stat_check" && node["op"] == "==")
    {
        return None;
    }
    node["value"]
        .as_i64()
        .filter(|n| lom_core::character_profile::LOVER_IDS.contains(n))
}

fn refs(nodes: &[Value]) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    for n in nodes {
        visit(&mut n.clone(), &mut |s| {
            ids.insert(s[5..].to_owned());
        });
    }
    ids
}

fn directory(meta: &Value) -> Result<String> {
    let kind = meta["type"].as_str().context("缺少素材类别")?;
    ensure!(content::CONTENT_TYPES.contains(&kind), "未知的素材类别");
    content::package_content_dir(kind, meta["id"].as_str().context("缺少素材编号")?)
}

fn file_name(name: &str) -> Result<()> {
    package::canonical_archive_name(name)?;
    let ext = name
        .rsplit_once('.')
        .map_or("", |(_, e)| e)
        .to_ascii_lowercase();
    ensure!(
        !name.contains('/')
            && (content::IMAGE_EXTENSIONS.contains(&ext.as_str())
                || matches!(ext.as_str(), "ogg" | "wav")),
        "无效的素材文件名 {name}"
    );
    Ok(())
}

pub(super) fn encode(nodes: &[Value], assets: &Assets) -> Result<String> {
    let mut pending = refs(nodes);
    let mut bundles = BTreeMap::new();
    // An official appearance can use a project-supplied portrait extension.
    let mut selected = BTreeSet::new();
    fn collect(v: &Value, out: &mut BTreeSet<(String, String)>) {
        if let (Some(c), Some(p)) = (v["character"].as_str(), v["portrait"].as_str()) {
            out.insert((c.to_owned(), p.to_owned()));
        }
        if let Some(xs) = v["actions"].as_array() {
            for n in xs {
                collect(n, out);
            }
        }
    }
    for n in nodes {
        collect(n, &mut selected);
    }
    let lovers: BTreeSet<_> = nodes.iter().flat_map(lover_references).collect();
    if !selected.is_empty() || !lovers.is_empty() {
        for (path, b) in assets.iter().filter(|(k, _)| {
            k.starts_with("assets/user/character/") && k.ends_with("/content.json")
        }) {
            let meta = b.json().with_context(|| path.clone())?;
            if meta["lover_id"]
                .as_i64()
                .is_some_and(|n| lovers.contains(&n))
                || selected
                    .iter()
                    .any(|(c, p)| meta["extends"] == *c && meta["portraits"].get(p).is_some())
            {
                if let Some(id) = meta["id"].as_str() {
                    pending.insert(id.to_owned());
                }
            }
        }
    }
    while let Some(id) = pending.pop_first() {
        if bundles.contains_key(&id) {
            continue;
        }
        let Some((path, file)) = content::CONTENT_TYPES.iter().find_map(|kind| {
            let path = format!("assets/user/{kind}/{id}/content.json");
            assets.get(&path).map(|f| (path, f))
        }) else {
            continue;
        };
        let meta = file.json().with_context(|| path.clone())?;
        let dir = directory(&meta)?;
        ensure!(format!("{dir}/content.json") == path, "素材与路径不符 {id}");
        pending.extend(refs(std::slice::from_ref(&meta)));
        let mut files = BTreeMap::new();
        for name in content::listed_content_files(&meta) {
            file_name(&name)?;
            let path = format!("{dir}/{name}");
            let data = assets
                .read(&path)?
                .with_context(|| format!("缺少素材 {path}"))?;
            files.insert(name, STANDARD.encode(data));
        }
        bundles.insert(id, json!({"metadata":meta,"files":files}));
    }
    let mut payload = json!({"format":super::clipboard::FORMAT,"version":1,"nodes":nodes});
    if !bundles.is_empty() {
        payload["version"] = json!(2);
        payload["content"] = serde_json::to_value(bundles)?;
    }
    Ok(serde_json::to_string(&payload)?)
}

#[derive(Clone)]
pub(super) struct Transfer {
    pub(super) nodes: Vec<Value>,
    data: BTreeMap<String, (Value, Assets)>,
    pub(super) rename: BTreeMap<String, String>,
    reuse: BTreeMap<String, String>,
    pub(super) chapter: String,
    pub(super) anchor: Value,
    pub(super) revision: u64,
}

fn existing(assets: &Assets) -> impl Iterator<Item = (&String, &Asset)> {
    assets
        .iter()
        .filter(|(k, _)| k.starts_with("assets/user/") && k.ends_with("/content.json"))
}

fn same(meta: &Value, files: &Assets, other: &Value, assets: &Assets) -> Result<bool> {
    if meta["type"] != other["type"] {
        return Ok(false);
    }
    let Ok(existing) = content::normalize_content_metadata(other) else {
        return Ok(false);
    };
    let mut left = meta.clone();
    left["id"] = existing["id"].clone();
    if matches!(meta["type"].as_str(), Some("audio" | "image")) {
        // Display names are not part of the image/audio rendering contract.
        left["name"] = existing["name"].clone();
    }
    if left != existing {
        return Ok(false);
    }
    let dir = directory(other)?;
    for (name, data) in files {
        let Some(file) = assets.get(&format!("{dir}/{name}")) else {
            return Ok(false);
        };
        if !data.same_bytes(file)? {
            return Ok(false);
        }
    }
    Ok(true)
}

impl Transfer {
    pub(super) fn new(payload: &Value, nodes: Vec<Value>, app: &App) -> Result<Self> {
        let assets = &app.project.assets;
        let source = payload["content"].as_object().context("缺少剪贴板素材")?;
        let existing: BTreeMap<_, _> = existing(assets)
            .filter_map(|(path, b)| Some((path.split('/').nth(3)?.to_owned(), b)))
            .collect();
        let mut used: BTreeSet<_> = existing.keys().chain(source.keys()).cloned().collect();
        let mut rename = BTreeMap::new();
        let mut data = BTreeMap::new();
        let mut reuse = BTreeMap::new();
        for (id, item) in source {
            let meta = content::normalize_content_metadata(&item["metadata"])?;
            ensure!(meta["id"] == *id, "素材编号不一致");
            directory(&meta)?;
            let mut files = Assets::new();
            let listed = content::listed_content_files(&meta);
            ensure!(
                item["files"]
                    .as_object()
                    .is_some_and(|map| map.len() == listed.len()),
                "素材清单不匹配"
            );
            for name in listed {
                file_name(&name)?;
                let bytes =
                    STANDARD.decode(item["files"][&name].as_str().context("缺少文件内容")?)?;
                ensure!(!bytes.is_empty(), "空素材 {name}");
                files.insert(name.clone(), Asset::stage(&name, bytes)?);
            }
            let mut found = None;
            for (key, other) in &existing {
                if key != id && !matches!(meta["type"].as_str(), Some("audio" | "image")) {
                    continue;
                }
                if same(&meta, &files, &other.json()?, assets)? {
                    found = Some(key.clone());
                    break;
                }
            }
            if let Some(target) = found {
                reuse.insert(id.clone(), target);
                continue;
            }
            if existing.contains_key(id) {
                let (_, part) = id.split_once('.').context("无效的素材编号")?;
                let mut i = 1;
                loop {
                    let name = format!("paste{i}.{part}");
                    if used.insert(name.clone()) {
                        rename.insert(id.clone(), name);
                        break;
                    }
                    i += 1;
                }
            }
            data.insert(id.clone(), (meta, files));
        }
        Ok(Self {
            nodes,
            data,
            rename,
            reuse,
            chapter: app.current.clone(),
            anchor: app.story()["nodes"][app.selected]["id"].clone(),
            revision: app.document_revision,
        })
    }

    pub(super) fn prepare(&self, app: &App) -> Result<(Vec<Value>, Assets)> {
        let mut plan = self.clone();
        ensure!(
            self.chapter == app.current
                && self.anchor == app.story()["nodes"][app.selected]["id"]
                && self.revision == app.document_revision,
            "{}",
            key("transfer.stale")
        );
        let mut assets = app.project.assets.clone();
        let mut taken: BTreeSet<_> = assets
            .keys()
            .filter_map(|p| {
                p.strip_prefix("assets/user/")?
                    .split('/')
                    .nth(1)
                    .map(str::to_owned)
            })
            .collect();
        let mut rewrite = |s: &mut String| {
            if let Some(new) = self.rename.get(&s[5..]).or_else(|| self.reuse.get(&s[5..])) {
                *s = format!("user:{new}");
            }
        };
        for node in &mut plan.nodes {
            visit(node, &mut rewrite);
        }
        for (old, (mut meta, files)) in plan.data {
            let id = self.rename.get(&old).unwrap_or(&old);
            content::validate_content_id(id)?;
            ensure!(
                taken.insert(id.clone()),
                "{} {id}",
                key("transfer.occupied")
            );
            if let Some(number) = meta["lover_id"].as_i64() {
                for (path, asset) in
                    existing(&assets).filter(|(p, _)| p.starts_with("assets/user/character/"))
                {
                    ensure!(
                        asset.json()?["lover_id"] != number,
                        "{} {number} · {path}",
                        key("profile.lover_duplicate")
                    );
                }
            }
            meta["id"] = id.clone().into();
            visit(&mut meta, &mut rewrite);
            let dir = directory(&meta)?;
            for (name, bytes) in files.iter() {
                assets.insert(format!("{dir}/{name}"), bytes.clone());
            }
            assets.insert(
                format!("{dir}/content.json"),
                lom_core::stable_json(&content::content_metadata_payload(&meta))?,
            );
        }
        project::check_local_asset_count(assets.len())?;
        content::character_extensions(&assets)?;
        Ok((plan.nodes, assets))
    }
}
