//! Opt-in export only. Stage an ordinary archive and compare against actual ZIP bytes.
use super::*;
use crate::i18n::{key, message};
use anyhow::{ensure, Result};
use image::ImageFormat;
use lom_core::package::{self, Entries};
use sha2::{Digest, Sha256};
use std::{
    io::Cursor,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    thread::JoinHandle,
};

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    #[default]
    Lossless,
    Balanced,
    Small,
}

#[derive(Default)]
struct Progress {
    cancel: AtomicBool,
    done: AtomicUsize,
    count: AtomicUsize,
}
impl Progress {
    fn check(&self) -> Result<()> {
        ensure!(!self.cancel.load(Ordering::Relaxed), "已取消压缩");
        Ok(())
    }
}

#[derive(Default, Debug)]
struct Stats {
    before: u64,
    after: u64,
    shared: usize,
    images: usize,
    audio: usize,
    skipped: Vec<String>,
}
struct Preview {
    _dir: tempfile::TempDir,
    path: PathBuf,
    stats: Stats,
}
impl Preview {
    fn save(&self, project: &Project, target: &Path) -> Result<()> {
        ensure!(
            target
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("lommod")),
            "请使用 .lommod 扩展名"
        );
        if let (Some(source), Ok(dest)) = (&project.source, target.canonicalize()) {
            ensure!(source.canonicalize()? != dest, "请另存为新文件，保留原作品");
        }
        lom_core::game_tools::check_export_mod_ids(target, &project.manifest)?;
        let mut temp = tempfile::NamedTempFile::new_in(target.parent().context("缺少导出目录")?)?;
        let bytes = std::io::copy(&mut std::fs::File::open(&self.path)?, temp.as_file_mut())?;
        ensure!(bytes == self.stats.after, "压缩包写入不完整");
        temp.persist(target)?;
        Ok(())
    }
}

fn vorbis(wav: &[u8], mode: Mode) -> Result<Vec<u8>> {
    let balanced = encode_vorbis(wav, 0.5)?;
    if mode == Mode::Small {
        // Very short or tonal clips sometimes cost more at a lower VBR quality.
        if let Ok(smaller) = encode_vorbis(wav, 0.15) {
            if smaller.len() < balanced.len() {
                return Ok(smaller);
            }
        }
    }
    Ok(balanced)
}

fn encode_vorbis(wav: &[u8], target_quality: f32) -> Result<Vec<u8>> {
    use vorbis_rs::{VorbisBitrateManagementStrategy, VorbisEncoderBuilder};
    let mut reader = hound::WavReader::new(Cursor::new(wav))?;
    let spec = reader.spec();
    ensure!(
        matches!(spec.channels, 1 | 2) && (8000..=96000).contains(&spec.sample_rate),
        "不支持此采样率或声道数"
    );
    let mut enc = VorbisEncoderBuilder::new_with_serial(
        spec.sample_rate.try_into()?,
        (spec.channels as u8).try_into()?,
        Vec::new(),
        1,
    )
    .bitrate_management_strategy(VorbisBitrateManagementStrategy::QualityVbr { target_quality })
    .build()?;
    let mut planes = vec![Vec::with_capacity(4096); spec.channels as usize];
    let scale = 2f32.powi(i32::from(spec.bits_per_sample) - 1);
    let mut samples: Box<dyn Iterator<Item = std::result::Result<f32, hound::Error>> + '_> =
        match spec.sample_format {
            hound::SampleFormat::Float => Box::new(reader.samples::<f32>()),
            hound::SampleFormat::Int => {
                Box::new(reader.samples::<i32>().map(|s| s.map(|x| x as f32 / scale)))
            }
        };
    loop {
        for plane in &mut planes {
            plane.clear();
        }
        for (i, sample) in samples
            .by_ref()
            .take(4096 * spec.channels as usize)
            .enumerate()
        {
            let x = sample?;
            ensure!(x.is_finite(), "无效采样值");
            planes[i % spec.channels as usize].push(x.clamp(-1., 1.));
        }
        if planes[0].is_empty() {
            break;
        }
        ensure!(
            planes[0].len() == planes.last().unwrap().len(),
            "不完整的音频帧"
        );
        enc.encode_audio_block(&planes)?;
    }
    Ok(enc.finish()?)
}

fn optimize_png(data: &[u8]) -> Result<Vec<u8>> {
    let mut opts = oxipng::Options::from_preset(1);
    opts.max_decompressed_size = Some(128 * 1024 * 1024);
    opts.optimize_alpha = false;
    Ok(oxipng::optimize_from_memory(data, &opts)?)
}

fn image_candidate(
    data: &[u8],
    mode: Mode,
    standalone: bool,
) -> Result<(Vec<u8>, Option<&'static str>)> {
    let format = image::guess_format(data)?;
    ensure!(
        matches!(format, ImageFormat::Png | ImageFormat::Jpeg),
        "图片编码不匹配"
    );
    if standalone && mode != Mode::Lossless {
        let mut reader = image::ImageReader::with_format(Cursor::new(data), format);
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(128 * 1024 * 1024);
        reader.limits(limits);
        if format == ImageFormat::Png && data.windows(4).any(|v| v == b"acTL") {
            return Ok((optimize_png(data)?, None));
        }
        let mut img = reader.decode()?;
        let opaque = !img.color().has_alpha() || img.to_rgba8().pixels().all(|p| p[3] == 255);
        let (side, quality) = if mode == Mode::Balanced {
            (2560, 90)
        } else {
            (1600, 76)
        };
        let resized = img.width().max(img.height()) > side;
        if resized {
            img = img.resize(side, side, image::imageops::FilterType::Lanczos3);
        }
        let mut out = Vec::new();
        if opaque {
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
                .encode_image(&img.to_rgb8())?;
            return Ok((out, (format == ImageFormat::Png).then_some("jpg")));
        }
        if resized {
            img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png)?;
            return Ok((optimize_png(&out)?, None));
        }
    }
    Ok((optimize_png(data)?, None))
}

// A format change is confined to the declared main file of an image/audio ID.
// Character portraits, animations and gameplay icons retain pixel geometry and names.
fn transform(
    entries: &mut Entries,
    original: &Path,
    mode: Mode,
    stats: &mut Stats,
    progress: &Progress,
) -> Result<()> {
    let names: Vec<_> = entries
        .keys()
        .filter(|p| p.starts_with("assets/user/"))
        .cloned()
        .collect();
    progress.count.store(names.len(), Ordering::Relaxed);
    let mut archive = zip::ZipArchive::new(std::fs::File::open(original)?)?;
    let mut cache = BTreeMap::new();
    let mut unchanged = BTreeSet::new();
    for (i, path) in names.into_iter().enumerate() {
        progress.check()?;
        progress.done.store(i, Ordering::Relaxed);
        let Some((dir, file)) = path.rsplit_once('/') else {
            continue;
        };
        let Some((stem, ext)) = file.rsplit_once('.') else {
            continue;
        };
        let ext = ext.to_ascii_lowercase();
        let audio = ext == "wav" && dir.starts_with("assets/user/audio/");
        let image = dir.starts_with("assets/user/image/");
        if !(ext == "png"
            || mode != Mode::Lossless && (audio || image && matches!(ext.as_str(), "jpg" | "jpeg")))
        {
            continue;
        }
        let data = &entries[&path];
        let hash = (image, audio, Sha256::digest(data));
        if unchanged.contains(&hash) {
            continue;
        }
        let result = if let Some((previous, change)) = cache.get(&hash) {
            Ok((entries[previous].clone(), *change))
        } else if audio {
            vorbis(data, mode).map(|v| (v, Some("ogg")))
        } else {
            image_candidate(data, mode, image)
        };
        let (encoded, change) = match result {
            Ok(v) => v,
            Err(e) => {
                stats.skipped.push(format!("{path} · {e}"));
                continue;
            }
        };
        // A silent PCM track can already be smaller than Ogg after ZIP compression.
        if encoded.len() >= data.len()
            || (audio && encoded.len() as u64 >= archive.by_name(&path)?.compressed_size())
        {
            unchanged.insert(hash);
            continue;
        }
        let mut target = path.clone();
        if let Some(suffix) = change {
            let meta_path = format!("{dir}/content.json");
            let Some(raw) = entries.get(&meta_path) else {
                continue;
            };
            let mut meta: Value = serde_json::from_slice(raw)?;
            let next = format!("{stem}.{suffix}");
            target = format!("{dir}/{next}");
            if meta["files"]["main"] != file
                || entries.keys().any(|k| k.eq_ignore_ascii_case(&target))
            {
                continue;
            }
            meta["files"]["main"] = json!(next);
            entries.insert(meta_path, lom_core::stable_json(&meta)?);
            entries.remove(&path);
        }
        cache.insert(hash, (target.clone(), change));
        entries.insert(target, encoded);
        if audio {
            stats.audio += 1
        } else {
            stats.images += 1
        }
    }
    Ok(())
}

fn prepare(project: &Project, mode: Mode, progress: &Progress) -> Result<Preview> {
    let dir = tempfile::tempdir()?;
    let original = project.export(&dir.path().join("original.lommod"))?;
    progress.check()?;
    let mut entries = package::read_package(&original)?;
    entries.remove("package-content.sha256");
    let mut stats = Stats {
        before: original.metadata()?.len(),
        ..Default::default()
    };
    transform(&mut entries, &original, mode, &mut stats, progress)?;
    progress.check()?;
    stats.shared = package::shared_media::deduplicate(&mut entries)?;
    let mut path = package::write_package(entries, &dir.path().join("optimized.lommod"))?;
    stats.after = path.metadata()?.len();
    if stats.after >= stats.before {
        path = original;
        stats = Stats {
            before: stats.before,
            after: stats.before,
            skipped: stats.skipped,
            ..Default::default()
        };
    } else {
        Project::open(&path).context("压缩包回读校验失败")?;
    }
    Ok(Preview {
        _dir: dir,
        path,
        stats,
    })
}

#[derive(Default)]
pub(super) struct Dialog {
    warnings: Vec<String>,
    confirmed: bool,
    mode: Mode,
    worker: Option<JoinHandle<Result<Preview>>>,
    progress: Arc<Progress>,
    preview: Option<Preview>,
    error: Option<String>,
}
impl Drop for Dialog {
    fn drop(&mut self) {
        self.progress.cancel.store(true, Ordering::Relaxed);
    }
}
impl Stats {
    fn comparison(&self) -> String {
        let size = |n: u64| {
            if n < 1_000_000 {
                format!("{:.1} KB", n as f64 / 1000.)
            } else {
                format!("{:.2} MB", n as f64 / 1e6)
            }
        };
        format!(
            "{}  →  {}   (−{:.1}%)",
            size(self.before),
            size(self.after),
            100. * (self.before - self.after) as f64 / self.before.max(1) as f64
        )
    }
    fn show(&self, ui: &mut egui::Ui) {
        ui.heading(self.comparison());
        ui.label(message(
            "compress.counts",
            &[
                ("shared", self.shared.to_string()),
                ("images", self.images.to_string()),
                ("audio", self.audio.to_string()),
            ],
        ));
        if self.before == self.after {
            ui.small(key("compress.same"));
        }
        if !self.skipped.is_empty() {
            ui.collapsing(
                format!("{} ({})", key("compress.skipped"), self.skipped.len()),
                |ui| {
                    egui::ScrollArea::vertical().max_height(96.).show(ui, |ui| {
                        for line in &self.skipped {
                            ui.small(line);
                        }
                    });
                },
            );
        }
    }
}
impl App {
    pub(super) fn request_compression(&mut self) {
        if self.dev_ready_to_write()
            && self.apply_pending_drafts()
            && self.check_before_run_or_export()
        {
            self.flush();
            let mut dialog = Dialog::default();
            dialog.warnings = developer::export_warnings(&self.project);
            self.compression = Some(dialog);
        }
    }
    pub(super) fn compression_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.compression.take() else {
            return;
        };
        if dialog.worker.as_ref().is_some_and(|w| w.is_finished()) {
            match dialog
                .worker
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("压缩线程异常")))
            {
                Ok(preview) => dialog.preview = Some(preview),
                Err(e) => dialog.error = Some(format!("{e:#}")),
            }
        }
        let mut close = false;
        let running = dialog.worker.is_some();
        let response = egui::Modal::new(egui::Id::new("smart-compression")).show(ctx, |ui| {
            ui.set_width(485.0_f32.min(ctx.content_rect().width() - 64.));
            close |= shell::dialog_header(ui, &key("compress.title"));
            ui.small(key("compress.copy"));
            if !dialog.warnings.is_empty() {
                egui::ScrollArea::vertical()
                    .id_salt("compression-warnings")
                    .max_height(96.)
                    .show(ui, |ui| {
                        for warning in &dialog.warnings {
                            ui.colored_label(ui.visuals().warn_fg_color, warning);
                        }
                    });
                ui.checkbox(&mut dialog.confirmed, key("dev.accept_warning"));
            }
            let old = dialog.mode;
            ui.add_enabled_ui(!running, |ui| {
                for (mode, id) in [
                    (Mode::Lossless, "lossless"),
                    (Mode::Balanced, "balanced"),
                    (Mode::Small, "small"),
                ] {
                    ui.add_space(6.);
                    ui.radio_value(
                        &mut dialog.mode,
                        mode,
                        RichText::new(key(&format!("compress.{id}"))).strong(),
                    );
                    ui.indent(id, |ui| {
                        ui.small(key(&format!("compress.{id}.hint")));
                    });
                }
            });
            if dialog.mode != old {
                dialog.preview = None;
                dialog.error = None;
            }
            ui.add_space(6.);
            ui.separator();
            if running {
                let p = &dialog.progress;
                let count = p.count.load(Ordering::Relaxed);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(key("compress.running"));
                });
                if count > 0 {
                    ui.add(
                        egui::ProgressBar::new(
                            p.done.load(Ordering::Relaxed) as f32 / count as f32,
                        )
                        .show_percentage(),
                    );
                }
                ctx.request_repaint_after(Duration::from_millis(100));
            } else if let Some(preview) = &dialog.preview {
                preview.stats.show(ui);
            }
            if dialog.preview.as_ref().is_none_or(|p| p.stats.shared > 0) {
                ui.colored_label(ui.visuals().warn_fg_color, key("compress.host"));
            }
            if let Some(e) = &dialog.error {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            ui.add_space(6.);
            ui.horizontal(|ui| {
                if let Some(preview) = &dialog.preview {
                    if ui
                        .add_enabled(
                            dialog.confirmed || dialog.warnings.is_empty(),
                            egui::Button::new(key("compress.save")),
                        )
                        .clicked()
                    {
                        let id = self.project.manifest["id"].as_str().unwrap_or("mod");
                        if let Some(path) = self
                            .export_dialog()
                            .add_filter("MOD", &["lommod"])
                            .set_file_name(format!("{id}-optimized.lommod"))
                            .save_file()
                        {
                            match preview.save(&self.project, &path) {
                                Ok(()) => {
                                    self.remember_export_directory(&path);
                                    self.status = format!(
                                        "{} · {} · {}",
                                        key("compress.done"),
                                        preview.stats.comparison(),
                                        path.display()
                                    );
                                    close = true;
                                }
                                Err(e) => dialog.error = Some(format!("{e:#}")),
                            }
                        }
                    }
                } else if !running && ui.button(key("compress.preview")).clicked() {
                    dialog.error = None;
                    let project = self.project.clone();
                    let progress = dialog.progress.clone();
                    let mode = dialog.mode;
                    dialog.worker = Some(std::thread::spawn(move || {
                        prepare(&project, mode, &progress)
                    }));
                    ctx.request_repaint();
                }
                close |= ui.button(tr("取消")).clicked();
            });
        });
        if !close && !response.should_close() {
            self.compression = Some(dialog);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn fixture(root: &Path, n: usize) -> Result<Project> {
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = App::new(&cc, None, None);
        app.project = Project::new();
        let mut nodes =
            vec![json!({"id":"say1","type":"say","mode":"narrative","text":"素材回读"})];
        let base =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/showcase3/assets/user");
        let mut png = root.join("sample.png");
        image::RgbaImage::from_fn(192, 128, |x, y| {
            image::Rgba([(x * y) as u8, (x + y) as u8, x as u8, y as u8])
        })
        .save(&png)?;
        let wav = root.join("sine.wav");
        for i in 0..n {
            let mut writer = hound::WavWriter::create(
                &wav,
                hound::WavSpec {
                    channels: 2,
                    sample_rate: 44100,
                    bits_per_sample: 16,
                    sample_format: hound::SampleFormat::Int,
                },
            )?;
            for frame in 0..44100 {
                let v =
                    ((frame as f32 * (0.06269 + (i % 24) as f32 * 0.004)).sin() * 15000.) as i16;
                writer.write_sample(v)?;
                writer.write_sample(-v)?;
            }
            writer.finalize()?;
            let bg = format!("test.bg{i}");
            let actor = format!("test.actor{i}");
            let sound = format!("test.sound{i}");
            if n > 2 {
                png = base.join(
                    [
                        "image/showcase.courier_station/courier_station.png",
                        "image/showcase.departure_cg/departure_cg.png",
                        "image/showcase.lantern_overlay/lantern_overlay.png",
                        "image/showcase.gif_lantern/lantern.gif",
                    ][i % 4],
                );
            }
            if n > 2 && i >= 20 {
                png = root.join(if i % 2 == 0 {
                    "pattern.jpg"
                } else {
                    "pattern.png"
                });
                image::RgbImage::from_fn(if i == 21 { 2800 } else { 512 }, 320, |x, y| {
                    image::Rgb([
                        (x * y + i as u32) as u8,
                        (x + y) as u8,
                        ((i + 1) * x as usize) as u8,
                    ])
                })
                .save(&png)?;
            }
            app.import_assets(vec![png.clone()], &bg, &bg, 0)?;
            let portraits = if n > 2 {
                vec![
                    base.join("character/showcase.lin_deng/normal.png"),
                    base.join("character/showcase.lin_deng/happy.png"),
                ]
            } else {
                vec![png.clone()]
            };
            app.import_assets(portraits, &actor, &actor, 1)?;
            app.import_assets(vec![wav.clone()], &sound, &sound, 3)?;
            nodes.extend([
          json!({"id":format!("bg{i}"),"type":"background","action":"show","image":format!("user:{bg}"),"fade":0.5}),
          json!({"id":format!("actor{i}"),"type":"show","character":format!("user:{actor}"),"position":"R1"}),
          json!({"id":format!("sound{i}"),"type":"sound","name":format!("user:{sound}"),"kind":"sound","op":"play"})
        ]);
        }
        app.import_assets(vec![wav], "test.unused", "未引用", 3)?;
        nodes.push(json!({"id":"end1","type":"end"}));
        app.project.stories.get_mut("main").unwrap()["nodes"] = json!(nodes);
        let source = root.join("project");
        app.project.save_to(&source)?;
        Project::open(&source)
    }

    fn roundtrip(root: &Path, n: usize) -> Result<()> {
        let project = fixture(root, n)?;
        let original = project.assets.detached()?;
        eprintln!(
            "imported {} IDs, {} project files, {} bytes",
            n * 3 + 1,
            original.len(),
            original.values().map(|a| a.len()).sum::<u64>()
        );
        for mode in [Mode::Lossless, Mode::Balanced, Mode::Small] {
            let start = Instant::now();
            let preview = prepare(&project, mode, &Progress::default())?;
            eprintln!("{mode:?} {:?} {:?}", preview.stats, start.elapsed());
            assert!(preview.stats.shared > 0 && preview.stats.after < preview.stats.before);
            assert!(preview.stats.skipped.is_empty());
            let dest = root.join(format!("{mode:?}.lommod"));
            preview.save(&project, &dest)?;
            let mut opened = Project::open(&dest)?;
            assert_eq!(opened.stories, project.stories);
            assert_eq!(opened.assets.len(), project.assets.len() - 2);
            for i in 0..n {
                for (kind, id) in [("character", "actor"), ("audio", "sound"), ("image", "bg")] {
                    let dir = format!("assets/user/{kind}/test.{id}{i}");
                    let meta = opened.assets[&format!("{dir}/content.json")].json()?;
                    for file in lom_core::content::listed_content_files(&meta) {
                        let path = format!("{dir}/{file}");
                        let data = opened.assets[&path].read()?;
                        if kind == "audio" {
                            if mode == Mode::Lossless {
                                assert_eq!(data, original[&path].read()?);
                            } else {
                                assert!(file.ends_with(".ogg"));
                                let mut dec = vorbis_rs::VorbisDecoder::new(Cursor::new(&*data))?;
                                let mut frames = 0;
                                while let Some(block) = dec.decode_audio_block()? {
                                    frames += block.samples()[0].len();
                                }
                                assert_eq!(frames, 44100);
                            }
                        } else if i < 4 {
                            let img = image::load_from_memory(&data)?;
                            if mode == Mode::Lossless || kind == "character" {
                                assert_eq!(
                                    img.to_rgba8(),
                                    image::load_from_memory(&original[&path].read()?)?.to_rgba8()
                                );
                            }
                        }
                    }
                }
            }
            assert!(preview.save(&opened, &dest).is_err());
            opened.stories.get_mut("main").unwrap()["title"] = json!("编辑后");
            let regular = opened.export(&root.join("again.lommod"))?;
            let back = Project::open(&regular)?;
            assert_eq!(back.stories["main"]["title"], "编辑后");
            assert!(back.assets.same_contents(&opened.assets)?);
            assert!(Project::open(project.source.as_ref().unwrap())?
                .assets
                .same_contents(&original)?);
        }
        Ok(())
    }
    #[test]
    fn compressed_imports_reopen_and_export_normally() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        roundtrip(tmp.path(), 2)
    }
    #[test]
    fn released_package_keeps_lua_ownership_after_compression() -> Result<()> {
        let root = tempfile::tempdir()?;
        let old = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../lom-core/tests/fixtures/released-1.5.11-render-base.lommod");
        let mut edited = Project::open(&old)?;
        edited.stories.get_mut("main").unwrap()["title"] = json!("压缩测试");
        let dir = root.path().join("edited");
        edited.save_to(&dir)?;
        let saved = Project::open(&dir)?;
        let preview = prepare(&saved, Mode::Lossless, &Progress::default())?;
        let path = root.path().join("saved.lommod");
        preview.save(&saved, &path)?;
        let reopened = Project::open(&path)?;
        assert_eq!(reopened.stories, saved.stories);
        let mut entries = package::read_package(&path)?;
        entries.remove("package-content.sha256");
        let lua = entries.get_mut("lua/main.lua").unwrap();
        let before = format!("{:X}", Sha256::digest(&lua));
        lua.extend_from_slice(b"\nerror('unrelated')\n");
        let after = format!("{:X}", Sha256::digest(&lua));
        let pairs = entries.get_mut("story-lua.sha256").unwrap();
        *pairs = std::str::from_utf8(pairs)?
            .replace(&before, &after)
            .into_bytes();
        let bad = package::write_package(entries, &root.path().join("unrelated.lommod"))?;
        let report = package::inspect_package(&bad)?;
        assert_eq!(report["integrity_verified"], true);
        assert_eq!(report["source_lua_match"], false);
        assert!(Project::open(&bad).is_err());
        Ok(())
    }
    #[test]
    fn no_media_keeps_ordinary_package_and_cancel_stops_before_transform() -> Result<()> {
        let project = Project::new();
        let progress = Progress::default();
        let preview = prepare(&project, Mode::Balanced, &progress)?;
        assert_eq!(preview.stats.before, preview.stats.after);
        assert_eq!(
            Project::open(&preview.path)?.manifest["min_host_version"],
            Value::Null
        );
        progress.cancel.store(true, Ordering::Relaxed);
        assert!(prepare(&project, Mode::Small, &progress).is_err());
        Ok(())
    }
    #[test]
    #[ignore = "large editor import and offline Host fixture"]
    fn bulk_compression() -> Result<()> {
        let dir = PathBuf::from(
            std::env::var_os("LOM_COMPRESSION_TEST_DIR").context("missing fixture directory")?,
        );
        fs::create_dir(&dir)?;
        roundtrip(&dir, 36)?;
        let mut unique = Project::open(&dir.join("project"))?;
        unique.stories.get_mut("main").unwrap()["nodes"]
            .as_array_mut()
            .unwrap()
            .retain(|node| {
                let id = node["id"].as_str().unwrap();
                match node["type"].as_str().unwrap() {
                    "show" => id == "actor0",
                    "background" => matches!(id[2..].parse::<usize>().unwrap(),0..=3|20..=35),
                    "sound" => id[5..].parse::<usize>().unwrap() < 24,
                    _ => true,
                }
            });
        for mode in [Mode::Lossless, Mode::Balanced, Mode::Small] {
            let preview = prepare(&unique, mode, &Progress::default())?;
            eprintln!("45 distinct IDs {mode:?}: {:?}", preview.stats);
            assert_eq!(preview.stats.shared, 0);
            assert!(preview.stats.skipped.is_empty());
            let opened = Project::open(&preview.path)?;
            assert_eq!(opened.assets.len(), 91);
            assert!(opened.manifest["min_host_version"] != "1.8.5");
            preview.save(&unique, &dir.join(format!("unique-{mode:?}.lommod")))?;
        }
        Ok(())
    }
}
