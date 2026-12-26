//! Editor-only settings. No fields are injected into story JSON or generated Lua.
use super::*;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub(super) type Source = (String, String);
pub(super) const OPS: [&str; 6] = ["==", "!=", ">=", "<=", ">", "<"];
pub(super) const QUEST_STATES: [&str; 4] = ["inactive", "active", "completed", "failed"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Stop {
    pub key: String,
    pub op: String,
    pub value: String,
    pub hit: u32,
}

impl Default for Stop {
    fn default() -> Self {
        Self {
            key: String::new(),
            op: "==".into(),
            value: "1".into(),
            hit: 0,
        }
    }
}

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    pub stops: BTreeMap<String, BTreeMap<String, Stop>>,
    /// Empty means observe only. A non-empty entry is explicitly applied on first node.
    pub watch: BTreeMap<String, String>,
}

impl Settings {
    pub fn active(&self, script: &str, node: &str) -> bool {
        self.stops
            .get(script)
            .is_some_and(|rows| rows.contains_key(node))
    }

    pub fn toggle(&mut self, script: &str, node: &str) -> bool {
        let rows = self.stops.entry(script.to_owned()).or_default();
        if rows.remove(node).is_none() {
            rows.insert(node.to_owned(), Stop::default());
            return true;
        }
        if rows.is_empty() {
            self.stops.remove(script);
        }
        false
    }

    pub fn payload(&self, target: Option<&Source>) -> Result<Value> {
        let mut watch = BTreeSet::new();
        let mut initial = BTreeMap::new();
        let mut stops = Vec::new();
        for (key, value) in &self.watch {
            check_key(key)?;
            watch.insert(key);
            if !value.is_empty() {
                initial.insert(key, checked_value(key, value)?);
            }
        }
        for (script, rows) in &self.stops {
            for (node, stop) in rows {
                ensure!(
                    stops.len() < 512
                        && printable(script, 256)
                        && printable(node, 256)
                        && stop.hit <= 50_000,
                    "{} · {script}/{node}",
                    t("bad_stop")
                );
                ensure!(OPS.contains(&stop.op.as_str()), "{}", t("bad_stop"));
                let mut row = json!({"script":script, "node":node, "hit":stop.hit});
                if !stop.key.is_empty() {
                    let key = &stop.key;
                    check_key(key)?;
                    watch.insert(key);
                    ensure!(printable(&stop.value, 128), "{} · {key}", t("bad_value"));
                    let expected = if key.starts_with("quest:")
                        || key.starts_with("event_task:")
                        || key == "date:current"
                    {
                        ensure!(matches!(stop.op.as_str(), "==" | "!="), "{}", t("bad_stop"));
                        if key == "date:current" {
                            condition_date(&stop.value)?
                        } else {
                            checked_value(key, &stop.value)?
                        }
                    } else {
                        stop.value
                            .parse::<i32>()
                            .with_context(|| format!("{} · {key}", t("bad_value")))?
                            .to_string()
                    };
                    row["key"] = json!(key);
                    row["value"] = json!(expected);
                    row["op"] = json!(stop.op);
                }
                stops.push(row);
            }
        }
        ensure!(watch.len() <= 32, "{}", t("max_watch"));
        if let Some((script, node)) = target {
            ensure!(
                printable(script, 256) && printable(node, 256),
                "{}",
                t("bad_stop")
            );
        }
        let until = target.map(|(s, n)| json!({"script":s,"node":n}));
        Ok(json!({"format":1,"watch":watch,"initial":initial,"stops":stops,"until":until}))
    }

    pub fn launch(&self, project: &Project, until: Option<&Source>) -> Result<Launch> {
        // A suspended node preserves its ID for bookmarks, but its replacement
        // wait/end must not inherit an enabled breakpoint or a conditional watch.
        let mut active = std::borrow::Cow::Borrowed(self);
        for (script, rows) in &self.stops {
            let mut missing: BTreeSet<_> = rows.keys().map(String::as_str).collect();
            if let Some(story) = project.stories.get(script) {
                for row in story["nodes"].as_array().into_iter().flatten() {
                    if let Some(id) = row["id"].as_str() {
                        if missing.remove(id) && lom_core::authoring_lab::is_disabled(row) {
                            active.to_mut().toggle(script, id);
                        }
                    }
                    if missing.is_empty() {
                        break;
                    }
                }
            }
            if let Some(id) = missing.first() {
                anyhow::bail!("{} · {script}/{id}", t("gone"));
            }
        }
        if let Some((script, node)) = until {
            let row = lookup(project, script, node)
                .with_context(|| format!("{} · {script}/{node}", t("gone")))?;
            ensure!(
                !lom_core::authoring_lab::is_disabled(row),
                "{} · {script}/{node}",
                t("disabled")
            );
        }
        let mut payload = active.payload(until)?;
        let request = uuid::Uuid::new_v4().simple().to_string();
        payload["request_id"] = json!(request);
        let bytes = serde_json::to_vec(&payload)?;
        ensure!(bytes.len() <= 256 * 1024, "{}", t("oversize"));
        Ok(Launch { request, bytes })
    }
}

pub(crate) struct Launch {
    pub(crate) request: String,
    pub(super) bytes: Vec<u8>,
}

pub(super) fn lookup<'a>(project: &'a Project, script: &str, node: &str) -> Option<&'a Value> {
    project
        .stories
        .get(script)
        .and_then(|s| s["nodes"].as_array())
        .and_then(|rows| rows.iter().find(|r| r["id"] == node))
}

fn printable(s: &str, max: usize) -> bool {
    !s.trim().is_empty() && s.encode_utf16().count() <= max && !s.chars().any(char::is_control)
}

fn id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn condition_date(raw: &str) -> Result<String> {
    let mut parts = raw.split('-');
    let year = parts.next().and_then(|p| p.parse::<i32>().ok());
    let month = parts.next().and_then(|p| p.parse::<u8>().ok());
    let stage = parts.next().and_then(|p| p.parse::<u8>().ok());
    match (year, month, stage, parts.next()) {
        (Some(y), Some(m @ 1..=12), Some(s @ 1..=3), None) if y >= 0 => Ok(format!("{y}-{m}-{s}")),
        _ => anyhow::bail!("{}", t("bad_date")),
    }
}

pub(super) fn check_key(key: &str) -> Result<()> {
    let ok = printable(key, 192)
        && key.split_once(':').is_some_and(|(kind, rest)| {
            printable(rest, 190)
                && match kind {
                    "date" => rest == "current",
                    "item" => rest.split_once(':').is_some_and(|(cat, n)| {
                        matches!(cat, "book" | "misc" | "consumable" | "special")
                            && !n.trim().is_empty()
                    }),
                    "quest" | "event_var" | "event_task" => id(rest),
                    "flag" | "custom_flag" | "affinity" | "game_flag" | "talent" | "stat"
                    | "persistent" => true,
                    _ => false,
                }
        });
    ensure!(ok, "{} · {key}", t("bad_key"));
    Ok(())
}

pub(super) fn checked_value(key: &str, value: &str) -> Result<String> {
    check_key(key)?;
    ensure!(printable(value, 128), "{} · {key}", t("bad_value"));
    let kind = key.split(':').next().unwrap_or_default();
    let n = value.parse::<i32>().ok();
    let valid = match kind {
        "date" | "talent" => false,
        "quest" => QUEST_STATES.contains(&value),
        "event_task" => id(value),
        "flag" => matches!(n, Some(0 | 1)),
        "affinity" => matches!(n, Some(0..=100)),
        "item" => matches!(n, Some(0..)),
        _ => n.is_some(),
    };
    ensure!(valid, "{} · {key}", t("bad_value"));
    Ok(if kind == "event_task" {
        value.to_owned()
    } else {
        n.map_or_else(|| value.to_owned(), |v| v.to_string())
    })
}

pub(super) fn selected_key(row: &Value) -> Option<String> {
    let (kind, prop) = match row["type"].as_str()? {
        "custom_flag" | "custom_flag_check" => ("custom_flag", "key"),
        "flag" => ("flag", "flag"),
        "flag_check" if row["source"] == "mod" => ("flag", "flag"),
        "flag_check" if row["source"] == "flag_value" => ("game_flag", "flag"),
        "game_flag" => ("game_flag", "flag"),
        "stat" | "stat_set" | "stat_check" => ("stat", "key"),
        "affinity" | "affinity_check" => ("affinity", "character"),
        "talent" | "talent_check" => ("talent", "talent"),
        "item" => {
            return Some(format!(
                "item:{}:{}",
                row["kind"].as_str()?,
                row["item"].as_str()?
            ))
        }
        "item_check" => {
            return Some(format!(
                "item:{}:{}",
                row["category"].as_str()?,
                row["item"].as_str()?
            ))
        }
        "use_item" => ("item:consumable", "item"),
        "persistent_var" | "persistent_check" => ("persistent", "key"),
        "time" => return Some("date:current".into()),
        "mod_quest" | "quest_check" => ("quest", "quest"),
        _ => return None,
    };
    Some(format!("{kind}:{}", row[prop].as_str()?))
}

pub(super) fn reward_key(row: &Value) -> Option<String> {
    let kind = row["kind"].as_str()?;
    let key = row["key"].as_str()?;
    match kind {
        "item" => Some(format!("item:{}:{key}", row["category"].as_str()?)),
        "stat" | "affinity" | "flag" | "talent" => Some(format!("{kind}:{key}")),
        _ => None,
    }
}

pub(super) type Profiles = BTreeMap<String, Settings>;

pub(super) fn profile_path(project: &Project) -> PathBuf {
    let identity = project.manifest["campaign_id"]
        .as_str()
        .or_else(|| project.manifest["id"].as_str())
        .unwrap_or_default();
    user_root()
        .join("rust/debug-presets")
        .join(format!("{:x}.json", Sha256::digest(identity.as_bytes())))
}

pub(super) fn read_profiles(path: &Path) -> Result<Profiles> {
    if !path.try_exists()? {
        return Ok(Profiles::default());
    }
    let bytes = super::transport::bounded_read(path, 4 * 1024 * 1024)?;
    let rows: Profiles = serde_json::from_slice(&bytes)?;
    ensure!(rows.len() <= 64, "{}", t("max_presets"));
    for (name, config) in &rows {
        ensure!(printable(name, 64), "{}", t("bad_name"));
        config.payload(None)?;
    }
    Ok(rows)
}

pub(super) fn save_profile(
    path: &Path,
    name: &str,
    settings: Option<&Settings>,
) -> Result<Profiles> {
    ensure!(printable(name, 64), "{}", t("bad_name"));
    let mut rows = read_profiles(path)?;
    if let Some(s) = settings {
        s.payload(None)?;
        rows.insert(name.to_owned(), s.clone());
    } else {
        rows.remove(name);
    }
    let bytes = serde_json::to_vec_pretty(&rows)?;
    ensure!(
        rows.len() <= 64 && bytes.len() <= 4 * 1024 * 1024,
        "{}",
        t("max_presets")
    );
    lom_core::project::atomic_write(path, &bytes)?;
    Ok(rows)
}
