//! Narrow, per-operation readers for plain Unity player data. Loading full
//! dependency trees builds texture and sprite metadata that story operations
//! do not consume. The general Studio reader remains the compatibility path.
use super::*;
use std::collections::HashMap;
use unity_rs_core::{
    monobehaviour::{read_mono_behaviour_with_script_data, read_mono_script},
    serialized::SerializedFile,
    source::Region,
};

struct File {
    data: SerializedFile,
    paths: HashMap<i64, usize>,
}

impl File {
    fn open(path: &Path) -> Result<Self> {
        // Unity metadata consists of many small fields. Bound the read-ahead,
        // leaving the asset payloads file-backed even for very large libraries.
        let file = Region::from_file(path)?;
        let head = file.len().min(2 * 1024 * 1024);
        let header = Region::from_bytes(file.subregion(0, head)?.read_to_vec(head)?);
        let input = if head == file.len() {
            header
        } else {
            Region::concatenate(
                vec![header, file.subregion(head, file.len() - head)?],
                file.len(),
            )?
        };
        let data = SerializedFile::open(input)?;
        let mut paths = HashMap::with_capacity(data.objects.len());
        for (i, o) in data.objects.iter().enumerate() {
            ensure!(paths.insert(o.path_id, i).is_none(), "资源路径编号重复");
        }
        Ok(Self { data, paths })
    }
}

/// ResourceManager and MonoBehaviour pointers are relative to the root file.
/// Follow only their direct references. Never infer a chapter from a filename.
struct References<'a> {
    root: &'a Path,
    owner: &'a File,
    files: BTreeMap<i32, File>,
}
impl<'a> References<'a> {
    fn new(root: &'a Path, owner: &'a File) -> Self {
        Self {
            root,
            owner,
            files: BTreeMap::new(),
        }
    }
    fn get(&mut self, file_id: i32, path_id: i64) -> Result<(&SerializedFile, usize)> {
        ensure!(file_id >= 0 && path_id != 0, "资源引用为空");
        let file = if file_id == 0 {
            self.owner
        } else {
            use std::collections::btree_map::Entry;
            match self.files.entry(file_id) {
                Entry::Occupied(e) => e.into_mut(),
                Entry::Vacant(e) => {
                    let path = &self
                        .owner
                        .data
                        .externals
                        .get(file_id as usize - 1)
                        .context("资源引用不存在")?
                        .path;
                    ensure!(
                        !path.is_empty()
                            && path == unity::basename(path)
                            && path != "."
                            && path != ".."
                            && !path.contains(':'),
                        "非本地资源引用"
                    );
                    e.insert(File::open(&self.root.join(path))?)
                }
            }
        };
        Ok((
            &file.data,
            *file.paths.get(&path_id).context("资源引用不存在")?,
        ))
    }
}

/// With a filter, leave the values of unrequested chapters empty. Name
/// lookups keep the same asset name and duplicate ordering as a full read.
pub(super) fn sources(
    game: &Path,
    include: Option<&dyn Fn(&str) -> bool>,
) -> Result<BTreeMap<String, String>> {
    let root = game.join("Mortal_Data");
    let owner = File::open(&root.join("globalgamemanagers"))?;
    let manager = owner
        .data
        .objects
        .iter()
        .position(|o| o.class_id == 147)
        .context("没有找到游戏资源目录")?;
    let table = owner
        .data
        .read_resource_manager_metadata(manager, Default::default())?;
    let mut refs = References::new(&root, &owner);
    let mut sources = BTreeMap::new();
    for e in table.container.iter().filter(|v| v.key.starts_with(PREFIX)) {
        let (file, i) = refs.get(e.asset.file_id, e.asset.path_id)?;
        if let Some(include) = include {
            ensure!(file.objects[i].class_id == 49, "原版章节资源不是 Lua 文本");
            let name =
                unity_rs_core::object_name::read_object_name_metadata(file, i, Default::default())?
                    .and_then(|details| details.name)
                    .context("原版章节资源没有名称")?;
            if !include(&name) {
                sources.insert(name, String::new());
                continue;
            }
        }
        let asset = file.read_text_asset(i, 16 * 1024 * 1024)?;
        let mut text = String::from_utf8(asset.script)?;
        let start = text.len() - text.trim_start_matches('\u{feff}').len();
        if start > 0 {
            text.drain(..start);
        }
        sources.insert(asset.name, text);
    }
    ensure!(!sources.is_empty(), "没有找到原版章节");
    Ok(sources)
}

pub(super) fn translations(
    game: &Path,
    accept: &impl Fn(&str) -> bool,
) -> Result<BTreeMap<String, String>> {
    let root = game.join("Mortal_Data");
    let owner = File::open(&root.join("level0"))?;
    let mut refs = References::new(&root, &owner);
    let mut classes = BTreeMap::new();
    let mut result = BTreeMap::new();
    for (i, _) in owner
        .data
        .objects
        .iter()
        .enumerate()
        .filter(|(_, o)| o.class_id == 114)
    {
        let (behaviour, payload) =
            read_mono_behaviour_with_script_data(&owner.data, i, Default::default())?;
        let ptr = behaviour.script;
        if ptr.file_id > 0
            && owner
                .data
                .externals
                .get(ptr.file_id as usize - 1)
                .is_some_and(|e| e.path == "Library/unity default resources")
        {
            continue;
        }
        let key = (ptr.file_id, ptr.path_id);
        let lean = if let Some(&matched) = classes.get(&key) {
            matched
        } else {
            let (file, j) = refs.get(ptr.file_id, ptr.path_id)?;
            let script = read_mono_script(file, j, Default::default())?;
            let matched =
                script.namespace == "Lean.Localization" && script.class_name == "LeanLanguageCSV";
            classes.insert(key, matched);
            matched
        };
        if lean {
            let bytes = payload.read_to_vec(256 * 1024 * 1024)?;
            read_table(Reader::new(&bytes), accept, &mut result)?;
        }
    }
    ensure!(!result.is_empty(), "没有读到原版章节的简体文字");
    Ok(result)
}

#[test]
#[ignore = "local installed player, compare all story data against the general reader"]
fn matches_studio_for_all_chapters_and_translations() {
    let root = PathBuf::from(std::env::var_os("LOM_GAME_DIR").unwrap());
    let start = std::time::Instant::now();
    let fast = sources(&root, None).unwrap();
    let t1 = start.elapsed();
    let old = Stories::open(&root, true).unwrap().sources;
    let t2 = start.elapsed();
    assert_eq!(fast.len(), old.len());
    assert!(fast.iter().all(|(k, v)| old.get(k) == Some(v)));
    println!(
        "verified chapters={} direct={t1:?} studio={:?}",
        fast.len(),
        t2 - t1
    );
    let target = fast
        .keys()
        .nth(fast.len() / 2)
        .unwrap()
        .to_ascii_lowercase();
    let single = sources(&root, Some(&|id: &str| id.eq_ignore_ascii_case(&target))).unwrap();
    assert!(single.keys().eq(old.keys()));
    for (id, src) in &single {
        if id.eq_ignore_ascii_case(&target) {
            assert_eq!(src, &old[id]);
        } else {
            assert!(src.is_empty());
        }
    }
    assert!(chapter_source(&root, "___MISSING_CHAPTER___")
        .unwrap()
        .is_none());
    drop((single, fast, old));
    let start = std::time::Instant::now();
    let fast = translations(&root, &|_| true).unwrap();
    let t1 = start.elapsed();
    let old = studio_translations(&root, &|_| true).unwrap();
    let t2 = start.elapsed();
    assert_eq!(fast.len(), old.len());
    assert!(fast.iter().all(|(k, v)| old.get(k) == Some(v)));
    println!(
        "verified strings={} direct={t1:?} studio={:?}",
        fast.len(),
        t2 - t1
    );
}
