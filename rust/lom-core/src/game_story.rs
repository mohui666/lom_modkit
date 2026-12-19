//! Read the installed game's chapter TextAssets and Simplified Chinese strings.
use crate::game_assets::{self as unity, Reader};
use anyhow::{ensure, Context, Result};
use regex::Regex;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};
use unity_rs_core::studio::Studio;

mod direct;

pub(crate) fn chapter_sources(game: &Path) -> Result<BTreeMap<String, String>> {
    direct::sources(game, None).or_else(|_| Stories::open(game, true).map(|s| s.sources))
}

/// Return sorted asset names without reading every chapter body.
pub fn chapter_names(game: &Path) -> Result<Vec<String>> {
    let catalog = direct::sources(game, Some(&|_| false))
        .or_else(|_| Stories::open(game, false).map(|s| s.sources))?;
    Ok(catalog.into_keys().collect())
}

pub fn chapter_source(game: &Path, target: &str) -> Result<Option<String>> {
    let matches = |name: &str| name.eq_ignore_ascii_case(target);
    let catalog = direct::sources(game, Some(&matches))
        .or_else(|_| Stories::open(game, true).map(|s| s.sources))?;
    Ok(catalog
        .into_iter()
        .find_map(|(name, source)| matches(&name).then_some(source)))
}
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
    let mut result = read_translations(game, |key| keys.contains(key))?;
    for reference in options {
        if let Some((key, suffix)) = reference.split_once('|') {
            if let Some(text) = result.get(key) {
                result.insert(reference.clone(), format!("{text}|{suffix}"));
            }
        }
    }
    Ok(result)
}

/// Read the localization table once when every chapter is being indexed.
pub(crate) fn read_translations(
    game: &Path,
    accept: impl Fn(&str) -> bool,
) -> Result<BTreeMap<String, String>> {
    direct::translations(game, &accept).or_else(|_| studio_translations(game, &accept))
}
fn studio_translations(
    game: &Path,
    accept: &impl Fn(&str) -> bool,
) -> Result<BTreeMap<String, String>> {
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
        read_table(r, accept, &mut result)?;
    }
    ensure!(
        !result.is_empty(),
        "没有读到原版章节的简体文字，请核对当前游戏版本"
    );
    Ok(result)
}
fn read_table(
    mut r: Reader<'_>,
    accept: &impl Fn(&str) -> bool,
    result: &mut BTreeMap<String, String>,
) -> Result<()> {
    r.skip(12)?;
    if r.str_ref()? != "ChineseSimplified" {
        return Ok(());
    }
    for _ in 0..3 {
        r.str_ref()?;
    }
    r.skip(4)?;
    for _ in 0..r.count(1_000_000)? {
        let name = r.str_ref()?;
        let text = r.str_ref()?;
        if let Some(key) = name.strip_prefix("Story/") {
            if accept(key) {
                result.insert(key.to_owned(), text.to_owned());
            }
        }
    }
    Ok(())
}
