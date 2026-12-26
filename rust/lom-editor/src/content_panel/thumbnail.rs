//! The asset inspector never reads or decodes an image on the UI thread.
//! Limit outstanding work even when scrolling through a large folder or
//! playing a 60 fps skill. Upload textures only on the owning egui context.
use crate::{gif_preview::Player, i18n::key};
use anyhow::{ensure, Result};
use eframe::egui;
use lom_core::project::Asset;
use std::{
    collections::VecDeque,
    sync::{mpsc, Arc, OnceLock},
    time::Duration,
};

const LONG_EDGE: u32 = 768;
const SKILL_EDGE: u32 = 384;
const MAX_TEXTURE_BYTES: usize = 16 * 1024 * 1024;
const MAX_ENTRIES: usize = 32;

struct Image {
    pixels: Arc<egui::ColorImage>,
    gif: Option<Player>,
}

fn decode(asset: &Asset, ext: &str, side: u32) -> Result<Image> {
    ensure!(
        (1..=256 * 1024 * 1024).contains(&asset.len()),
        "{}",
        key("media_lab.size_limit")
    );
    let bytes = asset.read()?;
    if lom_core::gif_image::is_gif(&bytes) {
        let (gif, _) = Player::load(&bytes, side.min(512))?;
        return Ok(Image {
            pixels: gif.first(),
            gif: Some(gif),
        });
    }
    let input = crate::workspace::media_lab::decode_content_image(&bytes, ext)?;
    // Never upscale a small inventory icon while generating its thumbnail.
    let pixels = if input.width().max(input.height()) <= side {
        input.into_rgba8()
    } else {
        input.thumbnail(side, side).into_rgba8()
    };
    let size = [pixels.width() as usize, pixels.height() as usize];
    Ok(Image {
        pixels: Arc::new(egui::ColorImage::from_rgba_unmultiplied(
            size,
            pixels.as_raw(),
        )),
        gif: None,
    })
}

struct Request {
    asset: Asset,
    ext: String,
    side: u32,
    ctx: egui::Context,
    result: mpsc::SyncSender<Result<Image>>,
}

fn send(request: Request) -> Result<bool> {
    static WORKER: OnceLock<Option<mpsc::SyncSender<Request>>> = OnceLock::new();
    let tx = WORKER.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<Request>(4);
        std::thread::Builder::new()
            .name("lom-asset-thumbnails".into())
            .spawn(move || {
                for req in rx {
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        decode(&req.asset, &req.ext, req.side)
                    }))
                    .unwrap_or_else(|_| Err(anyhow::anyhow!(key("media_lab.image_invalid"))));
                    if req.result.send(result).is_ok() {
                        req.ctx.request_repaint();
                    }
                }
            })
            .ok()
            .map(|_| tx)
    });
    let worker = tx
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!(key("media_lab.image_invalid")))?;
    match worker.try_send(request) {
        Ok(()) => Ok(true),
        Err(mpsc::TrySendError::Full(_)) => Ok(false),
        Err(mpsc::TrySendError::Disconnected(_)) => {
            Err(anyhow::anyhow!(key("media_lab.image_invalid")))
        }
    }
}
struct Ready {
    revision: u64,
    texture: egui::TextureHandle,
    player: Option<Player>,
    cost: usize,
}
#[derive(Default)]
pub(super) struct Cache {
    requested_side: Option<u32>,
    entries: VecDeque<Ready>,
    pending: Option<(u64, mpsc::Receiver<Result<Image>>)>,
    failed: Option<(u64, String)>,
    bytes: usize,
}
impl Cache {
    pub(super) fn pending(&mut self, ctx: &egui::Context) -> bool {
        let was_pending = self.pending.is_some();
        self.poll(ctx);
        // A completed upload needs a full layout and paint pass before capture.
        was_pending
    }
    pub(super) fn clear(&mut self) {
        // In-flight decoding is bounded independently. A later selection
        // never sees its result: lookup requires the exact asset identity.
        self.pending = None;
        self.entries.clear();
        self.failed = None;
        self.bytes = 0;
    }
    fn poll(&mut self, ctx: &egui::Context) {
        let Some((id, rx)) = self.pending.take() else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(reply) => reply,
            Err(mpsc::TryRecvError::Empty) => {
                self.pending = Some((id, rx));
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(anyhow::anyhow!(key("media_lab.image_invalid")))
            }
        };
        match result {
            Err(e) => self.failed = Some((id, e.to_string())),
            Ok(decoded) => {
                let cost = decoded.pixels.pixels.len() * 4;
                // A GIF can own an independent frame decoder in addition to its
                // texture. Keep at most one of those readers in the inspector.
                if decoded.gif.is_some() || self.entries.iter().any(|v| v.player.is_some()) {
                    self.clear();
                }
                while self.entries.len() >= MAX_ENTRIES || self.bytes + cost > MAX_TEXTURE_BYTES {
                    let Some(last) = self.entries.pop_back() else {
                        break;
                    };
                    self.bytes -= last.cost;
                }
                self.bytes += cost;
                self.entries.push_front(Ready {
                    revision: id,
                    texture: ctx.load_texture(
                        format!("content-{id}"),
                        egui::ImageData::Color(decoded.pixels),
                        egui::TextureOptions::LINEAR,
                    ),
                    player: decoded.gif,
                    cost,
                });
            }
        }
    }
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        asset: &Asset,
        name: &str,
        kind: &str,
        playing: bool,
    ) {
        let side = match kind {
            "item" => (114.0 * ui.ctx().pixels_per_point())
                .ceil()
                .clamp(114., 456.) as u32,
            "skill" => SKILL_EDGE,
            _ => LONG_EDGE,
        };
        if self
            .requested_side
            .replace(side)
            .is_some_and(|previous| previous != side)
        {
            self.clear();
        }
        let id = asset.revision();
        self.poll(ui.ctx());
        if let Some((_, message)) = self.failed.as_ref().filter(|(v, _)| *v == id) {
            ui.colored_label(ui.visuals().error_fg_color, key("media_lab.image_invalid"))
                .on_hover_text(message);
            return;
        }
        let index = self.entries.iter().position(|v| v.revision == id);
        if let Some(index) = index {
            if index > 0 {
                if let Some(found) = self.entries.remove(index) {
                    self.entries.push_front(found);
                }
            }
        } else if self.pending.is_none() {
            let ext = std::path::Path::new(name)
                .extension()
                .and_then(|v| v.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let (tx, rx) = mpsc::sync_channel(1);
            match send(Request {
                asset: asset.clone(),
                ext,
                ctx: ui.ctx().clone(),
                side,
                result: tx,
            }) {
                Ok(true) => self.pending = Some((id, rx)),
                Ok(false) => ui.ctx().request_repaint_after(Duration::from_millis(50)),
                Err(e) => {
                    self.failed = Some((id, e.to_string()));
                    ui.ctx().request_repaint();
                }
            }
        }
        ui.vertical_centered(|ui| {
            if let Some(ready) = self
                .entries
                .front_mut()
                .filter(|entry| entry.revision == id || playing)
            {
                if let Some(pixels) = ready.player.as_mut().and_then(|gif| gif.update(ui.ctx())) {
                    ready
                        .texture
                        .set(egui::ImageData::Color(pixels), egui::TextureOptions::LINEAR);
                }
                ui.add(
                    egui::Image::new(&ready.texture)
                        .max_width(ui.available_width())
                        .max_height(if kind == "item" { 114. } else { 245. }),
                );
            } else {
                ui.spinner();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn icon(w: u32, h: u32) -> Asset {
        let mut png = std::io::Cursor::new(Vec::new());
        let image = image::RgbaImage::from_pixel(w, h, image::Rgba([240, 117, 88, 128]));
        image.write_to(&mut png, image::ImageFormat::Png).unwrap();
        Asset::from(png.into_inner())
    }

    #[test]
    fn thumbnail_keeps_alpha_and_never_upscales_the_file() {
        let small = decode(&icon(6, 3), "png", 40).unwrap();
        assert_eq!(small.pixels.size, [6, 3]);
        assert_eq!(small.pixels.pixels[0].a(), 128);
        assert_eq!(
            decode(&icon(180, 90), "png", 40).unwrap().pixels.size,
            [40, 20]
        );
        assert!(decode(&Asset::from(vec![0, 1, 2]), "png", 64).is_err());
    }

    #[test]
    fn selection_rejects_stale_results_and_does_not_retry_bad_files_each_frame() {
        let ctx = egui::Context::default();
        let mut cache = Cache::default();
        let draw = |cache: &mut Cache, asset: &Asset| {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default()
                    .show(ctx, |ui| cache.show(ui, asset, "icon.png", "item", false));
            });
        };
        let wait = |cache: &mut Cache| {
            let start = std::time::Instant::now();
            while cache.pending(&ctx) {
                assert!(start.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        let previous = icon(12, 18);
        draw(&mut cache, &previous);
        cache.clear();
        let bad = Asset::from(vec![0, 255, 64]);
        draw(&mut cache, &bad);
        wait(&mut cache);
        assert_eq!(cache.failed.as_ref().map(|v| v.0), Some(bad.revision()));
        draw(&mut cache, &bad);
        assert!(cache.pending.is_none() && cache.entries.is_empty());
        for i in 0..MAX_ENTRIES + 2 {
            let current = icon(12 + i as u32, 7);
            draw(&mut cache, &current);
            wait(&mut cache);
            let first = cache.entries.front().unwrap();
            assert_eq!(first.revision, current.revision());
            assert_eq!(first.texture.size(), [12 + i, 7]);
            assert!(cache.bytes <= MAX_TEXTURE_BYTES);
            assert!(cache
                .entries
                .iter()
                .all(|v| v.revision != previous.revision()));
        }
        assert_eq!(cache.entries.len(), MAX_ENTRIES);
        cache.clear();
        assert_eq!(cache.bytes, 0);
    }
}
