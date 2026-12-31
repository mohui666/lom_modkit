//! Confined resources, deterministic v3 packages and read-only integrity checks.
use crate::{codegen::compile_story, content, load_json, localization, stable_json, validate};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{BufReader, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};
use unicode_casefold::UnicodeCaseFold;
use zip::{write::SimpleFileOptions, CompressionMethod, DateTime, ZipArchive, ZipWriter};

const INSPECTION_PREVIEW_BYTES: usize = 4 * 1024 * 1024;
const CONTENT_HASH: &str = "package-content.sha256";
const STORY_HASH: &str = "story-lua.sha256";
pub type Entries = BTreeMap<String, Vec<u8>>;
pub mod shared_media;

pub fn canonical_archive_name(name: &str) -> Result<String> {
    ensure!(
        !name.is_empty() && !name.contains(['\0', '\\']) && !name.starts_with('/'),
        "包内不安全路径: {name:?}"
    );
    let body = name.strip_suffix('/').unwrap_or(name);
    ensure!(!body.is_empty(), "包内空路径");
    for part in body.split('/') {
        ensure!(
            !part.is_empty()
                && part != "."
                && part != ".."
                && !part.contains(':')
                && !part.ends_with(['.', ' ']),
            "包内非规范路径: {name:?}"
        );
        let stem = part.split('.').next().unwrap().to_uppercase();
        let numbered = (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && matches!(stem.as_bytes()[3], b'1'..=b'9');
        ensure!(
            !["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) && !numbered,
            "包内 Windows 设备名: {name}"
        );
    }
    Ok(name.into())
}
pub fn resolve_confined_file(root: &Path, path: &Path) -> Result<PathBuf> {
    ConfinedRoot::new(root)?.resolve(path)
}

/// Reuse the canonical root within a single asset validation pass. The leaf
/// must still be resolved for every distinct path, including directory links.
pub struct ConfinedRoot(PathBuf);

impl ConfinedRoot {
    pub fn new(root: &Path) -> Result<Self> {
        Ok(Self(root.canonicalize()?))
    }

    pub fn resolve(&self, path: &Path) -> Result<PathBuf> {
        let real = path
            .canonicalize()
            .with_context(|| format!("无法读取 {}", path.display()))?;
        ensure!(
            real.starts_with(&self.0) && real.is_file(),
            "文件指向项目目录外或不是普通文件: {}",
            path.display()
        );
        Ok(real)
    }
}
pub(crate) fn folded(name: &str) -> String {
    name.case_fold().collect()
}
pub(crate) fn check_names<'a>(names: impl IntoIterator<Item = &'a str>) -> Result<()> {
    let mut seen = BTreeSet::new();
    let mut files = BTreeSet::new();
    let mut dirs = BTreeSet::new();
    for name in names {
        canonical_archive_name(name)?;
        let fold = folded(name);
        ensure!(
            seen.insert(fold.clone()),
            "包内重复或大小写冲突路径: {name}"
        );
        if name.ends_with('/') {
            dirs.insert(fold.trim_end_matches('/').to_string());
        } else {
            files.insert(fold);
        }
    }
    for name in &seen {
        let parts: Vec<_> = name.trim_end_matches('/').split('/').collect();
        for end in 1..parts.len() {
            ensure!(
                !files.contains(&parts[..end].join("/")),
                "包内路径同时作为文件和目录: {name}"
            );
        }
    }
    ensure!(files.is_disjoint(&dirs), "包内路径同时作为文件和目录");
    Ok(())
}
pub fn content_hash(entries: &Entries) -> String {
    let mut hash = Sha256::new();
    for (name, data) in entries
        .iter()
        .filter(|(n, _)| n.as_str() != CONTENT_HASH && !n.ends_with('/'))
    {
        hash.update((name.len() as u32).to_be_bytes());
        hash.update(name.as_bytes());
        hash.update((data.len() as u64).to_be_bytes());
        hash.update(data);
    }
    format!("{:X}", hash.finalize())
}
fn sha(data: &[u8]) -> String {
    format!("{:X}", Sha256::digest(data))
}
pub fn verify_integrity(entries: &Entries) -> Result<()> {
    verify_integrity_with_hash(entries, || content_hash(entries))
}
fn verify_integrity_with_hash(entries: &Entries, hash: impl FnOnce() -> String) -> Result<()> {
    let record = entries
        .get(CONTENT_HASH)
        .context("缺少 package-content.sha256")?;
    let expected = format!("algorithm=lom-entry-sha256-v1\nsha256={}\n", hash());
    ensure!(
        record == expected.as_bytes(),
        "package-content.sha256 校验失败"
    );
    let record = std::str::from_utf8(entries.get(STORY_HASH).context("缺少 story-lua.sha256")?)?;
    let mut lines = record.lines();
    ensure!(
        lines.next() == Some("algorithm=lom-story-lua-sha256-v1"),
        "story-lua.sha256 algorithm 无效"
    );
    let mut linked = BTreeSet::new();
    for line in lines.filter(|l| !l.is_empty()) {
        let cols: Vec<_> = line.split('\t').collect();
        ensure!(cols.len() == 4, "story-lua.sha256 必须四列");
        ensure!(
            cols[0].starts_with("story/")
                && cols[0].ends_with(".json")
                && cols[2].starts_with("lua/")
                && cols[2].ends_with(".lua"),
            "Story/Lua 记录路径无效"
        );
        ensure!(linked.insert(cols[2].to_string()), "重复 Lua 完整性记录");
        for (path, hash) in [(cols[0], cols[1]), (cols[2], cols[3])] {
            ensure!(
                entries.get(path).is_some_and(|bytes| sha(bytes) == hash),
                "Story/Lua 完整性校验失败: {path}"
            );
        }
    }
    let expected: BTreeSet<_> = entries
        .keys()
        .filter(|n| n.starts_with("lua/") && n.ends_with(".lua"))
        .cloned()
        .collect();
    ensure!(
        !linked.is_empty() && linked == expected,
        "Story/Lua 完整性记录与 Lua 条目集合不一致"
    );
    Ok(())
}
// zip 2.x stores central-directory entries in a name-keyed map. Duplicate
// names disappear before `len`/`by_index`, so inspect the raw record count as
// well. ZIP64 extra fields do not change the fixed central header or its
// variable-name/extra/comment lengths.
fn validate_raw_directory(file: &mut File, start: u64, unique_count: usize) -> Result<()> {
    file.seek(SeekFrom::Start(start))?;
    let limit = file.metadata()?.len();
    let mut count = 0;
    loop {
        let mut signature = [0u8; 4];
        file.read_exact(&mut signature)
            .context("ZIP 中央目录被截断")?;
        if signature != [0x50, 0x4b, 0x01, 0x02] {
            break;
        }
        count += 1;
        let mut header = [0u8; 42];
        file.read_exact(&mut header)
            .context("ZIP 中央目录头被截断")?;
        let name = u16::from_le_bytes([header[24], header[25]]) as u64;
        let extra = u16::from_le_bytes([header[26], header[27]]) as u64;
        let comment = u16::from_le_bytes([header[28], header[29]]) as u64;
        let next = file
            .stream_position()?
            .checked_add(name + extra + comment)
            .context("ZIP 中央目录长度溢出")?;
        ensure!(next <= limit, "ZIP 中央目录长度超出文件");
        file.seek(SeekFrom::Start(next))?;
    }
    ensure!(
        count == unique_count,
        "包内存在重复路径或中央目录条目数量不一致"
    );
    Ok(())
}
pub(crate) fn read_archive(file: &mut File) -> Result<Entries> {
    let (mut archive, listing) = checked_archive(file.try_clone()?)?;
    let mut entries = Entries::new();
    for (i, name) in listing.into_iter().enumerate() {
        let mut entry = archive.by_index(i)?;
        let bytes = read_entry_bytes(&mut entry)?;
        if !name.ends_with('/') {
            entries.insert(name, bytes);
        }
    }
    Ok(entries)
}

pub(crate) fn checked_archive(file: File) -> Result<(ZipArchive<BufReader<File>>, Vec<String>)> {
    let mut raw_directory = file.try_clone()?;
    let mut archive = ZipArchive::new(BufReader::with_capacity(32 * 1024, file))?;
    validate_raw_directory(
        &mut raw_directory,
        archive.central_directory_start(),
        archive.len(),
    )?;
    let mut listing = Vec::new();
    for i in 0..archive.len() {
        // No decoder or CRC state is needed until the validated read below.
        let entry = archive.by_index_raw(i)?;
        ensure!(!entry.is_symlink(), "包内不允许符号链接: {}", entry.name());
        listing.push(entry.name().to_owned());
    }
    check_names(listing.iter().map(String::as_str))?;
    Ok((archive, listing))
}

pub(crate) fn read_entry_bytes(entry: &mut zip::read::ZipFile<'_>) -> Result<Vec<u8>> {
    let mut remaining = usize::try_from(entry.size()).context("条目超出当前系统的地址空间")?;
    let mut bytes = Vec::new();
    let mut buffer = [0; 64 * 1024];
    while remaining > 0 {
        let chunk = remaining.min(buffer.len());
        let count = entry.read(&mut buffer[..chunk])?;
        ensure!(count > 0, "包内条目大小不符: {}", entry.name());
        // Reserve once for ordinary images after the first decoded block.
        // Never trust a ZIP header enough to allocate an unbounded buffer.
        if bytes.is_empty() && count == buffer.len() {
            bytes.try_reserve_exact(remaining.min(8 * 1024 * 1024))
        } else {
            bytes.try_reserve(count)
        }
        .with_context(|| format!("内存不足，无法读取 {}", entry.name()))?;
        bytes.extend_from_slice(&buffer[..count]);
        remaining -= count;
    }
    ensure!(
        entry.read(&mut buffer[..1])? == 0,
        "包内条目大小不符: {}",
        entry.name()
    );
    Ok(bytes)
}
pub fn read_package(path: &Path) -> Result<Entries> {
    let entries = read_archive(&mut File::open(path)?)?;
    validate_entries(&entries)?;
    Ok(entries)
}
pub(crate) struct Documents {
    pub(crate) media: Vec<(String, String)>,
    pub(crate) manifest: Value,
    pub(crate) scenario: Option<Value>,
    pub(crate) stories: BTreeMap<String, Value>,
}
pub(crate) fn open_project(path: PathBuf) -> Result<crate::project::Project> {
    let entries = read_archive(&mut File::open(&path)?)?;
    let documents = validate_entries(&entries)?;
    crate::project::Project::from_verified_package(path, documents, entries)
}
fn read_manifest(entries: &Entries) -> Result<Value> {
    Ok(serde_json::from_slice(
        entries
            .get("manifest.json")
            .context("包缺少 manifest.json")?,
    )?)
}
fn validate_entries(entries: &Entries) -> Result<Documents> {
    let manifest = read_manifest(entries)?;
    validate::validate_manifest(&manifest)?;
    verify_integrity(entries)?;
    let media = shared_media::validate(entries, &manifest)?;
    let stories = verify_story_lua_pairs(entries, &manifest, &media)?;
    finish_documents(entries, manifest, stories, media)
}
fn finish_documents(
    entries: &Entries,
    manifest: Value,
    stories: BTreeMap<String, Value>,
    media: Vec<(String, String)>,
) -> Result<Documents> {
    crate::hhg::validate_entries(&manifest,entries)?;
    crate::hrs::validate_entries(&manifest,entries)?;
    let scenario = if crate::scenario::enabled(&manifest) {
        let config: Value =
            serde_json::from_slice(entries.get("scenario.json").context("缺少 scenario.json")?)?;
        crate::scenario::validate(&config, &manifest, &stories)?;
        Some(config)
    } else {
        ensure!(
            !entries.contains_key("scenario.json"),
            "scenario.json 需要 manifest.play_mode"
        );
        None
    };
    Ok(Documents {
        media,
        manifest,
        scenario,
        stories,
    })
}
/// Read-only inspection can explain a malformed manifest or integrity failure.
/// Unsafe ZIP containers are still rejected before any preview is produced.
pub fn inspect_package(path: &Path) -> Result<Value> {
    Ok(inspect(path, false)?.0)
}
/// Build a project from the same verified documents for subsequent editor checks.
pub fn inspect_package_with_project(
    path: &Path,
) -> Result<(Value, Option<crate::project::Project>)> {
    inspect(path, true)
}
fn inspect(path: &Path, load_project: bool) -> Result<(Value, Option<crate::project::Project>)> {
    let mut file = File::open(path)?;
    let entries = read_archive(&mut file)?;
    file.rewind()?;
    // Only the inspector needs the archive and per-entry digest columns.
    // For media-heavy packages compute them alongside document verification.
    // The reader remains on the original handle, even if the path is replaced.
    let details = || inspection_details(&file, &entries);
    let (documents, report) = std::thread::scope(|scope| -> Result<_> {
        let worker = if file.metadata()?.len() >= 4 * 1024 * 1024 {
            std::thread::Builder::new()
                .spawn_scoped(scope, details)
                .ok()
        } else {
            None
        };
        let content_digest = content_hash(&entries);
        let integrity = verify_integrity_with_hash(&entries, || content_digest.clone());
        let integrity_verified = integrity.is_ok();
        let manifest = read_manifest(&entries);
        let manifest_preview = manifest.as_ref().ok().cloned();
        let mut source_lua_match = false;
        let documents = manifest.and_then(|manifest| {
            // Report the source comparison even if an independent check fails, but
            // keep the import error in its usual manifest/integrity/source order.
            let media = shared_media::validate(&entries, &manifest)?;
            let stories = verify_story_lua_pairs(&entries, &manifest, &media);
            source_lua_match = stories.is_ok();
            validate::validate_manifest(&manifest)?;
            integrity?;
            finish_documents(&entries, manifest, stories?, media)
        });
        let (rows, package_hash) = match worker {
            Some(h) => h
                .join()
                .map_err(|_| anyhow::anyhow!("校验包文件时线程异常"))??,
            None => details()?,
        };
        let error = documents.as_ref().err().map(|e| format!("{e:#}"));
        let report = json!({
            "ok": error.is_none(),
            "validation_error": error,
            "manifest": manifest_preview,
            "integrity_verified": integrity_verified,
            "source_lua_match": source_lua_match,
            "content_hash": content_digest,
            "package_sha256": package_hash,
            "entries": rows
        });
        Ok((documents, report))
    })?;
    let project = match documents {
        Ok(documents) if load_project => Some(crate::project::Project::from_verified_package(
            path.canonicalize()?,
            documents,
            entries,
        )?),
        _ => None,
    };
    Ok((report, project))
}
fn inspection_details(file: &File, entries: &Entries) -> Result<(Vec<Value>, String)> {
    let mut package_hash = Sha256::new();
    let mut input = BufReader::with_capacity(128 * 1024, file);
    std::io::copy(&mut input, &mut package_hash)?;
    let rows = entries
        .iter()
        .map(|(name, bytes)| {
            let is_text = ["json", "lua", "txt", "sha256", "md"].contains(
                &Path::new(name)
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or(""),
            );
            let count = bytes.len().min(INSPECTION_PREVIEW_BYTES);
            let preview = is_text.then(|| {
                String::from_utf8_lossy(&bytes[..count])
                    .trim_start_matches('\u{feff}')
                    .to_owned()
            });
            json!({"path":name,"size":bytes.len(),"sha256":sha(bytes),"preview":preview,
            "preview_truncated":is_text&&bytes.len()>count})
        })
        .collect();
    Ok((rows, format!("{:X}", package_hash.finalize())))
}
/// Hashes establish byte consistency only. Independently compile the authored
/// documents so rewriting both hashes cannot conceal substituted executable Lua.
/// Bundled resources are confined to a disposable directory, never registered.
fn verify_story_lua_pairs(
    entries: &Entries,
    manifest: &Value,
    media: &[(String, String)],
) -> Result<BTreeMap<String, Value>> {
    let mut stories = BTreeMap::new();
    let declared_deltas = delta_ids(manifest)?;
    let mut actual_deltas = BTreeSet::new();
    let mut game = None;
    for (name, bytes) in entries {
        if let Some(id) = name
            .strip_prefix("story/")
            .and_then(|s| s.strip_suffix(".json"))
        {
            ensure!(
                !id.is_empty() && !id.contains('/'),
                "包内 Story 路径层级无效: {name}"
            );
            let mut story: Value = serde_json::from_slice(bytes)
                .with_context(|| format!("包内 {name} 不是合法 JSON"))?;
            ensure!(
                story["id"].as_str() == Some(id),
                "包内 {name} 的 id 与文件名不一致"
            );
            ensure!(
                entries.contains_key(&format!("lua/{id}.lua")),
                "包内 Story 缺少对应 Lua: {name}"
            );
            if story.get("vanilla_delta").is_some() {
                ensure!(
                    declared_deltas.contains(id),
                    "原版差量章节 {id} 缺少清单声明"
                );
                if game.is_none() {
                    game = Some(
                        crate::vanilla_delta::Game::discover()?
                            .context("打开原版差量包需要对应版本的《活侠传》游戏目录")?,
                    );
                }
                story = crate::vanilla_delta::expand(story, game.as_ref().unwrap())
                    .with_context(|| format!("还原章节 {id}"))?;
                actual_deltas.insert(id.to_owned());
            }
            stories.insert(id.to_owned(), story);
        }
    }
    ensure!(
        actual_deltas == declared_deltas,
        "原版差量章节与清单声明不一致"
    );
    if !declared_deltas.is_empty() {
        verify_delta_localization(entries, &stories)?;
    }
    ensure!(!stories.is_empty(), "包内没有 story/*.json");
    if stories.values().any(validate::needs_performance_host) {
        let required = validate::PERFORMANCE_HOST;
        ensure!(
            !validate::host_below(manifest, "min_host_version", required)?,
            "移动曲线与音乐交叉淡化需要 Host {required}"
        );
    }
    if has_lover_bindings(entries)? || stories.values().any(validate::needs_authoring_host) {
        let required = validate::AUTHORING_MIN_HOST;
        // The local 1.6.28 preview already emitted this exact authoring format.
        // Recognize it only on read. All exports require the public Host below.
        ensure!(
            manifest["min_host_version"] == "1.6.28"
                || !validate::host_below(manifest, "min_host_version", required)?,
            "作品使用新版演出、心系或检定参数，需要 Host {required}"
        );
    }
    if stories.values().any(validate::uses_combat_player) {
        let required = validate::COMBAT_PLAYER_MIN_HOST;
        ensure!(
            !validate::host_below(manifest, "min_host_version", required)?,
            "决斗自选我方角色需要 Host {required}"
        );
    }
    if stories.values().any(validate::uses_combat_draw) {
        let required = validate::COMBAT_DRAW_MIN_HOST;
        ensure!(
            !validate::host_below(manifest, "min_host_version", required)?,
            "决斗僵持分支需要 Host {required}"
        );
    }
    if stories.values().any(crate::activity_menu::uses_feature) {
        ensure!(
            !validate::host_below(manifest, "min_host_version", crate::activity_menu::MIN_HOST)?,
            "议题面板要求最低 Host 版本 {}",
            crate::activity_menu::MIN_HOST
        );
        crate::activity_menu::validate_chapters(&stories)?;
    }
    let overrides = crate::vanilla_patch::targets(&stories)?;
    let declared: BTreeMap<String, String> = manifest
        .get("vanilla_overrides")
        .cloned()
        .map(serde_json::from_value)
        .transpose()?
        .unwrap_or_default();
    ensure!(overrides == declared, "原版章节补丁声明与 Story 不一致");
    let catalog =
        validate::extend_portrait_catalog(&content::archive_character_extensions(entries)?);
    let resources = crate::codegen::CompileContent::Archive(entries, &catalog, media);
    for (path, packaged) in entries
        .iter()
        .filter(|(path, _)| path.starts_with("lua/") && path.ends_with(".lua"))
    {
        let parts: Vec<_> = path.split('/').collect();
        let (id, locale) = match parts.as_slice() {
            ["lua", file] => (&file[..file.len() - 4], None),
            ["lua", locale, file] => {
                let locale = localization::normalize_locale(locale);
                ensure!(
                    localization::SUPPORTED_LOCALES.contains(&locale),
                    "包内包含不支持的 locale Lua 路径: {path}"
                );
                (&file[..file.len() - 4], Some(locale))
            }
            _ => anyhow::bail!("包内 Lua 路径层级无效: {path}"),
        };
        let source = format!("story/{id}.json");
        let story = stories
            .get(id)
            .with_context(|| format!("包内 Lua 没有对应 Story: {path}"))?;
        let localized;
        let story = if let Some(locale) = locale {
            localized = localization::apply_story_locale(story, locale)?;
            &localized
        } else {
            story
        };
        let generated =
            crate::codegen::compile_story_with_archive(story, manifest, &source, resources);
        if declared_deltas.contains(id) {
            ensure!(
                packaged == crate::vanilla_delta::lua_reference(id).as_bytes(),
                "包内 {path} 不是对应 {source} 的差量引用，拒绝导入"
            );
            generated.with_context(|| format!("无法编译差量章节 {source}"))?;
            continue;
        }
        let old_displayed_set = story["nodes"].as_array().is_some_and(|nodes| {
            nodes.iter().any(|node| {
                node["type"] == "stat_set"
                    && node["update"] == true
                    && node.get("show_message").is_none()
            })
        });
        let matches_compiled =
            |lua: &str| crate::codegen::matches_compiled_lua(story, lua, packaged);
        let matches = generated.as_ref().is_ok_and(|lua| matches_compiled(lua))
            || (crate::vanilla_import::uses_duel_continuation(story)
                && crate::codegen::compile_story_previous_duel_effects(
                    story,
                    Some(manifest),
                    Some(&source),
                    resources,
                )
                .is_ok_and(|lua| matches_compiled(&lua)))
            || crate::codegen::compile_story_previous_think_mask(
                story,
                Some(manifest),
                Some(&source),
                resources,
            )
            .is_ok_and(|lua| matches_compiled(&lua))
            || crate::codegen::compile_story_previous_dialogue_portraits(
                story,
                Some(manifest),
                Some(&source),
                resources,
            )
            .is_ok_and(|lua| matches_compiled(&lua))
            || crate::codegen::compile_story_previous_parallel_shock(
                story,
                Some(manifest),
                Some(&source),
                resources,
            )
            .is_ok_and(|lua| matches_compiled(&lua))
            || crate::codegen::compile_story_previous_big_picture_fades(
                story,
                Some(manifest),
                Some(&source),
                resources,
            )
            .is_ok_and(|lua| matches_compiled(&lua))
            || crate::codegen::compile_story_previous_big_pictures(
                story,
                Some(manifest),
                Some(&source),
                resources,
            )
            .is_ok_and(|lua| matches_compiled(&lua))
            || matches_compiled(
                &crate::codegen::compile_story_previous_shock_wait(
                    story,
                    Some(manifest),
                    Some(&source),
                    resources,
                )
                .with_context(|| format!("无法复编译 {source} 以验证 {path}"))?,
            )
            || matches_compiled(&crate::codegen::compile_story_previous_visual_calls(
                story,
                Some(manifest),
                Some(&source),
                resources,
            )?)
            || (old_displayed_set
                && matches_compiled(&crate::codegen::compile_story_previous_stat_sets(
                    story,
                    Some(manifest),
                    Some(&source),
                    resources,
                )?));
        ensure!(
            matches,
            "包内 {path} 不是由对应 {source} 编译生成，拒绝导入"
        );
    }
    Ok(stories)
}

fn verify_delta_localization(entries: &Entries, stories: &BTreeMap<String, Value>) -> Result<()> {
    let read_texts = |path: &str| -> Result<BTreeMap<String, String>> {
        let bytes = entries
            .get(path)
            .with_context(|| format!("原版差量包缺少 {path}"))?;
        serde_json::from_slice(bytes)
            .with_context(|| format!("原版差量包的 {path} 必须为字符串台词表"))
    };
    let base_texts = read_texts("texts.json")?;
    let Some(metadata) = entries.get("localization.json") else {
        let has_localized_entries = entries.keys().any(|path| {
            path.starts_with("texts/")
                || path
                    .strip_prefix("lua/")
                    .is_some_and(|lua| lua.contains('/'))
        });
        ensure!(
            !has_localized_entries
                && !stories
                    .values()
                    .any(|story| story.get("localization").is_some()),
            "原版差量包缺少 localization.json"
        );
        return Ok(());
    };
    let metadata: Value =
        serde_json::from_slice(metadata).context("localization.json 不是合法 JSON")?;
    ensure!(metadata["schema"] == 1, "localization.json schema 必须为 1");
    let default = &metadata["default_locale"];
    let fallback = metadata.get("fallback_locale").unwrap_or(default);
    ensure!(
        [default, fallback].into_iter().all(|locale| {
            locale.as_str().is_some_and(|value| {
                localization::SUPPORTED_LOCALES.contains(&localization::normalize_locale(value))
            })
        }),
        "localization.json 的 default_locale/fallback_locale 只支持 chs/cht/ja/ko"
    );
    for locale in localization::SUPPORTED_LOCALES {
        for id in stories.keys() {
            let path = format!("lua/{locale}/{id}.lua");
            ensure!(entries.contains_key(&path), "原版差量包缺少 {path}");
        }
        let path = format!("texts/{locale}.json");
        let texts = read_texts(&path)?;
        ensure!(
            texts.keys().eq(base_texts.keys()),
            "{path} 的 key 必须与 texts.json 完全一致"
        );
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn delta_localization_requires_each_chapter_and_complete_text_tables() {
    let mut entries = Entries::from([("texts.json".into(), br#"{"line":"default"}"#.to_vec())]);
    let mut stories = BTreeMap::from([("main".into(), json!({})), ("side".into(), json!({}))]);
    verify_delta_localization(&entries, &stories).unwrap();
    stories.get_mut("side").unwrap()["localization"] = json!({"default_locale": "chs"});
    assert!(verify_delta_localization(&entries, &stories)
        .unwrap_err()
        .to_string()
        .contains("localization.json"));

    entries.insert(
        "localization.json".into(),
        br#"{"schema":1,"default_locale":"chs"}"#.to_vec(),
    );
    for locale in localization::SUPPORTED_LOCALES {
        entries.insert(
            format!("texts/{locale}.json"),
            br#"{"line":"translated"}"#.to_vec(),
        );
        for id in stories.keys() {
            entries.insert(format!("lua/{locale}/{id}.lua"), Vec::new());
        }
    }
    verify_delta_localization(&entries, &stories).unwrap();
    entries.insert("texts/ja.json".into(), b"{}".to_vec());
    assert!(verify_delta_localization(&entries, &stories)
        .unwrap_err()
        .to_string()
        .contains("texts/ja.json"));
    entries.remove("lua/ja/side.lua");
    assert!(verify_delta_localization(&entries, &stories)
        .unwrap_err()
        .to_string()
        .contains("lua/ja/side.lua"));
}

fn delta_ids(manifest: &Value) -> Result<BTreeSet<String>> {
    let Some(ids) = manifest.get("vanilla_deltas") else {
        ensure!(
            manifest.get("vanilla_delta_text_order").is_none(),
            "没有声明原版差量章节，无法使用差量台词顺序"
        );
        return Ok(BTreeSet::new());
    };
    ensure!(
        manifest
            .get("vanilla_delta_text_order")
            .is_none_or(|version| version == 1),
        "不支持的原版差量台词顺序版本"
    );
    let required = crate::vanilla_delta::MIN_HOST;
    ensure!(
        !validate::host_below(manifest, "min_host_version", required)?,
        "原版差量要求最低 Host 版本 {required}"
    );
    let ids = ids.as_array().context("vanilla_deltas 必须是章节列表")?;
    let mut result = BTreeSet::new();
    for id in ids {
        let id = id.as_str().context("vanilla_deltas 包含无效章节编号")?;
        ensure!(
            crate::vanilla_patch::valid_target(id) && result.insert(id.to_owned()),
            "vanilla_deltas 中的章节编号无效或重复：{id}"
        );
    }
    ensure!(!result.is_empty(), "vanilla_deltas 为空");
    Ok(result)
}

/// Avoid deflating large compressed assets a second time on every F5/export.
/// Use the data signature, not a user-controlled file extension. Keep the
/// same deterministic metadata and content hash for both ZIP methods.
fn compressed_media(name: &str, bytes: &[u8]) -> bool {
    name == crate::hrs::ASSET || bytes.len() >= 128 * 1024
        && name.starts_with("assets/")
        && (bytes.starts_with(b"\x89PNG\r\n\x1a\n")
            || bytes.starts_with(b"\xff\xd8\xff")
            || bytes.starts_with(b"GIF89a")
            || bytes.starts_with(b"GIF87a")
            || bytes.starts_with(b"OggS")
            || bytes.starts_with(b"fLaC")
            || bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
}

pub fn write_package(mut entries: Entries, output: &Path) -> Result<PathBuf> {
    ensure!(
        !entries.keys().any(|name| name.ends_with('/')),
        "打包器不接受目录条目"
    );
    ensure!(
        !entries.contains_key(CONTENT_HASH),
        "package-content.sha256 由打包器保留"
    );
    const HASH_PREFIX: &str = "algorithm=lom-entry-sha256-v1\nsha256=";
    check_names(
        entries
            .keys()
            .map(String::as_str)
            .chain(std::iter::once(CONTENT_HASH)),
    )?;
    entries.insert(
        CONTENT_HASH.into(),
        format!("{HASH_PREFIX}{}\n", content_hash(&entries)).into_bytes(),
    );
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    {
        let mut archive = ZipWriter::new(temp.as_file_mut());
        let metadata = SimpleFileOptions::default()
            .last_modified_time(DateTime::default())
            .unix_permissions(0o644);
        let stored = metadata.compression_method(CompressionMethod::Stored);
        let deflated = metadata
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(9));
        for (name, bytes) in entries {
            let options = if compressed_media(&name, &bytes) {
                stored
            } else {
                deflated
            };
            archive.start_file(
                name,
                options.large_file(bytes.len() as u64 >= u64::from(u32::MAX)),
            )?;
            archive.write_all(&bytes)?;
        }
        archive.finish()?;
    }
    temp.as_file().sync_all()?;
    temp.persist(output)?;
    Ok(output.to_path_buf())
}

pub fn free_trigger_from_node(node: &Value) -> Option<Value> {
    if node["type"] != "free_trigger"
        || !node["position"].as_str().is_some_and(|s| !s.is_empty())
        || !node["script"].as_str().is_some_and(|s| !s.is_empty())
    {
        return None;
    }
    let mut trigger =
        json!({"type":"position","position":node["position"],"script":node["script"]});
    for key in ["when_flag_set", "when_flag_clear"] {
        if node[key].as_str().is_some_and(|s| !s.trim().is_empty()) {
            trigger[key] = json!(node[key].as_str().unwrap().trim());
        }
    }
    for key in ["when_month", "when_stage"] {
        let raw = &node[key];
        if raw.is_null() || raw == "" || raw == "any" {
            continue;
        }
        let rendered = raw
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| raw.to_string());
        if let Ok(n) = rendered.trim().parse::<i64>() {
            trigger[key] = json!(n);
        } else {
            return None;
        }
    }
    if let Some(character) = node["when_affinity"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
    {
        trigger["when_affinity"] = json!({"character":character.trim(),"min":node.get("when_affinity_min").unwrap_or(&json!(0))});
    }
    Some(trigger)
}
#[test]
fn mixed_media_archives_are_deterministic_and_keep_logical_content() {
    let root = tempfile::tempdir().unwrap();
    let a = root.path().join("a.lommod");
    let b = root.path().join("b.lommod");
    let mut image = b"\x89PNG\r\n\x1a\n".to_vec();
    image.resize(150 * 1024, 0xab);
    let entries = Entries::from([
        ("assets/portrait.png".into(), image),
        ("assets/voice.wav".into(), b"RIFF0000WAVE".repeat(16_000)),
        ("assets/misnamed.png".into(), vec![0; 150 * 1024]),
        ("lua/main.lua".into(), b"return true".to_vec()),
    ]);
    write_package(entries.clone(), &a).unwrap();
    write_package(entries.clone(), &b).unwrap();
    assert_eq!(fs::read(&a).unwrap(), fs::read(&b).unwrap());
    let mut zip = ZipArchive::new(File::open(&a).unwrap()).unwrap();
    assert_eq!(
        zip.by_name("assets/portrait.png").unwrap().compression(),
        CompressionMethod::Stored
    );
    for path in ["assets/voice.wav", "assets/misnamed.png", "lua/main.lua"] {
        assert_eq!(
            zip.by_name(path).unwrap().compression(),
            CompressionMethod::Deflated
        );
    }
    let mut unpacked = read_archive(&mut File::open(&a).unwrap()).unwrap();
    unpacked.remove(CONTENT_HASH);
    assert_eq!(unpacked, entries);
}

fn merge_triggers(manifest: &mut Value, stories: &BTreeMap<String, Value>) -> Result<()> {
    let generated: Vec<_> = stories
        .values()
        .flat_map(|s| s["nodes"].as_array().into_iter().flatten())
        .filter_map(free_trigger_from_node)
        .collect();
    let previous = manifest
        .get("node_free_triggers")
        .cloned()
        .unwrap_or(json!([]));
    ensure!(
        previous
            .as_array()
            .is_some_and(|v| v.iter().all(Value::is_object)),
        "node_free_triggers 必须为对象数组"
    );
    if generated.is_empty() && previous.as_array().unwrap().is_empty() {
        return Ok(());
    }
    ensure!(
        manifest["campaign"].is_object(),
        "自由模式触发缺少 campaign"
    );
    let mut current = manifest["campaign"]["triggers"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    for old in previous.as_array().unwrap().iter().rev() {
        if let Some(i) = current.iter().rposition(|v| v == old) {
            current.remove(i);
        }
    }
    let mut tracked = Vec::new();
    for trigger in generated {
        if !current.contains(&trigger) {
            current.push(trigger.clone());
            tracked.push(trigger);
        }
    }
    manifest["campaign"]["triggers"] = json!(current);
    if tracked.is_empty() {
        manifest
            .as_object_mut()
            .unwrap()
            .remove("node_free_triggers");
    } else {
        manifest["node_free_triggers"] = json!(tracked);
    }
    Ok(())
}
#[derive(Clone, Copy)]
enum PackSource<'a> {
    Directory(&'a Path),
    Project(&'a crate::project::Assets),
}

impl PackSource<'_> {
    fn extensions(self) -> Result<BTreeMap<String, (String, Value)>> {
        match self {
            Self::Directory(root) => content::character_extensions_at(root),
            Self::Project(assets) => content::character_extensions(assets),
        }
    }

    fn picture_kind(self, id: &str) -> Result<&'static str> {
        match self {
            Self::Directory(root) => content::picture_content_kind(root, id),
            Self::Project(assets) => content::project_picture_kind(assets, id),
        }
    }

    fn metadata(self, kind: &str, id: &str) -> Result<Value> {
        match self {
            Self::Directory(root) => {
                content::resolve_content(root, kind, id).map(|(metadata, _)| metadata)
            }
            Self::Project(assets) => content::resolve_project_metadata(assets, kind, id),
        }
    }

    fn compile(self, story: &Value, manifest: &Value, source: &str) -> Result<Vec<u8>> {
        let compiled = match self {
            Self::Directory(root) => compile_story(story, Some(manifest), Some(source), Some(root)),
            Self::Project(assets) => crate::codegen::compile_story_with_assets(
                story,
                Some(manifest),
                Some(source),
                assets,
            ),
        }?;
        Ok(compiled.into_bytes())
    }

    fn add_file(self, entries: &mut Entries, name: &str) -> Result<()> {
        if entries.contains_key(name) {
            return Ok(());
        }
        let asset = match self {
            Self::Directory(root) => crate::project::Asset::from_file(
                name,
                &resolve_confined_file(root, &root.join(name))?,
            )?,
            Self::Project(assets) => assets
                .get(name)
                .with_context(|| format!("找不到作品素材：{name}"))?
                .clone(),
        };
        ensure!(!asset.is_empty(), "素材文件为空：{name}");
        entries.insert(name.into(), asset.read()?.into_owned());
        Ok(())
    }

    fn character_documents(self) -> Result<BTreeMap<String, crate::project::Asset>> {
        let mut documents = BTreeMap::new();
        match self {
            Self::Directory(root) => {
                let directory = root.join("assets/user/character");
                if directory.is_dir() {
                    for entry in fs::read_dir(directory)? {
                        let entry = entry?;
                        let filename = entry.path().join("content.json");
                        if filename.is_file() {
                            let id = entry
                                .file_name()
                                .into_string()
                                .map_err(|_| anyhow::anyhow!("人物素材 ID 不是 UTF-8"))?;
                            let path = resolve_confined_file(root, &filename)?;
                            documents
                                .insert(id.clone(), crate::project::Asset::from_file(&id, &path)?);
                        }
                    }
                }
            }
            Self::Project(assets) => {
                for (name, asset) in assets {
                    if let Some(id) = name
                        .strip_prefix("assets/user/character/")
                        .and_then(|s| s.strip_suffix("/content.json"))
                        .filter(|id| !id.contains('/'))
                    {
                        documents.insert(id.into(), asset.clone());
                    }
                }
            }
        }
        Ok(documents)
    }
}

fn has_lover_bindings(entries: &Entries) -> Result<bool> {
    let mut owners = BTreeMap::new();
    for (path, bytes) in entries.iter().filter(|(path, _)| {
        path.starts_with("assets/user/character/") && path.ends_with("/content.json")
    }) {
        let metadata: Value = serde_json::from_slice(bytes).with_context(|| path.clone())?;
        if let Some(id) =
            crate::character_profile::lover_id(&metadata).with_context(|| path.clone())?
        {
            if let Some(previous) = owners.insert(id, path) {
                anyhow::bail!("心系编号 {id} 重复。{previous} 和 {path} 共用了编号，请在人物传记中给其中一人另选 9～98 的编号");
            }
        }
    }
    Ok(!owners.is_empty())
}

fn add_user_content(
    entries: &mut Entries,
    source: PackSource<'_>,
    stories: &BTreeMap<String, Value>,
    scenario: Option<&Value>,
    manifest: &Value,
) -> Result<()> {
    let mut referenced: BTreeMap<String, String> = BTreeMap::new();
    let mut resolved = BTreeMap::new();
    let extensions = source.extensions()?;
    let mut scenario_nodes = scenario
        .map(content::scenario_gameplay_nodes)
        .unwrap_or_default();
    for (id, asset) in source.character_documents()? {
        let raw = asset.json()?;
        if raw["biography"].is_null()
            && raw.get("biography_pages").is_none()
            && raw.get("initially_known").is_none()
            && raw.get("lover_id").is_none()
            && raw["social_thumbnail"].is_null()
        {
            continue;
        }
        let metadata =
            content::normalize_content_metadata(&raw).with_context(|| format!("人物资料：{id}"))?;
        crate::character_profile::validate_for_export(&metadata)
            .with_context(|| format!("人物资料：{id}"))?;
        ensure!(
            metadata["type"] == "character" && metadata["id"] == id,
            "人物资料 ID 与素材目录不一致：{id}"
        );
        if crate::character_profile::has_profile(&metadata) {
            let character = crate::character_profile::affinity_reference(&metadata)
                .context("人物资料缺少 id")?;
            scenario_nodes.push(json!({"type":"affinity","character":character,"delta":0}));
        }
    }
    for trigger in manifest["campaign"]["triggers"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if let Some(character) = trigger["when_affinity"]["character"]
            .as_str()
            .filter(|id| id.starts_with("user:"))
        {
            scenario_nodes.push(json!({"type":"affinity","character":character,"delta":0}));
        }
    }
    let mut menu_nodes: Vec<_> = crate::development::library_nodes(manifest)
        .map(|node| ("manifest.json / development_library", node)).collect();
    for (id, story) in stories {
        menu_nodes.extend(
            crate::activity_menu::content_nodes(story)?
                .into_iter()
                .map(|node| (id.as_str(), node)),
        );
    }
    for (story_id, parent, node) in stories
        .iter()
        .flat_map(|(id, story)| {
            crate::parallel::story_actions(story)
                .chain(crate::cues::actions(story))
                .map(move |(parent, node)| (id.as_str(), parent, node))
        })
        .chain(
            scenario_nodes
                .iter()
                .map(|node| ("scenario.json", node, node)),
        )
        .chain(menu_nodes.iter().map(|(id, node)| (*id, node, node)))
    {
        let kind = node["type"].as_str().unwrap_or("");
        let mut refs = Vec::new();
        if kind == "music" {
            refs.push(("name", "audio", Some("music")));
        }
        if matches!(kind, "combat" | "battle") {
            refs.push(("music", "audio", Some("music")));
        }
        if kind == "sound" && node["op"] != "fadeout" {
            refs.push((
                "name",
                "audio",
                Some(node["kind"].as_str().unwrap_or("sound")),
            ));
        }
        if kind == "say" {
            refs.push(("voice", "audio", None));
            if node["mood_icon"]
                .as_str()
                .is_some_and(|icon| !icon.is_empty())
            {
                refs.push(("mood_character", "character", None));
            }
        }
        if kind == "cg"
            && matches!(
                node["kind"].as_str(),
                Some("event" | "picture" | "item" | "big")
            )
            && node["action"] == "show"
            && node["background_only"] != true
        {
            refs.push(("key", "picture", None));
        }
        if [
            "show",
            "portrait",
            "move",
            "face",
            "hide",
            "focus",
            "offset",
            "say",
            "shock",
            "dim",
            "rotate",
            "intro",
            "combat",
            "mood",
            "character_title",
        ]
        .contains(&kind)
        {
            refs.push(("character", "character", None));
        }
        if let Some(field) = content::node_image_field(node) {
            refs.push((field, "image", None));
        }
        let mut content_refs: Vec<(&str, &str, Option<&str>, Option<&str>)> = refs
            .into_iter()
            .map(|(field, kind, audio)| (node[field].as_str().unwrap_or(""), kind, audio, None))
            .collect();
        // Inactive takes are still editable and audible when a work is
        // reopened. Retain only their explicit voice assets, never draft text
        // or arbitrary editor metadata as runtime content references.
        if kind == "say" {
            for (index, take) in node["_editor"]["dialogue_takes"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
            {
                if let Some(raw) = take["voice"].as_str().filter(|v| !v.is_empty()) {
                    validate::user_ref(&take["voice"], "voice").with_context(|| {
                        format!(
                            "章节 {story_id}，步骤 {}，第 {} 个候选的配音",
                            parent["id"],
                            index + 1
                        )
                    })?;
                    content_refs.push((raw, "audio", None, None));
                }
            }
        }
        content_refs.extend(
            content::gameplay_references(node)
                .into_iter()
                .map(|(raw, kind, category)| (raw, kind, None, Some(category))),
        );
        for (raw, ctype, expected, category) in content_refs {
            let extension_id = if ctype == "character" {
                extensions
                    .get(content::extension_character_id(raw))
                    .and_then(|(_, m)| m["id"].as_str())
            } else {
                None
            };
            let Some(id) = raw.strip_prefix("user:").or(extension_id) else {
                ensure!(
                    kind != "character_profile" || !raw.starts_with(content::STORY_AFFINITY_PREFIX),
                    "章节 {story_id}，步骤 {} 需要在人物素材中为 {raw} 设置人际资料",
                    parent["id"]
                );
                continue;
            };
            let ctype = if ctype == "picture" {
                source
                    .picture_kind(id)
                    .with_context(|| format!("章节 {story_id}，步骤 {} 的图片引用", parent["id"]))?
            } else {
                ctype
            };
            if let Some(previous) = referenced.get(id) {
                ensure!(
                    previous == ctype,
                    "用户内容 {id} 同时被当作 {previous}/{ctype}"
                );
            }
            let meta = match resolved.entry((ctype.to_owned(), id.to_owned())) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(source.metadata(ctype, id).with_context(|| {
                        format!("章节 {story_id}，步骤 {}，无法读取素材 {raw}", parent["id"])
                    })?)
                }
            };
            if ctype == "character" {
                crate::character_profile::validate_for_export(meta)?;
                if kind == "character_profile" {
                    crate::character_profile::validate_reference(node, meta).with_context(
                        || format!("章节 {story_id}，步骤 {} 的人物资料操作", parent["id"]),
                    )?;
                }
            }
            if ctype == "support" {
                crate::support_script::validate_keys(meta, manifest).with_context(|| {
                    format!(
                        "章节 {story_id}，步骤 {}，assets/user/support/{id}/content.json",
                        parent["id"]
                    )
                })?;
            }
            if ctype == "item" && category.is_some() {
                ensure!(
                    category.is_some_and(|category| meta["category"] == category),
                    "用户物品 {id} 类别不匹配"
                );
                ensure!(
                    kind != "use_item" || meta["use_in"] == "field",
                    "use_item 只能同步使用 field 消耗品"
                );
            }
            if let Some(expected) = expected {
                ensure!(
                    meta["audio_kind"] == expected,
                    "用户音频 {id} 类型不匹配: 需要 {expected}"
                );
            }
            if ctype == "character"
                && extension_id.is_none()
                && ["show", "say", "portrait"].contains(&kind)
                && raw == node["character"].as_str().unwrap_or("")
            {
                if let Some(portrait) = node["portrait"].as_str().filter(|s| !s.is_empty()) {
                    ensure!(
                        meta["portraits"].get(portrait).is_some(),
                        "自定义人物 {id} 缺少表情 {portrait}"
                    );
                }
            }
            if referenced.insert(id.into(), ctype.into()).is_none() {
                let dir = format!("assets/user/{ctype}/{id}");
                entries.insert(
                    format!("{dir}/content.json"),
                    stable_json(&content::content_metadata_payload(meta))?,
                );
                for file in content::listed_content_files(meta) {
                    canonical_archive_name(&file)?;
                    source.add_file(entries, &format!("{dir}/{file}"))?;
                }
            }
        }
    }
    let martial_entries: Vec<_> = entries
        .iter()
        .filter(|(path, _)| {
            path.starts_with("assets/user/martial/") && path.ends_with("/content.json")
        })
        .map(|(path, bytes)| Ok((path.clone(), serde_json::from_slice::<Value>(bytes)?)))
        .collect::<Result<_>>()?;
    for (path, meta) in martial_entries {
        for (level, definition) in meta["levels"].as_array().into_iter().flatten().enumerate() {
            for grant in definition["talents"].as_array().into_iter().flatten() {
                let Some(id) = grant["talent"]
                    .as_str()
                    .and_then(|s| s.strip_prefix("user:"))
                else {
                    continue;
                };
                let talent = source
                    .metadata("talent", id)
                    .with_context(|| format!("{path}，第 {} 级升级天赋 user:{id}", level + 1))?;
                let key = format!("assets/user/talent/{id}/content.json");
                entries.insert(
                    key,
                    stable_json(&content::content_metadata_payload(&talent))?,
                );
            }
        }
    }
    for (kind, id) in crate::legacy_loose::resource_references(manifest) {
        if let Some(previous) = referenced.get(id) {
            ensure!(
                previous == kind,
                "用户内容 {id} 同时被当作 {previous}/{kind}"
            );
            continue;
        }
        let metadata = source.metadata(kind, id)?;
        let directory = format!("assets/user/{kind}/{id}");
        entries.insert(
            format!("{directory}/content.json"),
            stable_json(&content::content_metadata_payload(&metadata))?,
        );
        for file in content::listed_content_files(&metadata) {
            canonical_archive_name(&file)?;
            source.add_file(entries, &format!("{directory}/{file}"))?;
        }
        referenced.insert(id.into(), kind.into());
    }
    Ok(())
}
fn normalize_package_story(story: &mut Value, id: &str) -> Result<()> {
    ensure!(story.is_object(), "story/{id}.json 必须是对象");
    ensure!(
        story.get("vanilla_delta").is_none(),
        "story/{id}.json 的原版差量须先通过原版游戏还原"
    );
    ensure!(story["id"] == id, "story/{id}.json 的 id 必须与文件名一致");
    ensure!(
        story
            .get("story_schema")
            .is_none_or(|schema| schema.as_f64() == Some(2.0)),
        "story/{id}.json 的 story_schema 必须为 2，请使用支持该章节格式的编辑器。"
    );
    story["story_schema"] = json!(2);
    if let Some(config) = localization::localization_config(story) {
        story["localization"] = config;
    }
    Ok(())
}

pub fn pack_mod(root: &Path, output: Option<&Path>) -> Result<PathBuf> {
    let default = if let Some(name) = root.file_name() {
        let mut name = name.to_os_string();
        name.push(".lommod");
        root.with_file_name(name)
    } else {
        let canonical = root.canonicalize().context("mod 目录不存在")?;
        let mut name = canonical.as_os_str().to_os_string();
        name.push(".lommod");
        PathBuf::from(name)
    };
    let root = root.canonicalize().context("mod 目录不存在")?;
    let manifest = load_json(resolve_confined_file(&root, &root.join("manifest.json"))?)?;
    validate::validate_manifest(&manifest)?;
    let story_dir = root.join("story");
    let mut stories = BTreeMap::new();
    for entry in fs::read_dir(&story_dir).context("缺少 story/ 目录")? {
        let path = entry?.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") || !path.is_file() {
            continue;
        }
        let stem = path
            .file_stem()
            .unwrap()
            .to_str()
            .context("剧情文件名不是 UTF-8")?
            .to_string();
        let path = resolve_confined_file(&root, &path)?;
        let mut story = load_json(&path)?;
        normalize_package_story(&mut story, &stem)?;
        stories.insert(stem, story);
    }
    ensure!(!stories.is_empty(), "story/ 下没有剧情 JSON");
    let scenario = if crate::scenario::enabled(&manifest) {
        let config = load_json(resolve_confined_file(&root, &root.join("scenario.json"))?)?;
        crate::scenario::validate(&config, &manifest, &stories)?;
        Some(config)
    } else {
        None
    };
    let entries = pack_documents(manifest, stories, scenario, PackSource::Directory(&root))?;
    write_package(entries, output.unwrap_or(&default))
}

pub(crate) fn pack_project(project: &crate::project::Project, output: &Path) -> Result<PathBuf> {
    write_package(project_entries(project)?, output)
}

/// Compute the same compatibility floor as export, including asset and delta rules.
/// Do not create an archive or modify the working manifest.
pub fn projected_minimum_host(project: &crate::project::Project) -> Result<Option<String>> {
    let manifest = read_manifest(&project_entries(project)?)?;
    Ok(manifest["min_host_version"].as_str().map(str::to_owned))
}

fn project_entries(project: &crate::project::Project) -> Result<Entries> {
    crate::hhg::validate_project(project)?;
    crate::hrs::validate_project(project)?;
    let manifest = project.manifest.clone();
    validate::validate_manifest(&manifest)?;
    for name in project.assets.keys() {
        canonical_archive_name(name)?;
        ensure!(
            name.starts_with("assets/"),
            "项目资源路径必须在 assets/ 下：{name}"
        );
    }
    let mut stories: BTreeMap<String, Value> = project
        .stories
        .iter()
        .map(|(id, story)| (id.clone(), story.clone()))
        .collect();
    for (id, story) in &mut stories {
        normalize_package_story(story, id)?;
    }
    let scenario = if crate::scenario::enabled(&manifest) {
        let config = project.scenario.clone().context("作品缺少 scenario.json")?;
        crate::scenario::validate(&config, &manifest, &stories)?;
        Some(config)
    } else {
        None
    };
    pack_documents(
        manifest,
        stories,
        scenario,
        PackSource::Project(&project.assets),
    )
}

// Keys are owned by the option, not its current caption or array index.
// Legacy persistent_check nodes still accept arbitrary user variable names.
fn check_choice_links(stories: &BTreeMap<String, Value>) -> Result<()> {
    let mut keys = BTreeMap::new();
    let mut refs = vec![];
    for (chapter, story) in stories {
        for n in story["nodes"].as_array().into_iter().flatten() {
            let step = n["id"].as_str().unwrap_or_default();
            if n["type"] == "choice" {
                for (i, row) in n["options"].as_array().into_iter().flatten().enumerate() {
                    if let Some(key) = row["remember"].as_str() {
                        if let Some(prev) = keys.insert(key, format!("{chapter}/{step} #{}", i + 1))
                        {
                            anyhow::bail!("{chapter}/{step} 的选项 {} 与 {prev} 重复使用伏笔编号，请重新标记副本",i+1);
                        }
                    }
                }
            }
            for row in n["address"]["rules"].as_array().into_iter().flatten() {
                if let Some(key) = row["choice"].as_str() {
                    refs.push((chapter, step, key));
                }
            }
            if n["type"] == "persistent_check" && n["_editor"]["echo"] == true {
                refs.push((chapter, step, n["key"].as_str().unwrap_or_default()));
            }
        }
    }
    for (chapter, step, key) in refs {
        ensure!(
            keys.contains_key(key),
            "{chapter}/{step} 引用了已失效的选择 {key}，请重新选择伏笔"
        );
    }
    Ok(())
}

fn pack_documents(
    mut manifest: Value,
    mut stories: BTreeMap<String, Value>,
    mut scenario: Option<Value>,
    assets: PackSource<'_>,
) -> Result<Entries> {
    ensure!(!stories.is_empty(), "项目没有剧情章节");
    // Local migration excerpts and search positions are private authoring data.
    for story in stories.values_mut() {
        if let Some(editor) = story.get_mut("_editor").and_then(Value::as_object_mut) {
            let migrated = editor.remove("patch_context").is_some();
            let searched = editor.remove("source_view").is_some();
            if (migrated || searched) && editor.is_empty() {
                if let Some(obj) = story.as_object_mut() {
                    obj.remove("_editor");
                }
            }
        }
    }
    check_choice_links(&stories)?;
    // Compilation and source verification must see the same key order as the
    // stored Story. In particular, some nested gameplay tables are emitted as JSON.
    manifest.sort_all_objects();
    for story in stories.values_mut() {
        story.sort_all_objects();
    }
    if let Some(config) = scenario.as_mut() {
        config.sort_all_objects();
    }
    merge_triggers(&mut manifest, &stories)?;
    validate::validate_manifest(&manifest)?;
    for (key, val) in [
        ("format", 3),
        ("package_format", 3),
        ("story_schema", 2),
        ("content_schema", 1),
    ] {
        manifest[key] = json!(val);
    }
    let character_mood = stories.values().any(|story| {
        crate::parallel::story_actions(story)
            .any(|(_, node)| node["type"] == "mood" && node.get("character").is_some())
    });
    let custom_mood = stories.values().any(|story| {
        let automatic = story["mood"] == true
            || crate::parallel::story_actions(story).any(|(_, node)| {
                node["type"] == "mood" && node["character"].is_null() && node["enabled"] == true
            });
        crate::parallel::story_actions(story).any(|(_, node)| {
            node["character"]
                .as_str()
                .is_some_and(|id| id.starts_with("user:"))
                && (node["type"] == "mood" || automatic)
        })
    });
    let positioned_mood = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| {
            node["type"] == "mood"
                && (node.get("offset_x").is_some() || node.get("offset_y").is_some())
        })
    });
    let event_picture = stories.values().any(|story| {
        crate::parallel::story_actions(story)
            .any(|(_, node)| node["type"] == "cg" && node["kind"] == "event")
    });
    if event_picture
        || custom_mood
        || character_mood
        || stories.values().any(|story| {
            crate::parallel::story_actions(story).any(|(_, node)| {
                content::gameplay_references(node)
                    .iter()
                    .any(|(raw, _, _)| raw.starts_with("user:"))
            })
        })
        || scenario
            .as_ref()
            .is_some_and(|config| !content::scenario_gameplay_nodes(config).is_empty())
    {
        let version = manifest["min_host_version"].as_str().unwrap_or("0.0.0");
        let core = version
            .split(['.', '-', '+'])
            .take(3)
            .map(|n| n.parse::<u32>().unwrap_or(0))
            .collect::<Vec<_>>();
        let minimum = if event_picture || custom_mood || positioned_mood {
            [1, 4, 2]
        } else if character_mood {
            [1, 4, 1]
        } else {
            [1, 4, 0]
        };
        let required = if event_picture || custom_mood || positioned_mood {
            "1.4.2"
        } else if character_mood {
            "1.4.1"
        } else {
            "1.4.0"
        };
        if core.as_slice() < minimum.as_slice()
            || core.as_slice() == minimum.as_slice()
                && version.split('+').next().unwrap_or(version).contains('-')
        {
            manifest["min_host_version"] = json!(required);
        }
        validate::validate_manifest(&manifest).with_context(|| {
            format!(
                "作品使用的功能需要 Host {}；请核对作品设置中的最低和已测试 Host 版本",
                required
            )
        })?;
    }
    if stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| {
            matches!(node["type"].as_str(), Some("portrait" | "mood"))
                || node["type"] == "say"
                    && matches!(
                        node["mode"].as_str(),
                        Some("narrative" | "center" | "center2")
                    )
                    && node["text_align"] == "left"
        })
    }) {
        let version = manifest["min_host_version"].as_str().unwrap_or("0.0.0");
        let core = version
            .split(['.', '-', '+'])
            .take(3)
            .map(|n| n.parse::<u32>().unwrap_or(0))
            .collect::<Vec<_>>();
        if core.as_slice() < [1, 3, 6].as_slice()
            || core.as_slice() == [1, 3, 6].as_slice()
                && version.split('+').next().unwrap_or(version).contains('-')
        {
            manifest["min_host_version"] = json!("1.3.6");
        }
    }
    if stories.values().any(|s| {
        crate::parallel::story_actions(s)
            .any(|(_, n)| n["appearance"].as_str().is_some_and(|s| !s.is_empty()))
    }) {
        let version = manifest
            .get("min_host_version")
            .and_then(Value::as_str)
            .unwrap_or("1.1.2");
        let core: Vec<_> = version
            .split(['.', '-', '+'])
            .take(3)
            .map(|v| v.parse::<u32>().unwrap_or(0))
            .collect();
        let prerelease = version.split('+').next().unwrap_or(version).contains('-');
        ensure!(
            core.as_slice() > [1, 1, 2].as_slice()
                || (core.as_slice() == [1, 1, 2].as_slice() && !prerelease),
            "appearance 要求 min_host_version 至少 1.1.2"
        );
        if manifest.get("min_host_version").is_none() {
            manifest["min_host_version"] = json!("1.1.2");
        }
        validate::validate_manifest(&manifest)?;
    }
    let exists = |target: &Value| target.as_str().is_some_and(|s| stories.contains_key(s));
    if stories.values().any(|story| {
        story["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|n| n.get("event_result").is_some())
    }) {
        if manifest.get("min_host_version").is_none() {
            manifest["min_host_version"] = json!(crate::scenario::MIN_HOST);
        }
        let version = manifest["min_host_version"].as_str().unwrap_or("");
        let core = version
            .split(['.', '-', '+'])
            .take(3)
            .map(|n| n.parse::<u32>().unwrap_or(0))
            .collect::<Vec<_>>();
        ensure!(
            core.as_slice() > [1, 1, 3].as_slice()
                || core.as_slice() == [1, 1, 3].as_slice()
                    && !version.split('+').next().unwrap_or(version).contains('-'),
            "event_result 要求 min_host_version 至少 1.1.3"
        );
        validate::validate_manifest(&manifest)?;
    }
    ensure!(exists(&manifest["entry"]), "entry 指向不存在的章节");
    let overrides = crate::vanilla_patch::targets(&stories)?;
    let requires_149 = !overrides.is_empty()
        || stories
            .values()
            .any(crate::codegen::requires_system_message_host);
    if overrides.is_empty() {
        manifest
            .as_object_mut()
            .unwrap()
            .remove("vanilla_overrides");
    } else {
        manifest["vanilla_overrides"] = json!(overrides);
    }
    let requires_dialogue_mood = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| {
            node["type"] == "say"
                && node["mood_icon"]
                    .as_str()
                    .is_some_and(|icon| !icon.is_empty())
        })
    });
    let requires_hide_all = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| node["type"] == "hide_all")
    });
    let requires_timed_hide_all = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| {
            node["type"] == "hide_all" && node["fadeDuration"].as_f64().unwrap_or(0.0) > 0.0
        })
    });
    let requires_extended_import = manifest.get("legacy").is_some()
        || stories
            .values()
            .any(|story| story["vanilla_import"]["schema"] == 2);
    let requires_presentation_1520 = stories.values().any(|story| {
        story["nodes"].as_array().into_iter().flatten().any(|node| {
            (node["type"] == "say"
                && node["mode"] == "narrative"
                && node["inherit_dialog"] != true
                && node["highlight_characters"]
                    .as_array()
                    .is_some_and(|ids| !ids.is_empty()))
                || (node["type"] == "parallel"
                    && crate::parallel::actions(node).iter().any(|action| {
                        action["type"] == "shock"
                            && !action["character"]
                                .as_str()
                                .unwrap_or("")
                                .starts_with("user:")
                            || action["type"] == "sound"
                                && action["name"].as_str().unwrap_or("").starts_with("user:")
                    }))
        })
    });
    if requires_149
        || requires_dialogue_mood
        || requires_hide_all
        || requires_extended_import
        || requires_presentation_1520
    {
        let version = manifest["min_host_version"].as_str().unwrap_or("0.0.0");
        let core = version
            .split(['.', '-', '+'])
            .take(3)
            .map(|n| n.parse::<u32>().unwrap_or(0))
            .collect::<Vec<_>>();
        let minimum = if requires_presentation_1520 {
            [1, 5, 20]
        } else if requires_timed_hide_all {
            [1, 4, 15]
        } else if requires_extended_import || requires_hide_all {
            [1, 4, 11]
        } else if requires_dialogue_mood {
            [1, 4, 10]
        } else {
            [1, 4, 9]
        };
        if core.as_slice() < minimum.as_slice()
            || core.as_slice() == minimum.as_slice()
                && version.split('+').next().unwrap_or(version).contains('-')
        {
            manifest["min_host_version"] = json!(if requires_presentation_1520 {
                "1.5.20"
            } else if requires_timed_hide_all {
                "1.4.15"
            } else if requires_extended_import || requires_hide_all {
                "1.4.11"
            } else if requires_dialogue_mood {
                "1.4.10"
            } else {
                crate::vanilla_patch::MIN_HOST
            });
        }
        validate::validate_manifest(&manifest)?;
    }
    for trigger in manifest["campaign"]["triggers"]
        .as_array()
        .into_iter()
        .flatten()
    {
        ensure!(exists(&trigger["script"]), "自由模式触发指向不存在的章节");
    }
    let combat_host = if stories.values().any(validate::uses_combat_player) {
        Some(validate::COMBAT_PLAYER_MIN_HOST)
    } else if stories.values().any(validate::uses_combat_draw) {
        Some(validate::COMBAT_DRAW_MIN_HOST)
    } else {
        None
    };
    if let Some(required) = combat_host {
        if validate::host_below(&manifest, "min_host_version", required)? {
            manifest["min_host_version"] = json!(required);
            if validate::host_below(&manifest, "tested_host_version", required)? {
                manifest
                    .as_object_mut()
                    .unwrap()
                    .remove("tested_host_version");
            }
        }
        validate::validate_manifest(&manifest)?;
    }
    if stories.values().any(crate::activity_menu::uses_feature) {
        let required = crate::activity_menu::MIN_HOST;
        if validate::host_below(&manifest, "min_host_version", required)? {
            manifest["min_host_version"] = json!(required);
            // An older test result cannot describe a package that requires this Host.
            if validate::host_below(&manifest, "tested_host_version", required)? {
                manifest
                    .as_object_mut()
                    .unwrap()
                    .remove("tested_host_version");
            }
        }
        crate::activity_menu::validate_chapters(&stories)?;
        validate::validate_manifest(&manifest)?;
    }
    if stories
        .values()
        .any(crate::vanilla_import::uses_duel_continuation)
    {
        let required = crate::vanilla_import::DUEL_CONTINUATION_MIN_HOST;
        if validate::host_below(&manifest, "min_host_version", required)? {
            manifest["min_host_version"] = json!(required);
            if validate::host_below(&manifest, "tested_host_version", required)? {
                manifest
                    .as_object_mut()
                    .unwrap()
                    .remove("tested_host_version");
            }
        }
        validate::validate_manifest(&manifest)?;
    }
    if stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| {
            node["type"] == "legend_text"
                || node["type"] == "goto_scene"
                    && node["scene"] == "End"
                    && node["image"]
                        .as_str()
                        .is_some_and(|image| image.starts_with("user:"))
        })
    }) {
        let required = "1.6.22";
        if validate::host_below(&manifest, "min_host_version", required)? {
            manifest["min_host_version"] = json!(required);
            if validate::host_below(&manifest, "tested_host_version", required)? {
                manifest
                    .as_object_mut()
                    .unwrap()
                    .remove("tested_host_version");
            }
        }
        validate::validate_manifest(&manifest)?;
    }
    if stories
        .values()
        .any(crate::builtin_music::uses_gameplay_music_track)
    {
        let required = crate::builtin_music::MIN_HOST;
        if validate::host_below(&manifest, "min_host_version", required)? {
            manifest["min_host_version"] = json!(required);
            if validate::host_below(&manifest, "tested_host_version", required)? {
                manifest
                    .as_object_mut()
                    .unwrap()
                    .remove("tested_host_version");
            }
        }
        validate::validate_manifest(&manifest)?;
    }
    // Older Hosts cannot execute these Lua calls. Reject the package before playback.
    if stories.values().any(|story| {
        story["nodes"].as_array().into_iter().flatten().any(|node| {
            node["type"] == "develop"
                || (node["type"] == "sound" && node["kind"] == "sound" && node["op"] == "fadeout")
        })
    }) {
        let required = if stories.values().any(|story| story["nodes"].as_array().into_iter().flatten().any(crate::development::advanced)) {
            "1.8.9"
        } else { "1.8.8" };
        if validate::host_below(&manifest, "min_host_version", required)? {
            manifest["min_host_version"] = json!(required);
            if validate::host_below(&manifest, "tested_host_version", required)? {
                manifest.as_object_mut().unwrap().remove("tested_host_version");
            }
        }
        validate::validate_manifest(&manifest)?;
    }
    let projects = crate::development::collect(&manifest, &stories)?;
    let fields = manifest.as_object_mut().unwrap();
    fields.remove("development_projects");
    if !projects.is_empty() {
        fields.insert("development_projects".into(),json!(projects));
    }
    fields.remove("vanilla_deltas");
    fields.remove("vanilla_delta_text_order");
    let mut deltas = BTreeMap::new();
    if manifest["id"] != "lom_modkit_preview"
        && stories.values().any(crate::vanilla_delta::can_pack)
    {
        if let Some(game) = crate::vanilla_delta::Game::discover()? {
            for (id, story) in stories
                .iter()
                .filter(|(_, story)| crate::vanilla_delta::can_pack(story))
            {
                if let Some(delta) = crate::vanilla_delta::pack(story, &game)
                    .with_context(|| format!("导出原版差量章节 {id}"))?
                {
                    deltas.insert(id.clone(), delta);
                }
            }
        }
    }
    if !deltas.is_empty() {
        let required = crate::vanilla_delta::MIN_HOST;
        manifest["vanilla_deltas"] = json!(deltas.keys().collect::<Vec<_>>());
        manifest["vanilla_delta_text_order"] = json!(1);
        if validate::host_below(&manifest, "min_host_version", required)? {
            manifest["min_host_version"] = json!(required);
            if validate::host_below(&manifest, "tested_host_version", required)? {
                manifest
                    .as_object_mut()
                    .unwrap()
                    .remove("tested_host_version");
            }
        }
        validate::validate_manifest(&manifest)?;
    }
    let mut entries = Entries::new();
    if crate::hhg::present(&manifest) {
        assets.add_file(&mut entries,crate::hhg::ASSET)?;
        crate::hhg::validate_entries(&manifest,&entries)?;
    }
    if crate::hrs::present(&manifest) {
        assets.add_file(&mut entries,crate::hrs::ASSET)?;
        crate::hrs::validate_entries(&manifest,&entries)?;
    }
    if let Some(config) = &scenario {
        entries.insert("scenario.json".into(), stable_json(&config)?);
    }
    let mut texts = json!({});
    let mut loc_pair: Option<(String, String)> = None;
    for (id, story) in &stories {
        if let Some(config) = localization::localization_config(story) {
            let default = config["default_locale"].as_str().unwrap_or("");
            let fallback = config
                .get("fallback_locale")
                .and_then(Value::as_str)
                .unwrap_or(default);
            let pair = (default.into(), fallback.into());
            ensure!(
                loc_pair.as_ref().is_none_or(|prev| prev == &pair),
                "同包章节本地化 default/fallback 不一致"
            );
            loc_pair = Some(pair);
        }
        let source = format!("story/{id}.json");
        let story_bytes = if let Some(delta) = deltas.get(id) {
            stable_json(delta)?
        } else if story.get("vanilla_import").is_some() {
            crate::compact_json(story)?
        } else {
            stable_json(story)?
        };
        entries.insert(source.clone(), story_bytes);
        let lua = assets
            .compile(story, &manifest, &source)
            .with_context(|| source.clone())?;
        let is_delta = deltas.contains_key(id);
        append_packaged_chapter_texts(&mut texts, story, &manifest, id, is_delta)?;
        entries.insert(
            format!("lua/{id}.lua"),
            if is_delta {
                crate::vanilla_delta::lua_reference(id).into_bytes()
            } else {
                lua
            },
        );
        for node in story["nodes"].as_array().unwrap() {
            if node["type"] == "end" && node["next_script"].as_str().is_some_and(|s| !s.is_empty())
            {
                ensure!(exists(&node["next_script"]), "next_script 指向不存在的章节");
            }
            if (node["type"] == "goto_scene" && node["scene"] == "End")
                || (node["type"] == "intro" && node["intro_source"] == "custom")
            {
                if let Some(image) = node["image"]
                    .as_str()
                    .filter(|s| !s.is_empty() && !s.starts_with("user:"))
                {
                    canonical_archive_name(image)?;
                    ensure!(image.starts_with("assets/"), "image 必须位于 assets/");
                    let lower = image.to_lowercase();
                    ensure!(
                        [".png", ".jpg", ".jpeg", ".gif"]
                            .iter()
                            .any(|e| lower.ends_with(e)),
                        "image 必须 PNG/JPEG/GIF"
                    );
                    assets.add_file(&mut entries, image)?;
                }
            }
        }
    }
    entries.insert("manifest.json".into(), stable_json(&manifest)?);
    entries.insert("texts.json".into(), stable_json(&texts)?);
    if let Some((default, fallback)) = loc_pair {
        entries.insert("localization.json".into(),stable_json(&json!({"schema":1,"default_locale":default,"fallback_locale":fallback,"locales":localization::SUPPORTED_LOCALES}))?);
        for locale in localization::SUPPORTED_LOCALES {
            let mut texts = json!({});
            for (id, story) in &stories {
                let localized = localization::apply_story_locale(story, locale)?;
                let lua = assets.compile(&localized, &manifest, &format!("story/{id}.json"))?;
                let is_delta = deltas.contains_key(id);
                append_packaged_chapter_texts(&mut texts, &localized, &manifest, id, is_delta)?;
                entries.insert(
                    format!("lua/{locale}/{id}.lua"),
                    if is_delta {
                        crate::vanilla_delta::lua_reference(id).into_bytes()
                    } else {
                        lua
                    },
                );
            }
            entries.insert(format!("texts/{locale}.json"), stable_json(&texts)?);
        }
    }
    let mut integrity = "algorithm=lom-story-lua-sha256-v1\n".to_string();
    for (path, bytes) in entries
        .iter()
        .filter(|(p, _)| p.starts_with("lua/") && p.ends_with(".lua"))
    {
        let id = Path::new(path).file_stem().unwrap().to_str().unwrap();
        let source = format!("story/{id}.json");
        integrity.push_str(&format!(
            "{source}\t{}\t{path}\t{}\n",
            sha(&entries[&source]),
            sha(bytes)
        ));
    }
    entries.insert(STORY_HASH.into(), integrity.into_bytes());
    add_user_content(&mut entries, assets, &stories, scenario.as_ref(), &manifest)?;
    let combat_effects = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| {
            node["type"] == "combat"
                && ["player_effects", "enemy_effects"]
                    .iter()
                    .any(|field| node[*field].as_array().is_some_and(|rows| !rows.is_empty()))
        })
    });
    let extended_support = entries.iter().any(|(path, bytes)| {
        path.starts_with("assets/user/support/")
            && path.ends_with("/content.json")
            && serde_json::from_slice::<Value>(bytes)
                .is_ok_and(|meta| crate::support_script::extended(&meta))
    });
    let scripted_support = entries.iter().any(|(path, bytes)| {
        path.starts_with("assets/user/support/")
            && path.ends_with("/content.json")
            && serde_json::from_slice::<Value>(bytes)
                .is_ok_and(|meta| meta["support_lua"].is_string())
    });
    if extended_support
        || scripted_support
        || combat_effects
        || has_lover_bindings(&entries)?
        || stories.values().any(validate::needs_authoring_host)
    {
        let required = if extended_support {
            "1.7.4"
        } else if scripted_support || combat_effects {
            "1.7.2"
        } else {
            validate::AUTHORING_MIN_HOST
        };
        if validate::host_below(&manifest, "min_host_version", required)? {
            manifest["min_host_version"] = json!(required);
            if validate::host_below(&manifest, "tested_host_version", required)? {
                if let Some(fields) = manifest.as_object_mut() {
                    fields.remove("tested_host_version");
                }
            }
        }
        validate::validate_manifest(&manifest)?;
        entries.insert("manifest.json".into(), stable_json(&manifest)?);
    }
    let new_portrait_layout = entries.iter().any(|(key, bytes)| {
        key.starts_with("assets/user/character/")
            && key.ends_with("/content.json")
            && serde_json::from_slice::<Value>(bytes).is_ok_and(|meta| meta["type"] == "character")
    });
    let free_image_scale = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, n)| {
            let (key, low, high) = match n["type"].as_str() {
                Some("intro") => ("image_scale", 40.0, 160.0),
                Some("custom_cg" | "overlay") => ("scale", 10.0, 300.0),
                _ => return false,
            };
            n[key].as_f64().is_some_and(|v| v < low || v > high)
        })
    });
    let stage_layout = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| {
            node["type"] == "offset"
                && (node.get("absolute").is_some() || node.get("scale").is_some())
                || node["type"] == "overlay"
                    && node["action"] == "show"
                    && (node.get("x").is_some() || node.get("y").is_some())
        })
    });
    // Host 1.5.10 cancels the pending native move before a same-frame layout change.
    let initial_character_placement = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| {
            node["type"] == "show"
                && (node.get("initial_x").is_some() || node.get("initial_y").is_some())
        })
    });
    let effect_controls = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| {
            node["type"] == "effect"
                && validate::EFFECT_CONTROL_FIELDS
                    .iter()
                    .any(|key| node.get(*key).is_some())
        })
    });
    let portrait_calibration = entries.iter().any(|(key, bytes)| {
        key.starts_with("assets/user/character/")
            && key.ends_with("/content.json")
            && serde_json::from_slice::<Value>(bytes).is_ok_and(|meta| {
                meta.get("portrait_reference").is_some()
                    || meta["portrait_layouts"]
                        .as_object()
                        .is_some_and(|v| !v.is_empty())
            })
    });
    let event_fade = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| {
            node["type"] == "cg"
                && node["kind"] == "event"
                && node["action"] == "show"
                && node["fade_in"]
                    .as_f64()
                    .is_some_and(|seconds| seconds > 0.0)
        })
    });
    let positioned_event_picture = stories.values().any(|story| {
        crate::parallel::story_actions(story)
            .any(|(_, node)| content::has_event_picture_offset(node))
    });
    let dialogue_dimming = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| {
            (node["type"] == "dim"
                && matches!(node["mode"].as_str(), Some("until_dialogue" | "auto")))
                || node["type"] == "say" && node["mode"] == "offscreen"
                || node["type"] == "portrait" && node["brighten"] == true
        })
    });
    let extended_big_picture = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| {
            node["type"] == "cg"
                && node["kind"] == "big"
                && node["action"] == "show"
                && (node["background_only"] == true
                    || node["key"]
                        .as_str()
                        .is_some_and(|key| key.starts_with("user:"))
                    || node.get("fade_in").is_some())
        })
    });
    let custom_talents = entries
        .keys()
        .any(|key| key.starts_with("assets/user/talent/") && key.ends_with("/content.json"));
    let martial_talents = entries.iter().any(|(key, bytes)| {
        key.starts_with("assets/user/martial/")
            && key.ends_with("/content.json")
            && serde_json::from_slice::<Value>(bytes).is_ok_and(|meta| {
                meta["levels"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|level| {
                        level["talents"]
                            .as_array()
                            .is_some_and(|rows| !rows.is_empty())
                    })
            })
    });
    let character_titles = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| node["type"] == "character_title")
    });
    let character_names = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| {
            node["type"] == "character_title"
                && (node["action"] == "keep"
                    || matches!(node["name_action"].as_str(), Some("set" | "reset")))
        })
    });
    let custom_affinity = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| {
            matches!(node["type"].as_str(), Some("affinity" | "affinity_check"))
                && node["character"]
                    .as_str()
                    .is_some_and(|id| id.starts_with("user:"))
                || content::gameplay_references(node)
                    .iter()
                    .any(|(raw, kind, _)| *kind == "character" && raw.starts_with("user:"))
        })
    }) || entries.iter().any(|(path, bytes)| {
        path.starts_with("assets/user/character/")
            && path.ends_with("/content.json")
            && serde_json::from_slice::<Value>(bytes).is_ok_and(|meta| {
                !meta["avatar"].is_null()
                    || !meta["initial_affinity"].is_null()
                    || !meta["biography"].is_null()
                    || meta.get("initially_known").is_some()
                    || meta.get("biography_pages").is_some()
            })
    }) || scenario.as_ref().is_some_and(|config| {
        content::scenario_gameplay_nodes(config).iter().any(|node| {
            node["type"] == "affinity"
                && node["character"]
                    .as_str()
                    .is_some_and(|id| id.starts_with("user:"))
        })
    }) || manifest["campaign"]["triggers"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|trigger| {
            trigger["when_affinity"]["character"]
                .as_str()
                .is_some_and(|id| id.starts_with("user:"))
        });
    let story_affinity_ref = |value: &Value| {
        value
            .as_str()
            .is_some_and(|id| id.starts_with(content::STORY_AFFINITY_PREFIX))
    };
    let story_affinity = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| {
            content::gameplay_references(node)
                .iter()
                .any(|(id, kind, _)| {
                    *kind == "character" && id.starts_with(content::STORY_AFFINITY_PREFIX)
                })
        })
    }) || scenario.as_ref().is_some_and(|config| {
        content::scenario_gameplay_nodes(config)
            .iter()
            .any(|node| node["type"] == "affinity" && story_affinity_ref(&node["character"]))
    }) || manifest["campaign"]["triggers"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|trigger| story_affinity_ref(&trigger["when_affinity"]["character"]));
    let filter_controls = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| {
            node["type"] == "camera"
                && (node["duration"].as_f64().unwrap_or(0.0) > 0.0
                    || node.get("exclude_characters").is_some())
        })
    });
    let story_entry = scenario.as_ref().is_some_and(|config| {
        config["events"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|event| event["trigger"] == "story_entry")
    });
    let render_priority = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| node["type"] == "render_priority")
    });
    let custom_pictures = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| {
            if node["type"] != "cg" || node["action"] != "show" || node["background_only"] == true {
                return false;
            }
            let Some(id) = node["key"]
                .as_str()
                .and_then(|key| key.strip_prefix("user:"))
            else {
                return false;
            };
            matches!(node["kind"].as_str(), Some("picture" | "item"))
                || matches!(node["kind"].as_str(), Some("event" | "big"))
                    && ["item", "martial"].iter().any(|kind| {
                        entries.contains_key(&format!("assets/user/{kind}/{id}/content.json"))
                    })
        })
    });
    let picture_controls = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| {
            node["type"] == "cg"
                && (node["kind"] == "big"
                    && node["action"] == "hide"
                    && node.get("fade_out").is_some()
                    || node["key"]
                        .as_str()
                        .is_some_and(|key| key.starts_with("item:")))
        })
    });
    let presentation_controls = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(parent, node)| {
            matches!(node["type"].as_str(), Some("show" | "cg")) && node.get("scale").is_some()
                || node["type"] == "cg"
                    && node["kind"] == "event"
                    && node["action"] == "hide"
                    && node["fade_out"].as_f64().unwrap_or(0.0) > 0.0
                || parent["type"] == "parallel"
                    && crate::parallel::independent_transforms(
                        parent,
                        node["character"].as_str().unwrap_or(""),
                    )
        })
    });
    let gameplay_music = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| {
            matches!(node["type"].as_str(), Some("combat" | "battle"))
                && node["music"]
                    .as_str()
                    .is_some_and(|music| !music.is_empty())
        })
    });
    let combat_backgrounds = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| {
            node["type"] == "combat"
                && node["background"]
                    .as_str()
                    .is_some_and(|id| id.starts_with("combat:"))
        })
    });
    let extended_character_profile = entries.iter().any(|(path, bytes)| {
        path.starts_with("assets/user/character/")
            && path.ends_with("/content.json")
            && serde_json::from_slice::<Value>(bytes).is_ok_and(|meta| {
                meta["social_thumbnail"].is_string()
                    || (meta["extends"]
                        .as_str()
                        .is_some_and(|target| !target.is_empty())
                        && crate::character_profile::has_profile(&meta))
            })
    });
    let mut gif_images = false;
    let mut large_gif = false;
    for (path, bytes) in &entries {
        if path.starts_with("assets/")
            && (path.to_ascii_lowercase().ends_with(".gif") || crate::gif_image::is_gif(bytes))
        {
            large_gif |= crate::gif_image::validate_for_host(bytes)
                .with_context(|| format!("无法导出 GIF 素材：{path}"))?;
            gif_images = true;
        }
    }
    let dialogue_auto_wait = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| {
            node["type"] == "say"
                && node["auto_wait_seconds"]
                    .as_f64()
                    .is_some_and(|seconds| seconds > 0.0)
        })
    });
    let dialogue_auto_continue = stories.values().any(|story| {
        crate::parallel::story_actions(story)
            .any(|(_, node)| node["type"] == "say" && node["auto_continue"] == true)
    });
    let dialogue_speed = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| {
            node["type"] == "say" && node["text_speed"].as_i64().is_some_and(|speed| speed > 0)
        })
    });
    let requires_host_1616 = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| validate::uses_extended_combat(node))
    });
    let requires_host_1614 = stories.values().any(|story| {
        crate::parallel::story_actions(story).any(|(_, node)| {
            node["type"] == "dim" && node["all"] == true || validate::uses_combat_rounds(node)
        })
    });
    let performance = stories.values().any(validate::needs_performance_host);
    if performance
        || dialogue_auto_wait
        || dialogue_auto_continue
        || dialogue_speed
        || requires_host_1616
        || requires_host_1614
        || gif_images
        || extended_character_profile
        || story_affinity
        || gameplay_music
        || combat_backgrounds
        || picture_controls
        || presentation_controls
        || custom_pictures
        || render_priority
        || martial_talents
        || story_entry
        || filter_controls
        || custom_affinity
        || extended_big_picture
        || custom_talents
        || character_names
        || character_titles
        || new_portrait_layout
        || free_image_scale
        || initial_character_placement
        || stage_layout
        || effect_controls
        || portrait_calibration
        || event_fade
        || positioned_event_picture
        || dialogue_dimming
    {
        let (minimum, required) = if performance || large_gif {
            ([1, 8, 0], validate::PERFORMANCE_HOST)
        } else if dialogue_auto_wait {
            ([1, 6, 19], "1.6.19")
        } else if dialogue_auto_continue {
            ([1, 6, 18], "1.6.18")
        } else if dialogue_speed {
            ([1, 6, 17], "1.6.17")
        } else if requires_host_1616 {
            ([1, 6, 16], "1.6.16")
        } else if requires_host_1614 {
            ([1, 6, 14], "1.6.14")
        } else if positioned_event_picture {
            ([1, 6, 12], "1.6.12")
        } else if gif_images {
            ([1, 6, 11], "1.6.11")
        } else if extended_character_profile {
            ([1, 6, 10], "1.6.10")
        } else if story_affinity {
            ([1, 6, 9], "1.6.9")
        } else if gameplay_music {
            ([1, 6, 8], "1.6.8")
        } else if combat_backgrounds {
            ([1, 6, 2], "1.6.2")
        } else if picture_controls {
            ([1, 5, 19], "1.5.19")
        } else if presentation_controls {
            ([1, 5, 15], "1.5.15")
        } else if custom_pictures {
            ([1, 5, 13], "1.5.13")
        } else if render_priority {
            ([1, 5, 12], "1.5.12")
        } else if martial_talents {
            ([1, 5, 11], "1.5.11")
        } else if story_entry || filter_controls || custom_affinity || initial_character_placement {
            ([1, 5, 10], "1.5.10")
        } else if extended_big_picture {
            ([1, 5, 9], "1.5.9")
        } else if custom_talents {
            ([1, 5, 8], "1.5.8")
        } else if character_names {
            ([1, 5, 5], "1.5.5")
        } else if character_titles {
            ([1, 5, 4], "1.5.4")
        } else if dialogue_dimming {
            ([1, 5, 1], "1.5.1")
        } else if event_fade {
            ([1, 4, 19], "1.4.19")
        } else if portrait_calibration {
            ([1, 4, 6], "1.4.6")
        } else if effect_controls {
            ([1, 4, 5], "1.4.5")
        } else if stage_layout {
            ([1, 4, 4], "1.4.4")
        } else {
            ([1, 4, 3], "1.4.3")
        };
        let version = manifest["min_host_version"].as_str().unwrap_or("0.0.0");
        let core: Vec<_> = version
            .split(['.', '-', '+'])
            .take(3)
            .map(|v| v.parse::<u32>().unwrap_or(0))
            .collect();
        if core.as_slice() < minimum.as_slice()
            || core.as_slice() == minimum.as_slice()
                && version.split('+').next().unwrap_or(version).contains('-')
        {
            manifest["min_host_version"] = json!(required);
        }
        validate::validate_manifest(&manifest).with_context(|| {
            format!("作品的演出控制需要 Host {required}，请核对最低和已测试 Host 版本")
        })?;
        entries.insert("manifest.json".into(), stable_json(&manifest)?);
    }
    Ok(entries)
}

fn append_packaged_chapter_texts(
    texts: &mut Value,
    story: &Value,
    manifest: &Value,
    id: &str,
    is_delta: bool,
) -> Result<()> {
    if !is_delta {
        return append_chapter_texts(texts, story, manifest, id);
    }
    let packaged = texts.as_object_mut().context("台词表必须是对象")?;
    if !packaged.is_empty() {
        // Legacy exports use chapter order when two chapter/node IDs form
        // the same text key. Leave an entry out only when a delta owns it.
        let mut generated = json!({});
        append_chapter_texts(&mut generated, story, manifest, id)?;
        for key in generated.as_object().unwrap().keys() {
            packaged.remove(key);
        }
    }
    Ok(())
}

fn append_chapter_texts(
    texts: &mut Value,
    story: &Value,
    manifest: &Value,
    id: &str,
) -> Result<()> {
    let mod_id = manifest["id"].as_str().context("包缺少作品 id")?;
    for (key, text) in crate::vanilla_patch::texts(story, mod_id)?
        .into_iter()
        .chain(crate::activity_menu::custom_texts(story, mod_id))
    {
        texts[key] = json!(text);
    }
    for node in story["nodes"].as_array().context("章节缺少步骤")? {
        if node["type"] == "say" {
            texts[format!("MOD_{mod_id}_{id}_{}", node["id"].as_str().unwrap())] =
                node["text"].clone();
        }
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn packaged_text_retains_the_last_chapter_owner_across_delta_boundaries() {
    let manifest = json!({"id": "collision"});
    let early = json!({"nodes": [{"id": "side_end", "type": "say", "text": "first"}]});
    let late = json!({"nodes": [{"id": "end", "type": "say", "text": "last"}]});
    let key = "MOD_collision_main_side_end";

    let mut ordinary_last = json!({});
    append_packaged_chapter_texts(&mut ordinary_last, &early, &manifest, "main", true).unwrap();
    append_packaged_chapter_texts(&mut ordinary_last, &late, &manifest, "main_side", false)
        .unwrap();
    assert_eq!(ordinary_last[key], "last");

    let mut delta_last = json!({});
    append_packaged_chapter_texts(&mut delta_last, &early, &manifest, "main", false).unwrap();
    append_packaged_chapter_texts(&mut delta_last, &late, &manifest, "main_side", true).unwrap();
    assert_eq!(delta_last, json!({}));
}

/// Materialize the chapters for the Host from its verified package snapshot.
/// Only authored chapter records and asset metadata cross the FFI.
#[doc(hidden)]
pub fn materialize_vanilla_deltas(request: &Value) -> Result<Value> {
    let manifest = &request["manifest"];
    validate::validate_manifest(manifest)?;
    let ids = delta_ids(manifest)?;
    ensure!(!ids.is_empty(), "请求缺少原版差量章节");
    let game_path = request["game"].as_str().context("原版差量缺少游戏目录")?;
    let game = crate::vanilla_delta::Game::open(Path::new(game_path))?;
    let deltas = request["stories"].as_object().context("请求缺少差量章节")?;
    ensure!(
        deltas.keys().cloned().collect::<BTreeSet<_>>() == ids,
        "原版差量章节与清单声明不一致"
    );
    let localized = request["localized"] == true;
    let mut entries = Entries::new();
    for (path, text) in request["metadata"]
        .as_object()
        .context("请求缺少工程素材元数据")?
    {
        canonical_archive_name(path)?;
        ensure!(
            path.starts_with("assets/") && path.ends_with("/content.json"),
            "无效素材元数据路径"
        );
        entries.insert(
            path.clone(),
            text.as_str()
                .context("无效素材元数据内容")?
                .as_bytes()
                .to_vec(),
        );
    }
    let catalog =
        validate::extend_portrait_catalog(&content::archive_character_extensions(&entries)?);
    let resources = crate::codegen::CompileContent::Archive(&entries, &catalog, &[]);
    let mut stories = json!({});
    let mut scripts = json!({});
    let mut texts = json!({"base": {}});
    for id in &ids {
        let stored = &deltas[id];
        ensure!(stored["id"] == *id, "原版差量章节 {id} 的 id 无效");
        let story = crate::vanilla_delta::expand(stored.clone(), &game)
            .with_context(|| format!("还原章节 {id}"))?;
        let target = crate::vanilla_import::target(&story).context("原版差量缺少目标")?;
        ensure!(
            manifest["vanilla_overrides"][target] == *id,
            "原版差量章节 {id} 的目标与清单不一致"
        );
        let source = format!("story/{id}.json");
        stories[id] = json!(String::from_utf8(stable_json(&story)?)?);
        scripts[format!("lua/{id}.lua")] = json!(crate::codegen::compile_story_with_archive(
            &story, manifest, &source, resources
        )?);
        append_chapter_texts(&mut texts["base"], &story, manifest, id)?;
        if localized {
            for locale in localization::SUPPORTED_LOCALES {
                let story = localization::apply_story_locale(&story, locale)?;
                scripts[format!("lua/{locale}/{id}.lua")] =
                    json!(crate::codegen::compile_story_with_archive(
                        &story, manifest, &source, resources
                    )?);
                if texts[locale].is_null() {
                    texts[locale] = json!({});
                }
                append_chapter_texts(&mut texts[locale], &story, manifest, id)?;
            }
        }
    }
    Ok(json!({"stories": stories, "scripts": scripts, "texts": texts}))
}
