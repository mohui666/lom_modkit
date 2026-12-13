//! Static overlap checks mirror the registration and play-mode boundaries in
//! ModLoader.ScanMods, ModRegistry.Rebuild and ModPlayModeSession.Allows.
//! No Lua is executed. A winning chapter applies even if its edits are disjoint.
use crate::{project::Project, vanilla_import, vanilla_patch};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Direct,
    Overlap,
    Review,
}
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Identity,
    Chapter,
    Character,
    Event,
    Dynamic,
    Invalid,
}
#[derive(Debug)]
pub struct Finding {
    pub level: Level,
    pub kind: Kind,
    pub target: String,
    pub changes: Vec<(String, Vec<String>)>,
    /// An actual priority rule (e.g. chapter override), not an event prediction.
    pub first: Option<String>,
}
type Registrations = Vec<(String, Vec<Edit>)>;

#[derive(Default)]
pub(crate) struct Index {
    seen: BTreeMap<String, String>,
    resources: BTreeMap<(Kind, String), Registrations>,
    results: Vec<Finding>,
}
#[derive(Debug)]
struct Edit {
    field: String,
    value: String,
    where_: String,
}
fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}
fn short(value: &str) -> String {
    let mut s: String = value.chars().take(100).collect();
    if s.len() != value.len() {
        s.push('…');
    }
    s.replace(['\r', '\n'], " ")
}
fn label(path: &Path, m: &Value) -> String {
    format!(
        "{} · {} · {}",
        text(m, "name"),
        text(m, "id"),
        path.file_name().unwrap_or_default().to_string_lossy()
    )
}
fn key_site(find: &str, occ: usize) -> String {
    let name = vanilla_patch::text_sites(find)
        .first()
        .map(|s| s.original.clone())
        .unwrap_or_else(|| find.trim_matches(['"', '\'']).to_owned());
    format!("{name} #{occ}")
}
#[derive(Default)]
struct PerMod(BTreeMap<(Kind, String), Vec<Edit>>);
impl PerMod {
    fn add(&mut self, kind: Kind, target: &str, field: &str, value: &str, where_: &str) {
        self.0
            .entry((kind, target.to_owned()))
            .or_default()
            .push(Edit {
                field: field.into(),
                value: value.into(),
                where_: where_.into(),
            });
    }
    fn actor(&mut self, n: &Value, at: &str) {
        let id = text(n, "character");
        if id.is_empty() || id.starts_with("user:") {
            return;
        }
        match text(n, "type") {
            "character_title" => {
                for (k, op) in [("title", "action"), ("name", "name_action")] {
                    if matches!(text(n, op), "set" | "reset") {
                        self.add(
                            Kind::Character,
                            id,
                            k,
                            &format!("{} {}", text(n, op), text(n, k)),
                            at,
                        );
                    }
                }
            }
            "affinity" => self.add(Kind::Character, id, "affinity", &n["delta"].to_string(), at),
            "character_profile" => self.add(
                Kind::Character,
                id,
                &format!("profile.{}", n["page"]),
                text(n, "op"),
                at,
            ),
            _ => {}
        }
    }
    fn chapter(&mut self, id: &str, s: &Value) {
        if let Some(target) = s["vanilla_patch"]["target"].as_str() {
            let chapter = target.to_ascii_lowercase();
            self.add(Kind::Chapter, &chapter, "", "vanilla_patch", id);
            for e in s["vanilla_patch"]["edits"].as_array().into_iter().flatten() {
                let at = key_site(
                    text(e, "find"),
                    e["occurrence"].as_u64().unwrap_or(1) as usize,
                );
                for field in ["text", "before", "after"] {
                    if let Some(value) = e[field]
                        .as_str()
                        .filter(|s| !s.is_empty() || field == "text")
                    {
                        self.add(
                            Kind::Chapter,
                            &chapter,
                            &format!("{at} · {field}"),
                            value,
                            id,
                        );
                    }
                }
            }
        }
        let target = s["vanilla_import"]["target"]
            .as_str()
            .map(str::to_ascii_lowercase);
        let mut origins = BTreeMap::new();
        if let Some(target) = target.as_ref() {
            self.add(Kind::Chapter, target, "", "vanilla_import", id);
            let mut counts = BTreeMap::<String, usize>::new();
            for (i, o) in s["vanilla_import"]["origins"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
            {
                let mut names = vec![];
                if o["node"]["type"] == "say" || o["node"]["type"] == "choice" {
                    for site in vanilla_patch::text_sites(text(o, "code")) {
                        let nth = counts.entry(site.find.clone()).or_default();
                        *nth += 1;
                        names.push(key_site(&site.find, *nth));
                    }
                }
                origins.insert(i, (&o["node"], names));
            }
        }
        for n in s["nodes"].as_array().into_iter().flatten() {
            let pos = format!("{id}/{}", text(n, "id"));
            if let Some(target) = target.as_ref() {
                if let Some((old, names)) =
                    vanilla_import::origin_index(n).and_then(|i| origins.remove(&i))
                {
                    if vanilla_import::comparable(old) == vanilla_import::comparable(n) {
                        continue;
                    }
                    if n["type"] == "say" && old["text"] != n["text"] {
                        if let Some(at) = names.first() {
                            self.add(
                                Kind::Chapter,
                                target,
                                &format!("{at} · text"),
                                text(n, "text"),
                                &pos,
                            );
                        }
                    } else if n["type"] == "choice" {
                        for (i, at) in names.iter().enumerate() {
                            if n["options"][i]["text"] != old["options"][i]["text"] {
                                self.add(
                                    Kind::Chapter,
                                    target,
                                    &format!("{at} · text"),
                                    text(&n["options"][i], "text"),
                                    &pos,
                                );
                            }
                        }
                    }
                }
                self.add(Kind::Chapter, target, "", text(n, "type"), &pos);
            }
            if matches!(text(n, "type"), "raw" | "native_action" | "native_branch") {
                self.add(Kind::Dynamic, "Lua", "", text(n, "type"), &pos);
            }
            self.actor(n, &pos);
            for a in n["actions"].as_array().into_iter().flatten() {
                self.actor(a, &pos);
            }
        }
        if let Some(target) = target.as_ref() {
            for (i, (_, names)) in origins {
                for at in names {
                    self.add(
                        Kind::Chapter,
                        target,
                        &format!("{at} · text"),
                        "−",
                        &format!("{id}/#{}", i + 1),
                    );
                }
            }
        }
    }
    fn scan(p: &Project) -> Self {
        let mut edits = Self::default();
        for (id, story) in &p.stories {
            edits.chapter(id, story);
        }
        for (path, data) in p.assets.iter().filter(|(path, _)| {
            path.starts_with("assets/user/character/") && path.ends_with("/content.json")
        }) {
            let Ok(info) = data.json() else { continue };
            if let Some(id) = info["lover_id"].as_i64() {
                let owner = format!("{}:{}", text(&p.manifest, "id"), text(&info, "id"));
                edits.add(
                    Kind::Character,
                    &format!("lover:{id}"),
                    "lover_id",
                    &owner,
                    path,
                );
            }
            let Some(actor) = info["extends"].as_str().filter(|s| !s.is_empty()) else {
                continue;
            };
            for field in [
                "biography",
                "biography_pages",
                "social_thumbnail",
                "initially_known",
                "initial_affinity",
            ] {
                if let Some(v) = info.get(field).filter(|v| !v.is_null()) {
                    edits.add(Kind::Character, actor, field, &v.to_string(), path);
                }
            }
            for (k, file) in info["portraits"].as_object().into_iter().flatten() {
                let relative = file.as_str().unwrap_or("");
                let asset = path.strip_suffix("content.json").unwrap_or("").to_owned() + relative;
                // Two unrelated image files may share a filename.
                let sig = p
                    .assets
                    .get(&asset)
                    .and_then(|v| v.read().ok())
                    .map(|bytes| {
                        use sha2::Digest;
                        format!("{:x}", sha2::Sha256::digest(&bytes))
                    })
                    .unwrap_or_default();
                edits.add(
                    Kind::Character,
                    actor,
                    &format!("portrait.{k}"),
                    &format!("{relative} {sig}"),
                    path,
                );
            }
        }
        if let Some(cfg) = p.scenario.as_ref() {
            for e in cfg["events"].as_array().into_iter().flatten() {
                if e["enabled"] == false {
                    continue;
                }
                let trigger = text(e, "trigger");
                let target = match trigger {
                    "story_entry" => text(e, "target").to_ascii_lowercase(),
                    "position" => text(e, "position").into(),
                    _ => String::new(),
                };
                let scope = format!("{trigger} {target}").trim().to_owned();
                let detail = format!(
                    "{} → {}  priority={}  from={}  {}",
                    text(e, "id"),
                    text(e, "script"),
                    e["priority"].as_i64().unwrap_or_default(),
                    text(e, "from"),
                    e["when"]
                );
                edits.add(Kind::Event, &scope, "", &detail, "scenario");
            }
        }
        edits
    }
}
impl Index {
    pub(crate) fn invalid(&mut self, path: &Path, reason: &str) {
        self.results.push(Finding {
            level: Level::Review,
            kind: Kind::Invalid,
            target: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            changes: vec![(short(reason), vec![])],
            first: None,
        });
    }
    pub(crate) fn push(&mut self, path: &Path, p: &Project) {
        let owner = label(path, &p.manifest);
        let id = text(&p.manifest, "id");
        let mut keys = vec![
            format!("campaign_id {}", text(&p.manifest, "campaign_id")),
            format!("id {id}"),
        ];
        keys.extend(p.stories.keys().map(|s| format!("MOD_{id}_{s}")));
        if let Some((field, first)) = keys.iter().find_map(|k| self.seen.get(k).map(|v| (k, v))) {
            self.results.push(Finding {
                level: Level::Direct,
                kind: Kind::Identity,
                target: field.clone(),
                changes: vec![(first.clone(), vec![]), (owner, vec![])],
                first: Some(first.clone()),
            });
            return;
        }
        for k in keys {
            self.seen.insert(k, owner.clone());
        }
        if p.manifest["play_mode"] != "addon" {
            return;
        }
        for (group, items) in PerMod::scan(p).0 {
            self.resources
                .entry(group)
                .or_default()
                .push((owner.clone(), items));
        }
    }
    pub(crate) fn finish(mut self) -> Vec<Finding> {
        for ((kind, target), items) in self.resources {
            if items.len() < 2 && kind != Kind::Dynamic {
                continue;
            }
            let mut repeated = BTreeSet::new();
            let mut fields: BTreeMap<&str, (&str, &str)> = BTreeMap::new();
            for (owner, changes) in &items {
                for change in changes
                    .iter()
                    .filter(|c| !c.field.is_empty() && c.field != "affinity")
                {
                    let (previous, value) = fields
                        .entry(&change.field)
                        .or_insert((owner, &change.value));
                    if *previous != owner && *value != change.value {
                        repeated.insert(change.field.as_str());
                    }
                }
            }
            let level = if kind == Kind::Dynamic {
                Level::Review
            } else if repeated.is_empty() {
                Level::Overlap
            } else {
                Level::Direct
            };
            let first = (kind == Kind::Chapter).then(|| items[0].0.clone());
            let changes = items
                .iter()
                .map(|(owner, edits)| {
                    let mut ordered: Vec<_> = edits.iter().collect();
                    ordered.sort_by_key(|v| !repeated.contains(v.field.as_str()));
                    let mut summary = ordered
                        .iter()
                        .take(100)
                        .map(|c| format!("{}  {}  {}", c.where_, short(&c.field), short(&c.value)))
                        .collect::<Vec<_>>();
                    if ordered.len() > summary.len() {
                        summary.push(format!("… +{}", ordered.len() - summary.len()));
                    }
                    (owner.clone(), summary)
                })
                .collect();
            self.results.push(Finding {
                level,
                kind,
                target,
                changes,
                first,
            });
        }
        self.results.sort_by_key(|v| (v.level, v.kind));
        self.results
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_tools::{mods_with_conflicts, plugin_dir, set_enabled};
    use serde_json::json;
    use std::fs;

    #[test]
    fn fresh_scan_distinguishes_same_line_and_recomputes_after_toggle() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("Mortal_Data/Managed")).unwrap();
        fs::write(root.join("Mortal.exe"), b"fixture").unwrap();
        let mods = plugin_dir(root).join("mods");
        fs::create_dir_all(&mods).unwrap();
        let patch = |name: &str, which: usize, words: &str| {
            let mut p = Project::new_vanilla_patch(if name == "a" { "CH_DEMO" } else { "ch_demo" })
                .unwrap();
            p.manifest["id"] = json!(name);
            p.manifest["name"] = json!(name);
            p.stories.get_mut("main").unwrap()["vanilla_patch"]["edits"] = json!([{
                "find":"say(luamanager.GetStoryText(\"rain\"))","kind":"say","occurrence":which,"text":words}]);
            p.export(&mods.join(format!("{name}.lommod"))).unwrap()
        };
        let b = patch("b", 2, "保留");
        let a = patch("a", 1, "归还");
        let (_, rows) = mods_with_conflicts(root).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (rows[0].kind, rows[0].level),
            (Kind::Chapter, Level::Overlap)
        );
        assert!(rows[0].first.as_ref().unwrap().contains("a.lommod"));
        let c = patch("c", 1, "改送");
        let (_, rows) = mods_with_conflicts(root).unwrap();
        assert_eq!(rows[0].level, Level::Direct);
        assert_eq!(rows[0].changes.len(), 3);
        assert!(rows[0].changes[2].1[0].contains("rain #1"));
        let off = set_enabled(root, &a, false).unwrap();
        let (_, rows) = mods_with_conflicts(root).unwrap();
        assert_eq!(rows[0].level, Level::Overlap);
        assert!(rows[0].first.as_ref().unwrap().contains("b.lommod"));
        set_enabled(root, &c, false).unwrap();
        assert!(mods_with_conflicts(root).unwrap().1.is_empty());
        set_enabled(root, &off, true).unwrap();
        assert_eq!(
            mods_with_conflicts(root).unwrap().1[0].level,
            Level::Overlap
        );
        assert!(b.is_file());
    }
    #[test]
    fn disjoint_actor_fields_event_and_opaque_steps_have_no_fake_winner() {
        let mut index = Index::default();
        let mut a = Project::new_scenario("addon");
        let mut b = Project::new_scenario("addon");
        a.stories.get_mut("main").unwrap()["nodes"] = json!([
            {"id":"rename","type":"character_title","character":"sister1","action":"keep","name_action":"set","name":"改名"},
            {"id":"custom","type":"raw","lua":"return"}
        ]);
        b.stories.get_mut("main").unwrap()["nodes"] = json!([
            {"id":"title","type":"character_title","character":"sister1","action":"set","title":"改称号"}]);
        index.push(Path::new("a.lommod"), &a);
        index.push(Path::new("b.lommod"), &b);
        let rows = index.finish();
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|x| x.first.is_none()));
        assert!(rows
            .iter()
            .any(|x| x.kind == Kind::Character && x.level == Level::Overlap));
        assert!(rows
            .iter()
            .any(|x| x.kind == Kind::Event && x.level == Level::Overlap));
        assert!(rows
            .iter()
            .any(|x| x.kind == Kind::Dynamic && x.level == Level::Review));
        let mut index = Index::default();
        b.stories.get_mut("main").unwrap()["nodes"][0] = json!({"id":"rename","type":"character_title","character":"sister1","name_action":"set","name":"另一名字"});
        index.push(Path::new("a.lommod"), &a);
        index.push(Path::new("b.lommod"), &b);
        assert_eq!(index.finish()[0].level, Level::Direct);
    }
    #[test]
    fn whole_package_registration_precedes_mode_filter() {
        let mut index = Index::default();
        let mut a = Project::new_scenario("addon");
        let mut b = a.clone();
        a.manifest["play_mode"] = json!("sandbox");
        b.manifest["id"] = json!("second");
        index.push(Path::new("a.lommod"), &a);
        index.push(Path::new("b.lommod"), &b);
        let rows = index.finish();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, Kind::Identity);
    }
}
