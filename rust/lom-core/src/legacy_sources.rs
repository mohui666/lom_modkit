//! Lossless source editing for loose mods. Never treats loose Lua as generated v3 Lua.
use crate::{
    legacy_loose,
    package::{self, Entries},
    project::Project,
};
use anyhow::{ensure, Context, Result};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    fs::{self, File},
    io::{self, BufReader, Read, Write},
    path::{Path, PathBuf},
};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

pub struct Sources {
    pub files: BTreeMap<String, u64>,
    edits: Entries,
    origin: Origin,
    pub root: String,
}
enum Origin {
    Archive(RefCell<zip::ZipArchive<BufReader<File>>>),
    Directory(PathBuf, BTreeMap<String, std::time::SystemTime>),
    Memory,
}

fn marker(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "stringtable.csv" | "customstory.csv" | "strings.csv" | "luatext.csv" | "scenario.json"
    ) || lower.starts_with("text.") && lower.ends_with(".csv")
        || lower.starts_with("story_") && lower.ends_with(".csv")
        || lower.starts_with("translation/") && lower.ends_with(".txt")
        || lower.starts_with("translation ") && lower.ends_with(".txt")
        || lower.starts_with("story/") && lower.ends_with(".lua")
        || lower.starts_with("datatable/") && lower.ends_with(".json")
        || lower.starts_with("luaequivalent/") && lower.ends_with(".lua")
}
// Solid 7z streams must be decoded in order. Spool to an anonymous ZIP so
// individual files remain seekable without unpacking paths onto the filesystem.
fn read_seven(path: &Path) -> Result<File> {
    use std::io::Seek;
    let mut reader = sevenz_rust2::ArchiveReader::open(path, sevenz_rust2::Password::empty())?;
    let mut names = Vec::new();
    for entry in &reader.archive().files {
        let attrs = entry.windows_attributes();
        ensure!(
            !entry.is_anti_item() && attrs & 0x400 == 0 && (attrs >> 16) & 0xf000 != 0xa000,
            "7z 不支持链接或删除项"
        );
        let mut name = entry.name().to_owned();
        if entry.is_directory() && !name.ends_with('/') {
            name.push('/');
        }
        ensure!(entry.is_directory() == name.ends_with('/'), "7z 文件名无效");
        names.push(name);
    }
    package::check_names(names.iter().map(String::as_str))?;
    let mut zip = ZipWriter::new(tempfile::tempfile()?);
    let mut count = 0;
    reader.for_each_entries(|entry, input| {
        if !entry.is_directory() {
            zip.start_file(
                entry.name(),
                SimpleFileOptions::default()
                    .large_file(entry.size() >= u32::MAX as u64)
                    .compression_method(CompressionMethod::Stored),
            )
            .map_err(io::Error::other)?;
            if io::copy(input, &mut zip)? != entry.size() {
                return Err(io::Error::other("7z 文件长度不匹配").into());
            }
            count += 1;
        }
        Ok(true)
    })?;
    ensure!(
        count == names.iter().filter(|s| !s.ends_with('/')).count(),
        "7z 解压不完整"
    );
    let mut file = zip.finish()?;
    file.rewind()?;
    Ok(file)
}

impl Sources {
    pub fn open(path: &Path) -> Result<Self> {
        let mut files = BTreeMap::new();
        let origin = if path.is_dir() {
            let root = path.canonicalize()?;
            let mut paths = Vec::new();
            legacy_loose::collect_files(&root, &root, &mut paths)?;
            let mut stamps = BTreeMap::new();
            for file in paths {
                let name = file
                    .strip_prefix(&root)?
                    .to_str()
                    .context("路径编码无效")?
                    .replace('\\', "/");
                let metadata = file.metadata()?;
                stamps.insert(name.clone(), metadata.modified()?);
                ensure!(files.insert(name, metadata.len()).is_none(), "目录文件重名");
            }
            package::check_names(files.keys().map(String::as_str))?;
            Origin::Directory(root, stamps)
        } else {
            let ext = path.extension().unwrap_or_default();
            let file = if ext.eq_ignore_ascii_case("7z") {
                read_seven(path).context("无法读取 7z，请先解压加密包或不支持的压缩格式")?
            } else {
                ensure!(
                    ext.eq_ignore_ascii_case("zip"),
                    "请选择旧 MOD 的 ZIP、7z 或目录"
                );
                File::open(path)?
            };
            let (mut zip, names) = package::checked_archive(file)?;
            for (index, name) in names.into_iter().enumerate() {
                if !name.ends_with('/') {
                    files.insert(name, zip.by_index_raw(index)?.size());
                }
            }
            Origin::Archive(RefCell::new(zip))
        };
        ensure!(
            !files.keys().any(|k| matches!(
                k.rsplit('/').next().unwrap().to_ascii_lowercase().as_str(),
                "manifest.json" | "story-lua.sha256" | "package-content.sha256"
            )),
            "标准工程及 .lommod 请用普通打开功能校验"
        );
        let mut root = String::new();
        while !files.keys().any(|k| marker(&k[root.len()..])) {
            let first = files.keys().next().context("空目录")?;
            let Some((dir, _)) = first[root.len()..].split_once('/') else {
                break;
            };
            let next = format!("{root}{dir}/");
            if !files.keys().all(|k| k.starts_with(&next)) {
                break;
            }
            root = next;
        }
        ensure!(
            files.keys().any(|k| marker(&k[root.len()..])
                || k.match_indices('/').any(|(i, _)| marker(&k[i + 1..]))),
            "没有可识别的旧 MOD 剧情或表格"
        );
        Ok(Self {
            files,
            root,
            origin,
            edits: Entries::new(),
        })
    }
    pub fn copy_to(&self, name: &str, mut out: impl Write) -> Result<()> {
        let size = *self.files.get(name).context("未知文件")?;
        if let Some(data) = self.edits.get(name) {
            out.write_all(data)?;
            return Ok(());
        }
        let mut transfer = |reader: &mut dyn Read| -> Result<()> {
            let copied = io::copy(&mut reader.take(size), &mut out)?;
            ensure!(
                copied == size && reader.read(&mut [0u8])? == 0,
                "文件大小不符：{name}"
            );
            Ok(())
        };
        match &self.origin {
            Origin::Archive(zip) => transfer(&mut zip.borrow_mut().by_name(name)?),
            Origin::Directory(dir, stamps) => {
                let path = package::resolve_confined_file(dir, &dir.join(name))?;
                let mut file = File::open(path)?;
                ensure!(
                    file.metadata()?.modified()? == stamps[name],
                    "文件已在外部修改，请重新打开：{name}"
                );
                transfer(&mut file)
            }
            Origin::Memory => anyhow::bail!("缺少文件：{name}"),
        }
        .with_context(|| format!("读取失败：{name}"))
    }
    pub fn load(&self, name: &str) -> Result<Vec<u8>> {
        let mut data = Vec::new();
        self.copy_to(name, &mut data)?;
        Ok(data)
    }
    pub fn replace(&mut self, name: String, data: Vec<u8>) {
        self.files.insert(name.clone(), data.len() as u64);
        self.edits.insert(name, data);
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        ensure!(
            path.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("zip")),
            "请另存为 .zip"
        );
        let mut temp = tempfile::NamedTempFile::new_in(path.parent().context("缺少输出目录")?)?;
        let mut zip = ZipWriter::new(temp.as_file_mut());
        package::check_names(self.files.keys().map(String::as_str))?;
        for (name, &size) in &self.files {
            let method = if matches!(name.rsplit('.').next(), Some("png" | "jpg" | "mp3" | "ogg")) {
                CompressionMethod::Stored
            } else {
                CompressionMethod::Deflated
            };
            zip.start_file(
                name,
                SimpleFileOptions::default()
                    .large_file(size >= u32::MAX as u64)
                    .compression_method(method),
            )?;
            self.copy_to(name, &mut zip)?;
        }
        zip.finish()?;
        temp.persist_noclobber(path)
            .context("请使用未占用的新文件名")?;
        Ok(())
    }
    pub fn script_table(&self, script: &str) -> Option<String> {
        let mut folder = script;
        while let Some((parent, _)) = folder.rsplit_once('/') {
            let candidate = format!("{parent}/StringTable.csv");
            if let Some(key) = self
                .files
                .keys()
                .find(|k| k.eq_ignore_ascii_case(&candidate))
            {
                return Some(key.clone());
            }
            folder = parent;
        }
        self.files
            .keys()
            .find(|k| k.eq_ignore_ascii_case("StringTable.csv"))
            .cloned()
    }
    /// Explicitly extract one chapter without installing sibling hooks or resources.
    pub fn chapter(&self, script: &str) -> Result<Project> {
        let name = script.rsplit('/').next().unwrap();
        ensure!(
            script.split('/').any(|s| s.eq_ignore_ascii_case("story"))
                && name.to_ascii_lowercase().ends_with(".lua"),
            "请选择 story/ 内的剧情脚本"
        );
        let data = self.load(script)?;
        let mut files = Entries::from([(format!("story/{name}"), data.clone())]);
        if let Some(key) = self.script_table(script) {
            let (rows, recovered) = table(&text(&self.load(&key)?, &key)?, true)?;
            ensure!(!recovered, "请先在 {key} 核对并应用译表修复");
            let keys: std::collections::HashSet<_> =
                dialogue_keys(&text(&data, script)?).into_iter().collect();
            let selected: Vec<_> = rows
                .into_iter()
                .filter(|r| keys.contains(r[0].strip_prefix("Story/").unwrap_or(&r[0])))
                .collect();
            if !selected.is_empty() {
                files.insert("StringTable.csv".into(), encode(&selected).into_bytes());
            }
        }
        let mut project = Self {
            files: files
                .iter()
                .map(|(n, b)| (n.clone(), b.len() as u64))
                .collect(),
            edits: files,
            origin: Origin::Memory,
            root: String::new(),
        }
        .convert()?;
        project.manifest["name"] = format!("单章 · {name}").into();
        project.manifest["description"] =
            "单章提取，仅含剧情脚本与直接引用的译文。其他章节、资源与第三方插件需另行配置。".into();
        Ok(project)
    }
    /// TimeBack ships its script set alongside an obsolete loader. Only the
    /// scripts under its one Mods directory belong in a native project.
    pub fn timeback_root(&self) -> Option<&str> {
        let mut found = None;
        for name in self.files.keys() {
            let relative = name.strip_prefix(&self.root)?;
            let lower = relative.to_ascii_lowercase();
            if lower.starts_with("mods/") && !lower.starts_with("mods/timeback/") {
                return None;
            }
            if lower == "mods/timeback/story/ch1_1.lua"
                || (lower == "story/ch1_1.lua"
                    && self.root.to_ascii_lowercase().ends_with("timeback/"))
            {
                found = Some(&name[..name.len() - "story/ch1_1.lua".len()]);
            }
        }
        found
    }
    pub fn convert(&self) -> Result<Project> {
        ensure!(
            !self.files.keys().any(|k| k
                .split('/')
                .any(|p| p.eq_ignore_ascii_case("HaRyeongSeoEnhanced"))),
            "HRS 旧包需使用已验证的 .lommod 只读指令版，请从 MOD 管理器导入。"
        );
        let timeback = self.timeback_root();
        let prefix = timeback.unwrap_or(&self.root);
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("LegacyMod");
        for name in self.files.keys().filter(|k| k.starts_with(prefix)) {
            let local = name.strip_prefix(prefix).context("不在作品根目录")?;
            let file = root.join(package::canonical_archive_name(local)?);
            fs::create_dir_all(file.parent().unwrap())?;
            self.copy_to(name, File::create_new(file)?)?;
        }
        let src = legacy_loose::read(&root)?;
        let mut p = src.into_project()?;
        if timeback.is_some() {
            p.manifest["name"] = "回歸雲裳傳".into();
            p.manifest["description"] =
                "TimeBack 原生转换版。开新局时在一般开局与回歸雲裳傳之间选择。无需旧加载器。"
                    .into();
        } else if p.manifest["name"] == "LegacyMod" && !self.root.is_empty() {
            p.manifest["name"] = self
                .root
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap()
                .into();
        }
        Ok(p)
    }
}

pub fn text(bytes: &[u8], name: &str) -> Result<String> {
    legacy_loose::decode_text(bytes, Path::new(name))
}
pub fn replace_text(data: &mut Vec<u8>, value: &str) {
    let le = data.starts_with(&[0xff, 0xfe]);
    if le || data.starts_with(&[0xfe, 0xff]) {
        data.truncate(2);
        for unit in value.encode_utf16() {
            let bytes = if le {
                unit.to_le_bytes()
            } else {
                unit.to_be_bytes()
            };
            data.extend_from_slice(&bytes);
        }
    } else {
        data.truncate(if data.starts_with(b"\xef\xbb\xbf") {
            3
        } else {
            0
        });
        data.extend_from_slice(value.as_bytes());
    }
}

/// Literal text references in script order, ignoring comments and string contents.
pub fn dialogue_keys(source: &str) -> Vec<String> {
    crate::vanilla_patch::tokens(source)
        .windows(4)
        .filter_map(|w| {
            (!w[0].string
                && w[0].value == "GetStoryText"
                && w[1].value == "("
                && w[2].string
                && w[3].value == ")")
                .then(|| w[2].value.clone())
        })
        .collect()
}
// Keep line endings in the first column so edited text retains mixed CRLF and LF.
pub fn lines(text: &str) -> Vec<Vec<String>> {
    text.split_inclusive('\n')
        .map(|line| {
            let body = line.trim_end_matches(['\r', '\n']);
            vec![line[body.len()..].into(), body.into()]
        })
        .collect()
}
pub fn join_lines(rows: &[Vec<String>]) -> String {
    let mut text = String::new();
    for row in rows {
        text.push_str(&row[1]);
        text.push_str(&row[0]);
    }
    text
}
pub fn table(source: &str, strings: bool) -> Result<(Vec<Vec<String>>, bool)> {
    let parsed = legacy_loose::csv_rows(source);
    if !strings
        || parsed
            .as_ref()
            .is_ok_and(|rows| rows.iter().all(|r| r.len() == 2))
    {
        return Ok((parsed?, false));
    }
    // Some translations leave literal line breaks and unmatched quotes in the
    // second field. Only offer recovery for the documented two-column header.
    let mut rows: Vec<Vec<String>> = Vec::new();
    ensure!(
        source
            .lines()
            .next()
            .is_some_and(|h| h.starts_with("Key,") && h.matches(',').count() == 1),
        "无法确定翻译表的列"
    );
    for line in source.lines() {
        if let Some((key, text)) = line.split_once(',').filter(|(key, _)| {
            !key.is_empty()
                && key
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_./-".contains(&b))
        }) {
            rows.push(vec![key.into(), text.into()]);
        } else {
            let value = &mut rows.last_mut().context("缺少翻译键")?[1];
            value.push('\n');
            value.push_str(line);
        }
    }
    for row in &mut rows {
        let text = &mut row[1];
        if let Some(body) = text.strip_prefix('"') {
            *text = body.strip_suffix('"').unwrap_or(body).replace("\"\"", "\"");
        }
    }
    // Some exports contain both fields of a bare key and its Story/ twin
    // inside one quoted value. Only split two identical copies, and never
    // overwrite an existing translation or infer differences in prose.
    let keys: std::collections::BTreeSet<_> = rows.iter().map(|r| r[0].clone()).collect();
    let mut repaired: Vec<Vec<String>> = Vec::with_capacity(rows.len());
    for mut row in rows {
        if let Some(bare) = row[0].strip_prefix("Story/") {
            if let Some(prev) = repaired.last() {
                if prev[0] == bare
                    && row[1].strip_suffix('"') == Some(prev[1].as_str())
                    && !prev[1].ends_with('"')
                {
                    row[1].pop();
                }
            }
        } else if row[1].contains("Story/") {
            let twin = format!("Story/{}", row[0]);
            if !keys.contains(&twin) {
                if let Some((a, b)) = row[1].split_once(&format!("\" {twin},\"")) {
                    if !a.is_empty() && b.strip_suffix('"') == Some(a) {
                        repaired.push(vec![row[0].clone(), a.into()]);
                        repaired.push(vec![twin, a.into()]);
                        continue;
                    }
                }
            }
        }
        repaired.push(row);
    }
    Ok((repaired, true))
}
pub fn encode(rows: &[Vec<String>]) -> String {
    let mut s = String::new();
    for row in rows {
        for (i, value) in row.iter().enumerate() {
            if i != 0 {
                s.push(',');
            }
            if value.contains([',', '"', '\r', '\n']) {
                s.push('"');
                s.push_str(&value.replace('"', "\"\""));
                s.push('"');
            } else {
                s.push_str(value);
            }
        }
        s.push_str("\r\n");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    fn identical(a: &Sources, b: &Sources) {
        assert_eq!(a.files, b.files);
        for name in a.files.keys() {
            assert!(a.load(name).unwrap() == b.load(name).unwrap(), "{name}");
        }
    }
    #[test]
    fn legacy_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("demo");
        fs::create_dir_all(root.join("story")).unwrap();
        fs::write(root.join("story/a.lua"), "wait(1)").unwrap();
        let mut src = Sources::open(&root).unwrap();
        src.replace("story/a.lua".into(), b"wait(2)".to_vec());
        let out = tmp.path().join("changed.zip");
        src.save(&out).unwrap();
        assert!(src.save(&out).is_err());
        let loaded = Sources::open(&out).unwrap();
        identical(&src, &loaded);
        assert_eq!(fs::read(root.join("story/a.lua")).unwrap(), b"wait(1)");
        let package = tmp.path().join("demo.lommod");
        loaded.convert().unwrap().export(&package).unwrap();
        Project::open(&package).unwrap();
        src.replace("unknown.lua".into(), b"wait(4)".to_vec());
        assert!(src.convert().is_err());
        assert!(src.chapter("unknown.lua").is_err());
        assert!(src
            .chapter("story/a.lua")
            .unwrap()
            .stories
            .contains_key("a"));
        src.replace("../outside".into(), vec![]);
        assert!(src.save(&tmp.path().join("bad.zip")).is_err());
    }
    #[test]
    fn translation_recovery() {
        assert_eq!(
            dialogue_keys("-- GetStoryText('x')\nsay(luamanager.GetStoryText(\"D\"))"),
            ["D"]
        );
        for mut bytes in [
            vec![],
            vec![0xff, 0xfe],
            vec![0xfe, 0xff],
            vec![0xef, 0xbb, 0xbf],
        ] {
            let bom = bytes.clone();
            replace_text(&mut bytes, "繁體\n简体");
            assert!(bytes.starts_with(&bom));
            assert_eq!(text(&bytes, "a.lua").unwrap(), "繁體\n简体");
        }
        let (twins,_)=table("Key,Language\nA,\"甲\"\" Story/A,\"\"甲\"\"\"\nB,乙\nStory/B,\"乙\"\"\nC,丙\nStory/C,第三",true).unwrap();
        assert_eq!(twins[2], ["Story/A", "甲"]);
        assert_eq!(twins[4], ["Story/B", "乙"]);
        assert_eq!(twins[6], ["Story/C", "第三"]);
        let (rows, fixed) =
            table("Key,Korean\nA,\"甲」\n乙\nB,他,她\nC,\"丙\"\"丁\"", true).unwrap();
        assert!(fixed);
        assert_eq!(rows[1][1], "甲」\n乙");
        assert_eq!(rows[2][1], "他,她");
        assert_eq!(table(&encode(&rows), true).unwrap(), (rows, false));
    }
    #[test]
    #[ignore = "local mods supplied through LOM_SOURCE_CASES"]
    fn local_files() {
        for path in std::env::split_paths(&std::env::var_os("LOM_SOURCE_CASES").unwrap()) {
            let mut src = Sources::open(&path).unwrap();
            let check_chapter = |src: &Sources, key: &str| {
                let name = src.files.keys().find(|k| k.ends_with(key)).unwrap();
                let mut p = src.chapter(name).unwrap();
                let id = p.stories.keys().next().unwrap().clone();
                p.stories.get_mut(&id).unwrap()["title"] = "测试章节".into();
                let tmp = tempfile::tempdir().unwrap();
                let out = tmp.path().join("chapter.lommod");
                p.export(&out).unwrap();
                let reopened = Project::open(&out).unwrap();
                assert_eq!(reopened.stories[&id]["title"], "测试章节");
                println!(
                    "{} nodes={}",
                    key,
                    reopened.stories[&id]["nodes"].as_array().unwrap().len()
                );
            };
            if src.files.keys().any(|k| k.ends_with("lsa_test_meet.lua")) {
                check_chapter(&src, "lsa_test_meet.lua");
            }
            if let Some(name) = src
                .files
                .keys()
                .find(|k| k.ends_with("Translation zh-CN to en.txt"))
                .cloned()
            {
                let bytes = src.load(&name).unwrap();
                let text = std::str::from_utf8(&bytes).unwrap();
                let mut rows = lines(text);
                assert!(join_lines(&rows) == text);
                println!(
                    "{} files={} lines={}",
                    path.display(),
                    src.files.len(),
                    rows.len()
                );
                rows[2][1].push_str(" - test");
                src.replace(name, join_lines(&rows).into_bytes());
                let tmp = tempfile::tempdir().unwrap();
                let out = tmp.path().join("edited.zip");
                src.save(&out).unwrap();
                identical(&src, &Sources::open(&out).unwrap());
                continue;
            }
            let name = src
                .files
                .keys()
                .filter(|k| {
                    k.ends_with("StringTable.csv")
                        || k.ends_with("Strings.csv")
                        || k.ends_with("text.ja.csv")
                        || k.ends_with("Story_1.csv")
                })
                .min_by_key(|k| !k.ends_with("StringTable.csv"))
                .unwrap()
                .clone();
            let (mut rows, recovered) = table(
                std::str::from_utf8(&src.load(&name).unwrap())
                    .unwrap()
                    .trim_start_matches('\u{feff}'),
                name.ends_with("StringTable.csv"),
            )
            .unwrap();
            println!(
                "{} files={} rows={} recovered={}",
                path.display(),
                src.files.len(),
                rows.len(),
                recovered
            );
            if recovered
                && src
                    .files
                    .keys()
                    .any(|k| k.ends_with("section_01_free_07_02_504.lua"))
            {
                if let Some(out) = std::env::var_os("LOM_REPAIRED_ZIP") {
                    let mut bytes = src.load(&name).unwrap();
                    replace_text(&mut bytes, &encode(&rows));
                    src.replace(name.clone(), bytes);
                    let path = std::path::PathBuf::from(out);
                    src.save(&path).unwrap();
                    identical(&src, &Sources::open(&path).unwrap());
                }
            }
            rows[1][1].push_str("，编辑测试");
            src.replace(name.clone(), encode(&rows).into_bytes());
            let tmp = tempfile::tempdir().unwrap();
            let out = tmp.path().join("roundtrip.zip");
            src.save(&out).unwrap();
            let reopened = Sources::open(&out).unwrap();
            if reopened
                .files
                .keys()
                .any(|k| k.ends_with("section_01_free_07_02_504.lua"))
            {
                check_chapter(&reopened, "section_01_free_07_02_504.lua");
            }
            identical(&src, &reopened);
            assert!(
                table(
                    std::str::from_utf8(&reopened.load(&name).unwrap()).unwrap(),
                    false
                )
                .unwrap()
                .0 == rows
            );
        }
    }
}
