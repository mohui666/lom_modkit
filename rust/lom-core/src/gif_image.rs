//! Shared GIF canvas composition for import, preview, and the Windows Host.
use image::{
    codecs::gif::GifDecoder, metadata::LoopCount, AnimationDecoder, Frame, Frames, ImageDecoder,
    ImageError, ImageResult, Limits,
};
use std::{io::Cursor, sync::Arc};

// GIF compression can represent many full-size canvases in a small input file.
// The legacy all-frames decoder and each streaming decode retain their own
// working-set limit. Separately bound total work and timing-table allocation.
const MAX_RGBA_BYTES: u64 = 256 * 1024 * 1024;
const MAX_PLAYBACK_BYTES: u64 = 32 * 1024 * 1024 * 1024;
const MAX_FRAMES: usize = 1_000_000;
const CACHE_BYTES: u64 = 16 * 1024 * 1024;

/// Compressed input is scanned once for playback timing, without unpacking
/// pixels. A long animation keeps a single decoder instead of a frame array.
pub struct Timing {
    pub width: u32,
    pub height: u32,
    pub loops: u32,
    pub delays_cs: Vec<u16>,
}

impl Timing {
    pub fn canvas_bytes(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height) * 4
    }

    fn total_bytes(&self) -> u64 {
        self.canvas_bytes()
            .saturating_mul(self.delays_cs.len() as u64)
    }

    pub fn stream(&self) -> bool {
        self.total_bytes() > CACHE_BYTES
    }

    pub fn needs_new_host(&self) -> bool {
        self.total_bytes() > MAX_RGBA_BYTES
    }
}

fn gif_error(error: gif::DecodingError) -> ImageError {
    ImageError::Decoding(image::error::DecodingError::new(
        image::ImageFormat::Gif.into(),
        error,
    ))
}

pub fn timing(bytes: &[u8]) -> ImageResult<Timing> {
    let mut options = gif::DecodeOptions::new();
    options.skip_frame_decoding(true);
    let mut reader = options.read_info(Cursor::new(bytes)).map_err(gif_error)?;
    let loops = match reader.repeat() {
        gif::Repeat::Infinite => 0,
        gif::Repeat::Finite(n) => u32::from(n),
    };
    let mut timing = Timing {
        width: u32::from(reader.width()),
        height: u32::from(reader.height()),
        loops,
        delays_cs: Vec::new(),
    };
    let canvas = timing.canvas_bytes();
    if canvas == 0 || canvas > MAX_RGBA_BYTES {
        return Err(limit_error());
    }
    while let Some(frame) = reader.next_frame_info().map_err(gif_error)? {
        let count = timing.delays_cs.len() + 1;
        if count > MAX_FRAMES || canvas * count as u64 > MAX_PLAYBACK_BYTES {
            return Err(limit_error());
        }
        timing.delays_cs.push(frame.delay.max(1));
    }
    if timing.delays_cs.is_empty() {
        return Err(no_frames());
    }
    Ok(timing)
}

/// Frames are composed in order even on a forward seek. Reopening at a
/// loop boundary resets transparency and the GIF's disposal state.
pub struct Stream {
    bytes: Arc<[u8]>,
    frames: Frames<'static>,
    next: usize,
}

impl Stream {
    pub fn new(bytes: Arc<[u8]>) -> ImageResult<Self> {
        let frames = read(bytes.clone())?.3;
        Ok(Self {
            bytes,
            frames,
            next: 0,
        })
    }

    pub fn frame(&mut self, index: usize) -> ImageResult<Frame> {
        if index < self.next {
            self.frames = read(self.bytes.clone())?.3;
            self.next = 0;
        }
        loop {
            let frame = self.frames.next().transpose()?.ok_or_else(no_frames)?;
            self.next += 1;
            if self.next - 1 == index {
                return Ok(frame);
            }
        }
    }
}

pub struct Animation {
    pub width: u32,
    pub height: u32,
    pub loops: u32,
    pub frames: Vec<Frame>,
}

pub fn is_gif(bytes: &[u8]) -> bool {
    bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")
}

pub fn frame_seconds(frame: &Frame) -> f32 {
    let (numerator, denominator) = frame.delay().numer_denom_ms();
    (numerator as f32 / denominator as f32 / 1000.0).max(0.01)
}

fn limit_error() -> ImageError {
    ImageError::Limits(image::error::LimitError::from_kind(
        image::error::LimitErrorKind::InsufficientMemory,
    ))
}

fn read<'a>(bytes: impl AsRef<[u8]> + 'a) -> ImageResult<(u32, u32, u32, Frames<'a>)> {
    let mut decoder = GifDecoder::new(Cursor::new(bytes))?;
    let (width, height) = decoder.dimensions();
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_RGBA_BYTES);
    decoder.set_limits(limits)?;
    let loops = match decoder.loop_count() {
        LoopCount::Infinite => 0,
        LoopCount::Finite(count) => count.get(),
    };
    Ok((width, height, loops, decoder.into_frames()))
}

fn no_frames() -> ImageError {
    ImageError::Decoding(image::error::DecodingError::new(
        image::ImageFormat::Gif.into(),
        "GIF 没有可显示的帧",
    ))
}

pub fn first_frame(bytes: &[u8]) -> ImageResult<Frame> {
    read(bytes)?.3.next().transpose()?.ok_or_else(no_frames)
}

fn bounded_frames(
    width: u32,
    height: u32,
    frames: Frames<'_>,
) -> impl Iterator<Item = ImageResult<Frame>> + '_ {
    let canvas_bytes = u64::from(width) * u64::from(height) * 4;
    frames.enumerate().map(move |(index, frame)| {
        if (index as u64 + 1).saturating_mul(canvas_bytes) > MAX_RGBA_BYTES {
            return Err(limit_error());
        }
        frame
    })
}

pub fn validate(bytes: &[u8]) -> ImageResult<()> {
    validate_for_host(bytes).map(|_| ())
}

/// Decode every frame during export, discarding it before reading the next.
/// A metadata-only scan cannot catch damaged pixel data near the end.
pub fn validate_for_host(bytes: &[u8]) -> ImageResult<bool> {
    let info = timing(bytes)?;
    let mut frames = read(bytes)?.3;
    for _ in &info.delays_cs {
        frames.next().transpose()?.ok_or_else(no_frames)?;
    }
    if frames.next().transpose()?.is_some() {
        return Err(limit_error());
    }
    Ok(info.needs_new_host())
}

pub fn thumbnail(frame: Frame, side: u32) -> Frame {
    if frame.buffer().width() <= side && frame.buffer().height() <= side {
        return frame;
    }
    let delay = frame.delay();
    let pixels = image::DynamicImage::ImageRgba8(frame.into_buffer())
        .thumbnail(side, side)
        .into_rgba8();
    Frame::from_parts(pixels, 0, 0, delay)
}

/// Eager decoding for small animations and legacy users of the V1 API.
pub fn decode(bytes: &[u8], max_side: Option<u32>) -> ImageResult<Animation> {
    let (width, height, loops, frames) = read(bytes)?;
    let mut result = Vec::new();
    for frame in bounded_frames(width, height, frames) {
        let frame = frame?;
        result.push(match max_side {
            Some(side) => thumbnail(frame, side),
            None => frame,
        });
    }
    if result.is_empty() {
        return Err(no_frames());
    }
    Ok(Animation {
        width,
        height,
        loops,
        frames: result,
    })
}
