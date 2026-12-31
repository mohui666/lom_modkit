//! Decode the next captured frame while the current one is on screen.
use super::*;

fn decode(file: &Path, expected: [usize; 2], limit: usize) -> anyhow::Result<assets::Pixels> {
    anyhow::ensure!(
        expected.iter().all(|side| *side <= limit),
        crate::i18n::key("editor.preview.frame_too_large")
    );
    let image = image::ImageReader::open(file)?
        .with_guessed_format()?
        .into_decoder()?;
    let (width, height) = image::ImageDecoder::dimensions(&image);
    anyhow::ensure!(
        [width as usize, height as usize] == expected,
        crate::i18n::key("editor.preview.frame_size_mismatch")
    );
    let image = image::DynamicImage::from_decoder(image)?.into_rgba8();
    let opaque = effects::visible_bounds(&image);
    // RGB at alpha=0 carries additive light. Never premultiply again.
    let image = egui::ColorImage::from_rgba_premultiplied(expected, image.as_raw());
    Ok(assets::Pixels {
        image: Arc::new(image),
        filter: None,
        opaque,
        source_size: expected,
        gif: None,
    })
}

fn key(filter: &filters::Settings, frame: &effects::Frame) -> String {
    filter.cache_key(&format!("effect-frame:{}", frame.file.display()))
}

impl Preview {
    pub(super) fn effect_texture(
        &mut self,
        ctx: &egui::Context,
        frame: &effects::Frame,
        expected: [usize; 2],
    ) -> Option<(TextureHandle, Rect)> {
        let key = key(&self.camera_filter, frame);
        self.tick += 1;
        if let Some(cached) = self.cached_texture(ctx, &key) {
            return Some(cached);
        }
        // Never substitute a stale frame. Cold seeks, exports and missed
        // predictions still load the exact sample chosen by the timeline.
        let loaded = self
            .image_loader
            .as_mut()
            .and_then(|l| l.effects.remove(&key))
            .and_then(|job| job.try_recv().ok())
            .unwrap_or_else(|| decode(&frame.file, expected, ctx.input(|i| i.max_texture_side)));
        match loaded {
            Ok(pixels) => {
                let opaque = pixels.opaque;
                Some((self.cache_texture(ctx, key, pixels), opaque))
            }
            Err(error) => {
                self.effect_library_error = Some(format!("{}: {error:#}", frame.file.display()));
                None
            }
        }
    }

    pub(super) fn prefetch_effects(
        &mut self,
        ctx: &egui::Context,
        library: Option<&effects::Library>,
        items: &Value,
    ) {
        let Some(loader) = &mut self.image_loader else {
            return;
        };
        let Some(library) = library
            .filter(|_| !self.layout_mode && !self.stage_only && !self.effect_clock.paused())
        else {
            loader.effects.clear();
            return;
        };
        // At most two pending results and 32 MiB outside the texture LRU.
        // A filtered frame holds at most five copies, including its output.
        let size = library.size;
        let copies = if self.camera_filter == filters::Settings::default() {
            1
        } else {
            5
        };
        let cost = size[0].saturating_mul(size[1]).saturating_mul(4 * copies);
        let count = ((32 * 1024 * 1024) / cost.max(1)).min(2);
        let mut next = BTreeMap::new();
        for item in items.as_array().into_iter().flatten() {
            if next.len() >= count {
                break;
            }
            let Some(frame) = library.next_frame(item) else {
                continue;
            };
            let key = key(&self.camera_filter, frame);
            if self.cache.contains_key(&key) || next.contains_key(&key) {
                continue;
            }
            if let Some(task) = loader.effects.remove(&key) {
                next.insert(key, task);
                continue;
            }
            let file = frame.file.clone();
            let limit = ctx.input(|i| i.max_texture_side);
            let settings = self.camera_filter.clone();
            if let Ok(Some(task)) = crate::workers::Lane::Images.submit(ctx, move || {
                decode(&file, size, limit).map(|pixels| pixels.filtered(&settings))
            }) {
                next.insert(key, task);
            }
        }
        loader.effects = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn interactive_prediction_decodes_only_the_next_sample_and_drops_stale_work() {
        let dir = tempfile::tempdir().unwrap();
        let mut frames = vec![];
        for (i, name) in ["a.png", "b.png", "c.png"].into_iter().enumerate() {
            image::RgbaImage::from_pixel(2, 1, image::Rgba([i as u8, 10, 20, 0]))
                .save(dir.path().join(name))
                .unwrap();
            frames.push(json!({"file":name, "time":i}));
        }
        std::fs::write(
            dir.path().join("effect_map.json"),
            json!({
                "format":1,"source":"game-render","width":2,"height":1,
                "world_width":19.2,"world_height":10.8,"alpha_mode":"premultiplied",
                "effects":{"Glow_001":{"frames":frames, "preview_time":0,
                    "duration":3,"looping":false,"complete":true}}
            })
            .to_string(),
        )
        .unwrap();
        let library = effects::Library::load(dir.path()).unwrap();
        let ctx = egui::Context::default();
        let mut view = Preview::new(dir.path());
        let snapshot = Arc::new(lom_core::project::Assets::new());
        view.prepare_images(&snapshot, true);
        let items = |age| json!([{"name":"Glow_001","age":age}]);
        let deadline = Instant::now() + Duration::from_secs(5);
        let next = loop {
            view.prefetch_effects(&ctx, Some(&library), &items(0.5));
            let pending = &mut view.image_loader.as_mut().unwrap().effects;
            assert!(
                view.cache.is_empty(),
                "preloading must not upload on the worker"
            );
            if let Some((key, task)) = pending.first_key_value() {
                assert!(key.ends_with("b.png"));
                if let Ok(decoded) = task.try_recv() {
                    break decoded.unwrap();
                }
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(next.image.pixels[0].to_array(), [1, 10, 20, 0]);
        loop {
            view.prefetch_effects(&ctx, Some(&library), &items(1.5));
            let pending = &view.image_loader.as_ref().unwrap().effects;
            if let Some((key, _)) = pending.first_key_value() {
                assert_eq!(pending.len(), 1);
                assert!(key.ends_with("c.png"));
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        view.prefetch_effects(&ctx, Some(&library), &items(2.5));
        assert!(view.image_loader.as_ref().unwrap().effects.is_empty());
        assert!(decode(&dir.path().join("b.png"), [1, 2], 16).is_err());
        assert!(decode(&dir.path().join("b.png"), [2, 1], 1).is_err());
    }
}
