//! Assemble frame-aligned captures. A plain, same-duration text correction
//! retains the original audio stream. A changed tail uses fresh samples, with
//! a short ramp on either side of the join to avoid hard cuts mid-wave.
use super::*;
use eframe::egui;
use std::process::{Command, Stdio};
use timeline::Index;

pub(super) fn command(encoder: &Path) -> Command {
    let mut cmd = Command::new(encoder);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.args(["-nostdin", "-hide_banner", "-loglevel", "error"])
        .stdin(Stdio::null());
    cmd
}

fn graph(index: &Index) -> String {
    let prefix = index.reused_prefix;
    let suffix = index.reused_suffix;
    let fresh = index.frames - prefix - suffix;
    let samples = 48000 / index.settings.fps;
    let mut graph = String::new();
    let mut pictures = String::new();
    let mut parts = 0;
    for (i, n) in [prefix, fresh, suffix]
        .into_iter()
        .enumerate()
        .filter(|(_, n)| *n != 0)
    {
        graph.push_str(&format!(
            "[{i}:v:0]trim=end_frame={n},setpts=PTS-STARTPTS[v{i}];"
        ));
        pictures.push_str(&format!("[v{i}]"));
        parts += 1;
    }
    graph.push_str(&format!("{pictures}concat=n={parts}:v=1:a=0[v]"));
    if suffix == 0 {
        for (i, n) in [prefix, fresh].into_iter().enumerate() {
            let count = n * samples;
            let fade = if i == 0 {
                format!("out:ss={}", count - 120)
            } else {
                "in:ss=0".into()
            };
            graph.push_str(&format!(";[{i}:a:0]aresample=48000,apad=whole_len={count},atrim=end_sample={count},asetpts=PTS-STARTPTS,afade=t={fade}:ns=120[a{i}]"));
        }
        graph.push_str(";[a0][a1]concat=n=2:v=0:a=1[a]");
    }
    graph
}

pub(super) fn join(
    encoder: &Path,
    old: &Path,
    new: &Path,
    destination: &Path,
    index: &Index,
    cancel: &AtomicBool,
) -> Result<()> {
    let mut cmd = command(encoder);
    cmd.args(["-n", "-i"]).arg(old).arg("-i").arg(new);
    if index.reused_suffix > 0 {
        let time = (index.frames - index.reused_suffix) as f64 / index.settings.fps as f64;
        cmd.args(["-ss", &format!("{time:.9}"), "-i"]).arg(old);
    }
    cmd.args([
        "-filter_complex_threads",
        "2",
        "-filter_complex",
        &graph(index),
        "-map",
        "[v]",
    ]);
    if index.reused_suffix > 0 {
        cmd.args(["-map", "0:a:0", "-c:a", "copy"]);
    } else {
        cmd.args(["-map", "[a]", "-c:a", "aac", "-b:a", "192k"]);
    }
    let fps = index.settings.fps.to_string();
    let errors = tempfile::tempfile()?;
    let report = tempfile::tempfile()?;
    let mut child = cmd
        .args([
            "-c:v",
            "libx264",
            "-crf",
            "14",
            "-preset",
            "veryfast",
            "-pix_fmt",
            "yuv420p",
            "-threads:v",
            "4",
            "-r",
            &fps,
            "-movflags",
            "+faststart",
            "-progress",
            "pipe:1",
        ])
        .arg(destination)
        .stdout(Stdio::from(report.try_clone()?))
        .stderr(Stdio::from(errors.try_clone()?))
        .spawn()
        .context("无法启动内置视频合成器")?;
    let result = loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("视频生成已取消，保留原片")
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        std::thread::sleep(Duration::from_millis(120));
    };
    use std::io::{Read, Seek, SeekFrom};
    let tail = |mut f: fs::File| -> Result<String> {
        let len = f.metadata()?.len();
        f.seek(SeekFrom::Start(len.saturating_sub(4096)))?;
        let mut bytes = Vec::new();
        f.read_to_end(&mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    };
    ensure!(
        result.success(),
        "视频拼接失败，保留原片。{}",
        tail(errors)?
    );
    let report = tail(report)?;
    let actual = report
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix("frame=")?.trim().parse::<u32>().ok());
    ensure!(
        actual == Some(index.frames),
        "视频接缝帧数不符，期望 {}，实际 {:?}。请重新录制",
        index.frames,
        actual
    );
    Ok(())
}

pub(crate) fn picture(path: &Path, frame: u32, fps: u32) -> Result<egui::ColorImage> {
    let encoder = super::encoder()?;
    ensure!(matches!(fps, 30 | 60) && frame < fps * 3600, "时间点无效");
    let pos = format!("{:.9}", frame as f64 / fps as f64);
    let out = command(&encoder)
        .args(["-ss", &pos, "-i"])
        .arg(path)
        .args([
            "-an",
            "-frames:v",
            "1",
            "-vf",
            "scale=1280:720",
            "-pix_fmt",
            "rgba",
            "-f",
            "rawvideo",
            "pipe:1",
        ])
        .output()?;
    ensure!(
        out.status.success() && out.stdout.len() == 1280 * 720 * 4,
        "无法读取视频帧，请检查原片和配套组件。{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [1280, 720],
        &out.stdout,
    ))
}
