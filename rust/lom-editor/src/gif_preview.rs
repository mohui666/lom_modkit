use eframe::egui;
use lom_core::gif_image;
use std::{
    sync::{mpsc, Arc},
    time::Duration,
};

type Pixels = Arc<egui::ColorImage>;

fn color(pixels: &image::RgbaImage) -> Pixels {
    Arc::new(egui::ColorImage::from_rgba_unmultiplied(
        [pixels.width() as usize, pixels.height() as usize],
        pixels.as_raw(),
    ))
}

// Long GIFs keep a single job in flight. Inactive previews stop their worker
// and release the decoder canvas even if the texture remains in the LRU cache.
struct Worker {
    request: mpsc::SyncSender<(usize, egui::Context)>,
    ready: mpsc::Receiver<(usize, Option<Pixels>)>,
    pending: bool,
}

impl Worker {
    fn start(bytes: Arc<[u8]>, side: u32) -> Option<Self> {
        let (request, jobs) = mpsc::sync_channel::<(usize, egui::Context)>(1);
        let (complete, ready) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("gif-preview".into())
            .spawn(move || {
                let mut stream = gif_image::Stream::new(bytes).ok();
                while let Ok((index, ctx)) = jobs.recv_timeout(Duration::from_secs(4)) {
                    let pixels = stream
                        .as_mut()
                        .and_then(|s| s.frame(index).ok())
                        .map(|frame| color(gif_image::thumbnail(frame, side).buffer()));
                    if complete.send((index, pixels)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            })
            .ok()?;
        Some(Self {
            request,
            ready,
            pending: false,
        })
    }
}

struct Streaming {
    data: Arc<[u8]>,
    side: u32,
    worker: Option<Worker>,
    failed: bool,
}

impl Streaming {
    fn update(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        displayed: &mut usize,
        first: &Pixels,
    ) -> Option<Pixels> {
        if self.failed {
            return None;
        }
        let mut output = None;
        if let Some(worker) = &mut self.worker {
            match worker.ready.try_recv() {
                Ok((frame, Some(pixels))) => {
                    worker.pending = false;
                    if index != *displayed {
                        *displayed = frame;
                        output = Some(pixels);
                    }
                }
                Ok((_, None)) => {
                    self.failed = true;
                    self.worker = None;
                    return None;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.worker = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if index == *displayed {
            return output;
        }
        if index == 0 {
            *displayed = 0;
            return Some(first.clone());
        }
        if self.worker.is_none() {
            self.worker = Worker::start(self.data.clone(), self.side);
        }
        if let Some(worker) = &mut self.worker {
            if !worker.pending {
                if worker.request.try_send((index, ctx.clone())).is_ok() {
                    worker.pending = true;
                } else {
                    self.worker = None;
                    ctx.request_repaint();
                }
            }
        }
        output
    }
}

pub(crate) struct Player {
    pub(crate) source_size: [usize; 2],
    frames: Vec<Pixels>,
    stream: Option<Streaming>,
    ends: Vec<f64>,
    loops: u32,
    started: Option<f64>,
    displayed: usize,
}

impl Player {
    pub(crate) fn load(bytes: &[u8], side: u32) -> image::ImageResult<(Self, image::RgbaImage)> {
        let timing = gif_image::timing(bytes)?;
        let (frames, stream, first) = if timing.stream() {
            let first = gif_image::thumbnail(gif_image::first_frame(bytes)?, side).into_buffer();
            let stream = Streaming {
                data: bytes.into(),
                side,
                worker: None,
                failed: false,
            };
            (vec![color(&first)], Some(stream), first)
        } else {
            let decoded = gif_image::decode(bytes, Some(side))?;
            let frames = decoded.frames.iter().map(|f| color(f.buffer())).collect();
            (
                frames,
                None,
                decoded.frames.into_iter().next().unwrap().into_buffer(),
            )
        };
        let mut end = 0u64;
        let ends = timing
            .delays_cs
            .iter()
            .map(|&delay| {
                end += u64::from(delay);
                end as f64 / 100.0
            })
            .collect();
        Ok((
            Self {
                source_size: [timing.width as usize, timing.height as usize],
                frames,
                stream,
                ends,
                loops: timing.loops,
                started: None,
                displayed: 0,
            },
            first,
        ))
    }

    pub(crate) fn first(&self) -> Pixels {
        self.frames[0].clone()
    }

    pub(crate) fn bytes(&self) -> usize {
        let frames = self.frames.len() * self.frames[0].pixels.len() * 4;
        let working = self.stream.as_ref().map_or(0, |s| {
            s.data.len() + self.source_size[0] * self.source_size[1] * 8
        });
        frames + self.ends.len() * size_of::<f64>() + working
    }

    pub(crate) fn update(&mut self, ctx: &egui::Context) -> Option<Pixels> {
        if self.ends.len() == 1 {
            return None;
        }
        let now = ctx.input(|input| input.time);
        let elapsed = (now - *self.started.get_or_insert(now)).max(0.0);
        let last = self.ends.len() - 1;
        let duration = self.ends[last];
        let index = if self.loops != 0 && elapsed >= duration * f64::from(self.loops) {
            last
        } else {
            let position = elapsed % duration;
            let index = self.ends.partition_point(|end| *end <= position).min(last);
            ctx.request_repaint_after(Duration::from_secs_f64(self.ends[index] - position));
            index
        };
        if let Some(stream) = &mut self.stream {
            return stream.update(ctx, index, &mut self.displayed, &self.frames[0]);
        }
        if index == self.displayed {
            return None;
        }
        self.displayed = index;
        self.frames.get(index).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streamed_cg_requests_are_bounded_and_redraw_after_the_final_delay() {
        let mut bytes = include_bytes!(
            "../../../samples/showcase3/assets/user/image/showcase.gif_lantern/lantern.gif"
        )
        .to_vec();
        bytes[6..8].copy_from_slice(&1050u16.to_le_bytes());
        bytes[8..10].copy_from_slice(&1050u16.to_le_bytes());
        let (mut player, _) = Player::load(&bytes, 256).unwrap();
        assert!(player.stream.is_some());
        assert_eq!(player.frames.len(), 1);
        assert!(player.bytes() < 12 * 1024 * 1024);
        let ctx = egui::Context::default();
        let first = player.first();
        let mut paint = |time| {
            let mut result = None;
            let _ = ctx.run(
                egui::RawInput {
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| result = player.update(ctx),
            );
            result
        };
        assert!(paint(1.0).is_none());
        let start = std::time::Instant::now();
        let next = loop {
            if let Some(frame) = paint(1.34) {
                break frame;
            }
            assert!(start.elapsed() < Duration::from_secs(15));
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_ne!(next.pixels, first.pixels);
        assert_eq!(paint(1.56).unwrap().pixels, first.pixels);
    }

    #[test]
    fn gif_preview_updates_at_the_decoded_frame_boundaries_and_loops() {
        let bytes = include_bytes!(
            "../../../samples/showcase3/assets/user/image/showcase.gif_lantern/lantern.gif"
        );
        let (mut player, _) = Player::load(bytes, 512).unwrap();
        let first = player.first();
        let ctx = egui::Context::default();
        let mut updated = None;
        let mut paint_at = |time| {
            let _ = ctx.run(
                egui::RawInput {
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    updated = player.update(ctx);
                },
            );
            updated.take()
        };
        assert!(paint_at(1.0).is_none());
        assert!(paint_at(1.1).is_none());
        assert_ne!(paint_at(1.13).unwrap().pixels, first.pixels);
        assert_eq!(paint_at(1.56).unwrap().pixels, first.pixels);
    }
}
