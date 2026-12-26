//! Voice levelling. The meter measures gated, unweighted RMS in dBFS. A
//! single gain per clip preserves dynamics. Reject silence, non-finite values
//! and partial frames; never feed damaged PCM into the editor or a writer.
mod import;
use super::*;
use assets::{Index, Media};
use rodio::Source;
use std::io::{BufReader, BufWriter, Read, Seek, Write};
use tempfile::NamedTempFile;

const MAX_SAMPLES: u64 = 64 * 1024 * 1024;
#[derive(Clone, Copy, Debug)]
struct Meter {
    channels: u16,
    rate: u32,
    count: u64,
    rms: f64,
    peak: f64,
}
impl Meter {
    fn seconds(&self) -> f64 {
        self.count as f64 / f64::from(self.channels) / f64::from(self.rate)
    }
    fn gain(&self, goal: f64, limit: f64) -> f64 {
        (goal - self.rms).min(limit - self.peak).min(24.)
    }
}

fn decoder(asset: &Asset, extension: Option<&str>) -> Result<impl Source<Item = f32>> {
    ensure!(
        (1..=assets::MAX_BYTES).contains(&asset.len()),
        "{}",
        key_ref("media_lab.size_limit")
    );
    let mut input = BufReader::with_capacity(64 * 1024, asset.seekable_reader()?);
    let mut head = [0u8; 12];
    input
        .read_exact(&mut head)
        .context(key_ref("media_lab.partial_audio"))?;
    let detected = if &head[..4] == b"RIFF" && &head[8..] == b"WAVE" {
        let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
        ensure!(
            u64::from(size) + 8 <= asset.len(),
            "{}",
            key_ref("media_lab.partial_audio")
        );
        "wav"
    } else {
        ensure!(
            &head[..4] == b"OggS",
            "{}",
            key_ref("media_lab.audio_mismatch")
        );
        "ogg"
    };
    ensure!(
        extension.is_none_or(|e| e == detected),
        "{}",
        key_ref("media_lab.audio_mismatch")
    );
    input.rewind()?;
    Ok(rodio::Decoder::builder()
        .with_data(input)
        .with_byte_len(asset.len())
        .build()?)
}

pub(super) fn check_audio(asset: &Asset, path: &Path) -> Result<()> {
    let extension = assets::extension(path);
    let mut stream = decoder(asset, Some(&extension))?;
    ensure!(
        stream.next().is_some_and(f32::is_finite),
        "{}",
        key_ref("media_lab.no_samples")
    );
    Ok(())
}

fn meter(asset: &Asset, flag: &AtomicBool) -> Result<Meter> {
    running(flag)?;
    let stream = decoder(asset, None)?;
    let rate = stream.sample_rate();
    let channels = stream.channels();
    ensure!(
        (1..=2).contains(&channels) && (8000..=192000).contains(&rate),
        "{}",
        key_ref("media_lab.audio_format")
    );
    let window = u64::from(rate / 20) * u64::from(channels);
    let mut count = 0u64;
    let mut peak = 0f64;
    let mut blocks = Vec::new();
    let mut power = 0.;
    for sample in stream {
        ensure!(sample.is_finite(), "{}", key_ref("media_lab.bad_sample"));
        ensure!(
            count < MAX_SAMPLES,
            "{}",
            key_ref("media_lab.voice_too_long")
        );
        let x = f64::from(sample);
        peak = peak.max(x.abs());
        count += 1;
        power += x * x;
        if count.is_multiple_of(window) {
            running(flag)?;
            blocks.push((power, window));
            power = 0.;
        }
    }
    running(flag)?;
    asset.validate_source()?;
    ensure!(
        count > 0 && count.is_multiple_of(u64::from(channels)),
        "{}",
        key_ref("media_lab.partial_audio")
    );
    let rest = count % window;
    if rest > 0 {
        blocks.push((power, rest));
    }
    // Ignore background noise and silence without cropping any samples. Use
    // both an absolute -60 dB gate and a gate 25 dB below the loudest window.
    let top = blocks
        .iter()
        .map(|(e, n)| e / (*n as f64))
        .fold(0f64, f64::max);
    let threshold = (top * 10f64.powf(-2.5)).max(1e-6);
    let mut sum = 0.;
    let mut n = 0u64;
    for (energy, samples) in blocks {
        if energy >= threshold * samples as f64 {
            sum += energy;
            n += samples;
        }
    }
    ensure!(
        n != 0 && sum > 0. && peak > 0.,
        "{}",
        key_ref("media_lab.silent_skip")
    );
    Ok(Meter {
        channels,
        rate,
        count,
        rms: 10. * (sum / n as f64).log10(),
        peak: 20. * peak.log10(),
    })
}

/// PCM avoids the generation loss and peak overshoot of another Vorbis pass.
/// Preserve frame count, channel layout, and rate even when converting OGG.
fn level(asset: &Asset, m: Meter, gain: f64, flag: &AtomicBool) -> Result<Asset> {
    running(flag)?;
    level_into(asset, m, gain, flag, NamedTempFile::new()?)
}

/// Keep all preview tracks on disk, including short lines. This bounds the
/// live PCM working set even for chapters with thousands of small files.
fn level_into(
    asset: &Asset,
    m: Meter,
    gain: f64,
    flag: &AtomicBool,
    mut file: NamedTempFile,
) -> Result<Asset> {
    running(flag)?;
    let stream = decoder(asset, None)?;
    ensure!(
        stream.channels() == m.channels && stream.sample_rate() == m.rate && gain.is_finite(),
        "{}",
        key_ref("media_lab.asset_changed")
    );
    ensure!(
        m.count <= MAX_SAMPLES,
        "{}",
        key_ref("media_lab.voice_too_long")
    );
    let mut dst = BufWriter::with_capacity(64 * 1024, file.as_file_mut());
    let mut wav = hound::WavWriter::new(
        &mut dst,
        hound::WavSpec {
            channels: m.channels,
            sample_rate: m.rate,
            bits_per_sample: 24,
            sample_format: hound::SampleFormat::Int,
        },
    )?;
    let factor = 10f64.powf(gain / 20.);
    let mut samples = 0u64;
    for sample in stream {
        if samples % 4096 == 0 {
            running(flag)?;
        }
        let value = f64::from(sample) * factor;
        ensure!(
            samples < m.count && value.is_finite() && value.abs() <= 1.,
            "{}",
            key_ref("media_lab.invalid_peak")
        );
        wav.write_sample((value * 8388607.).round() as i32)?;
        samples += 1;
    }
    ensure!(samples == m.count, "{}", key_ref("media_lab.partial_audio"));
    wav.finalize()?;
    dst.flush()?;
    drop(dst);
    running(flag)?;
    asset.validate_source()?;
    Asset::stage_file(file)
}

struct Row {
    file: Media,
    measurement: Result<Meter, String>,
    picked: bool,
}
struct Report {
    base: Assets,
    rows: Vec<Row>,
}
struct Ready {
    assets: Assets,
    selected: BTreeSet<String>,
    delta: i64,
}
impl Ready {
    fn commit(&self, app: &mut App, base: &Assets) -> Result<()> {
        for path in &self.selected {
            base.get(path)
                .context(key_ref("media_lab.file_missing"))?
                .validate_source()
                .with_context(|| path.clone())?;
        }
        commit_assets(app, base, self.assets.clone(), None)
    }
}
enum Outcome {
    Measured(Report),
    Rendered(Ready),
}
pub(super) struct Audio {
    import: import::Import,
    all: bool,
    goal: f64,
    cap: f64,
    job: Option<Job<Outcome>>,
    report: Option<Report>,
    ready: Option<Ready>,
    filter: String,
}
impl Default for Audio {
    fn default() -> Self {
        Self {
            import: import::Import::default(),
            all: false,
            goal: -18.,
            cap: -1.,
            job: None,
            report: None,
            ready: None,
            filter: String::new(),
        }
    }
}
fn voice_refs(snapshot: &Snapshot) -> BTreeSet<String> {
    let mut refs = BTreeSet::new();
    for story in snapshot.stories.values() {
        for n in story.steps() {
            if let Some(id) = n["voice"].as_str().and_then(|id| id.strip_prefix("user:")) {
                refs.insert(id.to_string());
            }
        }
    }
    refs
}
fn measure(files: Vec<Media>, shot: &Snapshot, all: bool, flag: &AtomicBool) -> Result<Report> {
    let base = (*shot.assets).clone();
    let refs = voice_refs(shot);
    let mut rows = Vec::new();
    for file in files {
        running(flag)?;
        if !file.audio() || !file.primary {
            continue;
        }
        let voice = file.voice() || refs.contains(&file.id);
        if !voice && !all {
            continue;
        }
        let measurement = base
            .get(&file.path)
            .context(key_ref("media_lab.file_missing"))
            .and_then(|a| meter(a, flag))
            .map_err(|e| format!("{e:#}"));
        let picked = voice && measurement.is_ok() && !file.placeholder();
        rows.push(Row {
            file,
            measurement,
            picked,
        });
    }
    Ok(Report { base, rows })
}
fn render(base: Assets, items: Vec<(Media, Meter, f64)>, flag: &AtomicBool) -> Result<Ready> {
    let mut files = base.clone();
    let mut selected = BTreeSet::new();
    let mut delta = 0;
    for (row, m, gain) in items {
        running(flag)?;
        let src = base
            .get(&row.path)
            .context(key_ref("media_lab.file_missing"))?;
        // Avoid converting a compressed file if no perceptible change is needed.
        if gain.abs() < 0.05 {
            continue;
        }
        let audio = level(src, m, gain, flag).with_context(|| row.label())?;
        delta += audio.len() as i64 - src.len() as i64;
        let name = Path::new(&row.file).with_extension("wav");
        assets::replace(&mut files, &row, audio, &name)?;
        selected.insert(row.path);
    }
    ensure!(!selected.is_empty(), "{}", key_ref("media_lab.near_target"));
    Ok(Ready {
        assets: files,
        selected,
        delta,
    })
}
fn listen(
    app: &mut App,
    media: &Media,
    after: Option<&Ready>,
    player: &mut crate::audio::Player,
) -> Result<()> {
    app.stop_preview();
    app.audio.stop();
    if let Some(ready) = after {
        let mut project = Project::new();
        project.assets = ready.assets.clone();
        player.play_content(&project, &media.reference())
    } else {
        player.play_content(&app.project, &media.reference())
    }
}
impl Audio {
    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        app: &mut App,
        index: &Index,
        message: &mut String,
        player: &mut crate::audio::Player,
    ) -> Result<()> {
        if let Some(outcome) = Job::poll(&mut self.job)? {
            match outcome {
                Outcome::Measured(report) => {
                    self.report = Some(report);
                    self.ready = None;
                }
                Outcome::Rendered(ready) => self.ready = Some(ready),
            }
        }
        if self
            .report
            .as_ref()
            .is_some_and(|r| !r.base.same_index(&app.project.assets))
        {
            self.report = None;
            self.ready = None;
            anyhow::bail!("{}", key_ref("media_lab.reanalyze"));
        }
        let tracks = index
            .files
            .iter()
            .filter(|r| r.audio() && r.primary)
            .count();
        if tracks == 0 {
            chrome::title(ui, key_ref("media_lab.import_voices"));
        } else {
            chrome::title(
                ui,
                format!("{}  ·  {tracks}", key_ref("media_lab.levels_title")),
            );
        }
        if Job::busy(&mut self.job, ui) {
            return Ok(());
        }
        if tracks == 0 {
            chrome::note(ui, key_ref("media_lab.no_audio"));
        }
        if self.import.ui(ui, app, tracks == 0, message)? {
            if !index.current(&app.project.assets) {
                self.report = None;
                self.ready = None;
                player.stop();
            }
            return Ok(());
        }
        ui.horizontal_wrapped(|ui| -> Result<()> {
            if ui
                .checkbox(&mut self.all, key_ref("media_lab.all_tracks"))
                .changed()
            {
                self.report = None;
                self.ready = None;
            }
            let label = key_ref("media_lab.analyze");
            if ui
                .add(if self.report.is_none() {
                    chrome::primary(ui, label)
                } else {
                    egui::Button::new(label)
                })
                .clicked()
            {
                ensure!(
                    app.apply_pending_drafts(),
                    "{}",
                    key_ref("media_lab.resolve_drafts")
                );
                app.track();
                let all = self.all;
                let files = index
                    .files
                    .iter()
                    .filter(|r| r.audio() && r.primary)
                    .cloned()
                    .collect();
                let shot = app.last.clone();
                self.ready = None;
                self.report = None;
                message.clear();
                self.job = Some(Job::spawn(ui.ctx(), move |flag| {
                    Ok(Outcome::Measured(measure(files, &shot, all, flag)?))
                })?);
            }
            if player.playing() && ui.button(key_ref("media_lab.stop_listen")).clicked() {
                player.stop();
            }
            Ok(())
        })
        .inner?;
        let Some(report) = &mut self.report else {
            chrome::note(ui, key_ref("media_lab.meter_help"));
            return Ok(());
        };
        if report.rows.is_empty() {
            ui.label(key_ref("media_lab.no_voices"));
            return Ok(());
        }
        let mut dirty = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(key_ref("media_lab.target"));
            dirty |= ui
                .add(
                    egui::DragValue::new(&mut self.goal)
                        .range(-36.0..=-10.0)
                        .speed(0.1)
                        .fixed_decimals(1)
                        .suffix(" dBFS"),
                )
                .changed();
            ui.label(key_ref("media_lab.peak"));
            dirty |= ui
                .add(
                    egui::DragValue::new(&mut self.cap)
                        .range(-9.0..=-0.1)
                        .speed(0.1)
                        .fixed_decimals(1)
                        .suffix(" dBFS"),
                )
                .changed();
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .desired_width(168.)
                    .hint_text(key_ref("media_lab.filter_actor")),
            );
        });
        let q = self.filter.trim().to_lowercase();
        let filtered: Vec<_> = report
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                (q.is_empty()
                    || format!(
                        "{} {} {} {}",
                        r.file.name, r.file.id, r.file.actor, r.file.file
                    )
                    .to_lowercase()
                    .contains(&q))
                .then_some(i)
            })
            .collect();
        let mut listen_row = None;
        ui.horizontal_wrapped(|ui| {
            for (label, pick) in [
                ("media_lab.select_filtered", true),
                ("media_lab.uncheck", false),
            ] {
                if ui.small_button(key_ref(label)).clicked() {
                    for i in &filtered {
                        let row = &mut report.rows[*i];
                        row.picked = pick && row.measurement.is_ok() && !row.file.placeholder();
                    }
                    dirty = true;
                }
            }
            ui.weak(key_ref("media_lab.levels"));
        });
        egui::ScrollArea::vertical()
            .id_salt("levels")
            .max_height(278.)
            .auto_shrink([false, true])
            .show_rows(ui, 43., filtered.len(), |ui, range| {
                for i in range {
                    let row = &mut report.rows[filtered[i]];
                    ui.push_id(&row.file.path, |ui| {
                        ui.horizontal(|ui| {
                            let valid = row.measurement.is_ok() && !row.file.placeholder();
                            dirty |= ui
                                .add_enabled(valid, egui::Checkbox::without_text(&mut row.picked))
                                .changed();
                            let width = (ui.available_width() - 325.).clamp(70., 360.);
                            ui.add_sized([width, 32.], egui::Label::new(&row.file.name).truncate())
                                .on_hover_text(row.file.label());
                            if let Ok(m) = &row.measurement {
                                let gain = m.gain(self.goal, self.cap);
                                ui.monospace(format!(
                                    "{:.1} / {:.1} / {:+.1}",
                                    m.rms, m.peak, gain
                                ))
                                .on_hover_text(format!(
                                    "{:.2} s · {} Hz · {} ch",
                                    m.seconds(),
                                    m.rate,
                                    m.channels
                                ));
                                if ui.small_button(key_ref("media_lab.original")).clicked() {
                                    listen_row = Some((filtered[i], false));
                                }
                                if ui
                                    .add_enabled(
                                        !dirty
                                            && self.ready.as_ref().is_some_and(|r| {
                                                r.selected.contains(&row.file.path)
                                            }),
                                        egui::Button::new(key_ref("media_lab.adjusted")).small(),
                                    )
                                    .clicked()
                                {
                                    listen_row = Some((filtered[i], true));
                                }
                            } else if let Err(e) = &row.measurement {
                                ui.add(egui::Label::new(e).truncate()).on_hover_text(e);
                            }
                        });
                    });
                }
            });
        if dirty {
            self.ready = None;
            player.stop();
        }
        if let Some((row, after)) = listen_row {
            listen(
                app,
                &report.rows[row].file,
                if after { self.ready.as_ref() } else { None },
                player,
            )?;
        }
        let count = report.rows.iter().filter(|r| r.picked).count();
        let mut commit = false;
        ui.horizontal_wrapped(|ui| -> Result<()> {
            ui.label(format!(
                "{} {}/{}",
                key_ref("media_lab.checked"),
                count,
                report.rows.len()
            ));
            let label = key_ref("media_lab.prepare_preview");
            if ui
                .add_enabled(
                    count != 0,
                    if self.ready.is_none() {
                        chrome::primary(ui, label)
                    } else {
                        egui::Button::new(label)
                    },
                )
                .clicked()
            {
                let items = report
                    .rows
                    .iter()
                    .filter(|r| r.picked)
                    .filter_map(|r| {
                        let m = *r.measurement.as_ref().ok()?;
                        Some((r.file.clone(), m, m.gain(self.goal, self.cap)))
                    })
                    .collect();
                let base = report.base.clone();
                self.ready = None;
                message.clear();
                self.job = Some(Job::spawn(ui.ctx(), move |flag| {
                    Ok(Outcome::Rendered(render(base, items, flag)?))
                })?);
            }
            if let Some(ready) = &self.ready {
                ui.label(format!(
                    "{} {} · {:+.2} MiB",
                    ready.selected.len(),
                    key_ref("media_lab.changed_count"),
                    ready.delta as f64 / 1048576.
                ));
                commit = ui
                    .add(chrome::primary(ui, key_ref("media_lab.apply_levels")))
                    .clicked();
            }
            Ok(())
        })
        .inner?;
        if commit {
            player.stop();
            if let Some(next) = &self.ready {
                next.commit(app, &report.base)?;
                *message = format!(
                    "{} · {}",
                    key_ref("media_lab.adjusted_undo"),
                    next.selected.len()
                );
            }
            self.ready = None;
            self.report = None;
        }
        Ok(())
    }
}

/// Metadata is sufficient for most WAVs. Some Ogg streams omit a duration,
/// so fall back to a bounded cancellable scan for those clips only.
pub(super) fn duration(asset: &Asset, flag: &AtomicBool) -> Result<f64> {
    running(flag)?;
    let reader = decoder(asset, None)?;
    ensure!(
        reader.channels() > 0 && reader.sample_rate() > 0,
        "{}",
        key_ref("media_lab.audio_format")
    );
    if let Some(d) = reader.total_duration().filter(|d| !d.is_zero()) {
        return Ok(d.as_secs_f64());
    }
    let per_second = f64::from(reader.channels()) * f64::from(reader.sample_rate());
    let mut samples = 0u64;
    for value in reader {
        if samples % 16384 == 0 {
            running(flag)?;
        }
        ensure!(
            value.is_finite() && samples < MAX_SAMPLES,
            "{}",
            key_ref("media_lab.unknown_duration")
        );
        samples += 1;
    }
    asset.validate_source()?;
    ensure!(samples > 0, "{}", key_ref("media_lab.partial_audio"));
    Ok(samples as f64 / per_second)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    fn sample(amp: i16, channels: u16) -> Asset {
        let mut dst = Cursor::new(Vec::new());
        let spec = hound::WavSpec {
            channels,
            sample_rate: 24000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut wav = hound::WavWriter::new(&mut dst, spec).unwrap();
        for i in 0..24_000 {
            let y = if !(6000..18_000).contains(&i) {
                0
            } else if i % 2 == 0 {
                amp
            } else {
                -amp
            };
            for _ in 0..channels {
                wav.write_sample(y).unwrap();
            }
        }
        wav.finalize().unwrap();
        dst.into_inner().into()
    }
    #[test]
    fn voice_meter_excludes_silence_respects_headroom_and_preserves_duration() {
        let flag = AtomicBool::new(false);
        for (amp, ch) in [(1450, 1), (12_000, 2)] {
            let a = sample(amp, ch);
            let m = meter(&a, &flag).unwrap();
            assert_eq!(m.channels, ch);
            assert!((m.rms - m.peak).abs() < 0.1);
            let gain = m.gain(-18., -1.);
            let out = level(&a, m, gain, &flag).unwrap();
            let n = meter(&out, &flag).unwrap();
            assert_eq!(n.channels, ch);
            assert!((n.rms + 18.).abs() < 0.01 && n.peak <= -1.);
            assert_eq!(n.count, m.count);
            assert!((n.seconds() - 1.).abs() < 1e-6);
        }
        assert!(meter(&sample(0, 1), &flag).is_err());
        assert!(meter(&Asset::from(vec![0, 1, 2]), &flag).is_err());
        let transient = Meter {
            channels: 1,
            rate: 44100,
            count: 1000,
            rms: -32.,
            peak: -2.,
        };
        assert_eq!(transient.gain(-18., -1.), 1.);
    }
    #[test]
    fn invalid_or_cancelled_audio_batch_never_replaces_an_asset() {
        let a = sample(2000, 1);
        let cancel = AtomicBool::new(false);
        let stats = meter(&a, &cancel).unwrap();
        assert!(level(&a, stats, 99., &cancel).is_err());
        assert!(level(&a, stats, 0., &AtomicBool::new(true)).is_err());
        assert!(meter(&a, &cancel).is_ok());
    }
    #[test]
    fn cancelled_corrupt_or_oversize_previews_remove_every_partial_wav() {
        let dir = tempfile::tempdir().unwrap();
        let a = sample(2600, 2);
        let playing = AtomicBool::new(false);
        let cancelled = AtomicBool::new(true);
        let stats = meter(&a, &playing).unwrap();
        let mut bytes = a.read().unwrap().into_owned();
        bytes.truncate(bytes.len() - 21);
        let truncated = Asset::from(bytes);
        let invalid = Asset::from(b"RIFF1234WAVE".to_vec());
        assert!(meter(&truncated, &playing).is_err());
        assert!(check_audio(&invalid, Path::new("bad.wav")).is_err());
        assert!(check_audio(&a, Path::new("wrong.ogg")).is_err());
        for (source, measurement, gain, flag) in [
            (&a, stats, 0., &cancelled),
            (&a, stats, 99., &playing),
            (&truncated, stats, 0., &playing),
            (
                &a,
                Meter {
                    count: MAX_SAMPLES + 1,
                    ..stats
                },
                0.,
                &playing,
            ),
            (
                &a,
                Meter {
                    count: stats.count - 2,
                    ..stats
                },
                0.,
                &playing,
            ),
        ] {
            let file = NamedTempFile::new_in(dir.path()).unwrap();
            let path = file.path().to_owned();
            assert!(level_into(source, measurement, gain, flag, file).is_err());
            assert!(!path.exists());
        }
        assert!(std::fs::read_dir(dir.path()).unwrap().next().is_none());
    }

    #[test]
    fn changed_original_cannot_be_overwritten_by_an_earlier_preview() {
        let mut app = super::super::tests::fixture(&egui::Context::default());
        let dir = tempfile::tempdir().unwrap();
        let disk = dir.path().join("actor.wav");
        std::fs::write(&disk, sample(1200, 2).read().unwrap()).unwrap();
        let asset = Asset::from_file("actor.wav", &disk).unwrap();
        let flag = AtomicBool::new(false);
        let m = meter(&asset, &flag).unwrap();
        let meta = json!({"schema":1,"type":"audio","id":"demo.actor","name":"actor",
            "audio_kind":"sound","character":"player","files":{"main":"actor.wav"}});
        assets::insert(
            &mut app.project.assets,
            meta,
            BTreeMap::from([("actor.wav".into(), asset)]),
        )
        .unwrap();
        app.track();
        app.flush();
        let base = app.project.assets.clone();
        let mut index = Index::default();
        index.sync(&base);
        let item = (index.files[0].clone(), m, m.gain(-18., -1.));
        let preview = render(base.clone(), vec![item], &flag).unwrap();
        std::fs::write(&disk, b"new revision").unwrap();
        assert!(preview.commit(&mut app, &base).is_err());
        assert!(app.project.assets.same_index(&base));
        assert_eq!(std::fs::read(&disk).unwrap(), b"new revision");
    }

    #[test]
    fn preview_prepares_two_adjusted_voices_leaves_an_effect_untouched_and_roundtrips() {
        let mut app = super::super::tests::fixture(&egui::Context::default());
        for (name, amp, speaker) in [
            ("low", 1450, true),
            ("high", 12000, false),
            ("other", 4100, false),
        ] {
            let mut meta = json!({"schema":1,"type":"audio","id":format!("demo.{name}"),"name":name,"audio_kind":"sound","files":{"main":"clip.wav"}});
            if speaker {
                meta["character"] = json!("player");
            }
            assets::insert(
                &mut app.project.assets,
                meta,
                BTreeMap::from([("clip.wav".into(), sample(amp, 1))]),
            )
            .unwrap();
        }
        app.project.stories.get_mut("main").unwrap()["nodes"][0] = json!({
            "id":"line","type":"say","character":"player","voice":"user:demo.high","text":"测试"
        });
        app.track();
        app.flush();
        let original = app.project.clone();
        let mut index = Index::default();
        index.sync(&app.project.assets);
        let flag = AtomicBool::new(false);
        let report = measure(index.files.clone(), &app.last, false, &flag).unwrap();
        assert_eq!(report.rows.len(), 2);
        let selected = report
            .rows
            .iter()
            .map(|r| {
                let meter = *r.measurement.as_ref().unwrap();
                (r.file.clone(), meter, meter.gain(-18., -1.))
            })
            .collect();
        let preview = render(report.base.clone(), selected, &flag).unwrap();
        assert_eq!(preview.selected.len(), 2);
        assert_eq!(app.project, original);
        let mut player = crate::audio::Player::preparer();
        listen(&mut app, &report.rows[0].file, Some(&preview), &mut player).unwrap();
        let file = player.prepared_file().unwrap();
        let bytes = std::fs::read(file).unwrap();
        assert!((meter(&Asset::from(bytes), &flag).unwrap().rms + 18.).abs() < 0.02);
        player.stop();
        preview.commit(&mut app, &report.base).unwrap();
        let path = report.rows[0].file.path.clone();
        assert!(app.project.assets[&path].resident().is_none());
        let adjusted = app.project.assets[&path].revision();
        drop(preview);
        app.undo();
        assert_eq!(app.project, original);
        app.redo();
        assert_eq!(app.project.assets[&path].revision(), adjusted);
        assert!((meter(&app.project.assets[&path], &flag).unwrap().rms + 18.).abs() < 0.02);
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("voices");
        app.project.save_to(&root).unwrap();
        let next = Project::open(&root).unwrap();
        for row in &report.rows {
            let m = meter(&next.assets[&row.file.path], &flag).unwrap();
            assert!((m.rms + 18.).abs() < 0.02);
        }
        let fx = "assets/user/audio/demo.other/clip.wav";
        assert!(next.assets[fx].read().unwrap() == original.assets[fx].read().unwrap());
        assert_eq!(next.stories["main"]["nodes"][0]["voice"], "user:demo.high");
    }
}
