use crate::Value;
use std::sync::OnceLock;

pub(crate) const MIN_HOST: &str = "1.6.24";

/// These MusicData assets belong to Battle and Combat, outside the Story collection.
pub fn gameplay_key(name: &str) -> Option<&'static str> {
    static KEYS: OnceLock<Value> = OnceLock::new();
    KEYS.get_or_init(|| {
        serde_json::from_str(include_str!("../../../data/ref/gameplay_music_keys.json"))
            .expect("built-in gameplay music keys")
    })[name]
        .as_str()
}

pub(crate) fn uses_gameplay_music_track(story: &Value) -> bool {
    crate::parallel::story_actions(story).any(|(_, node)| {
        let name = match node["type"].as_str() {
            Some("music") if matches!(node["op"].as_str(), None | Some("play")) => &node["name"],
            Some("combat" | "battle") => &node["music"],
            _ => return false,
        };
        name.as_str().and_then(gameplay_key).is_some()
    })
}
