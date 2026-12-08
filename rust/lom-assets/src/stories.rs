use crate::unity::{self, Reader};
use anyhow::{ensure, Context, Result};
pub use lom_core::game_story::{translations, Stories};
use regex::Regex;
use serde_json::{json, Value};
use std::{collections::{BTreeMap, BTreeSet}, path::Path};

pub fn read(game: &Path, target: Option<&str>) -> Result<Value> {
    let stories = Stories::open(game, target.is_some())?;
    if let Some(target) = target {
        ensure!(
            Regex::new(r"^[A-Za-z0-9_-]{1,64}$")?.is_match(target) && !target.starts_with("MOD_"),
            "原版章节编号无效"
        );
        let source = stories
            .sources
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(target))
            .map(|(_, s)| s)
            .with_context(|| format!("当前游戏中没有原版章节：{target}"))?;
        Ok(json!({"target":target,"source":source,"translations":translations(game,source)?}))
    } else {
        Ok(json!({"chapters":stories.sources.keys().collect::<Vec<_>>()}))
    }
}
pub fn positions(game: &Path, stories: &Stories) -> Result<BTreeMap<String, Vec<String>>> {
    let scene = stories.scene_path(game)?;
    let studio = unity::open(&scene)?;
    let available: BTreeSet<_> = stories.sources.keys().map(|n| n.to_lowercase()).collect();
    let mut result = BTreeMap::new();
    for object in studio.objects().filter(|o| {
        o.class_id() == 114 && Path::new(o.source_path()).file_name() == scene.file_name()
    }) {
        let (namespace, class) = unity::script_type(&studio, object)?;
        if namespace != "Mortal.Story" || class != "PositionResultData" {
            continue;
        }
        let bytes = unity::raw(object)?;
        let mut r = Reader::at(&bytes, 28);
        let name = r.string()?;
        let count = r.count(100000)?;
        let events = (0..count).map(|_| r.ptr()).collect::<Result<Vec<_>>>()?;
        r.string()?;
        let prefix = r.string()?;
        let mut candidates = BTreeSet::new();
        let default = format!("{prefix}_001");
        if available.contains(&default.to_lowercase()) {
            candidates.insert(default);
        }
        for pointer in events {
            let event = unity::resolve(&studio, object, pointer)?;
            let bytes = unity::raw(event)?;
            let mut r = Reader::at(&bytes, 28);
            r.string()?;
            r.string()?;
            let value = unity::mapping(&studio, event, r.ptr()?)?;
            candidates.insert(format!("{prefix}_{value}"));
        }
        result.insert(name, candidates.into_iter().collect());
    }
    ensure!(!result.is_empty(), "没有读到原版场所检定配置");
    Ok(result)
}
pub fn audio_key(game: &Path, kind: &str, name: &str) -> Result<String> {
    let expected = match kind {
        "music" => "MusicDataCollection",
        "sound" => "SoundDataCollection",
        "env" => "EnvSoundDataCollection",
        _ => anyhow::bail!("试听音频类型无效"),
    };
    let stories = Stories::open(game, false)?;
    let scene = stories.scene_path(game)?;
    let studio = unity::open(&scene)?;
    for object in studio.objects().filter(|o| {
        o.class_id() == 114 && Path::new(o.source_path()).file_name() == scene.file_name()
    }) {
        let (namespace, class) = unity::script_type(&studio, object)?;
        if namespace != "Mortal.Core" || class != expected {
            continue;
        }
        let bytes = unity::raw(object)?;
        let mut r = Reader::at(&bytes, 28);
        r.string()?;
        for _ in 0..r.count(100000)? {
            let entry = unity::resolve(&studio, object, r.ptr()?)?;
            let bytes = unity::raw(entry)?;
            let mut entry = Reader::at(&bytes, 28);
            let asset_name = entry.string()?;
            let key = entry.string()?;
            if asset_name == name {
                return Ok(key);
            }
        }
    }
    if kind == "music" {
        if let Some(key) = lom_core::builtin_music::gameplay_key(name) {
            return Ok(key.to_owned());
        }
    }
    anyhow::bail!("当前游戏的音频集合中没有资源“{name}”。请重新选择资源并确认音效类型；重建工程不会补回缺失资源。")
}
