use lom_core::gif_image;
use std::{ptr, slice};

pub struct TextureFrames {
    frames: Vec<(f32, Vec<u8>)>,
}

#[repr(C)]
pub struct GifInfo {
    width: i32,
    height: i32,
    count: i32,
    loops: i32,
}

/// The input must be readable for its declared length during this call. The
/// returned handle owns the composed frames and must be dropped exactly once.
#[no_mangle]
pub unsafe extern "C" fn lom_gif_open_v1(
    bytes: *const u8,
    len: i32,
    info: *mut GifInfo,
) -> *mut TextureFrames {
    if bytes.is_null() || info.is_null() || len <= 0 {
        return ptr::null_mut();
    }
    let input = unsafe { slice::from_raw_parts(bytes, len as usize) };
    let Ok(image) = gif_image::decode(input, None) else {
        return ptr::null_mut();
    };
    let count = image.frames.len() as i32;
    let frames = image.frames.into_iter().map(texture_frame).collect();
    unsafe {
        *info = GifInfo {
            width: image.width as i32,
            height: image.height as i32,
            count,
            loops: image.loops as i32,
        }
    };
    Box::into_raw(Box::new(TextureFrames { frames }))
}

/// The returned pointer is borrowed until the owning handle is dropped.
#[no_mangle]
pub unsafe extern "C" fn lom_gif_frame_v1(
    handle: *const TextureFrames,
    index: i32,
    seconds: *mut f32,
) -> *const u8 {
    if handle.is_null() || seconds.is_null() || index < 0 {
        return ptr::null();
    }
    let Some((delay, pixels)) = (unsafe { &*handle }).frames.get(index as usize) else {
        return ptr::null();
    };
    unsafe { *seconds = *delay };
    pixels.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn lom_gif_drop_v1(handle: *mut TextureFrames) {
    if !handle.is_null() {
        unsafe { drop(Box::from_raw(handle)) };
    }
}

fn texture_frame(frame: image::Frame) -> (f32, Vec<u8>) {
    let seconds = gif_image::frame_seconds(&frame);
    let mut pixels = frame.into_buffer();
    // Unity's raw rows start at the bottom of the canvas.
    image::imageops::flip_vertical_in_place(&mut pixels);
    (seconds, pixels.into_raw())
}

#[repr(C)]
pub struct PlaybackInfo {
    image: GifInfo,
    delays_cs: *const u16,
}

enum Pixels {
    Cached(TextureFrames),
    Streaming {
        stream: gif_image::Stream,
        current: Vec<u8>,
    },
}

pub struct Playback {
    delays_cs: Vec<u16>,
    pixels: Pixels,
}

/// V2 separates timing from uploading. The caller may read the delay table
/// until drop. The borrowed pixels stay valid only until the next frame call.
/// The input is pinned during open only, so a streaming decoder owns its bytes.
#[no_mangle]
pub unsafe extern "C" fn lom_gif_open_v2(
    bytes: *const u8,
    len: i32,
    info: *mut PlaybackInfo,
) -> *mut Playback {
    if bytes.is_null() || info.is_null() || len <= 0 {
        return ptr::null_mut();
    }
    let input = unsafe { slice::from_raw_parts(bytes, len as usize) };
    let Ok(timing) = gif_image::timing(input) else {
        return ptr::null_mut();
    };
    let pixels = if timing.stream() {
        let Ok(stream) = gif_image::Stream::new(input.into()) else {
            return ptr::null_mut();
        };
        Pixels::Streaming {
            stream,
            current: Vec::new(),
        }
    } else {
        let Ok(image) = gif_image::decode(input, None) else {
            return ptr::null_mut();
        };
        if image.frames.len() != timing.delays_cs.len() {
            return ptr::null_mut();
        }
        Pixels::Cached(TextureFrames {
            frames: image.frames.into_iter().map(texture_frame).collect(),
        })
    };
    unsafe {
        *info = PlaybackInfo {
            image: GifInfo {
                width: timing.width as i32,
                height: timing.height as i32,
                count: timing.delays_cs.len() as i32,
                loops: timing.loops as i32,
            },
            delays_cs: timing.delays_cs.as_ptr(),
        };
    }
    Box::into_raw(Box::new(Playback {
        delays_cs: timing.delays_cs,
        pixels,
    }))
}

/// The handle belongs to the Unity thread. Upload before requesting another
/// frame. Old callers keep the stronger until-drop guarantee of the V1 API.
#[no_mangle]
pub unsafe extern "C" fn lom_gif_frame_v2(handle: *mut Playback, index: i32) -> *const u8 {
    let Some(player) = (unsafe { handle.as_mut() }) else {
        return ptr::null();
    };
    let index = index as usize;
    if index >= player.delays_cs.len() {
        return ptr::null();
    }
    match &mut player.pixels {
        Pixels::Cached(cached) => cached.frames[index].1.as_ptr(),
        Pixels::Streaming { stream, current } => {
            // LoadRawTextureData has already copied the previous frame.
            *current = Vec::new();
            let Ok(frame) = stream.frame(index) else {
                return ptr::null();
            };
            *current = texture_frame(frame).1;
            current.as_ptr()
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn lom_gif_drop_v2(handle: *mut Playback) {
    if !handle.is_null() {
        unsafe { drop(Box::from_raw(handle)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v2_cached_and_streamed_frames_match_canvas_timing_flips_and_wraparound() {
        let sample = include_bytes!(
            "../../../samples/showcase3/assets/user/image/showcase.gif_lantern/lantern.gif"
        );
        for width in [304u16, 1050] {
            let mut bytes = sample.to_vec();
            if width > 304 {
                bytes[6..8].copy_from_slice(&width.to_le_bytes());
                bytes[8..10].copy_from_slice(&1050u16.to_le_bytes());
            }
            let expected = gif_image::decode(&bytes, None).unwrap();
            let mut info = std::mem::MaybeUninit::<PlaybackInfo>::uninit();
            unsafe {
                let player = lom_gif_open_v2(bytes.as_ptr(), bytes.len() as i32, info.as_mut_ptr());
                assert!(!player.is_null());
                bytes.fill(0);
                drop(bytes);
                let info = info.assume_init();
                assert_eq!(info.image.width, i32::from(width));
                assert_eq!(info.image.count, 4);
                assert_eq!(info.image.loops, 0);
                assert_eq!(slice::from_raw_parts(info.delays_cs, 4), [12, 18, 9, 15]);
                assert_eq!(
                    matches!((*player).pixels, Pixels::Streaming { .. }),
                    width > 304
                );
                for i in [0, 3, 1, 2, 0] {
                    let expected = texture_frame(expected.frames[i].clone()).1;
                    let actual = lom_gif_frame_v2(player, i as i32);
                    assert!(!actual.is_null());
                    assert_eq!(slice::from_raw_parts(actual, expected.len()), expected);
                }
                assert!(lom_gif_frame_v2(player, -1).is_null());
                assert!(lom_gif_frame_v2(player, 4).is_null());
                lom_gif_drop_v2(player);
                assert!(lom_gif_open_v2(sample.as_ptr(), 7, &mut std::mem::zeroed()).is_null());
            }
        }
    }
}
