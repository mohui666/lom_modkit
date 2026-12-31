//! Lossless project documents. Opening is transactional; writes preserve file ownership.
use crate::{load_json, package, stable_json};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
mod stories;
pub use stories::Stories;
mod assets;
pub use assets::{Asset, Assets};

#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    pub manifest: Value,
    pub scenario: Option<Value>,
    pub stories: Stories,
    /// Story ID -> original filename relative to story/ (or standalone parent).
    pub paths: BTreeMap<String, PathBuf>,
    pub source: Option<PathBuf>,
    pub assets: Assets,
    /// Files persisted in the current source directory, for ownership and undo.
    pub saved_assets: Assets,
    /// Disk ownership before automatic instruction splitting. Kept out of
    /// story JSON, packages and undo history, and retired on successful save.
    pub unsplit_story_hashes: BTreeMap<String, [u8; 32]>,
    pub story_subdir: bool,
    pub has_manifest: bool,
}
impl Default for Project {
    fn default() -> Self {
        Self::new()
    }
}
impl Project {
    pub fn new() -> Self {
        let mut project = Self::draft();
        project.manifest["id"] = json!(format!("mod_{}", uuid::Uuid::new_v4().simple()));
        project.manifest["campaign_id"] =
            json!(format!("campaign_{}", uuid::Uuid::new_v4().simple()));
        project
    }
    pub fn new_scenario(mode: &str) -> Self {
        let mut project = Self::new();
        project.manifest["play_mode"] = json!(mode);
        project.manifest["min_host_version"] = json!(crate::scenario::MIN_HOST);
        project.manifest["tested_host_version"] = json!(env!("CARGO_PKG_VERSION"));
        project.manifest["campaign"] =
            json!({"new_game":mode=="sandbox","disable_official_events":mode=="sandbox"});
        let mut config = crate::scenario::default_config();
        if mode == "addon" {
            config.as_object_mut().unwrap().remove("entry_event");
            config["events"][0]["trigger"] = json!("position");
            config["events"][0]["position"] = json!("Center");
        }
        project.scenario = Some(config);
        project
    }
    pub fn new_vanilla_patch(target: &str) -> Result<Self> {
        let mut project = Self::new_scenario("addon");
        project.manifest["name"] = json!("原版剧情补丁");
        project.manifest["description"] = json!("在原版章节中修改文字或按旗标插入对白");
        project.manifest["min_host_version"] = json!(crate::vanilla_patch::MIN_HOST);
        project.scenario = Some(json!({"schema":1,"events":[],"tasks":[]}));
        project.stories.insert(
            "main".into(),
            crate::vanilla_patch::new_story("main", target)?,
        );
        Ok(project)
    }
    // Existing documents without a manifest must not acquire a new save identity on import.
    fn draft() -> Self {
        let story = json!({"story_schema":2,"id":"main","title":"新的剧情","start":"say1","nodes":[{"id":"say1","type":"say","mode":"narrative","text":"从这里开始你的故事。"},{"id":"end1","type":"end"}]});
        Self {
            scenario: None,
            manifest: json!({"format":3,"package_format":3,"story_schema":2,"content_schema":1,"id":"my_mod","name":"新的作品","version":"1.0.0","author":"作者","description":"原创剧情","entry":"main","campaign":{"new_game":true,"triggers":[]}}),
            stories: BTreeMap::from([("main".into(), story)]).into(),
            paths: BTreeMap::new(),
            source: None,
            assets: Assets::new(),
            saved_assets: Assets::new(),
            unsplit_story_hashes: BTreeMap::new(),
            story_subdir: true,
            has_manifest: true,
        }
    }
    /// Keep archival reads and package validation byte-faithful. The editor
    /// and authoring API only expose independent instructions after loading.
    pub fn prepare_editable_steps(&mut self) {
        for story in self.stories.values_mut() {
            crate::native_instructions::split_imported_actions(story);
        }
    }

    pub fn open_for_editing(path: &Path) -> Result<Self> {
        let mut project = Self::open(path)?;
        project.prepare_editable_steps();
        Ok(project)
    }

    /// Read a snapshot for inspection, diffing or other non-writing tools.
    /// Migrate loose chapters in memory without rewriting them or creating
    /// backup files. Packages still use the full verification path.
    pub fn open_read_only(path: &Path) -> Result<Self> {
        Self::open_inner(path, false)
    }

    /// As `open_for_editing`, including expansion of imported instructions,
    /// without persisting migrations in the source project.
    pub fn open_read_only_for_editing(path: &Path) -> Result<Self> {
        let mut project = Self::open_read_only(path)?;
        project.prepare_editable_steps();
        Ok(project)
    }

    pub fn open(path: &Path) -> Result<Self> {
        Self::open_inner(path, true)
    }

    fn open_inner(path: &Path, persist_migrations: bool) -> Result<Self> {
        if path.is_dir()
            && !path.join("manifest.json").is_file()
            && crate::legacy_loose::has_content(path)?
        {
            return crate::legacy_loose::read(path)?.into_project();
        }
        if path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("lua"))
        {
            return Self::import_lua(path).map(|(project, _)| project);
        }
        let path = path.canonicalize()?;
        let directory = path.is_dir();
        if !directory && path.extension().and_then(|s| s.to_str()) == Some("lommod") {
            return package::open_project(path);
        }
        let mut project = Self::draft();
        project.stories.clear();
        project.paths.clear();
        project.source = Some(path.clone());
        let mut migrations = Vec::new();
        if directory {
            project.has_manifest = path.join("manifest.json").is_file();
            if project.has_manifest {
                let manifest = package::resolve_confined_file(&path, &path.join("manifest.json"))?;
                project.manifest = load_json(manifest).context("无法读取 manifest.json")?;
                ensure!(project.manifest.is_object(), "manifest 必须是对象");
                ensure!(
                    project.manifest.get("entry").is_none_or(Value::is_string),
                    "manifest.entry 必须是字符串"
                );
                if crate::scenario::enabled(&project.manifest) {
                    let scenario = package::resolve_confined_file(&path, &path.join("scenario.json"))?;
                    project.scenario = Some(load_json(scenario).context("无法读取 scenario.json")?);
                }
            }
            project.story_subdir = path.join("story").is_dir();
            let folder = if project.story_subdir {
                path.join("story")
            } else {
                path.clone()
            };
            let mut files = fs::read_dir(&folder)?
                .map(|e| e.map(|e| e.path()))
                .collect::<std::io::Result<Vec<_>>>()?;
            files.sort();
            for file in files {
                if file.extension().and_then(|s| s.to_str()) != Some("json") || !file.is_file() {
                    continue;
                }
                if [Some("manifest.json"), Some("scenario.json")]
                    .contains(&file.file_name().and_then(|s| s.to_str()))
                {
                    continue;
                }
                package::resolve_confined_file(&path, &file)?;
                let value =
                    load_json(&file).with_context(|| format!("无法读取章节 {}", file.display()))?;
                if !value.get("nodes").is_some_and(Value::is_array)
                    && !value.get("id").is_some_and(Value::is_string)
                {
                    continue;
                }
                let migrated = crate::migration::migrate_story(&value)?;
                if persist_migrations && migrated.changed {
                    migrations.push((file.clone(), migrated.document.clone()));
                }
                project
                    .insert_story(migrated.document, PathBuf::from(file.file_name().unwrap()))?;
            }
            collect_assets(&path, &path.join("assets"), &mut project.assets)?;
        } else {
            project.has_manifest = false;
            let migrated = crate::migration::migrate_story(&load_json(&path)?)?;
            if persist_migrations && migrated.changed {
                migrations.push((path.clone(), migrated.document.clone()));
            }
            let story = migrated.document;
            let id = story["id"].as_str().context("剧情缺少 id")?.to_owned();
            project.manifest["entry"] = json!(id);
            project.insert_story(story, PathBuf::from(path.file_name().unwrap()))?;
            let parent = path.parent().unwrap();
            let root = if parent.file_name().and_then(|s| s.to_str()) == Some("story") {
                parent.parent().unwrap_or(parent)
            } else {
                parent
            };
            collect_assets(root, &root.join("assets"), &mut project.assets)?;
        }
        crate::hhg::validate_project(&project)?;
        crate::hrs::validate_project(&project)?;
        ensure!(!project.stories.is_empty(), "项目没有剧情章节");
        project.saved_assets = project.assets.clone();
        // Use the exact document we opened, including any on-disk schema
        // migration. Never reopen it later to establish the ownership baseline.
        for (id, story) in project.stories.iter() {
            if story["nodes"].as_array().is_some_and(|nodes| {
                nodes.iter().any(crate::native_instructions::needs_split)
            }) {
                project.unsplit_story_hashes.insert(
                    id.clone(),
                    Sha256::digest(crate::compact_json(story)?).into(),
                );
            }
        }
        if !project.has_manifest {
            let entry = if project.stories.contains_key("main") {
                "main"
            } else {
                project.stories.keys().next().unwrap()
            };
            project.manifest["entry"] = json!(entry);
        }
        // Read and shape-check every chapter and asset before touching any source.
        // Each changed source keeps an exact backup and is replaced atomically.
        for (path, expected) in migrations {
            crate::migration::migrate_json_file(
                &path,
                "story",
                Some(&|actual| {
                    ensure!(actual == &expected, "章节在读取期间发生变化，拒绝迁移");
                    Ok(())
                }),
            )?;
        }
        Ok(project)
    }
    pub(crate) fn from_verified_package(
        path: PathBuf,
        documents: package::Documents,
        entries: package::Entries,
    ) -> Result<Self> {
        let mut project = Self {
            manifest: documents.manifest,
            scenario: documents.scenario,
            stories: Stories::default(),
            paths: BTreeMap::new(),
            source: Some(path),
            assets: entries
                .into_iter()
                .filter(|(name, _)| name.starts_with("assets/"))
                .collect(),
            saved_assets: Assets::new(),
            unsplit_story_hashes: BTreeMap::new(),
            story_subdir: true,
            has_manifest: true,
        };
        for (name, source) in documents.media {
            let asset = project.assets.get(&source).context("共享素材源文件缺失")?.clone();
            project.assets.insert(name, asset);
        }
        for (id, story) in documents.stories {
            project.insert_story(story, PathBuf::from(format!("{id}.json")))?;
        }
        Ok(project)
    }
    /// Import into an unsaved project. Saving must never overwrite the original
    /// Lua file; retain its exact bytes even when editable nodes were recognized.
    pub fn import_lua(path: &Path) -> Result<(Self, crate::lua_import::ImportReport)> {
        let name = "assets/imported/source.lua";
        let asset = Asset::from_file(name, path)?;
        let bytes = asset.read()?;
        let source = std::str::from_utf8(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))
            .context("Lua 文件需要使用 UTF-8 编码")?;
        let title = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("导入的 Lua");
        let imported = crate::lua_import::import_external(source, "main", title)?;
        let mut project = Self::new();
        project.manifest["name"] = json!(title);
        project.stories = BTreeMap::from([("main".into(), imported.story)]).into();
        project
            .assets
            .insert(name.into(), Asset::stage(name, bytes.into_owned())?);
        Ok((project, imported.report))
    }
    fn insert_story(&mut self, story: Value, filename: PathBuf) -> Result<()> {
        let id = story["id"].as_str().context("剧情缺少 id")?.to_string();
        check_id(&id)?;
        ensure!(story["nodes"].is_array(), "章节 {id} 的 nodes 必须是数组");
        ensure!(
            story["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .all(|node| node.is_object()
                    && node.get("id").is_some()
                    && node.get("type").is_some()),
            "章节 {id} 的节点缺少 id/type"
        );
        ensure!(
            story
                .get("story_schema")
                .is_none_or(|s| s.as_u64() == Some(2)),
            "章节 {id} 的 story_schema 必须为 2"
        );
        ensure!(
            !self.stories.contains_key(&id),
            "重复章节 ID {id}: {} / {}",
            self.paths
                .get(&id)
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            filename.display()
        );
        self.paths.insert(id.clone(), filename);
        self.stories.insert(id, story);
        Ok(())
    }
    /// Compare the on-disk chapter to the original, not the editable view.
    /// Sorted JSON ignores formatting but detects changes to any stored field.
    pub fn matches_saved_story(&self, id: &str, disk: &Value, saved: &Value) -> Result<bool> {
        match self.unsplit_story_hashes.get(id) {
            Some(original) => {
                let actual: [u8; 32] = Sha256::digest(crate::compact_json(disk)?).into();
                Ok(actual == *original)
            }
            None => Ok(disk == saved),
        }
    }

    pub fn save_to(&mut self, target: &Path) -> Result<()> {
        self.save_to_with_removals(target, &[])
    }

    pub fn save_to_with_removals(&mut self, target: &Path, removals: &[PathBuf]) -> Result<()> {
        crate::hhg::validate_project(self)?;
        crate::hrs::validate_project(self)?;
        self.save_documents(target, removals, None)?;
        self.unsplit_story_hashes.clear();
        Ok(())
    }

    pub fn save_recovery(&mut self, target: &Path, removals: &[PathBuf], session: &Value) -> Result<()> {
        ensure!(!matches!(target.extension().and_then(|ext| ext.to_str()), Some("json" | "lommod")),
            "恢复副本需要工程目录");
        self.save_documents(target, removals, Some(session))
    }

    pub fn recovery_asset_versions(&self) -> Value {
        Value::Object(self.saved_assets.iter().filter_map(|(name, asset)| {
            serde_json::to_value(asset.stamp()?).ok().map(|version| (name.clone(), version))
        }).collect())
    }

    /// Establish ownership only for the matching versions from the original
    /// directory. Older sessions can reuse an original file with identical bytes.
    pub fn recover_asset_ownership(&mut self, versions: &Value) -> Result<()> {
        let mut owned = Assets::new();
        if let Some(source) = self.source.as_deref().filter(|path| path.exists()) {
            let source = source.canonicalize()?;
            let root = if source.is_dir() {
                Some(source.as_path())
            } else if source.extension().is_some_and(|ext| ext == "json") {
                source.parent().and_then(|parent| {
                    if parent.file_name().is_some_and(|name| name == "story") {
                        parent.parent()
                    } else {
                        Some(parent)
                    }
                })
            } else {
                None
            };
            if let Some(root) = root {
                let mut original = Assets::new();
                collect_assets(root, &root.join("assets"), &mut original)?;
                for (name, asset) in original {
                    let matches = if let Some(version) = versions.get(&name) {
                        serde_json::from_value::<assets::FileStamp>(version.clone())
                            .is_ok_and(|stamp| asset.stamp() == Some(&stamp))
                    } else if versions.is_null() {
                        if let Some(recovered) = self.assets.get(&name) {
                            recovered.matches_disk(&root.join(&name))?
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    if matches {
                        owned.insert(name, asset);
                    }
                }
            }
        }
        self.saved_assets = owned;
        Ok(())
    }

    fn save_documents(&mut self, target: &Path, removals: &[PathBuf], recovery: Option<&Value>) -> Result<()> {
        if target.extension().and_then(|s| s.to_str()) == Some("lommod") {
            ensure!(removals.is_empty(), "导出作品包不能删除工程文件");
            self.export(target)?;
            self.source = Some(target.to_path_buf());
            self.saved_assets = Assets::new();
            return Ok(());
        }
        if target.extension().and_then(|s| s.to_str()) == Some("json") {
            ensure!(
                self.scenario.is_none(),
                "带事件和任务配置的作品请保存为项目目录，避免丢失 scenario.json"
            );
            ensure!(self.stories.len() == 1, "多章节项目请保存为目录");
            let (id, story) = self.stories.first_key_value().unwrap();
            check_id(id)?;
            ensure!(story["id"] == *id, "章节键与内部 id 不一致: {id}");
            let absolute = if target.is_absolute() {
                target.to_path_buf()
            } else {
                std::env::current_dir()?.join(target)
            };
            let parent = absolute.parent().context("无效保存路径")?;
            let asset_root = if parent.file_name().and_then(|v| v.to_str()) == Some("story") {
                parent.parent().unwrap_or(parent)
            } else {
                parent
            };
            let same_source = self
                .source
                .as_ref()
                .and_then(|p| p.canonicalize().ok())
                .zip(absolute.canonicalize().ok())
                .is_some_and(|(source, target)| source == target);
            ensure!(!absolute.exists() || same_source, "目标章节不属于当前工程，拒绝覆盖");
            ensure!(same_source || removals.is_empty(), "另存工程不能删除原工程文件");
            let mut writes = vec![(absolute.clone(), FileContents::Document(stable_json(story)?))];
            self.prepare_assets(asset_root, same_source, removals, &mut writes)?;
            write_confined_files(asset_root, writes, removals)?;
            self.paths = BTreeMap::from([(
                id.clone(),
                PathBuf::from(target.file_name().context("无效文件名")?),
            )]);
            self.source = Some(target.canonicalize()?);
            self.rebind_assets(&asset_root.canonicalize()?)?;
            return Ok(());
        }
        let target = if target.exists() {
            target.canonicalize()?
        } else {
            std::env::current_dir()?.join(target)
        };
        let same_source = self.source.as_ref().is_some_and(|p| p == &target);
        ensure!(same_source || removals.is_empty(), "另存工程不能删除原工程文件");
        let mut writes = Vec::new();
        let mut names = BTreeSet::new();
        let mut new_paths = BTreeMap::new();
        for (id, story) in &self.stories {
            check_id(id)?;
            ensure!(story["id"] == *id, "章节键与内部 id 不一致: {id}");
            let filename = self
                .paths
                .get(id)
                .cloned()
                .unwrap_or_else(|| PathBuf::from(format!("{id}.json")));
            let raw = filename.to_str().context("章节文件名无效")?;
            package::canonical_archive_name(raw)?;
            ensure!(
                !raw.contains('/') && filename.extension().and_then(|s| s.to_str()) == Some("json"),
                "章节文件名无效"
            );
            ensure!(names.insert(raw.to_lowercase()), "章节文件名冲突: {raw}");
            let path = if self.story_subdir {
                target.join("story").join(&filename)
            } else {
                target.join(&filename)
            };
            if path.exists() {
                ensure!(
                    same_source && self.paths.get(id) == Some(&filename),
                    "目标文件不属于当前项目，拒绝覆盖: {}",
                    path.display()
                );
            }
            writes.push((path, FileContents::Document(stable_json(story)?)));
            new_paths.insert(id.clone(), filename);
        }
        let manifest_path = target.join("manifest.json");
        ensure!(
            !manifest_path.exists() || same_source,
            "目标 manifest 不属于当前项目，拒绝覆盖"
        );
        writes.push((manifest_path, FileContents::Document(stable_json(&self.manifest)?)));
        if let Some(scenario) = &self.scenario {
            let path = target.join("scenario.json");
            ensure!(
                !path.exists() || same_source,
                "目标 scenario.json 不属于当前项目，拒绝覆盖"
            );
            writes.push((path, FileContents::Document(stable_json(scenario)?)));
        }
        if let Some(session) = recovery {
            let path = target.join("session.json");
            ensure!(!path.exists() || same_source, "恢复信息不属于当前工程，拒绝覆盖");
            writes.push((path, FileContents::Document(stable_json(session)?)));
        }
        self.prepare_assets(&target, same_source, removals, &mut writes)?;
        write_confined_files(&target, writes, removals)?;
        let root = target.canonicalize()?;
        self.rebind_assets(&root)?;
        self.paths = new_paths;
        self.source = Some(root);
        self.has_manifest = true;
        Ok(())
    }

    fn prepare_assets<'a>(
        &'a self, root: &Path, same_source: bool, removals: &[PathBuf],
        writes: &mut Vec<(PathBuf, FileContents<'a>)>,
    ) -> Result<()> {
        let mut existing = Assets::new();
        let canonical = root.is_dir().then(|| root.canonicalize()).transpose()?;
        if let Some(canonical) = &canonical {
            collect_assets(canonical, &canonical.join("assets"), &mut existing)?;
        }
        let mut effective = BTreeSet::new();
        for (name, asset) in &self.assets {
            package::canonical_archive_name(name)?;
            ensure!(name.starts_with("assets/"), "项目资源路径必须在 assets/ 下：{name}");
            ensure!(effective.insert(package::folded(name)), "本地作品素材路径冲突：{name}");
            let dest = root.join(name);
            if let Some(on_disk) = existing.get(name) {
                let previous = same_source.then(|| self.saved_assets.get(name)).flatten()
                    .with_context(|| format!("目标素材不属于当前工程，拒绝覆盖：{name}。请另选保存目录。"))?;
                ensure!(previous.same_disk_version(on_disk) || previous.matches_disk(&dest)?,
                    "本地作品素材已在编辑器外修改：{name}。请另存作品后重试。");
                if previous == asset {
                    continue;
                }
                previous.preserve_before_removing(&dest)?;
            } else {
                ensure!(!dest.exists(), "目标素材路径已被占用：{name}。请另选保存目录。");
            }
            writes.push((dest, FileContents::Asset(asset)));
        }
        // Unowned files already in the destination will be visible on reopen.
        // Include them in the same path collision checks.
        if let Some(canonical) = &canonical {
            for name in existing.keys() {
                let path = canonical.join(name);
                if !removals.contains(&path) {
                    if !self.assets.contains_key(name) {
                        ensure!(effective.insert(package::folded(name)), "本地作品素材路径冲突：{name}");
                    }
                }
            }
        }
        Ok(())
    }

    fn rebind_assets(&mut self, root: &Path) -> Result<()> {
        let assets = self.assets.iter().map(|(name, asset)| {
            let path = package::resolve_confined_file(root, &root.join(name))?;
            let next = asset.rebound(root, path, name)?;
            Ok((name.clone(), if asset.same_disk_version(&next) { asset.clone() } else { next }))
        }).collect::<Result<Assets>>()?;
        self.saved_assets = assets.clone();
        self.assets = assets;
        Ok(())
    }

    pub fn export(&self, target: &Path) -> Result<PathBuf> {
        crate::game_tools::check_export_mod_ids(target, &self.manifest)?;
        package::pack_project(self, target)
    }
}

enum FileContents<'a> {
    Document(Vec<u8>),
    Asset(&'a Asset),
}

struct PreparedFile {
    path: PathBuf,
    replacement: Option<tempfile::NamedTempFile>,
    original: Option<tempfile::NamedTempFile>,
    stamp: Option<assets::FileStamp>,
}

fn file_stamp(path: &Path) -> io::Result<Option<assets::FileStamp>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(Some(assets::FileStamp::read(&meta)?)),
        Ok(_) => Err(io::Error::new(io::ErrorKind::InvalidInput, "保存目标不是普通文件")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Stage writes and backups before changing the source. Reverse a partial commit
/// if a subsequent file is locked or cannot be replaced.
fn write_confined_files(
    root: &Path, writes: Vec<(PathBuf, FileContents<'_>)>, removals: &[PathBuf],
) -> Result<()> {
    fs::create_dir_all(root)?;
    let root = root.canonicalize()?;
    let mut unique = BTreeSet::new();
    for path in writes.iter().map(|(path, _)| path).chain(removals) {
        ensure!(
            !path.is_symlink(),
            "拒绝通过符号链接保存: {}",
            path.display()
        );
        ensure!(
            !path.exists() || path.is_file(),
            "保存目标不是文件: {}",
            path.display()
        );
        let parent = path.parent().context("无效保存路径")?;
        let existing_parent = parent
            .ancestors()
            .find(|p| p.exists())
            .context("保存目录不存在")?;
        ensure!(
            existing_parent.canonicalize()?.starts_with(&root),
            "保存目录逃逸: {}",
            path.display()
        );
        let canonical_parent = existing_parent.canonicalize()?.join(parent.strip_prefix(existing_parent)?);
        let canonical_path = canonical_parent.join(path.file_name().context("无效保存文件名")?);
        ensure!(unique.insert(canonical_path.to_string_lossy().to_lowercase()), "保存路径冲突：{}", path.display());
    }
    for (path, _) in &writes {
        fs::create_dir_all(path.parent().context("无效保存路径")?)?;
        ensure!(
            path.parent()
                .context("无效保存路径")?
                .canonicalize()?
                .starts_with(&root),
            "保存目录逃逸: {}",
            path.display()
        );
    }
    let mut prepared = Vec::new();
    for (path, content) in writes.into_iter().map(|(path, content)| (path, Some(content)))
        .chain(removals.iter().cloned().map(|path| (path, None)))
    {
        // tempfile's Windows persist calls Win32 directly, so both its source
        // and destination need the canonical parent for paths beyond MAX_PATH.
        #[cfg(windows)]
        let path = path
            .parent()
            .context("无效保存路径")?
            .canonicalize()?
            .join(path.file_name().context("无效保存文件名")?);
        let parent = path.parent().context("无效保存路径")?;
        let stamp = file_stamp(&path)?;
        let replacement = if let Some(content) = content {
            let mut file = tempfile::NamedTempFile::new_in(parent)?;
            match content {
                FileContents::Document(bytes) => file.write_all(&bytes)?,
                FileContents::Asset(asset) => asset.copy_to(&mut file)?,
            }
            file.as_file().sync_all()?;
            Some(file)
        } else { None };
        let original = if stamp.is_some() {
            let mut backup = tempfile::NamedTempFile::new_in(parent)?;
            io::copy(&mut fs::File::open(&path)?, &mut backup)?;
            Some(backup)
        } else { None };
        ensure!(file_stamp(&path)? == stamp, "保存期间目标文件已改变：{}", path.display());
        prepared.push(PreparedFile { path, replacement, original, stamp });
    }
    for index in 0..prepared.len() {
        let entry = &mut prepared[index];
        let result = file_stamp(&entry.path).and_then(|current| {
            if current != entry.stamp {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "保存期间目标文件已改变"));
            }
            if let Some(file) = entry.replacement.take() {
                let persisted = if current.is_some() { file.persist(&entry.path) }
                    else { file.persist_noclobber(&entry.path) };
                persisted.map(|_| ()).map_err(|error| error.error)
            } else {
                fs::remove_file(&entry.path)
            }
        });
        if let Err(error) = result {
            let failed = entry.path.display().to_string();
            let mut rollback_errors = Vec::new();
            for previous in prepared[..index].iter_mut().rev() {
                let rollback = if let Some(backup) = previous.original.take() {
                    backup.persist(&previous.path).map(|_| ()).map_err(|error| {
                        let backup = error.file.keep().ok().map(|(_, path)| path);
                        format!("{}（备份 {}）：{}", previous.path.display(),
                            backup.as_deref().map_or("不可用".into(), |path| path.display().to_string()),
                            error.error)
                    })
                } else {
                    fs::remove_file(&previous.path).map_err(|error| error.to_string())
                };
                if let Err(error) = rollback {
                    rollback_errors.push(error);
                }
            }
            ensure!(rollback_errors.is_empty(), "保存失败：{failed}：{error}。部分文件未能回滚：{}", rollback_errors.join("；"));
            return Err(error).with_context(|| format!("无法替换或移除项目文件：{failed}。请检查文件是否占用、只读或缺少权限。"));
        }
    }
    Ok(())
}
fn check_id(id: &str) -> Result<()> {
    ensure!(
        !id.is_empty()
            && id.len() <= 64
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'),
        "无效章节 id: {id}"
    );
    Ok(())
}
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    atomic_write_from(path, bytes)
}

pub(crate) fn atomic_write_from(path: &Path, mut source: impl std::io::Read) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)
        .with_context(|| format!("无法创建目标目录，请检查写入权限：{}", parent.display()))?;
    ensure!(!path.is_symlink(), "拒绝通过符号链接保存");
    #[cfg(windows)]
    let parent = parent.canonicalize()?;
    #[cfg(windows)]
    let path = parent.join(path.file_name().context("无效保存文件名")?);
    let mut temp = tempfile::NamedTempFile::new_in(&parent).with_context(|| {
        format!(
            "无法在目标目录创建临时文件，请检查写入权限：{}",
            parent.display()
        )
    })?;
    std::io::copy(&mut source, &mut temp)
        .with_context(|| format!("无法写入目标文件：{}", path.display()))?;
    temp.as_file()
        .sync_all()
        .with_context(|| format!("无法完成目标文件写入：{}", path.display()))?;
    temp.persist(&path).with_context(|| {
        format!(
            "无法替换目标文件，请检查写入权限、只读属性或文件占用：{}",
            path.display()
        )
    })?;
    Ok(())
}
fn collect_assets(root: &Path, dir: &Path, out: &mut Assets) -> Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    let resolved = dir.canonicalize()?;
    ensure!(
        !dir.is_symlink() && resolved.starts_with(root) && resolved != root,
        "资源目录不能是符号链接或目录联接: {}",
        dir.display()
    );
    // On Windows, a real directory named `Assets` also matches `assets`.
    // Walk its actual directory entries so nested names have the on-disk case.
    let mut directories = vec![resolved.clone()];
    let mut names = BTreeSet::new();
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let path = entry.path();
            let ty = entry.file_type()?;
            ensure!(!ty.is_symlink(), "资源不能是符号链接：{}", path.display());
            if ty.is_dir() {
                ensure!(path.canonicalize()? == path, "资源目录不能是目录联接：{}", path.display());
                directories.push(path);
            } else if ty.is_file() {
                let path = package::resolve_confined_file(root, &path)?;
                let relative = path.strip_prefix(&resolved)?
                    .to_str().context("资源名不是 UTF-8")?.replace('\\', "/");
                let name = format!("assets/{relative}");
                package::canonical_archive_name(&name)?;
                ensure!(names.insert(package::folded(&name)), "本地作品素材路径冲突：{name}");
                let asset = Asset::local(root, path, &name)?;
                out.insert(name, asset);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_local_project_keeps_assets_on_disk_and_rebinds_after_save_as() {
        let temporary = tempfile::tempdir().unwrap();
        let source = temporary.path().join("source");
        Project::new().save_to(&source).unwrap();
        let assets = source.join("assets");
        fs::create_dir(&assets).unwrap();
        for index in 0..9 {
            let mut asset = fs::File::create(assets.join(format!("{index}.bin"))).unwrap();
            asset.write_all(&[index]).unwrap();
            asset.set_len(33 * 1024 * 1024).unwrap();
        }
        let path = assets.join("8.bin");
        let modified = path.metadata().unwrap().modified().unwrap();
        let mut project = Project::open(&source).unwrap();
        assert_eq!(project.assets.values().map(Asset::len).sum::<u64>(), 297 * 1024 * 1024);
        assert!(project.assets.values().all(|asset| asset.resident().is_none()));
        project.stories.get_mut("main").unwrap()["title"] = json!("大工程已编辑");
        project.save_to(&source.canonicalize().unwrap()).unwrap();
        assert_eq!(path.metadata().unwrap().modified().unwrap(), modified);
        let target = temporary.path().join("saved");
        project.save_to(&target).unwrap();
        fs::rename(&source, temporary.path().join("moved")).unwrap();
        assert_eq!(project.assets["assets/8.bin"].read().unwrap()[0], 8);
        let reopened = Project::open(&target).unwrap();
        assert_eq!(reopened.stories["main"]["title"], "大工程已编辑");
        assert!(reopened.assets.same_contents(&project.assets).unwrap());
    }

    #[test]
    fn foreign_save_as_target_is_preserved() {
        let root = tempfile::tempdir().unwrap();
        let original = root.path().join("original");
        let mut project = Project::new();
        project.save_to(&original).unwrap();
        let original = original.canonicalize().unwrap();
        let chapter = original.join("story/main.json");
        let bytes = fs::read(&chapter).unwrap();
        project.stories.get_mut("main").unwrap()["title"] = json!("未保存");

        let destination = root.path().join("foreign");
        fs::create_dir_all(destination.join("assets")).unwrap();
        project.assets.insert("assets/huge".into(), vec![1]);
        fs::File::create(destination.join("assets/huge")).unwrap()
            .set_len(33 * 1024 * 1024).unwrap();
        assert!(project.save_to(&destination).is_err());
        assert!(!destination.join("manifest.json").exists());
        assert!(!destination.join("story/main.json").exists());
        assert_eq!(fs::read(chapter).unwrap(), bytes);
    }

    #[cfg(windows)]
    #[test]
    fn a_locked_file_rolls_back_an_earlier_document_replacement() {
        use std::os::windows::fs::OpenOptionsExt;
        let directory = tempfile::tempdir().unwrap();
        let first = directory.path().join("a.json");
        let second = directory.path().join("b.json");
        fs::write(&first, b"first").unwrap();
        fs::write(&second, b"second").unwrap();
        // Allow the transaction to inspect and back up the file, but deny replacement.
        let _lock = fs::OpenOptions::new().read(true).share_mode(1).open(&second).unwrap();
        let writes = vec![
            (first.clone(), FileContents::Document(b"new first".to_vec())),
            (second.clone(), FileContents::Document(b"new second".to_vec())),
        ];
        assert!(write_confined_files(directory.path(), writes, &[]).is_err());
        assert_eq!(fs::read(first).unwrap(), b"first");
        assert_eq!(fs::read(second).unwrap(), b"second");
    }

    #[cfg(windows)]
    #[test]
    fn local_project_opens_assets_directory_with_windows_case_insensitivity() {
        let dir = tempfile::tempdir().unwrap();
        Project::new().save_to(dir.path()).unwrap();
        let assets = dir.path().join("Assets");
        fs::create_dir(&assets).unwrap();
        fs::write(assets.join("note.txt"), b"asset").unwrap();
        if dir.path().join("assets").is_dir() {
            let reopened = Project::open(dir.path()).unwrap();
            assert_eq!(&*reopened.assets["assets/note.txt"].read().unwrap(), b"asset");
        }
    }
    #[cfg(windows)]
    fn long_windows_path(root: &Path, minimum_units: usize) -> PathBuf {
        use std::os::windows::ffi::OsStrExt;
        let mut path = root.join("长路径 验证");
        while path.as_os_str().encode_wide().count() < minimum_units {
            let remaining = minimum_units - path.as_os_str().encode_wide().count();
            path.push("x".repeat(remaining.saturating_sub(1).clamp(1, 64)));
        }
        path
    }
    #[cfg(windows)]
    #[test]
    fn windows_long_path_atomic_write_creates_and_replaces() {
        use std::os::windows::ffi::OsStrExt;
        let dir = tempfile::tempdir().unwrap();
        let parent = long_windows_path(dir.path(), 280);
        let path = parent.join("恢复 会话.json");
        assert!(path.as_os_str().encode_wide().count() > 260);
        println!(
            "atomic destination UTF-16 units: {}",
            path.as_os_str().encode_wide().count()
        );
        atomic_write(&path, b"initial").unwrap();
        atomic_write(&path, b"replacement").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"replacement");
        assert_eq!(fs::read_dir(parent).unwrap().count(), 1);
    }
    #[cfg(windows)]
    #[test]
    fn windows_long_path_project_save_reopens_replacement_assets() {
        use std::os::windows::ffi::OsStrExt;
        let dir = tempfile::tempdir().unwrap();
        let target = long_windows_path(dir.path(), 185);
        let name = "assets/user/character/showcase3.character1/asset_37928_1791132549850191700.png";
        let path = target.join(name);
        assert!(!target.exists());
        assert!(path.as_os_str().encode_wide().count() > 260);
        println!(
            "project asset destination UTF-16 units: {}",
            path.as_os_str().encode_wide().count()
        );
        let mut project = Project::new();
        project
            .assets
            .insert(name.into(), b"initial portrait".to_vec());
        project.save_to(&target).unwrap();
        project
            .assets
            .insert(name.into(), b"replacement portrait".to_vec());
        project.stories.get_mut("main").unwrap()["title"] = json!("恢复立绘替换");
        project.save_to(&target).unwrap();
        let reopened = Project::open(&target).unwrap();
        assert_eq!(&*reopened.assets[name].read().unwrap(), b"replacement portrait");
        assert_eq!(reopened.stories["main"]["title"], "恢复立绘替换");
        assert_eq!(reopened.source, Some(target.canonicalize().unwrap()));
    }
    #[test]
    fn folder_save_preserves_names_manifest_and_unrelated_files() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Project::new();
        p.manifest["author"] = json!("测试");
        p.paths.insert("main".into(), "original-name.json".into());
        p.save_to(dir.path()).unwrap();
        fs::write(dir.path().join("keep.txt"), "keep").unwrap();
        let mut loaded = Project::open(dir.path()).unwrap();
        loaded.stories.get_mut("main").unwrap()["nodes"][0]["text"] = json!("修改");
        loaded.save_to(dir.path()).unwrap();
        assert!(dir.path().join("story/original-name.json").exists());
        assert!(!dir.path().join("story/main.json").exists());
        assert_eq!(
            fs::read_to_string(dir.path().join("keep.txt")).unwrap(),
            "keep"
        );
        assert_eq!(
            Project::open(dir.path()).unwrap().manifest["author"],
            "测试"
        );
    }
    #[test]
    fn save_refuses_unowned_collision_and_duplicate_open() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Project::new();
        p.save_to(dir.path()).unwrap();
        assert!(Project::new().save_to(dir.path()).is_err());
        fs::copy(
            dir.path().join("story/main.json"),
            dir.path().join("story/duplicate.json"),
        )
        .unwrap();
        assert!(Project::open(dir.path()).is_err());
    }
    #[test]
    fn flat_folder_saves_every_chapter_without_moving_files() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Project::new();
        p.story_subdir = false;
        p.has_manifest = false;
        let mut second = p.stories["main"].clone();
        second["id"] = json!("second");
        p.stories.insert("second".into(), second);
        p.paths.insert("second".into(), "original.json".into());
        p.save_to(dir.path()).unwrap();
        fs::remove_file(dir.path().join("manifest.json")).unwrap();
        let mut loaded = Project::open(dir.path()).unwrap();
        assert_eq!(loaded.stories.len(), 2);
        assert!(!loaded.story_subdir);
        assert!(!loaded.has_manifest);
        for story in loaded.stories.values_mut() {
            story["title"] = json!("修改");
        }
        let expected = loaded.stories.clone();
        loaded.save_to(dir.path()).unwrap();
        assert!(!dir.path().join("story").exists());
        assert!(dir.path().join("manifest.json").exists());
        assert!(dir.path().join("original.json").exists());
        let reopened = Project::open(dir.path()).unwrap();
        assert_eq!(reopened.stories, expected);
    }
    #[test]
    fn draft_manifest_is_preserved_without_export_validation() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Project::new();
        p.manifest = json!({"entry":"main","campaign_id":"unchanged","name":"原有项目"});
        p.save_to(dir.path()).unwrap();
        let mut loaded = Project::open(dir.path()).unwrap();
        assert_eq!(loaded.manifest, p.manifest);
        loaded.save_to(dir.path()).unwrap();
        assert_eq!(
            load_json(dir.path().join("manifest.json")).unwrap(),
            p.manifest
        );
    }
}
