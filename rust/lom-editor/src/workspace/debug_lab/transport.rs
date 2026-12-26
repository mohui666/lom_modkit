//! Bounded local F5 transport, one worker per explicitly enabled request.
//! The worker owns file access. An inactive tab cannot accumulate an unbounded queue.
use super::*;
use anyhow::{ensure, Result};
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    sync::mpsc::{self, Receiver, SyncSender},
};

fn token(s: &str) -> bool {
    s.len() == 32
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn regular(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    !meta.file_type().is_symlink()
}

fn path(game: &Path, id: &str, suffix: &str) -> Result<PathBuf> {
    ensure!(
        !game.as_os_str().is_empty()
            && token(id)
            && matches!(
                suffix,
                "-plan.json" | "-command.json" | ".json" | ".trace" | "launch"
            ),
        "{}",
        t("invalid")
    );
    let mut p = game.to_path_buf();
    let basename = if suffix == "launch" {
        format!("{id}.json")
    } else {
        format!("{id}.debug{suffix}")
    };
    for name in [
        "BepInEx",
        "plugins",
        "MortalModHost",
        "playtest-status",
        &basename,
    ] {
        p.push(name);
        match fs::symlink_metadata(&p) {
            Ok(meta) => ensure!(regular(&meta), "{} · {}", t("invalid"), p.display()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(p)
}

pub(crate) fn stage(game: &Path, launch: Option<&Launch>) -> Result<()> {
    let Some(ticket) = launch else { return Ok(()) };
    let target = path(game, &ticket.request, "-plan.json")?;
    ensure!(!target.try_exists()?, "{}", t("invalid"));
    lom_core::project::atomic_write(&target, &ticket.bytes)
}

pub(super) fn bounded_read(path: &Path, max: u64) -> Result<Vec<u8>> {
    let m = fs::symlink_metadata(path)?;
    ensure!(
        regular(&m) && m.is_file() && m.len() <= max,
        "{}",
        t("invalid")
    );
    let mut bytes = Vec::with_capacity(m.len() as usize);
    File::open(path)?.take(max + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= max, "{}", t("oversize"));
    Ok(bytes)
}

fn publish(game: &Path, request: &str, command: &Value) -> Result<()> {
    let target = path(game, request, "-command.json")?;
    let bytes = serde_json::to_vec(command)?;
    ensure!(
        bytes.len() <= 8192
            && command["request_id"] == request
            && command["format"] == 1
            && command["nonce"].as_str().is_some_and(token),
        "{}",
        t("invalid")
    );
    ensure!(!target.try_exists()?, "{}", t("busy"));
    lom_core::project::atomic_write(&target, &bytes)
}

pub(super) fn message(
    request: &str,
    status: &Value,
    cmd: &str,
    key: &str,
    value: &str,
) -> Result<Value> {
    ensure!(
        status["state"] == "running"
            && status["request_id"] == request
            && token(request)
            && status["format"] == 1
            && status["visit"].as_u64().is_some_and(|v| v > 0),
        "{}",
        t("stale")
    );
    let mut msg = json!({"format":1,"request_id":request,"visit":status["visit"],"cmd":cmd,
        "nonce":uuid::Uuid::new_v4().simple().to_string()});
    match cmd {
        "pause" | "cancel" => {}
        "continue" | "step" | "set" | "restore" if status["paused"] == true => {
            if cmd == "set" {
                ensure!(status["watch"][key].is_string(), "{}", t("stale"));
                msg["key"] = json!(key);
                msg["value"] = json!(model::checked_value(key, value)?);
            }
        }
        _ => anyhow::bail!("{}", t("stale")),
    }
    Ok(msg)
}

pub(super) fn status(game: &Path, id: &str) -> Result<Option<Value>> {
    let file = path(game, id, ".json")?;
    if !file.try_exists()? {
        return Ok(None);
    }
    let value: Value = serde_json::from_slice(&bounded_read(&file, 256 * 1024)?)?;
    ensure!(
        value["format"] == 1
            && value["request_id"] == id
            && value["time_ms"].is_u64()
            && value["seq"].as_u64().is_some_and(|n| n <= 100001)
            && matches!(
                value["state"].as_str(),
                Some("running" | "callbacks" | "closed")
            ),
        "{}",
        t("invalid")
    );
    Ok(Some(value))
}

// The normal F5 launcher can fail before a single node reaches the debugger,
// e.g. when a new Host requires a restart. Preserve its explanation promptly.
pub(super) fn launch_failure(game: &Path, id: &str) -> Result<Option<String>> {
    let file = path(game, id, "launch")?;
    if !file.try_exists()? {
        return Ok(None);
    }
    let value: Value = serde_json::from_slice(&bounded_read(&file, 256 * 1024)?)?;
    ensure!(
        value["format"] == 1 && value["request_id"] == id,
        "{}",
        t("invalid")
    );
    if matches!(
        value["state"].as_str(),
        Some("failed" | "event_not_triggered" | "restart_required")
    ) {
        let message = field(&value, "message").trim();
        return Ok(Some(if message.is_empty() {
            t("launch_failed")
        } else {
            short(message, 1024)
        }));
    }
    Ok(None)
}

#[derive(Default)]
pub(super) struct TraceReader {
    offset: u64,
    pub seq: u64,
}

impl TraceReader {
    pub fn next(&mut self, game: &Path, id: &str) -> Result<Vec<Value>> {
        let file = path(game, id, ".trace")?;
        if !file.try_exists()? {
            return Ok(Vec::new());
        }
        let meta = fs::symlink_metadata(&file)?;
        ensure!(
            regular(&meta)
                && meta.is_file()
                && (self.offset..=34 * 1024 * 1024).contains(&meta.len()),
            "{}",
            t("invalid")
        );
        if meta.len() == self.offset {
            return Ok(Vec::new());
        }
        let mut f = File::open(file)?;
        f.seek(SeekFrom::Start(self.offset))?;
        let mut bytes = Vec::new();
        f.take(256 * 1024).read_to_end(&mut bytes)?;
        let mut rows = Vec::new();
        let mut consumed = 0;
        for line in bytes.split_inclusive(|&b| b == b'\n') {
            if !line.ends_with(b"\n") {
                break;
            }
            let row: Value = serde_json::from_slice(line)?;
            let expected = self.seq + rows.len() as u64 + 1;
            ensure!(
                expected <= 100001
                    && row["request_id"] == id
                    && row["seq"] == expected
                    && row["kind"].is_string()
                    && row["visit"].is_u64(),
                "{}",
                t("invalid")
            );
            rows.push(row);
            consumed += line.len();
            if rows.len() >= 512 {
                break;
            }
        }
        ensure!(
            consumed > 0 || bytes.len() < 256 * 1024,
            "{}",
            t("oversize")
        );
        self.seq += rows.len() as u64;
        self.offset += consumed as u64;
        Ok(rows)
    }
}

#[derive(Default)]
pub(super) struct Update {
    pub status: Option<Value>,
    pub rows: Vec<Value>,
    pub error: String,
    pub command_error: String,
    pub finished: bool,
}

pub(super) struct Worker {
    pub incoming: Receiver<Update>,
    pub outgoing: SyncSender<Value>,
}

impl Worker {
    pub fn spawn(game: PathBuf, id: String, ctx: egui::Context) -> Result<Self> {
        ensure!(token(&id), "{}", t("invalid"));
        let (tx, incoming) = mpsc::sync_channel(3);
        let (outgoing, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("lom-f5".into())
            .spawn(move || {
                let mut trace = Some(TraceReader::default());
                let mut last = None;
                let mut deadline = Instant::now() + Duration::from_secs(180);
                let mut check_launch = Instant::now();
                let mut interval = Duration::ZERO;
                let mut prior_error = String::new();
                loop {
                    let mut update = Update::default();
                    match rx.recv_timeout(interval) {
                        Ok(msg) => {
                            if let Err(e) = publish(&game, &id, &msg) {
                                update.command_error = e.to_string();
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                    interval = Duration::from_millis(105);
                    match status(&game, &id) {
                        Ok(Some(status)) => {
                            if status["state"] == "callbacks" {
                                interval = Duration::from_millis(500);
                            }
                            let stamp = (
                                status["time_ms"].as_u64(),
                                status["seq"].as_u64(),
                                status["paused"].as_bool(),
                            );
                            if last != Some(stamp) {
                                deadline = Instant::now() + Duration::from_secs(75);
                                last = Some(stamp);
                                update.status = Some(status.clone());
                                prior_error.clear();
                            }
                            if let Some(cursor) = &mut trace {
                                let expected = status["seq"].as_u64().unwrap_or(0);
                                if cursor.seq < expected {
                                    match cursor.next(&game, &id) {
                                        Ok(rows) => {
                                            if !rows.is_empty() && cursor.seq < expected {
                                                interval = Duration::ZERO;
                                            }
                                            update.rows = rows;
                                        }
                                        Err(error) => {
                                            // A damaged trace must not prevent resuming a paused game.
                                            update.error =
                                                format!("{} · {error}", t("trace_error"));
                                            trace = None;
                                        }
                                    }
                                }
                            }
                            if status["state"] == "closed"
                                && trace.as_ref().is_none_or(|r| r.seq >= stamp.1.unwrap_or(0))
                            {
                                update.finished = true;
                            }
                        }
                        Ok(None) => {
                            if last.is_none() && Instant::now() >= check_launch {
                                check_launch = Instant::now() + Duration::from_secs(1);
                                if let Ok(Some(message)) = launch_failure(&game, &id) {
                                    update.error = message;
                                    update.finished = true;
                                }
                            }
                        }
                        Err(error) => {
                            let reason = error.to_string();
                            if prior_error != reason {
                                prior_error = reason.clone();
                                update.error = reason;
                            }
                        }
                    }
                    if Instant::now() >= deadline {
                        update.error = t("timeout");
                        update.finished = true;
                    }
                    let finished = update.finished;
                    if update.status.is_some()
                        || !update.rows.is_empty()
                        || !update.error.is_empty()
                        || !update.command_error.is_empty()
                        || finished
                    {
                        if tx.send(update).is_err() {
                            break;
                        }
                        ctx.request_repaint();
                    }
                    if finished {
                        break;
                    }
                }
            })?;
        Ok(Self { incoming, outgoing })
    }
}
