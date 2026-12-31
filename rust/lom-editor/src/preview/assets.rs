use super::{egui, opaque_bounds, Rect, Value};
use lom_core::project::{Asset, Assets};
use std::{
    borrow::Cow,
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{mpsc, Arc},
};

type AssetMap = Assets;
pub(super) type AssetSnapshot = Arc<AssetMap>;
type ImageLocation = (String, Arc<Value>);

struct Content {
    path: String,
    metadata: Arc<Value>,
}

impl Content {
    fn read(path: &str, bytes: &Asset) -> Option<Self> {
        if !path.ends_with("/content.json") {
            return None;
        }
        Some(Self {
            path: path.to_owned(),
            metadata: Arc::new(bytes.json().ok()?),
        })
    }

    fn user_image(&self, character: bool, portrait: &str) -> Option<ImageLocation> {
        let main = self.metadata["files"]["main"].as_str();
        let file = if let Some(frame) = portrait.strip_prefix("@combat:").filter(|_| character) {
            self.metadata[format!("combat_{frame}")].as_str()
                .or_else(|| self.metadata["combat_idle"].as_str())
                .or_else(|| self.metadata["portraits"]["normal"].as_str())
        } else if character {
            self.metadata["portraits"][portrait]
                .as_str()
                .or_else(|| self.metadata["portraits"]["normal"].as_str())
                .or(main)
        } else {
            main
        }?;
        let path = Path::new(&self.path).parent()?.join(file);
        Some((
            path.to_string_lossy().replace('\\', "/"),
            self.metadata.clone(),
        ))
    }

    fn portrait_file(&self, file: &str) -> ImageLocation {
        let directory = self.path.strip_suffix("content.json").unwrap();
        (format!("{directory}{file}"), self.metadata.clone())
    }
}

pub(super) struct ProjectImages {
    pub(super) snapshot: AssetSnapshot,
    content: BTreeMap<String, Content>,
    overrides: BTreeMap<String, BTreeMap<String, ImageLocation>>,
}

impl ProjectImages {
    pub(super) fn new(snapshot: AssetSnapshot) -> Self {
        let mut content = BTreeMap::new();
        let mut overrides: BTreeMap<String, BTreeMap<String, ImageLocation>> = BTreeMap::new();
        for (path, bytes) in &*snapshot {
            let Some(entry) = Content::read(path, bytes) else {
                continue;
            };
            if path.starts_with("assets/user/character/") {
                if let Some(target) = entry.metadata["extends"].as_str() {
                    let portraits = overrides.entry(target.to_owned()).or_default();
                    for (slot, file) in entry.metadata["portraits"]
                        .as_object()
                        .into_iter()
                        .flatten()
                    {
                        if let Some(file) = file.as_str() {
                            portraits
                                .entry(slot.clone())
                                .or_insert_with(|| entry.portrait_file(file));
                        }
                    }
                }
            }
            if let Some(id) = entry.metadata["id"].as_str() {
                content.entry(id.to_owned()).or_insert(entry);
            }
        }
        Self {
            snapshot,
            content,
            overrides,
        }
    }
}

pub(super) fn user_image(
    assets: &AssetMap,
    index: Option<&ProjectImages>,
    id: &str,
    character: bool,
    portrait: &str,
) -> Option<ImageLocation> {
    match index {
        Some(index) => index.content.get(id)?.user_image(character, portrait),
        None => assets
            .iter()
            .filter_map(|(path, bytes)| Content::read(path, bytes))
            .find(|entry| entry.metadata["id"] == id)?
            .user_image(character, portrait),
    }
}

pub(super) fn portrait_override(
    assets: &AssetMap,
    index: Option<&ProjectImages>,
    target: &str,
    portrait: &str,
) -> Option<ImageLocation> {
    match index {
        Some(index) => index.overrides.get(target)?.get(portrait).cloned(),
        None => assets
            .iter()
            .filter(|(path, _)| path.starts_with("assets/user/character/"))
            .filter_map(|(path, bytes)| Content::read(path, bytes))
            .filter(|entry| entry.metadata["extends"] == target)
            .find_map(|entry| {
                let file = entry.metadata["portraits"][portrait].as_str()?;
                Some(entry.portrait_file(file))
            }),
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum AssetSource<'a> {
    Project(&'a Asset),
    Library(PathBuf),
}

impl<'a> AssetSource<'a> {
    pub(super) fn bytes(self) -> anyhow::Result<Cow<'a, [u8]>> {
        match self {
            Self::Project(bytes) => bytes.read(),
            Self::Library(path) => Ok(Cow::Owned(std::fs::read(path)?)),
        }
    }
}

pub(super) struct Pixels {
    pub(super) image: Arc<egui::ColorImage>,
    pub(super) filter: Option<Box<super::filters::FilterImage>>,
    pub(super) gif: Option<crate::gif_preview::Player>,
    pub(super) opaque: Rect,
    pub(super) source_size: [usize; 2],
}

impl Pixels {
    /// Compute expensive endpoints (notably blur) on the decoding worker.
    /// The frame thread can still apply the latest blend weights on arrival.
    pub(super) fn filtered(mut self, settings: &super::filters::Settings) -> Self {
        if *settings != super::filters::Settings::default() {
            let mut filter = super::filters::FilterImage::new(Arc::unwrap_or_clone(self.image));
            filter.update(settings);
            self.image = filter.pixels();
            self.filter = Some(Box::new(filter));
        }
        self
    }
}

pub(super) fn decode(source: AssetSource<'_>, max_side: u32) -> Option<Pixels> {
    let bytes = source.bytes().ok()?;
    if lom_core::gif_image::is_gif(&bytes) {
        let (gif, first) = crate::gif_preview::Player::load(&bytes, max_side.min(800)).ok()?;
        let source_size = gif.source_size;
        let opaque = opaque_bounds(&first);
        return Some(Pixels {
            image: gif.first(),
            filter: None,
            gif: Some(gif),
            opaque,
            source_size,
        });
    }
    let image = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    let source_size = [image.width() as usize, image.height() as usize];
    let image = if image.width() > max_side || image.height() > max_side {
        image.thumbnail(max_side, max_side)
    } else {
        image
    }
    .into_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    Some(Pixels {
        image: Arc::new(egui::ColorImage::from_rgba_unmultiplied(
            size,
            image.as_raw(),
        )),
        filter: None,
        gif: None,
        opaque: opaque_bounds(&image),
        source_size,
    })
}

// Capture only the selected asset. A cloned Asset shares its checked backing
// store and keeps unrelated project media out of a decoder's lifetime.
pub(super) enum LoadSource {
    Project(Asset),
    Library(PathBuf),
}
impl From<AssetSource<'_>> for LoadSource {
    fn from(source: AssetSource<'_>) -> Self {
        match source {
            AssetSource::Project(asset) => Self::Project(asset.clone()),
            AssetSource::Library(path) => Self::Library(path),
        }
    }
}
impl LoadSource {
    pub(super) fn source(&self) -> AssetSource<'_> {
        match self {
            Self::Project(asset) => AssetSource::Project(asset),
            Self::Library(path) => AssetSource::Library(path.clone()),
        }
    }
}

pub(super) enum Load {
    Ready(Pixels),
    Pending,
    Missing(String),
}

#[derive(Default)]
pub(super) struct Loader {
    queued: BTreeMap<String, crate::workers::Task<Result<Pixels, String>>>,
    ready: BTreeMap<String, Pixels>,
    failed: BTreeMap<String, String>,
    pub(super) effects: BTreeMap<String, crate::workers::Task<anyhow::Result<Pixels>>>,
}

impl Loader {
    pub(super) fn begin_frame(&mut self) {
        self.ready.clear();
        self.queued.retain(|key, task| {
            match task.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return true,
                Ok(Ok(pixels)) => {
                    self.ready.insert(key.clone(), pixels);
                }
                failure => {
                    if self.failed.len() >= 256 {
                        self.failed.clear();
                    }
                    let message = match failure {
                        Ok(Err(message)) => message,
                        _ => crate::i18n::key("media_lab.image_invalid"),
                    };
                    self.failed.insert(key.clone(), message);
                }
            }
            false
        });
    }

    pub(super) fn load(
        &mut self,
        ctx: &egui::Context,
        key: &str,
        decode: impl FnOnce() -> Result<Pixels, String> + Send + 'static,
    ) -> Load {
        if let Some(pixels) = self.ready.remove(key) {
            return Load::Ready(pixels);
        }
        if let Some(error) = self.failed.get(key) {
            return Load::Missing(error.clone());
        }
        // Bound both the queued work and the unconsumed results. A completed
        // job requests a repaint so visible images skipped here get another turn.
        let detail_pending = key.starts_with("detail:")
            && self.queued.keys().any(|name| name.starts_with("detail:"));
        if !detail_pending && self.queued.len() < 4 && !self.queued.contains_key(key) {
            match crate::workers::Lane::Images.submit(ctx, decode) {
                Ok(Some(task)) => {
                    self.queued.insert(key.to_owned(), task);
                }
                Ok(None) => {}
                Err(error) => {
                    log::error!("preview decoder unavailable: {error}");
                    return Load::Missing(error.to_string());
                }
            }
        }
        Load::Pending
    }
}
