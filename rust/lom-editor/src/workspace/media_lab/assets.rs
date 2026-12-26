//! Single source of truth for content files. File paths are never asset IDs.
//! Only the documented file slots are rewritten when an extension changes.
use super::*;
use lom_core::{content, package::canonical_archive_name};
use sha2::{Digest, Sha256};
use std::io::{Cursor, Read, Write};

use lom_core::content::PLACEHOLDER_PREFIX as MARKER;
pub(super) const MAX_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone)]
pub(super) struct Media {
    pub key: String,
    pub path: String,
    pub file: String,
    pub id: String,
    pub name: String,
    pub kind: String,
    pub actor: String,
    pub primary: bool,
    pub roles: Vec<String>,
}
impl Media {
    pub fn audio(&self) -> bool {
        self.kind == "audio"
    }
    pub fn voice(&self) -> bool {
        self.audio() && !self.actor.is_empty()
    }
    pub fn label(&self) -> String {
        if self.roles.is_empty() {
            format!("{} · {}", self.name, self.file)
        } else {
            format!("{} · {} · {}", self.name, self.roles.join(" / "), self.file)
        }
    }
    pub fn placeholder(&self) -> bool {
        content::is_placeholder_filename(&self.file)
    }
    pub fn reference(&self) -> String {
        format!("user:{}", self.id)
    }
}

#[derive(Default)]
pub(super) struct Index {
    snapshot: Assets,
    pub files: Vec<Media>,
    pub issues: Vec<String>,
}

impl Index {
    pub(super) fn current(&self, assets: &Assets) -> bool {
        self.snapshot.same_index(assets)
    }
    pub fn sync(&mut self, assets: &Assets) {
        if self.snapshot.same_index(assets) {
            return;
        }
        self.snapshot = assets.clone();
        self.files.clear();
        self.issues.clear();
        for (key, a) in assets.iter().filter(|(k, _)| k.ends_with("/content.json")) {
            let mark = self.files.len();
            let result = (|| -> Result<()> {
                ensure!(a.len() <= MAX_BYTES, "{}", key_ref("media_lab.size_limit"));
                let doc = a.json()?;
                let dir = key.strip_suffix("/content.json").context("content.json")?;
                let kind = field(&doc, "type");
                let id = field(&doc, "id");
                ensure!(
                    dir == content::package_content_dir(kind, id)?,
                    "{}",
                    key_ref("media_lab.id_mismatch")
                );
                let names = content::listed_content_files(&doc);
                let mut roles = std::collections::HashMap::<&str, Vec<String>>::new();
                for (role, entry) in doc["portraits"].as_object().into_iter().flatten() {
                    if let Some(file) = entry.as_str() {
                        roles.entry(file).or_default().push(role.clone());
                    }
                }
                self.files.reserve(names.len());
                for file in names {
                    let path = format!("{dir}/{file}");
                    canonical_archive_name(&path)?;
                    ensure!(
                        !file.contains(['/', '\\']) && assets.contains_key(&path),
                        "{} · {file}",
                        key_ref("media_lab.file_missing")
                    );
                    let roles = roles.remove(file.as_str()).unwrap_or_default();
                    self.files.push(Media {
                        key: key.clone(),
                        path,
                        primary: doc["files"]["main"] == file,
                        file,
                        id: id.to_owned(),
                        name: field(&doc, "name").into(),
                        kind: kind.into(),
                        actor: field(&doc, "character").into(),
                        roles,
                    });
                }
                Ok(())
            })();
            if let Err(e) = result {
                self.files.truncate(mark);
                self.issues.push(format!("{key} · {e}"));
            }
        }
    }
}

pub(super) use lom_core::content::placeholder_sources as placeholders;

pub(super) fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}
pub(super) fn link(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    meta.file_type().is_symlink()
}
fn source_file(path: &Path) -> Result<(std::fs::File, std::fs::Metadata)> {
    let m = std::fs::symlink_metadata(path)?;
    ensure!(
        m.is_file() && !link(&m),
        "{} · {}",
        key_ref("media_lab.regular_file"),
        path.display()
    );
    ensure!(
        (1..=MAX_BYTES).contains(&m.len()),
        "{} · {}",
        key_ref("media_lab.size_limit"),
        path.display()
    );
    Ok((std::fs::File::open(path)?, m))
}
fn unchanged(path: &Path, file: &std::fs::File, m: &std::fs::Metadata) -> Result<()> {
    let disk = std::fs::symlink_metadata(path)?;
    let current = file.metadata()?;
    ensure!(
        disk.is_file()
            && !link(&disk)
            && disk.len() == m.len()
            && current.len() == m.len()
            && m.modified()? == current.modified()?
            && m.modified()? == disk.modified()?
            && m.created().ok() == disk.created().ok(),
        "{} · {}",
        key_ref("media_lab.being_written"),
        path.display()
    );
    Ok(())
}

pub(super) fn stage_source(path: &Path, flag: &AtomicBool) -> Result<Asset> {
    running(flag)?;
    let (mut file, m) = source_file(path)?;
    let mut staged = tempfile::NamedTempFile::new()?;
    let mut buffer = vec![0u8; 64 * 1024];
    let mut left = m.len() as usize;
    while left > 0 {
        running(flag)?;
        let amount = left.min(buffer.len());
        file.read_exact(&mut buffer[..amount])?;
        staged.write_all(&buffer[..amount])?;
        left -= amount;
    }
    staged.flush()?;
    unchanged(path, &file, &m)?;
    running(flag)?;
    Asset::stage_file(staged)
}

/// Compare two nonresident sources one chunk at a time. The caller checks
/// directory ownership and symlinks before invoking this routine.
pub(super) fn same_external(asset: &Asset, path: &Path, flag: &AtomicBool) -> Result<bool> {
    running(flag)?;
    if asset.resident().is_some() && asset.len() <= 1024 * 1024 {
        return asset.matches_disk(path);
    }
    let mut original = asset.seekable_reader()?;
    let mut source = std::fs::File::open(path)?;
    if source.metadata()?.len() != asset.len() {
        return Ok(false);
    }
    let size = (asset.len() as usize).min(64 * 1024);
    let mut left = vec![0u8; size];
    let mut right = vec![0u8; size];
    let mut remaining = asset.len();
    while remaining != 0 {
        running(flag)?;
        let n = (remaining as usize).min(size);
        original.read_exact(&mut left[..n])?;
        source.read_exact(&mut right[..n])?;
        if left[..n] != right[..n] {
            return Ok(false);
        }
        remaining -= n as u64;
    }
    asset.validate_source()?;
    Ok(source.read(&mut [0u8; 1])? == 0)
}

pub(super) fn bytes(path: &Path) -> Result<Vec<u8>> {
    let (mut file, m) = source_file(path)?;
    let mut data = Vec::new();
    data.try_reserve_exact(m.len() as usize + 1)
        .context(key_ref("media_lab.memory_limit"))?;
    (&mut file).take(m.len() + 1).read_to_end(&mut data)?;
    unchanged(path, &file, &m)?;
    ensure!(
        data.len() as u64 == m.len(),
        "{} · {}",
        key_ref("media_lab.being_written"),
        path.display()
    );
    Ok(data)
}
pub(super) fn image(data: &[u8], ext: &str) -> Result<image::DynamicImage> {
    use image::ImageDecoder;
    ensure!(
        (1..=MAX_BYTES).contains(&(data.len() as u64)),
        "{}",
        key_ref("media_lab.size_limit")
    );
    let format =
        image::ImageFormat::from_extension(ext).context(key_ref("media_lab.image_invalid"))?;
    ensure!(
        content::IMAGE_EXTENSIONS.contains(&ext) && image::guess_format(data)? == format,
        "{}",
        key_ref("media_lab.image_mismatch")
    );
    let mut reader = image::ImageReader::with_format(Cursor::new(data), format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_BYTES);
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder()?;
    let (w, h) = decoder.dimensions();
    ensure!(
        w > 0 && h > 0 && u64::from(w) * u64::from(h) <= MAX_BYTES / 4,
        "{} · {w} × {h}",
        key_ref("media_lab.image_limit")
    );
    limits.reserve(decoder.total_bytes())?;
    if ext == "gif" {
        drop(decoder);
        return Ok(image::DynamicImage::ImageRgba8(
            lom_core::gif_image::first_frame(data)?.into_buffer(),
        ));
    }
    decoder.set_limits(limits)?;
    Ok(image::DynamicImage::from_decoder(decoder)?)
}

fn rekey(meta: &mut Value, from: &str, to: &str) -> Result<()> {
    let rename = |value: &mut Value| {
        if value == from {
            *value = json!(to);
        }
    };
    for key in [
        "/files/main",
        "/intro/image",
        "/avatar",
        "/social_thumbnail",
        "/combat_idle",
        "/combat_attack",
        "/combat_hurt",
        "/combat_defence",
    ] {
        if let Some(v) = meta.pointer_mut(key) {
            rename(v);
        }
    }
    for (_, v) in meta
        .get_mut("portraits")
        .and_then(Value::as_object_mut)
        .into_iter()
        .flatten()
    {
        rename(v);
    }
    for v in meta
        .pointer_mut("/animation/frames")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        rename(v);
    }
    let checked = content::normalize_content_metadata(meta)?;
    let files = content::listed_content_files(&checked);
    ensure!(
        !files.iter().any(|v| v == from) && files.iter().any(|v| v == to),
        "{}",
        key_ref("media_lab.file_changed")
    );
    Ok(())
}

pub(super) fn replace(
    assets: &mut Assets,
    row: &Media,
    data: Asset,
    source: &Path,
) -> Result<String> {
    let mut meta = assets
        .get(&row.key)
        .with_context(|| row.key.clone())?
        .json()?;
    let dir = row
        .key
        .strip_suffix("/content.json")
        .context("content.json")?;
    let ext = extension(source);
    ensure!(
        assets.contains_key(&row.path)
            && row.path == format!("{dir}/{}", row.file)
            && content::listed_content_files(&meta).contains(&row.file),
        "{}",
        key_ref("media_lab.file_changed")
    );
    ensure!(
        if row.audio() {
            ["wav", "ogg"].contains(&ext.as_str())
        } else {
            content::IMAGE_EXTENSIONS.contains(&ext.as_str())
        },
        "{}",
        key_ref("media_lab.wrong_type")
    );
    if row.kind == "skill" {
        ensure!(ext == "png", "{}", key_ref("media_lab.skill_png"));
    }
    let path = if row.placeholder() || extension(Path::new(&row.file)) != ext {
        let wanted = source.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let stem = if row.placeholder() {
            "replacement"
        } else {
            Path::new(&row.file)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("replacement")
        };
        let unique = (0..=assets.len() + 1)
            .map(|n| {
                if n == 0
                    && !wanted.is_empty()
                    && !wanted.starts_with(MARKER)
                    && !wanted.contains("..")
                {
                    wanted.to_owned()
                } else {
                    format!("{stem}_{n}.{ext}")
                }
            })
            .find(|f| {
                let path = format!("{dir}/{f}");
                canonical_archive_name(&path).is_ok()
                    && !assets.keys().any(|p| p.eq_ignore_ascii_case(&path))
            })
            .context(key_ref("media_lab.cannot_name"))?;
        rekey(&mut meta, &row.file, &unique)?;
        let bytes = lom_core::stable_json(&meta)?;
        assets.insert(row.key.clone(), bytes);
        assets.remove(&row.path);
        format!("{dir}/{unique}")
    } else {
        row.path.clone()
    };
    assets.insert(path.clone(), data);
    Ok(path)
}

pub(super) fn insert(
    assets: &mut Assets,
    meta: Value,
    files: BTreeMap<String, Asset>,
) -> Result<String> {
    let mut taken = identifiers(assets);
    insert_reserved(assets, meta, files, &mut taken)
}

pub(super) fn identifiers(assets: &Assets) -> BTreeSet<String> {
    assets
        .keys()
        .filter_map(|key| key.strip_prefix("assets/user/")?.split('/').nth(1))
        .map(str::to_owned)
        .collect()
}

pub(super) fn insert_reserved(
    assets: &mut Assets,
    meta: Value,
    files: BTreeMap<String, Asset>,
    taken: &mut BTreeSet<String>,
) -> Result<String> {
    let content = content::normalize_content_metadata(&meta)?;
    let id = field(&content, "id");
    let dir = content::package_content_dir(field(&content, "type"), id)?;
    ensure!(
        taken.insert(id.to_owned()),
        "{} · {id}",
        key_ref("media_lab.id_exists")
    );
    for file in content::listed_content_files(&content) {
        ensure!(
            files.contains_key(&file),
            "{} · {file}",
            key_ref("media_lab.file_missing")
        );
    }
    let key = format!("{dir}/content.json");
    let data = lom_core::stable_json(&content::content_metadata_payload(&content))?;
    let mut lower = BTreeSet::new();
    for file in files.keys() {
        canonical_archive_name(&format!("{dir}/{file}"))?;
        ensure!(
            !file.contains(['/', '\\']) && lower.insert(file.to_lowercase()),
            "{} · {file}",
            key_ref("media_lab.invalid_name")
        );
    }
    for (file, data) in files {
        assets.insert(format!("{dir}/{file}"), data);
    }
    assets.insert(key.clone(), data);
    Ok(key)
}
/// Scan existing identifiers once per batch, even for many outfits.
pub(super) fn id_generator(app: &App, kind: &str) -> impl FnMut() -> String {
    let name: String = field(&app.project.manifest, "id")
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(32)
        .collect();
    let prefix = if name.starts_with(|c: char| c.is_ascii_lowercase()) {
        name.as_str()
    } else {
        "project"
    };
    let prefix = format!("{prefix}.{kind}");
    let used = identifiers(&app.project.assets);
    let mut serial = 0usize;
    move || loop {
        serial += 1;
        let id = format!("{prefix}{serial}");
        if !used.contains(&id) {
            return id;
        }
    }
}

#[derive(Default)]
pub(super) struct Placeholder {
    kind: usize,
    name: String,
    actor: String,
    length: u32,
    pub replace: Option<String>,
    sample: Option<(bool, egui::TextureHandle)>,
}

fn size(person: bool) -> (u32, u32) {
    if person {
        (336, 660)
    } else {
        (960, 540)
    }
}
fn pixel(person: bool, x: u32, y: u32) -> image::Rgba<u8> {
    let (w, h) = size(person);
    let nx = x as f32 / w as f32;
    let ny = y as f32 / h as f32;
    if person {
        let head = ((nx - 0.5) / 0.225).powi(2) + ((ny - 0.175) / 0.135).powi(2) < 1.;
        let cloak = ny >= 0.28 && (nx - 0.5).abs() < (ny * 0.35 + 0.1);
        return image::Rgba(if head {
            [232, 202, 142, 238]
        } else if cloak {
            if (x + y) % 41 < 4 {
                [95, 166, 164, 245]
            } else {
                [46, 104, 112, 245]
            }
        } else {
            [0, 0, 0, 0]
        });
    }
    let border = x % 80 < 2 || y % 60 < 2;
    image::Rgba(if (ny - nx).abs() < 0.005 || (ny + nx - 1.).abs() < 0.005 {
        [227, 182, 103, 255]
    } else if border {
        [74, 110, 130, 255]
    } else {
        [35, 59, 80, 255]
    })
}
fn picture(person: bool) -> Result<Vec<u8>> {
    use std::sync::OnceLock;
    static PERSON: OnceLock<Vec<u8>> = OnceLock::new();
    static BACK: OnceLock<Vec<u8>> = OnceLock::new();
    let cache = if person { &PERSON } else { &BACK };
    if let Some(bytes) = cache.get() {
        return Ok(bytes.clone());
    }
    let (w, h) = size(person);
    let pixels = image::RgbaImage::from_fn(w, h, |x, y| pixel(person, x, y));
    let mut output = Cursor::new(Vec::new());
    pixels.write_to(&mut output, image::ImageFormat::Png)?;
    let bytes = output.into_inner();
    let _ = cache.set(bytes.clone());
    Ok(bytes)
}
pub(super) fn silence(ms: u32) -> Result<Vec<u8>> {
    ensure!(
        (100..=30_000).contains(&ms),
        "{}",
        key_ref("media_lab.silence_length")
    );
    let mut wav = Cursor::new(Vec::new());
    let mut writer = hound::WavWriter::new(
        &mut wav,
        hound::WavSpec {
            channels: 1,
            sample_rate: 24000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )?;
    for _ in 0..(ms * 24) {
        writer.write_sample(0_i16)?;
    }
    writer.finalize()?;
    Ok(wav.into_inner())
}
impl Placeholder {
    fn preview(&mut self, ui: &mut egui::Ui) {
        if self.kind == 2 {
            chrome::title(ui, key_ref("media_lab.placeholder_preview"));
            chrome::note(
                ui,
                format!(
                    "{}   ·   {} ms   ·   24 kHz WAV",
                    key_ref("media_lab.silent_voice"),
                    self.length
                ),
            );
            let (r, _) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 72.), egui::Sense::hover());
            let p = ui.painter();
            p.rect_filled(r, 6, ui.visuals().faint_bg_color);
            let stroke = egui::Stroke::new(1.5_f32, chrome::accent(ui));
            p.hline(r.x_range(), r.center().y, stroke);
            p.vline(r.left() + 1., r.shrink(11.).y_range(), stroke);
            p.vline(r.right() - 1., r.shrink(11.).y_range(), stroke);
            return;
        }
        let actor = self.kind == 1;
        let (w, h) = size(actor);
        ui.horizontal_wrapped(|ui| {
            chrome::title(ui, key_ref("media_lab.placeholder_preview"));
            chrome::note(ui, format!("PNG  ·  {w} × {h}"));
        });
        if self
            .sample
            .as_ref()
            .is_none_or(|(person, _)| *person != actor)
        {
            let pixels = image::RgbaImage::from_fn(w / 2, h / 2, |x, y| pixel(actor, x * 2, y * 2));
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [(w / 2) as usize, (h / 2) as usize],
                &pixels,
            );
            self.sample = Some((
                actor,
                ui.ctx()
                    .load_texture("placeholder-sample", image, egui::TextureOptions::LINEAR),
            ));
        }
        if let Some((_, texture)) = &self.sample {
            sources::artwork(ui, texture, 128.);
        }
    }
    fn create(&self, app: &mut App) -> Result<String> {
        validate_name(&self.name)?;
        let kind = match self.kind {
            0 => "image",
            1 => "character",
            _ => "audio",
        };
        let id = id_generator(app, kind)();
        let (data, ext) = if kind == "audio" {
            (silence(self.length)?, "wav")
        } else {
            (picture(kind == "character")?, "png")
        };
        let hash = format!("{:x}", Sha256::digest(&data));
        let file = format!("{MARKER}{}.{ext}", &hash[..16]);
        let mut meta =
            json!({"schema":1,"type":kind,"id":id,"name":self.name.trim(),"files":{"main":file}});
        if kind == "character" {
            meta["portraits"] = json!({"normal":file});
        }
        if kind == "audio" {
            meta["audio_kind"] = json!("sound");
            ensure!(
                app.catalog
                    .options("character", &json!({}), &[], &[])
                    .iter()
                    .any(|(k, _)| k == &self.actor),
                "{}",
                key_ref("media_lab.choose_voice_actor")
            );
            meta["character"] = json!(self.actor);
        }
        let base = app.project.assets.clone();
        let mut next = base.clone();
        let key = insert(&mut next, meta, BTreeMap::from([(file, Asset::from(data))]))?;
        commit_assets(app, &base, next, Some(&key))?;
        Ok(format!("user:{id}"))
    }

    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        app: &mut App,
        index: &Index,
        message: &mut String,
    ) -> Result<()> {
        split(ui, 0.49, |ui, list| {
            if list {
                let files = index
                    .files
                    .iter()
                    .filter(|row| row.placeholder())
                    .collect::<Vec<_>>();
                if files.is_empty() {
                    self.preview(ui);
                } else {
                    chrome::title(
                        ui,
                        format!("{}  ·  {}", key_ref("media_lab.replace_queue"), files.len()),
                    );
                    egui::ScrollArea::vertical()
                        .id_salt("pending-art")
                        .max_height(260.)
                        .auto_shrink([false, true])
                        .show_rows(ui, 34., files.len(), |ui, range| {
                            for i in range {
                                let row = files[i];
                                ui.horizontal(|ui| {
                                    if ui.button(key_ref("media_lab.preview_replace")).clicked() {
                                        self.replace = Some(row.path.clone());
                                    }
                                    ui.add(egui::Label::new(&row.name).truncate())
                                        .on_hover_text(row.reference());
                                });
                            }
                        });
                }
                return Ok(());
            }
            chrome::title(ui, key_ref("media_lab.new_placeholder"));
            ui.horizontal_wrapped(|ui| {
                for (i, kind) in [
                    "media_lab.backdrop",
                    "media_lab.portrait",
                    "media_lab.silent_voice",
                ]
                .iter()
                .enumerate()
                {
                    ui.selectable_value(&mut self.kind, i, key_ref(kind));
                }
            });
            let width = ui.available_width().min(425.);
            ui.add(
                egui::TextEdit::singleline(&mut self.name)
                    .desired_width((width - 12.).max(90.))
                    .hint_text(key_ref("media_lab.asset_name")),
            );
            if self.kind == 2 {
                if self.actor.is_empty() {
                    self.actor = "player".into();
                }
                if self.length == 0 {
                    self.length = 1800;
                }
                let actors = app.catalog.options("character", &json!({}), &[], &[]);
                ui.horizontal_wrapped(|ui| {
                    choose(ui, "speaker", &mut self.actor, &actors, 164.);
                    ui.add(
                        egui::DragValue::new(&mut self.length)
                            .range(100..=30_000)
                            .speed(10.)
                            .suffix(" ms"),
                    );
                });
            }
            if ui
                .add_enabled(
                    !self.name.trim().is_empty(),
                    chrome::primary(ui, key_ref("media_lab.add_asset")),
                )
                .clicked()
            {
                let id = self.create(app)?;
                *message = format!("{} · {id}", key_ref("media_lab.placeholder_inserted"));
                self.name.clear();
            }
            chrome::note(ui, key_ref("media_lab.placeholder_help"));
            Ok(())
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn streaming_import_is_independent_of_the_external_file_and_compares_late_chunks() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("media.dat");
        let mut data = vec![0x41u8; 2 * 1024 * 1024 + 93];
        std::fs::write(&source, &data).unwrap();
        let flag = AtomicBool::new(false);
        let staged = stage_source(&source, &flag).unwrap();
        assert!(staged.resident().is_none());
        assert!(same_external(&staged, &source, &flag).unwrap());
        *data.last_mut().unwrap() = 0x42;
        std::fs::write(&source, &data).unwrap();
        assert!(!same_external(&staged, &source, &flag).unwrap());
        assert_eq!(staged.read().unwrap().last(), Some(&0x41));
        let cancelled = AtomicBool::new(true);
        assert!(stage_source(&source, &cancelled).is_err());
        assert!(same_external(&staged, &source, &cancelled).is_err());
    }

    #[test]
    fn indexing_large_casts_preserves_alias_order_and_does_not_reparse_unchanged_projects() {
        let benchmark = std::env::var_os("LOM_MEDIA_BENCH").is_some();
        let (people, expressions, runs) = if benchmark { (28, 224, 7) } else { (2, 32, 2) };
        let mut base = Assets::new();
        for n in 0..people {
            let id = format!("cast.actor{n}");
            let dir = content::package_content_dir("character", &id).unwrap();
            let mut faces = json!({"normal":"00.png","neutral":"00.png"});
            for i in 0..expressions {
                let file = format!("{i:02}.png");
                faces[format!("p{i:03}")] = json!(file);
                base.insert(format!("{dir}/{file}"), vec![0x55]);
            }
            let meta = json!({"schema":1,"type":"character","name":format!("Actor {n}"),"id":id,
                "portraits":faces,"files":{"main":"00.png"}});
            base.insert(
                format!("{dir}/content.json"),
                lom_core::stable_json(&meta).unwrap(),
            );
        }
        let mut elapsed = Vec::new();
        let mut warm = Vec::new();
        for _ in 0..runs {
            let mut idx = Index::default();
            let start = std::time::Instant::now();
            idx.sync(&base);
            elapsed.push(start.elapsed());
            assert!(idx.issues.is_empty());
            assert_eq!(idx.files.len(), people * expressions);
            assert_eq!(idx.files[0].roles, ["neutral", "normal", "p000"]);
            assert_eq!(idx.files[0].file, "00.png");
            assert_eq!(idx.files[1].file, "01.png");
            assert_eq!(idx.files.iter().filter(|f| f.primary).count(), people);
            let first = idx.files.as_ptr();
            let start = std::time::Instant::now();
            for _ in 0..1000 {
                idx.sync(std::hint::black_box(&base));
            }
            warm.push(start.elapsed());
            assert_eq!(idx.files.as_ptr(), first);
        }
        if benchmark {
            elapsed.sort();
            warm.sort();
            eprintln!("cast index  people={people} expressions={expressions} rows={} runs={runs} cold={:?} cached_x1000={:?}",
                people*expressions,elapsed[runs/2],warm[runs/2]);
        }
    }
    #[test]
    fn rejects_oversize_sources_declared_canvases_and_mismatched_formats_before_decoding() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("oversized.wav");
        std::fs::File::create(&path)
            .unwrap()
            .set_len(MAX_BYTES + 1)
            .unwrap();
        assert!(bytes(&path).is_err());
        let asset = Asset::from_file("oversized.wav", &path).unwrap();
        assert!(super::super::audio::duration(&asset, &AtomicBool::new(false)).is_err());
        let mut png = Cursor::new(Vec::new());
        image::RgbaImage::new(16385, 1)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        assert!(image(png.get_ref(), "png").is_err());
        let mut gif = Cursor::new(Vec::new());
        image::RgbaImage::new(2, 2)
            .write_to(&mut gif, image::ImageFormat::Gif)
            .unwrap();
        assert!(image(gif.get_ref(), "gif").is_ok());
        let mut huge = gif.into_inner();
        huge[6..8].copy_from_slice(&12000u16.to_le_bytes());
        huge[8..10].copy_from_slice(&12000u16.to_le_bytes());
        assert!(image(&huge, "gif").is_err());
        assert!(image(&huge, "jpg").is_err());
    }
    #[test]
    fn three_placeholders_have_real_files_keep_ids_and_support_transactional_replacement() {
        let ctx = egui::Context::default();
        let mut app = super::super::tests::fixture(&ctx);
        for (kind, name) in ["大堂", "掌柜", "台词一"].iter().enumerate() {
            let d = Placeholder {
                kind,
                name: (*name).into(),
                actor: "player".into(),
                length: 550,
                ..Default::default()
            };
            d.create(&mut app).unwrap();
        }
        let base = app.project.assets.clone();
        assert_eq!(placeholders(&base).len(), 3);
        let mut idx = Index::default();
        idx.sync(&base);
        assert_eq!(idx.files.len(), 3);
        for row in &idx.files {
            assert!(row.placeholder());
            let data = base[&row.path].read().unwrap();
            if row.voice() {
                let decoder = hound::WavReader::new(Cursor::new(data.as_ref())).unwrap();
                assert_eq!(decoder.duration(), 24 * 550);
            } else {
                assert!(image(&data, "png").is_ok());
            }
        }
        let character = idx.files.iter().find(|r| r.kind == "character").unwrap();
        let mut next = base.clone();
        let path = replace(
            &mut next,
            character,
            picture(false).unwrap().into(),
            Path::new("normal.png"),
        )
        .unwrap();
        assert!(path.ends_with("/normal.png"));
        let meta = next[&character.key].json().unwrap();
        assert_eq!(meta["portraits"]["normal"], "normal.png");
        assert_eq!(meta["files"]["main"], "normal.png");
        assert_eq!(meta["id"], character.id);
        assert_eq!(placeholders(&next).len(), 2);
        commit_assets(&mut app, &base, next.clone(), None).unwrap();
        assert!(commit_assets(&mut app, &base, next, None).is_err());
        app.undo();
        assert_eq!(app.project.assets, base);
        app.redo();
        assert_eq!(placeholders(&app.project.assets).len(), 2);
    }
    #[test]
    fn same_filename_in_prose_is_not_renamed_with_the_image() {
        let mut doc = json!({"schema":1,"id":"example.a","type":"character","name":"idle.png","files":{"main":"idle.png"},"portraits":{"normal":"idle.png","happy":"idle.png"},"intro":{"name":"甲","image":"idle.png","text":"idle.png"},"avatar":"idle.png"});
        rekey(&mut doc, "idle.png", "new.jpg").unwrap();
        assert_eq!(doc["intro"]["text"], "idle.png");
        assert_eq!(doc["intro"]["image"], "new.jpg");
        assert_eq!(doc["name"], "idle.png");
        assert_eq!(doc["portraits"]["happy"], "new.jpg");
    }
}
