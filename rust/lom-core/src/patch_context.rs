//! Edition-specific dialogue positions for local migration. Context excerpts are
//! editor data and must never be copied to an exported addon.
use crate::vanilla_patch::{self, Edit, TextSite};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Anchor {
    pub kind: String,
    pub find: String,
    pub occurrence: usize,
    pub key: Option<String>,
    pub line: String,
    pub speaker: String,
    pub branch: String,
    pub before: String,
    pub after: String,
    #[serde(skip)]
    pub start: usize,
}
impl Anchor {
    pub fn matches(&self, e: &Edit) -> bool {
        self.find == e.find && self.occurrence == e.occurrence && self.kind == e.kind
    }
    pub fn retarget(&self, edit: &mut Edit) {
        edit.find = self.find.clone();
        edit.occurrence = self.occurrence;
        edit.kind = self.kind.clone();
    }
    pub fn legacy(e: &Edit) -> Self {
        let site = vanilla_patch::text_sites(&e.find).into_iter().next();
        let line = site
            .as_ref()
            .map(|s| s.original.clone())
            .unwrap_or_else(|| e.find.trim_matches(['"', '\'']).to_owned());
        Self {
            kind: e.kind.clone(),
            find: e.find.clone(),
            occurrence: e.occurrence,
            key: site.and_then(|s| s.key),
            line,
            before: String::new(),
            after: String::new(),
            speaker: String::new(),
            branch: String::new(),
            start: 0,
        }
    }
}
fn label(s: &TextSite, translations: &BTreeMap<String, String>) -> String {
    s.key
        .as_ref()
        .and_then(|k| translations.get(k))
        .cloned()
        .unwrap_or_else(|| s.original.clone())
}
pub fn catalog(source: &str, translations: &BTreeMap<String, String>) -> Vec<Anchor> {
    let source = source.trim_start_matches('\u{feff}');
    let sites = vanilla_patch::text_sites(source);
    let tokens = vanilla_patch::tokens(source);
    let mut cursor = 0;
    let mut branches = vec![];
    let mut speaker = String::new();
    let mut result = vec![];
    for (i, site) in sites.iter().enumerate() {
        let Some((start, _)) = source
            .match_indices(&site.find)
            .nth(site.occurrence.saturating_sub(1))
        else {
            continue;
        };
        while cursor < tokens.len() && tokens[cursor].start < start {
            let tok = &tokens[cursor];
            if !tok.string {
                match tok.value.as_str() {
                    "if" | "function" | "do" | "repeat" => branches.push(1usize),
                    "else" | "elseif" => {
                        if let Some(n) = branches.last_mut() {
                            *n += 1;
                        }
                    }
                    "end" | "until" => {
                        branches.pop();
                    }
                    "setcharacter" => {
                        let args = &tokens[cursor + 1..tokens.len().min(cursor + 14)];
                        if args
                            .get(1)
                            .is_some_and(|t| matches!(t.value.as_str(), "narrative" | "nil"))
                        {
                            speaker.clear();
                        } else {
                            speaker = args
                                .iter()
                                .take_while(|t| t.value != ")")
                                .find(|t| t.string)
                                .map(|t| t.value.clone())
                                .unwrap_or_default();
                        }
                    }
                    _ => {}
                }
            }
            cursor += 1;
        }
        let neighbor = |x: usize| {
            sites
                .get(x)
                .map(|s| label(s, translations))
                .unwrap_or_default()
        };
        result.push(Anchor {
            kind: site.kind.to_owned(),
            find: site.find.clone(),
            occurrence: site.occurrence,
            key: site.key.clone(),
            start,
            line: label(site, translations),
            speaker: speaker.clone(),
            branch: branches
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join("/"),
            before: neighbor(i.wrapping_sub(1)),
            after: neighbor(i + 1),
        });
    }
    result
}
pub fn remember(story: &mut Value, edits: &[Edit], current: &[Anchor], replace: bool) {
    let previous = saved(story);
    let rows = edits
        .iter()
        .filter_map(|e| {
            previous
                .iter()
                .find(|a| !replace && a.matches(e))
                .or_else(|| current.iter().find(|a| a.matches(e)))
        })
        .collect::<Vec<_>>();
    if rows.is_empty() {
        if let Some(obj) = story.get_mut("_editor").and_then(Value::as_object_mut) {
            obj.remove("patch_context");
        }
    } else if story["_editor"].is_null() || story["_editor"].is_object() {
        story["_editor"]["patch_context"] = json!(rows);
    }
}
pub fn saved(story: &Value) -> Vec<Anchor> {
    story["_editor"]["patch_context"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| serde_json::from_value(v.clone()).ok())
        .collect()
}
fn normalized(text: &str) -> Vec<char> {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .take(129)
        .collect()
}
/// Bounded edit distance. A long shared prefix alone is never an exact match.
fn close(a: &[char], b: &[char]) -> bool {
    if a.len().min(b.len()) < 3 || a.len().max(b.len()) > 128 {
        return false;
    }
    let limit = (a.len().max(b.len()) / 5).clamp(1, 10);
    if a.len().abs_diff(b.len()) > limit {
        return false;
    }
    let mut costs: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = costs[0];
        costs[0] = i + 1;
        let mut lowest = costs[0];
        for (j, y) in b.iter().enumerate() {
            let prev = costs[j + 1];
            costs[j + 1] = (prev + 1)
                .min(costs[j] + 1)
                .min(diagonal + usize::from(x != y));
            lowest = lowest.min(costs[j + 1]);
            diagonal = prev;
        }
        if lowest > limit {
            return false;
        }
    }
    costs[b.len()] <= limit
}
#[derive(Clone, Debug)]
pub struct Candidate {
    pub index: usize,
    pub score: usize,
    pub strong: bool,
}
pub fn rank(old: &Anchor, all: &[Anchor]) -> Vec<Candidate> {
    let mut out = vec![];
    let raw = normalized(&old.line);
    for (index, a) in all.iter().enumerate().filter(|(_, a)| a.kind == old.kind) {
        let same_key = a.key.is_some() && old.key == a.key;
        let cmp = normalized(&a.line);
        let exact = old.line == a.line || !raw.is_empty() && raw.len() < 129 && raw == cmp;
        if !same_key && !exact && !close(&raw, &cmp) {
            continue;
        }
        let before = !old.before.is_empty() && old.before == a.before;
        let after = !old.after.is_empty() && old.after == a.after;
        let speaker = !old.speaker.is_empty() && old.speaker == a.speaker;
        let branch = !old.branch.is_empty() && old.branch == a.branch;
        let score = usize::from(same_key) * 80
            + usize::from(exact) * 50
            + usize::from(before) * 15
            + usize::from(after) * 15
            + usize::from(speaker) * 10
            + usize::from(branch) * 10;
        let safe_speaker = old.speaker.is_empty() || speaker;
        let safe_branch = old.branch.is_empty() || branch;
        out.push(Candidate {
            index,
            score,
            strong: (same_key || exact || before || after) && safe_speaker && safe_branch,
        });
    }
    out.sort_by_key(|c| std::cmp::Reverse(c.score));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn lines(s: &str) -> Vec<Anchor> {
        catalog(s, &BTreeMap::new())
    }
    #[test]
    fn never_assume_occurrence_is_identity_across_a_game_update() {
        let old=lines("say(\"前文\")\nsetcharacter(characters.Get(\"sister1\"))\nif rain then\nsay(\"我来还伞了。\")\nend\nsay(\"尾声\")");
        assert_eq!(old[1].speaker, "sister1");
        let locate = |source: &str| rank(&old[1], &lines(source));
        let moved=locate("say(\"序\") say(\"前文\") setcharacter(characters.Get(\"sister1\")) if rain then say(\"我来还伞了。\") end say(\"尾声\")");
        assert_eq!(moved[0].index, 2);
        assert!(moved[0].strong);
        let near=locate("say(\"前文\") setcharacter(characters.Get(\"sister1\")) if rain then say(\"我来还伞啦。\") end say(\"尾声\")");
        assert!(near.len() == 1 && near[0].strong);
        let twice=locate("say(\"我来还伞了。\") say(\"前文\") setcharacter(characters.Get(\"sister1\")) if rain then say(\"我来还伞了。\") end say(\"尾声\")");
        assert_eq!(twice.len(), 2);
        assert_eq!(twice[0].index, 2);
        assert!(locate("say(\"前文\") say(\"尾声\")").is_empty());
    }
    #[test]
    fn snapshots_stay_local_and_never_leak_the_previous_lines() {
        let mut p = crate::project::Project::new_vanilla_patch("DEMO").unwrap();
        let original = lines("say(\"本机前文\") say(\"你好\") say(\"本机后文\")");
        let story = p.stories.get_mut("main").unwrap();
        story["vanilla_patch"]["edits"] =
            json!([{"kind":"say","find":"say(\"你好\")","occurrence":1,"after":"新台词"}]);
        let patch = vanilla_patch::parse(story).unwrap().unwrap();
        remember(story, &patch.edits, &original, false);
        assert_eq!(saved(story)[0].before, "本机前文");
        let dir = tempfile::tempdir().unwrap();
        let path = p.export(&dir.path().join("copy.lommod")).unwrap();
        let entries = crate::package::read_package(&path).unwrap();
        assert!(entries
            .values()
            .all(|v| !String::from_utf8_lossy(v).contains("本机前文")));
        assert_eq!(saved(&p.stories["main"])[0].after, "本机后文");
    }
}
