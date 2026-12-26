//! Owned bytes for edits and imported packages, and checked file references
//! for editable directories. A project clone never copies a media file.
use crate::package;
use anyhow::{ensure, Context, Result};
use std::{
    borrow::Cow,
    collections::BTreeMap,
    fs::{self, File, Metadata},
    io::{self, BufRead, Read, Write},
    ops::Deref,
    path::{Path, PathBuf},
    sync::{atomic::{AtomicU64, Ordering}, Arc, Mutex, OnceLock},
    time::SystemTime,
};
use tempfile::{NamedTempFile, TempPath};

const INLINE_STAGED_BYTES: usize = 1024 * 1024;

#[derive(Clone, Debug)]
pub struct Asset {
    identity: u64,
    data: Arc<Backing>,
    metadata: Arc<OnceLock<serde_json::Value>>,
}

#[derive(Debug)]
enum Backing {
    Bytes(Vec<u8>),
    Staged { path: TempPath, size: u64 },
    Local(LocalFile),
}

/// Keep the backing alive for as long as a decoder needs it. The file handle
/// must close before the last temporary path can be removed on Windows.
struct AssetReader {
    file: Option<File>,
    owner: Asset,
    position: u64,
}

impl AssetReader {
    fn memory<T>(
        &mut self,
        read: impl FnOnce(&mut io::Cursor<&[u8]>) -> io::Result<T>,
    ) -> io::Result<T> {
        let Backing::Bytes(data) = self.owner.data.as_ref() else {
            return Err(io::Error::other("missing asset reader"));
        };
        let mut cursor = io::Cursor::new(data.as_slice());
        cursor.set_position(self.position);
        let result = read(&mut cursor);
        self.position = cursor.position();
        result
    }
}

impl io::Read for AssetReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match &mut self.file {
            Some(file) => file.read(buf),
            None => self.memory(|cursor| cursor.read(buf)),
        }
    }
}

impl io::Seek for AssetReader {
    fn seek(&mut self, pos: io::SeekFrom) -> io::Result<u64> {
        match &mut self.file {
            Some(file) => file.seek(pos),
            None => self.memory(|cursor| cursor.seek(pos)),
        }
    }
}

#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct FileStamp {
    size: u64,
    modified: SystemTime,
    created: Option<SystemTime>,
}

impl FileStamp {
    pub(super) fn read(metadata: &Metadata) -> io::Result<Self> {
        Ok(Self {
            size: metadata.len(),
            modified: metadata.modified()?,
            created: metadata.created().ok(),
        })
    }
}

#[derive(Debug)]
struct LocalFile {
    root: PathBuf,
    path: PathBuf,
    stamp: FileStamp,
    // Keep a version used by undo or an in-flight snapshot before replacing or
    // deleting the source. Opening a project does not copy this file.
    old_version: Mutex<Option<Arc<NamedTempFile>>>,
}

impl LocalFile {
    fn check(&self, metadata: &Metadata) -> Result<()> {
        ensure!(
            metadata.is_file() && FileStamp::read(metadata)? == self.stamp,
            "本地作品素材已在编辑器外修改：{}。请重新打开作品后重试。",
            self.path.display()
        );
        Ok(())
    }

    fn open_original(&self) -> Result<File> {
        let path = package::resolve_confined_file(&self.root, &self.path)?;
        ensure!(path == self.path, "素材路径已改变：{}", self.path.display());
        let file = File::open(path)
            .with_context(|| format!("无法打开本地作品素材：{}", self.path.display()))?;
        self.check(&file.metadata()?)?;
        Ok(file)
    }

    fn copy_original(&self, output: &mut impl Write) -> Result<()> {
        let mut input = self.open_original()?;
        copy_exact(&mut input, self.stamp.size, output)?;
        self.check(&input.metadata()?)?;
        Ok(())
    }
}

fn copy_exact(input: &mut impl Read, expected: u64, output: &mut impl Write) -> Result<()> {
    ensure!(
        io::copy(&mut input.take(expected), output)? == expected,
        "素材在读取期间发生变化。请等文件写入完成后重试。"
    );
    ensure!(
        input.read(&mut [0; 1])? == 0,
        "素材在读取期间发生变化。请等文件写入完成后重试。"
    );
    Ok(())
}

impl Asset {
    fn new(data: Backing) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self { identity: NEXT.fetch_add(1, Ordering::Relaxed), data: Arc::new(data), metadata: Arc::new(OnceLock::new()) }
    }

    pub fn revision(&self) -> u64 { self.identity }

    pub fn from_file(name: &str, path: &Path) -> Result<Self> {
        let path = path.canonicalize()
            .with_context(|| format!("无法打开素材：{}", path.display()))?;
        let root = path.parent().context("素材缺少父目录")?.to_owned();
        Self::local(&root, path, name)
    }

    pub(super) fn local(root: &Path, path: PathBuf, name: &str) -> Result<Self> {
        let metadata = fs::metadata(&path)?;
        ensure!(metadata.is_file(), "项目素材不是普通文件：{name}");
        Ok(Self::new(Backing::Local(LocalFile {
            root: root.to_owned(),
            path,
            stamp: FileStamp::read(&metadata)?,
            old_version: Mutex::new(None),
        })))
    }

    pub fn stage(name: &str, bytes: Vec<u8>) -> Result<Self> {
        if bytes.len() <= INLINE_STAGED_BYTES {
            return Ok(bytes.into());
        }
        let mut file = NamedTempFile::new().with_context(|| format!("无法创建素材临时文件：{name}"))?;
        file.write_all(&bytes)?;
        Ok(Self::new(Backing::Staged { path: file.into_temp_path(), size: bytes.len() as u64 }))
    }

    /// Takes ownership of a completed, flushed temporary file without
    /// materializing it in memory. A clone shares its lifetime with history.
    pub fn stage_file(file: NamedTempFile) -> Result<Self> {
        let size = file.as_file().metadata()?.len();
        Ok(Self::new(Backing::Staged {
            path: file.into_temp_path(),
            size,
        }))
    }

    /// Open an independent cursor without cloning the media bytes. Like
    /// `read`, this uses the preserved version after an editor save. Long
    ///-running consumers should validate the source again before committing.
    pub fn seekable_reader(&self) -> Result<impl Read + io::Seek + Send + Sync + 'static> {
        let file = match self.data.as_ref() {
            Backing::Bytes(_) => None,
            Backing::Staged { path, size } => {
                let handle = File::open(path)?;
                ensure!(handle.metadata()?.len() == *size, "素材临时文件已改变");
                Some(handle)
            }
            Backing::Local(file) => {
                let previous = file
                    .old_version
                    .lock()
                    .map_err(|_| io::Error::other("素材版本不可用"))?;
                Some(match previous.as_ref() {
                    Some(copy) => copy.reopen()?,
                    None => file.open_original()?,
                })
            }
        };
        Ok(AssetReader {
            file,
            owner: self.clone(),
            position: 0,
        })
    }

    /// Detach a file brought in from another project while keeping the copy on disk.
    pub fn detached(&self) -> Result<Self> {
        if !matches!(self.data.as_ref(), Backing::Local(_)) {
            return Ok(self.clone());
        }
        let mut file = NamedTempFile::new().context("无法创建导入素材临时文件")?;
        self.copy_to(&mut file)?;
        Ok(Self {
            identity: self.identity,
            data: Arc::new(Backing::Staged { path: file.into_temp_path(), size: self.len() }),
            metadata: self.metadata.clone(),
        })
    }

    pub fn len(&self) -> u64 {
        match self.data.as_ref() {
            Backing::Bytes(bytes) => bytes.len() as u64,
            Backing::Staged { size, .. } => *size,
            Backing::Local(file) => file.stamp.size,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn resident(&self) -> Option<(*const (), usize)> {
        match self.data.as_ref() {
            Backing::Bytes(bytes) => Some((Arc::as_ptr(&self.data).cast(), bytes.len())),
            _ => None,
        }
    }

    pub fn read(&self) -> Result<Cow<'_, [u8]>> {
        if let Backing::Bytes(bytes) = self.data.as_ref() {
            return Ok(Cow::Borrowed(bytes));
        }
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(self.len() as usize)
            .context("无法为素材分配内存。请关闭其他作品或缩小素材后重试。")?;
        self.copy_to(&mut bytes)?;
        Ok(Cow::Owned(bytes))
    }

    pub fn json(&self) -> Result<serde_json::Value> {
        if let Some(value) = self.metadata.get() {
            return Ok(value.clone());
        }
        let bytes = self.read()?;
        let value: serde_json::Value =
            serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))?;
        if self.len() <= 8 * 1024 {
            let _ = self.metadata.set(value.clone());
        }
        Ok(value)
    }

    pub fn copy_to(&self, output: &mut impl Write) -> Result<()> {
        match self.data.as_ref() {
            Backing::Bytes(bytes) => Ok(output.write_all(bytes)?),
            Backing::Staged { path, size } => copy_exact(&mut File::open(path)?, *size, output),
            Backing::Local(file) => {
                let previous = file.old_version.lock().unwrap().clone();
                if let Some(previous) = previous {
                    return copy_exact(&mut previous.reopen()?, file.stamp.size, output);
                }
                file.copy_original(output)
            }
        }
    }

    pub fn same_bytes(&self, other: &Self) -> Result<bool> {
        Ok(self == other || (self.len() == other.len() && self.read()? == other.read()?))
    }

    pub(super) fn rebound(&self, root: &Path, path: PathBuf, name: &str) -> Result<Self> {
        let mut new = Self::local(root, path, name)?;
        new.identity = self.identity;
        new.metadata = self.metadata.clone();
        Ok(new)
    }

    pub fn matches_disk(&self, path: &Path) -> Result<bool> {
        if let Backing::Local(file) = self.data.as_ref() {
            let same_path = path.canonicalize()? == file.path;
            if same_path && file.old_version.lock().unwrap().is_none() {
                file.open_original()?;
                return Ok(true);
            }
        }
        let file = File::open(path)?;
        if file.metadata()?.len() != self.len() {
            return Ok(false);
        }
        let mut reader = io::BufReader::new(file);
        let bytes = self.read()?;
        let size = bytes.len();
        // Compare incrementally, without allocating a second file-sized buffer.
        let mut offset = 0;
        while offset < size {
            let found = reader.fill_buf()?;
            if found.is_empty() || !bytes[offset..].starts_with(found) {
                return Ok(false);
            }
            let amount = found.len();
            reader.consume(amount);
            offset += amount;
        }
        Ok(reader.fill_buf()?.is_empty())
    }

    pub(super) fn same_disk_version(&self, stored: &Self) -> bool {
        match (self.data.as_ref(), stored.data.as_ref()) {
            (Backing::Local(original), Backing::Local(current)) => {
                original.path == current.path && original.stamp == current.stamp
            }
            _ => false,
        }
    }

    pub(super) fn stamp(&self) -> Option<&FileStamp> {
        match self.data.as_ref() {
            Backing::Local(file) => Some(&file.stamp),
            _ => None,
        }
    }

    pub fn validate_source(&self) -> Result<()> {
        if let Backing::Local(file) = self.data.as_ref() {
            if file
                .old_version
                .lock()
                .map_err(|_| io::Error::other("素材版本不可用"))?
                .is_none()
            {
                file.open_original()?;
            }
        }
        Ok(())
    }

    pub fn preserve_before_removing(&self, path: &Path) -> Result<()> {
        if let Backing::Local(file) = self.data.as_ref() {
            if path.canonicalize()? != file.path {
                return Ok(());
            }
            let mut previous = file.old_version.lock().unwrap();
            if previous.is_none() {
                let mut copy = NamedTempFile::new().context("无法暂存素材的上一版本")?;
                file.copy_original(&mut copy)?;
                *previous = Some(Arc::new(copy));
            }
        }
        Ok(())
    }
}

impl From<Vec<u8>> for Asset {
    fn from(bytes: Vec<u8>) -> Self {
        Self::new(Backing::Bytes(bytes))
    }
}

impl PartialEq for Asset {
    fn eq(&self, other: &Self) -> bool {
        self.identity == other.identity
            || match (self.data.as_ref(), other.data.as_ref()) {
                (Backing::Bytes(a), Backing::Bytes(b)) => a == b,
                (Backing::Local(a), Backing::Local(b)) => a.path == b.path && a.stamp == b.stamp,
                _ => false,
            }
    }
}

type Map = BTreeMap<String, Asset>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Assets(Arc<Map>);

impl Assets {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn read(&self, name: &str) -> Result<Option<Cow<'_, [u8]>>> {
        self.get(name).map(Asset::read).transpose()
    }

    pub fn insert(&mut self, name: String, asset: impl Into<Asset>) -> Option<Asset> {
        Arc::make_mut(&mut self.0).insert(name, asset.into())
    }

    pub fn remove(&mut self, name: &str) -> Option<Asset> {
        Arc::make_mut(&mut self.0).remove(name)
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&String, &Asset) -> bool) {
        Arc::make_mut(&mut self.0).retain(|name, asset| keep(name, asset));
    }

    pub fn same_index(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn detached(&self) -> Result<Self> {
        self.iter().map(|(key, asset)| Ok((key.clone(), asset.detached()?))).collect()
    }

    pub fn same_contents(&self, other: &Self) -> Result<bool> {
        if !self.keys().eq(other.keys()) {
            return Ok(false);
        }
        for (left, right) in self.values().zip(other.values()) {
            if !left.same_bytes(right)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

impl Deref for Assets {
    type Target = Map;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<'a> IntoIterator for &'a Assets {
    type Item = (&'a String, &'a Asset);
    type IntoIter = std::collections::btree_map::Iter<'a, String, Asset>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl IntoIterator for Assets {
    type Item = (String, Asset);
    type IntoIter = std::collections::btree_map::IntoIter<String, Asset>;
    fn into_iter(self) -> Self::IntoIter {
        Arc::try_unwrap(self.0).unwrap_or_else(|map| (*map).clone()).into_iter()
    }
}

impl<T: Into<Asset>> Extend<(String, T)> for Assets {
    fn extend<I: IntoIterator<Item = (String, T)>>(&mut self, iter: I) {
        Arc::make_mut(&mut self.0).extend(iter.into_iter().map(|(name, asset)| (name, asset.into())));
    }
}

impl<T: Into<Asset>> FromIterator<(String, T)> for Assets {
    fn from_iter<I: IntoIterator<Item = (String, T)>>(iter: I) -> Self {
        Self(Arc::new(iter.into_iter().map(|(name, asset)| (name, asset.into())).collect()))
    }
}

#[cfg(test)]
mod stream_tests {
    use super::*;
    use std::io::{Seek, SeekFrom};

    #[test]
    fn staged_reader_keeps_the_file_until_the_last_handle_is_closed() {
        let dir = tempfile::tempdir().unwrap();
        let mut file = NamedTempFile::new_in(dir.path()).unwrap();
        file.write_all(b"abcdef").unwrap();
        let path = file.path().to_owned();
        let asset = Asset::stage_file(file).unwrap();
        assert_eq!(asset.len(), 6);
        assert!(asset.resident().is_none());
        let mut reader = asset.seekable_reader().unwrap();
        let copy = asset.clone();
        drop(asset);
        assert_eq!(copy.read().unwrap().as_ref(), b"abcdef");
        drop(copy);
        assert!(path.is_file());
        reader.seek(SeekFrom::End(-3)).unwrap();
        let mut tail = String::new();
        reader.read_to_string(&mut tail).unwrap();
        assert_eq!(tail, "def");
        drop(reader);
        assert!(!path.exists());
    }

    #[test]
    fn cursors_are_independent_and_local_history_is_distinct_from_external_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.dat");
        fs::write(&path, b"abcd").unwrap();
        let saved = Asset::from_file("saved", &path).unwrap();
        let current = Asset::from_file("other", &path).unwrap();
        saved.preserve_before_removing(&path).unwrap();
        fs::write(&path, b"new contents").unwrap();
        assert!(current.seekable_reader().is_err());
        for a in [Asset::from(b"abcd".to_vec()), saved] {
            let mut first = a.seekable_reader().unwrap();
            let mut second = a.seekable_reader().unwrap();
            first.seek(SeekFrom::Start(2)).unwrap();
            assert_eq!(second.stream_position().unwrap(), 0);
            let mut bytes = [0; 2];
            first.read_exact(&mut bytes).unwrap();
            assert_eq!(&bytes, b"cd");
            second.read_exact(&mut bytes).unwrap();
            assert_eq!(&bytes, b"ab");
            assert!(second.seek(SeekFrom::Current(-3)).is_err());
        }
    }
}
