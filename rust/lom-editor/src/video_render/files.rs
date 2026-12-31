//! File hand-off between the Windows game process, encoder and editor.
use super::*;
use std::io;

fn busy(error: &io::Error) -> bool {
    // ERROR_SHARING_VIOLATION / ERROR_LOCK_VIOLATION. Never retry a bad
    // permission, a malformed document or an existing no-clobber target.
    cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33))
}

fn retry<T>(operation: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    retry_with(operation, std::thread::sleep)
}

fn retry_with<T>(
    mut operation: impl FnMut() -> io::Result<T>,
    mut wait: impl FnMut(Duration),
) -> io::Result<T> {
    let mut delays = [15, 30, 60, 120, 240, 300, 300, 300, 300, 300, 300].into_iter();
    loop {
        match operation() {
            Err(e) if busy(&e) => match delays.next() {
                Some(ms) => wait(Duration::from_millis(ms)),
                None => return Err(e),
            },
            other => return other,
        }
    }
}

/// A previous snapshot can briefly be unavailable during ReplaceFile. While
/// the game runs, keep polling (including cancellation) instead of dropping
/// the worker. After exit there will be no further updates, so wait for the
/// final read here. Older Hosts publish all states in status.json.
pub(super) fn status(directory: &Path, exited: bool) -> Result<Option<Value>> {
    for name in ["status.final.json", "status.json"] {
        let path = directory.join(name);
        let read = || fs::read(&path);
        let result = if exited { retry(read) } else { read() };
        let bytes = match result {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) if !exited && busy(&e) => return Ok(None),
            Err(e) => {
                return Err(e).with_context(|| format!("无法读取视频任务状态：{}", path.display()))
            }
        };
        let json = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
        return serde_json::from_slice(json)
            .map(Some)
            .with_context(|| format!("视频任务状态格式错误：{}", path.display()));
    }
    Ok(None)
}

pub(super) fn open(path: &Path) -> io::Result<fs::File> {
    retry(|| fs::File::open(path))
}

/// Check both destinations before starting an explicit overwrite and again
/// before replacing either file. No writes or truncation during this check.
#[cfg(windows)]
pub(super) fn check_replacement(output: &Path) -> Result<()> {
    check_replacement_with(output, std::thread::sleep)
}

#[cfg(windows)]
fn check_replacement_with(output: &Path, mut wait: impl FnMut(Duration)) -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    for path in [output, &timeline::sidecar(output)] {
        let probe = || fs::OpenOptions::new().access_mode(0x0001_0000).open(path);
        match retry_with(probe, &mut wait) {
            Ok(_) => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => {
                return Err(e).with_context(|| format!("无法替换视频输出文件：{}", path.display()))
            }
        }
    }
    Ok(())
}

/// A failed persist returns the original temporary file. Retry just the
/// rename, never the encode, copy or overwrite decision.
pub(super) fn persist(
    temp: tempfile::NamedTempFile,
    destination: &Path,
    overwrite: bool,
) -> io::Result<()> {
    let mut pending = Some(temp);
    retry(|| {
        let file = pending.take().unwrap();
        let result = if overwrite {
            file.persist(destination)
        } else {
            file.persist_noclobber(destination)
        };
        match result {
            Ok(_) => Ok(()),
            Err(e) => {
                pending = Some(e.file);
                Err(e.error)
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_result_wins_over_stale_progress_but_bad_status_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        let dir = folder.path();
        assert_eq!(status(dir, false).unwrap(), None);
        let path = dir.join("status.json");
        fs::write(&path, b"{").unwrap();
        assert!(status(dir, false).is_err());
        fs::write(&path, "\u{feff}{\"state\":\"running\"}").unwrap();
        assert_eq!(status(dir, false).unwrap().unwrap()["state"], "running");
        for state in ["complete", "cancelled", "error"] {
            fs::write(
                dir.join("status.final.json"),
                json!({"state": state}).to_string(),
            )
            .unwrap();
            assert_eq!(status(dir, true).unwrap().unwrap()["state"], state);
        }
        fs::remove_file(dir.join("status.final.json")).unwrap();
        fs::write(&path, r#"{"state":"complete"}"#).unwrap();
        assert_eq!(status(dir, true).unwrap().unwrap()["state"], "complete");
    }

    #[cfg(windows)]
    #[test]
    fn busy_progress_is_skipped_and_the_last_read_survives_a_sharing_violation() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = tempfile::tempdir().unwrap();
        let dir = folder.path();
        let path = dir.join("status.json");
        fs::write(&path, r#"{"state":"complete"}"#).unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        assert_eq!(status(dir, false).unwrap(), None);
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(90));
            drop(lock);
        });
        assert_eq!(status(dir, true).unwrap().unwrap()["state"], "complete");
        release.join().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_locked_index_is_checked_before_replacing_the_movie() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("prior.mp4");
        let side = timeline::sidecar(&path);
        fs::write(&path, b"old movie").unwrap();
        fs::write(&side, b"old index").unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&side)
            .unwrap();
        // The real lock remains held through every retry. Record the full
        // schedule without sleeping for an error that cannot resolve.
        let mut delays = Vec::new();
        let err = check_replacement_with(&path, |d| delays.push(d.as_millis())).unwrap_err();
        assert_eq!(delays, [15, 30, 60, 120, 240, 300, 300, 300, 300, 300, 300]);
        assert!(err.to_string().contains("prior.lomvideo.json"));
        drop(lock);
        check_replacement(&path).unwrap();
        assert_eq!(fs::read(path).unwrap(), b"old movie");
        assert_eq!(fs::read(side).unwrap(), b"old index");
    }
}
