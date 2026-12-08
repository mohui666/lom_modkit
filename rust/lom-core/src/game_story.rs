//! Read the installed game's chapter TextAssets and Simplified Chinese strings.
use crate::game_assets::{self as unity, Reader};
use anyhow::{ensure, Context, Result};
use regex::Regex;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};
use unity_rs_core::studio::Studio;

const PREFIX: &str = "story/chinesetraditional/";
pub struct Stories {
    pub studio: Studio,
    pub sources: BTreeMap<String, String>,
}
impl Stories {
    pub fn open(game: &Path, with_source: bool) -> Result<Self> {
        let studio = unity::open(&game.join("Mortal_Data/globalgamemanagers"))?;
        let manager = studio
            .objects()
            .find(|o| o.class_id() == 147)
            .context("没有找到游戏资源目录")?;
        let entries = manager.read_resource_manager(Default::default())?;
        let mut sources = BTreeMap::new();
        for entry in entries
            .container
            .iter()
            .filter(|e| e.key.starts_with(PREFIX))
        {
            let object = unity::resolve(&studio, manager, entry.asset)?;
            ensure!(object.class_id() == 49, "原版章节资源不是 Lua 文本");
            let name = object.name().context("原版章节资源没有名称")?.to_owned();
            let source = if with_source {
                String::from_utf8(object.read_text_bytes(16 * 1024 * 1024)?)?
                    .trim_start_matches('\u{feff}')
                    .to_owned()
            } else {
                String::new()
            };
            sources.insert(name, source);
        }
        ensure!(!sources.is_empty(), "没有找到原版章节，请检查游戏资源结构");
        Ok(Self { studio, sources })
    }
    pub fn scene_path(&self, game: &Path) -> Result<PathBuf> {
        let settings = self
            .studio
            .objects()
            .find(|o| o.class_id() == 141)
            .context("游戏缺少场景目录")?
            .read_build_settings(Default::default())?;
        let scenes = settings.scenes.context("游戏缺少场景列表")?;
        let index = scenes
            .iter()
            .position(|p| unity::basename(p) == "Story.unity")
            .context("没有找到原版剧情场景")?;
        Ok(game.join(format!("Mortal_Data/sharedassets{index}.assets")))
    }
}
pub fn translations(game: &Path, source: &str) -> Result<BTreeMap<String, String>> {
    let mut keys = BTreeSet::new();
    let mut options = BTreeSet::new();
    for capture in
        Regex::new(r#"GetStoryText\s*\(\s*["']([A-Za-z0-9_-]+)["']"#)?.captures_iter(source)
    {
        keys.insert(capture[1].to_owned());
    }
    for capture in
        Regex::new(r#"["'](O_[A-Za-z0-9_]+(?:\|[^"'\r\n]*)?)["']"#)?.captures_iter(source)
    {
        let reference = capture[1].to_owned();
        keys.insert(reference.split('|').next().unwrap().into());
        options.insert(reference);
    }
    for capture in
        Regex::new(r#"["'][a-z]+\+((?:O_|T_)[A-Za-z0-9_-]+)\+\d+\+\d+["']"#)?.captures_iter(source)
    {
        keys.insert(capture[1].to_owned());
    }
    if keys.is_empty() {
        return Ok(BTreeMap::new());
    }
    let studio = unity::open(&game.join("Mortal_Data/level0"))?;
    let mut result = BTreeMap::new();
    for object in studio
        .objects()
        .filter(|o| o.class_id() == 114 && unity::basename(o.source_path()) == "level0")
    {
        let (namespace, class) = unity::script_type(&studio, object)?;
        if namespace != "Lean.Localization" || class != "LeanLanguageCSV" {
            continue;
        }
        let bytes = unity::raw(object)?;
        let mut r = Reader::at(&bytes, 28);
        r.string()?;
        r.skip(12)?;
        if r.string()? != "ChineseSimplified" {
            continue;
        }
        for _ in 0..3 {
            r.string()?;
        }
        r.skip(4)?;
        for _ in 0..r.count(1_000_000)? {
            let name = r.string()?;
            let text = r.string()?;
            if let Some(key) = name.strip_prefix("Story/") {
                if keys.contains(key) {
                    result.insert(key.to_owned(), text);
                }
            }
        }
    }
    ensure!(
        !result.is_empty(),
        "没有读到原版章节的简体文字，请核对当前游戏版本"
    );
    for reference in options {
        if let Some((key, suffix)) = reference.split_once('|') {
            if let Some(text) = result.get(key) {
                result.insert(reference.clone(), format!("{text}|{suffix}"));
            }
        }
    }
    Ok(result)
}
