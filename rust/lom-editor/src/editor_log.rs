//! Per-process disk logs. Only the writer does filesystem I/O or compression.
use anyhow::{ensure, Context, Result};
use eframe::egui;
use lom_core::release::utc_seconds;
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{mpsc, OnceLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

const LIMIT: u64 = 2 * 1024 * 1024;
const DAY: u64 = 86400;
const EXPORT_HOURS: u64 = 2;
const WINDOW: Duration = Duration::from_secs(EXPORT_HOURS * 3600);

type Reply = mpsc::Sender<Result<PathBuf>>;
enum Command {
    Line(SystemTime, String),
    Export(Reply),
    Flush(mpsc::Sender<()>),
    Stop,
}
struct Logger(mpsc::SyncSender<Command>);
static LOGGER: OnceLock<Logger> = OnceLock::new();

// Only static event names, fixed labels, counters and opaque session aliases may
// cross the channel. In particular there is no Display/String fallback here.
pub(crate) trait Field: std::fmt::Display {}
impl Field for &'static str {}
impl Field for u64 {}
impl Field for usize {}
impl Field for u128 {}
impl Field for i32 {}
impl Field for bool {}
macro_rules! operation {
    ($name:literal $(, $k:ident = $v:expr)* $(,)?) => {
        if $crate::editor_log::active() {
            $crate::editor_log::record($name, &[$((stringify!($k), &$v as &dyn $crate::editor_log::Field)),*]);
        }
    }
}
pub(crate) use operation;
pub(crate) fn active() -> bool {
    LOGGER.get().is_some()
}
pub(crate) fn record(name: &'static str, fields: &[(&'static str, &dyn Field)]) {
    use std::fmt::Write;
    if let Some(l) = LOGGER.get() {
        let mut line = format!("INFO {name}");
        for (key, value) in fields {
            let _ = write!(line, " {key}={value}");
        }
        let _ = l.0.send(Command::Line(SystemTime::now(), line));
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Alias(u64);
impl Field for Alias {}
impl std::fmt::Display for Alias {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "@{:016x}", self.0)
    }
}
// Process-private random key. A chapter can be followed across a single run,
// but the next session cannot link it back to this run by name.
pub fn alias(value: &str) -> Alias {
    use std::hash::BuildHasher;
    static KEY: OnceLock<std::collections::hash_map::RandomState> = OnceLock::new();
    Alias(KEY.get_or_init(Default::default).hash_one(value))
}
fn category(reason: &str) -> &'static str {
    let s = reason.to_ascii_lowercase();
    for (id, words) in [
        ("timeout", ["timeout", "timed out", "超时"]),
        (
            "permission",
            ["permission denied", "access denied", "拒绝访问"],
        ),
        ("missing", ["not found", "找不到", "不存在"]),
        ("storage", ["no space", "disk full", "磁盘空间"]),
        ("cancel", ["cancelled", "canceled", "取消"]),
        ("invalid", ["invalid", "无效", "格式错误"]),
        ("network", ["network", "connect", "网络"]),
        ("failure", ["failed", "失败", "错误"]),
    ] {
        if words.iter().any(|w| s.contains(w)) {
            return id;
        }
    }
    "other"
}
fn safe_line(record: &log::Record<'_>) -> String {
    let level = record.level();
    // Free-form diagnostics (including panic payloads and dependency logging)
    // are classified here, never forwarded as text, filenames or thread names.
    let module = record
        .module_path_static()
        .filter(|m| {
            m.starts_with("lom_editor::") || m.starts_with("lom_core::") || *m == "lom_editor"
        })
        .unwrap_or("dependency");
    let source = record.line().unwrap_or(0);
    let message = record.args().to_string();
    let kind = if record.target() == "editor::panic" {
        "panic"
    } else {
        "diagnostic"
    };
    format!(
        "{level} {kind} source={module}:{source} category={} ref={}",
        category(&message),
        alias(&message)
    )
}

pub fn playback(event: &serde_json::Value) {
    let kind = match event["kind"].as_str() {
        Some("choice") => "choice",
        Some("enter") => "enter",
        Some("mark") => "mark",
        None => "status",
        _ => "other",
    };
    let state = match event["state"].as_str() {
        Some("started") => "started",
        Some("running") => "running",
        Some("finished") => "finished",
        Some("completed") => "completed",
        Some("failed") => "failed",
        Some("playing") => "playing",
        Some("timeout") => "timeout",
        Some("ready") => "ready",
        Some("stopped") => "stopped",
        _ => "-",
    };
    operation!(
        "F5.event",
        kind = kind,
        state = state,
        chapter = alias(
            event["script"]
                .as_str()
                .or_else(|| event["current_script"].as_str())
                .unwrap_or("")
        ),
        node = alias(
            event["node"]
                .as_str()
                .or_else(|| event["current_node"].as_str())
                .unwrap_or("")
        ),
        choice = event["option"].as_u64().map_or(0, |v| v.saturating_add(1)),
        timeout = event["timed_out"] == true,
        reason = category(event["message"].as_str().unwrap_or(""))
    );
}

impl log::Log for Logger {
    fn enabled(&self, m: &log::Metadata<'_>) -> bool {
        m.level() <= log::Level::Info
            || m.target().starts_with("lom_")
            || m.target().starts_with("editor::")
    }
    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) && std::thread::current().name() != Some("editor-log") {
            let line = safe_line(record);
            let _ = self.0.send(Command::Line(SystemTime::now(), line));
        }
    }
    fn flush(&self) {
        let (tx, rx) = mpsc::channel();
        if self.0.send(Command::Flush(tx)).is_ok() {
            let _ = rx.recv_timeout(Duration::from_secs(1));
        }
    }
}
pub struct Guard(Option<std::thread::JoinHandle<()>>);
impl Drop for Guard {
    fn drop(&mut self) {
        operation!("process.closing");
        if let Some(logger) = LOGGER.get() {
            let _ = logger.0.send(Command::Stop);
        }
        if let Some(worker) = self.0.take() {
            let _ = worker.join();
        }
    }
}

pub fn exit(code: i32) -> ! {
    operation!("process.exit", code = code);
    log::logger().flush();
    std::process::exit(code)
}

// Trace UI actions without serializing text fields, clipboard or pointer motion.
pub fn interactions(ctx: &egui::Context, tab: usize) {
    if !active() || ctx.current_pass_index() != 0 {
        return;
    }
    use egui::output::OutputEvent::*;
    ctx.input(|input| {
        if !input.raw.dropped_files.is_empty() {
            operation!("files.drop", count = input.raw.dropped_files.len());
        }
        for e in &input.raw.events {
            use egui::Event;
            let action = match e {
                Event::Copy => "copy",
                Event::Cut => "cut",
                Event::Paste(_) => "paste",
                Event::PointerButton {
                    pressed: true,
                    button: egui::PointerButton::Secondary,
                    ..
                } => "context-menu",
                Event::PointerButton { pressed: false, .. } => "pointer-release",
                Event::Key {
                    pressed: true,
                    modifiers,
                    ..
                } if modifiers.command || modifiers.alt => "shortcut",
                Event::Key {
                    pressed: true,
                    key: egui::Key::F5,
                    ..
                } => "F5",
                Event::Key {
                    pressed: true,
                    key: egui::Key::F6,
                    ..
                } => "F6",
                Event::Key {
                    pressed: true,
                    key: egui::Key::Enter,
                    ..
                } => "confirm",
                Event::Key {
                    pressed: true,
                    key: egui::Key::Escape,
                    ..
                } => "cancel",
                _ => continue,
            };
            operation!("input", tab = tab + 1, action = action);
        }
    });
    ctx.output(|out| {
        for event in &out.events {
            let w = event.widget_info();
            let action = match event {
                Clicked(_) => "click",
                DoubleClicked(_) => "double-click",
                TripleClicked(_) => "triple-click",
                FocusGained(_) => "focus",
                ValueChanged(_) => "change",
                TextSelectionChanged(_) => "selection",
            };
            let label = match w.typ {
                egui::WidgetType::Button
                | egui::WidgetType::Checkbox
                | egui::WidgetType::RadioButton => w
                    .label
                    .as_deref()
                    .and_then(crate::i18n::operation_key)
                    .unwrap_or("-"),
                _ => "-",
            };
            let control = match w.typ {
                egui::WidgetType::TextEdit => "text",
                egui::WidgetType::Button => "button",
                egui::WidgetType::Checkbox => "checkbox",
                egui::WidgetType::RadioButton => "radio",
                egui::WidgetType::Slider => "slider",
                egui::WidgetType::ComboBox => "combo",
                egui::WidgetType::SelectableLabel => "select",
                _ => "other",
            };
            operation!(
                "ui",
                tab = tab + 1,
                action = action,
                control = control,
                label = label,
                item = alias(if control == "text" {
                    ""
                } else {
                    w.label.as_deref().unwrap_or("")
                })
            );
        }
    });
}

fn directory() -> Result<PathBuf> {
    let base = ["LOCALAPPDATA", "XDG_STATE_HOME"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .find(|p| p.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|p| {
                    p.join(if cfg!(target_os = "macos") {
                        "Library/Logs"
                    } else {
                        ".local/state"
                    })
                })
        })
        .context("LOCALAPPDATA / HOME")?;
    Ok(base.join("lom_modkit/logs"))
}
fn stamp(t: SystemTime) -> String {
    let d = t.duration_since(UNIX_EPOCH).unwrap_or_default();
    format!(
        "{}.{:03}Z",
        &utc_seconds(d.as_secs())[..19],
        d.subsec_millis()
    )
}
fn files(dir: &Path) -> Result<Vec<(SystemTime, PathBuf)>> {
    let mut list = vec![];
    for item in fs::read_dir(dir)? {
        let item = item?;
        let name = item.file_name();
        let Some(id) = name
            .to_str()
            .and_then(|n| n.strip_prefix("activity-v1-"))
            .and_then(|n| n.strip_suffix(".log"))
        else {
            continue;
        };
        if id.len() != 32
            || !id.bytes().all(|b| b.is_ascii_hexdigit())
            || !item.file_type()?.is_file()
        {
            continue;
        }
        if let Ok(meta) = item.metadata() {
            list.push((meta.modified()?, item.path()));
        }
    }
    list.sort_unstable_by(|a, b| b.cmp(a));
    Ok(list)
}

fn prune(dir: &Path) {
    if let Ok(list) = files(dir) {
        for (t, p) in list {
            if t.elapsed().unwrap_or_default().as_secs() > 7 * DAY {
                if let Ok(f) = File::options().read(true).write(true).open(&p) {
                    if f.try_lock().is_ok() {
                        let _ = fs::remove_file(p);
                    }
                }
            }
        }
    }
}

struct Writer {
    dir: PathBuf,
    current: Option<File>,
    bytes: u64,
    session: Uuid,
    sequence: u64,
}
impl Writer {
    fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            current: None,
            bytes: 0,
            session: Uuid::new_v4(),
            sequence: 0,
        }
    }
    fn write(&mut self, time: SystemTime, msg: &str) -> Result<()> {
        debug_assert!(!msg.contains(['\n', '\r']));
        let now = stamp(time);
        self.sequence += 1;
        let line = format!("{now} {msg} seq={}\n", self.sequence);
        if self.current.is_none() || self.bytes + line.len() as u64 > LIMIT {
            self.current = None;
            fs::create_dir_all(&self.dir)?;
            ensure!(
                !self.dir.symlink_metadata()?.is_symlink(),
                "log directory is a link"
            );
            prune(&self.dir);
            let mut options = File::options();
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                options.share_mode(1);
            }
            let mut f = options.create_new(true).read(true).write(true).open(
                self.dir
                    .join(format!("activity-v1-{}.log", Uuid::new_v4().simple())),
            )?;
            #[cfg(not(windows))]
            f.try_lock()?;
            let header = format!(
                "{now} INFO editor version={} os={}/{} session={}\n",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH,
                self.session
            );
            f.write_all(header.as_bytes())?;
            self.bytes = header.len() as u64;
            self.current = Some(f);
        }
        self.current.as_mut().unwrap().write_all(line.as_bytes())?;
        self.bytes += line.len() as u64;
        Ok(())
    }
}
fn export(dir: &Path, now: SystemTime) -> Result<PathBuf> {
    ensure!(dir.symlink_metadata()?.is_dir(), "invalid log directory");
    let cutoff = stamp(now.checked_sub(WINDOW).unwrap_or(UNIX_EPOCH));
    let out = dir.join("exports");
    fs::create_dir_all(&out)?;
    ensure!(out.symlink_metadata()?.is_dir(), "invalid export directory");
    let mut temp = tempfile::NamedTempFile::new_in(&out)?;
    let mut zip = zip::ZipWriter::new(temp.as_file_mut());
    let mut n = 0;
    for (modified, path) in files(dir)? {
        if now.duration_since(modified).unwrap_or_default() > WINDOW {
            break;
        }
        let file = File::open(&path)?;
        let mut buf = vec![];
        file.take(LIMIT).read_to_end(&mut buf)?;
        let mut started = false;
        for line in buf.split_inclusive(|c| *c == b'\n') {
            if !line.ends_with(b"\n") || line.get(..24).is_none_or(|ts| ts < cutoff.as_bytes()) {
                continue;
            }
            if !started {
                n += 1;
                zip.start_file(
                    format!("{n:02}-editor.log"),
                    zip::write::SimpleFileOptions::default(),
                )?;
                started = true;
            }
            zip.write_all(line)?;
        }
    }
    ensure!(n > 0, "no recent editor logs");
    zip.finish()?;
    let dest = out.join(format!(
        "LoM-logs-{}-{}.zip",
        stamp(now).replace(':', "-"),
        &Uuid::new_v4().simple().to_string()[..8]
    ));
    temp.persist_noclobber(&dest)?;
    Ok(dest)
}

pub fn export_previous() -> Result<PathBuf> {
    export(&directory()?, SystemTime::now())
}

fn worker(dir: PathBuf, rx: mpsc::Receiver<Command>) {
    let mut writer = Writer::new(dir);
    let mut failed = false;
    while let Ok(cmd) = rx.recv() {
        match cmd {
            Command::Line(time, line) => {
                if let Err(e) = writer.write(time, &line) {
                    if !failed {
                        std::eprintln!("Editor log: {e}");
                    }
                    writer.current = None;
                    failed = true;
                } else {
                    failed = false;
                }
            }
            Command::Export(tx) => {
                let result = writer
                    .write(SystemTime::now(), "INFO editor export recent logs")
                    .and_then(|_| export(&writer.dir, SystemTime::now()));
                let _ = tx.send(result);
            }
            Command::Flush(tx) => {
                if let Some(f) = &writer.current {
                    let _ = f.sync_data();
                }
                let _ = tx.send(());
            }
            Command::Stop => break,
        }
    }
}
pub fn start() -> Result<Guard> {
    let dir = directory()?;
    let (tx, rx) = mpsc::sync_channel(512);
    let thread = std::thread::Builder::new()
        .name("editor-log".into())
        .spawn(move || worker(dir, rx))?;
    ensure!(LOGGER.set(Logger(tx)).is_ok(), "logger already started");
    log::set_logger(LOGGER.get().unwrap()).map_err(|_| anyhow::anyhow!("logger unavailable"))?;
    log::set_max_level(log::LevelFilter::Trace);
    let old = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        if std::thread::current().name() != Some("editor-log") {
            log::error!(target:"editor::panic","{panic}");
            log::logger().flush();
        }
        old(panic);
    }));
    operation!("process.start");
    Ok(Guard(Some(thread)))
}

#[derive(Default)]
pub struct Panel {
    position: Option<(Alias, usize, u64)>,
    search: Option<Alias>,
    pending: Option<mpsc::Receiver<Result<PathBuf>>>,
    status: Option<Alias>,
    error: Option<Alias>,
}
impl Panel {
    pub fn observe(&mut self, chapter: &str, index: usize, revision: u64, search: &str) {
        if !active() {
            return;
        }
        let chapter = alias(chapter);
        let query = (!search.is_empty()).then(|| alias(search));
        if self.search != query {
            self.search = query;
            operation!("steps.search", cleared = search.is_empty());
        }
        if self
            .position
            .as_ref()
            .is_none_or(|(c, i, r)| *c != chapter || *i != index || *r != revision)
        {
            let modified = self
                .position
                .as_ref()
                .is_some_and(|(_, _, r)| *r != revision);
            operation!(
                "document",
                chapter = chapter,
                step = index + 1,
                revision = revision,
                modified = modified
            );
            self.position = Some((chapter, index, revision));
        }
    }

    pub fn button(&mut self, ui: &mut egui::Ui) {
        if ui
            .add_enabled(
                self.pending.is_none(),
                egui::Button::new(crate::i18n::key("logs.export")),
            )
            .on_hover_text(crate::i18n::key("logs.hint"))
            .clicked()
        {
            operation!("logs.export", hours = EXPORT_HOURS);
            let (tx, rx) = mpsc::channel();
            if let Some(logger) = LOGGER.get() {
                let _ = logger.0.send(Command::Export(tx));
            }
            self.pending = Some(rx);
            ui.close();
        }
    }
    pub fn poll(&mut self, ctx: &egui::Context, status: &mut String, error: &mut Option<String>) {
        if !active() && self.pending.is_none() {
            return;
        }
        let current = (!status.is_empty()).then(|| alias(status));
        if self.status != current {
            self.status = current;
            if !status.is_empty() {
                operation!(
                    "status",
                    category = category(status),
                    reference = alias(status)
                );
            }
        }
        let current = error.as_deref().map(alias);
        if self.error != current {
            self.error = current;
            if let Some(e) = error {
                operation!("dialog.error", category = category(e), reference = alias(e));
            }
        }
        let Some(rx) = self.pending.as_ref() else {
            return;
        };
        let result = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(80));
                return;
            }
            Err(_) => Err(anyhow::anyhow!("logger unavailable")),
            Ok(result) => result,
        };
        self.pending = None;
        match result {
            Err(e) => *error = Some(format!("{} · {e:#}", crate::i18n::key("logs.failed"))),
            Ok(path) => {
                *status = format!("{} · {}", crate::i18n::key("logs.saved"), path.display());
                #[cfg(windows)]
                let opened = std::process::Command::new("explorer.exe")
                    .arg("/select,")
                    .arg(&path)
                    .spawn();
                #[cfg(target_os = "macos")]
                let opened = std::process::Command::new("open")
                    .arg("-R")
                    .arg(&path)
                    .spawn();
                #[cfg(not(any(windows, target_os = "macos")))]
                let opened = std::process::Command::new("xdg-open")
                    .arg(path.parent().unwrap())
                    .spawn();
                if let Err(e) = opened {
                    log::warn!("reveal export: {e}");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn read_zip(path: &Path) -> Vec<String> {
        let mut zip = zip::ZipArchive::new(File::open(path).unwrap()).unwrap();
        (0..zip.len())
            .map(|i| {
                let mut s = String::new();
                zip.by_index(i).unwrap().read_to_string(&mut s).unwrap();
                s
            })
            .collect()
    }
    #[test]
    fn export_is_a_barrier_and_works_with_open_log_and_spaces() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("日志 空格");
        let (tx, rx) = mpsc::sync_channel(8);
        let d = root.clone();
        let job = std::thread::spawn(move || worker(d, rx));
        let logger = Logger(tx);
        for level in [
            log::Level::Trace,
            log::Level::Debug,
            log::Level::Info,
            log::Level::Warn,
            log::Level::Error,
        ] {
            log::Log::log(
                &logger,
                &log::Record::builder()
                    .target("lom_editor::test")
                    .level(level)
                    .args(format_args!(
                        "private user chapter14 口令敏感内容 C:/Hidden/secret.txt password=secret"
                    ))
                    .build(),
            );
        }
        for _ in 0..600 {
            logger
                .0
                .send(Command::Line(SystemTime::now(), "INFO test queued".into()))
                .unwrap();
        }
        let (reply, receive) = mpsc::channel();
        logger.0.send(Command::Export(reply)).unwrap();
        let path = receive.recv().unwrap().unwrap();
        let contents = read_zip(&path).join("");
        for level in ["TRACE", "DEBUG", "INFO", "WARN", "ERROR"] {
            assert!(contents.contains(level));
        }
        for secret in ["private", "chapter14", "口令敏感内容", "Hidden", "secret"] {
            assert!(!contents.contains(secret));
        }
        assert_eq!(contents.matches("test queued").count(), 600);
        logger.0.send(Command::Stop).unwrap();
        job.join().unwrap();
        assert_ne!(path, export(&root, SystemTime::now()).unwrap());
    }
    #[test]
    fn utc_rotation_and_recent_window_exclude_stale_lines_and_unrelated_files() {
        assert_eq!(
            stamp(UNIX_EPOCH + Duration::from_millis(123)),
            "1970-01-01T00:00:00.123Z"
        );
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::write(root.join("activity-v1-private.log"), "private").unwrap();
        assert!(export(root, SystemTime::now()).is_err());
        let mut w = Writer::new(root.into());
        let t = SystemTime::now();
        w.write(t - WINDOW - Duration::from_secs(1), "expired")
            .unwrap();
        w.write(t - WINDOW, "INFO boundary").unwrap();
        w.write(t, "INFO first second").unwrap();
        for i in 1..5 {
            w.bytes = LIMIT;
            w.write(t, &format!("INFO session-{i}")).unwrap();
        }
        let all = read_zip(&export(root, t).unwrap());
        assert_eq!(all.len(), 5);
        let text = all.join("");
        assert!(!text.contains("expired") && !text.contains("private") && !text.contains("fake"));
        assert!(text.contains("first second") && text.contains("boundary"));
        assert!(text.lines().all(|l| l.as_bytes().get(23) == Some(&b'Z')));
        assert!(root.join("activity-v1-private.log").exists());
    }
}
