//! Bounded sequential decoder for review. The UI commits a frame pair only
//! when both sides are ready. Dropping the player closes its private decoder.
use super::*;
use eframe::egui;
use std::{
    io::Read,
    process::{Child, Stdio},
    sync::mpsc::{sync_channel, Receiver, TryRecvError},
};
type Frame = (u32, egui::ColorImage);
pub(crate) struct Frames {
    child: Child,
    rx: Receiver<Frame>,
    pending: Option<Frame>,
    next: u32,
}
impl Drop for Frames {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}
impl Frames {
    fn spawn(program: &Path, path: &Path, at: u32, fps: u32) -> Result<Self> {
        ensure!(matches!(fps, 30 | 60) && at < fps * 3600, "不可播放的帧号");
        let mut child = splice::command(program)
            .args([
                "-ss",
                &format!("{:.9}", at as f64 / fps as f64),
                "-threads",
                "2",
                "-i",
            ])
            .arg(path)
            .args([
                "-an",
                "-vf",
                "scale=768:432",
                "-pix_fmt",
                "rgba",
                "-f",
                "rawvideo",
                "pipe:1",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut output = child.stdout.take().context("没有取得视频帧输出")?;
        let (tx, rx) = sync_channel(3);
        std::thread::spawn(move || {
            let mut buffer = vec![0; 768 * 432 * 4];
            for frame in at..fps * 3600 {
                if output.read_exact(&mut buffer).is_err() {
                    break;
                }
                let image = egui::ColorImage::from_rgba_unmultiplied([768, 432], &buffer);
                if tx.send((frame, image)).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            rx,
            pending: None,
            next: at,
        })
    }
    fn poll(&mut self, want: u32) -> Result<bool> {
        if self.pending.as_ref().is_some_and(|p| p.0 == want) {
            return Ok(true);
        }
        self.pending = None;
        for _ in 0..6 {
            match self.rx.try_recv() {
                Ok(frame) => {
                    self.next = frame.0 + 1;
                    if frame.0 == want {
                        self.pending = Some(frame);
                        return Ok(true);
                    }
                }
                Err(TryRecvError::Empty) => return Ok(false),
                Err(TryRecvError::Disconnected) => {
                    anyhow::bail!("视频解码提前结束，请检查原片和时间索引")
                }
            }
        }
        Ok(false)
    }
    pub(crate) fn prepare(
        slot: &mut Option<Self>,
        path: &Path,
        want: u32,
        fps: u32,
    ) -> Result<bool> {
        let restart = slot.as_ref().is_none_or(|s| {
            s.pending.as_ref().is_none_or(|p| p.0 != want)
                && (s.next > want || s.next.saturating_add(12) < want)
        });
        if restart {
            *slot = Some(Self::spawn(&encoder()?, path, want, fps)?);
        }
        slot.as_mut().unwrap().poll(want)
    }
    pub(crate) fn take(&mut self) -> Option<Frame> {
        self.pending.take()
    }
}

#[cfg(test)]
#[test]
#[ignore = "set LOM_ENCODER and LOM_CLIP to a local Windows test fixture"]
fn stream_reads_consecutive_real_frames_and_stops() {
    let program = PathBuf::from(std::env::var_os("LOM_ENCODER").unwrap());
    let movie = PathBuf::from(std::env::var_os("LOM_CLIP").unwrap());
    let mut dec = Frames::spawn(&program, &movie, 4, 30).unwrap();
    for at in 4..16 {
        let limit = Instant::now();
        while !dec.poll(at).unwrap() {
            assert!(limit.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(3));
        }
        let (frame, body) = dec.take().unwrap();
        assert_eq!(frame, at);
        assert_eq!(body.size, [768, 432]);
    }
    drop(dec);
}
