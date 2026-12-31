#![cfg(windows)]
use lom_core::editor_update::{finish_job, InstallJob, PROGRAM_FILES};
use std::{
    fs,
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    process::{Command, Stdio},
    time::Duration,
};

fn parent() -> std::process::Child {
    Command::new("cmd.exe")
        .args(["/D", "/C", "set /p LOM_UPDATE_TEST_WAIT="])
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

#[test]
fn native_installer_waits_and_preserves_user_data_and_locked_targets() {
    // All cases have independent workspaces. Keep one editor alive until
    // every installer has had the same opportunity to exit or touch files.
    let mut editor = parent();
    let mut pending = Vec::new();
    let markers = [
        "project/story/main.json",
        "repository/assets/user/my.music/track.ogg",
        "preferences.json",
    ];
    for (locked, missing) in [
        (false, vec![]),
        (true, vec![]),
        (false, vec!["lomc.exe"]),
        (false, vec!["runtime/MortalModHost.dll"]),
        (
            false,
            vec![
                "lomc.exe",
                "runtime/MortalModHost.dll",
                "runtime/NVorbis.dll",
            ],
        ),
        (true, vec!["lomc.exe", "runtime/MortalModHost.dll"]),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let local = temp.path().join("local");
        let work = local.join("lom_modkit/cache/work");
        fs::create_dir_all(&work).unwrap();
        let stage = tempfile::Builder::new()
            .prefix("lom-modkit-")
            .tempdir_in(&work)
            .unwrap();
        let root = temp.path().join("Editor 中文 [test]");
        for (_, name) in PROGRAM_FILES {
            fs::create_dir_all(root.join(name).parent().unwrap()).unwrap();
            fs::write(root.join(name), b"old").unwrap();
            fs::create_dir_all(stage.path().join("bundle").join(name).parent().unwrap()).unwrap();
            fs::write(stage.path().join("bundle").join(name), b"new").unwrap();
        }
        for name in &missing {
            fs::remove_file(root.join(name)).unwrap();
        }
        if missing.contains(&"runtime/MortalModHost.dll")
            && missing.contains(&"runtime/NVorbis.dll")
        {
            fs::remove_dir(root.join("runtime")).unwrap();
        }
        for name in markers {
            fs::create_dir_all(root.join(name).parent().unwrap()).unwrap();
            fs::write(root.join(name), b"my data").unwrap();
        }
        let lock = locked.then(|| {
            fs::OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(root.join("lom-editor.exe"))
                .unwrap()
        });
        let job_path = stage.path().join("install.json");
        let job = InstallJob {
            root: root.clone(),
            stage: stage.path().into(),
            files: PROGRAM_FILES
                .iter()
                .map(|(_, path)| path.to_string())
                .collect(),
            parent_pid: editor.id(),
            project: None,
            restart: false,
            installer_pid: None,
        };
        fs::write(&job_path, serde_json::to_vec(&job).unwrap()).unwrap();
        let installer = Command::new(env!("CARGO_BIN_EXE_lomc"))
            .arg("--apply-editor-update")
            .arg(&job_path)
            .env("LOCALAPPDATA", &local)
            .creation_flags(0x08000000)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        pending.push((installer, locked, missing, root, lock, stage, temp));
    }
    std::thread::sleep(Duration::from_millis(300));
    assert!(editor.try_wait().unwrap().is_none());
    for (installer, _, missing, root, _, stage, _) in &mut pending {
        assert!(
            installer.try_wait().unwrap().is_none(),
            "installer returned while the editor was running"
        );
        assert!(stage.path().join("install.json").is_file());
        for (_, name) in PROGRAM_FILES {
            if missing.contains(&name) {
                assert!(!root.join(name).exists());
            } else {
                assert_eq!(fs::read(root.join(name)).unwrap(), b"old");
            }
        }
    }
    // Child::wait closes piped stdin, allowing the fake editor to exit.
    editor.wait().unwrap();
    for (installer, locked, missing, root, lock, stage, _temp) in pending {
        let output = installer.wait_with_output().unwrap();
        assert_eq!(
            output.status.success(),
            !locked,
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        for (_, name) in PROGRAM_FILES {
            if locked && missing.contains(&name) {
                assert!(
                    !root.join(name).exists(),
                    "locked install must not create {name}"
                );
                continue;
            }
            assert_eq!(
                fs::read(root.join(name)).unwrap(),
                if locked { b"old" } else { b"new" }
            );
        }
        for name in markers {
            assert_eq!(fs::read(root.join(name)).unwrap(), b"my data");
        }
        assert!(!stage.path().exists());
        drop(lock);
    }
}

#[test]
fn native_cleanup_waits_for_its_installer_before_removing_the_private_cache() {
    // Exercise this in a child test process so LOCALAPPDATA stays isolated.
    const PROBE: &str = "LOM_NATIVE_CLEANUP_PROBE";
    if let Some(path) = std::env::var_os(PROBE) {
        finish_job(std::path::Path::new(&path)).unwrap();
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let local = temp.path().join("local");
    let work = local.join("lom_modkit/cache/work");
    fs::create_dir_all(&work).unwrap();
    let stage = tempfile::Builder::new()
        .prefix("lom-modkit-")
        .tempdir_in(&work)
        .unwrap();
    let root = temp.path().join("Editor");
    fs::create_dir_all(root.join("runtime")).unwrap();
    fs::write(root.join("lomc.exe"), b"keep cli").unwrap();
    fs::write(root.join("lom-editor.exe"), b"keep editor").unwrap();
    fs::write(root.join("runtime/MortalModHost.dll"), b"keep host").unwrap();
    let mut helper = parent();
    let job_path = stage.path().join("install.json");
    let job = InstallJob {
        root: root.clone(),
        stage: stage.path().into(),
        files: vec!["lom-editor.exe".into()],
        parent_pid: helper.id(),
        project: None,
        restart: true,
        installer_pid: Some(helper.id()),
    };
    fs::write(&job_path, serde_json::to_vec(&job).unwrap()).unwrap();
    let mut cleanup = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "native_cleanup_waits_for_its_installer_before_removing_the_private_cache",
        ])
        .env("LOCALAPPDATA", &local)
        .env(PROBE, &job_path)
        .creation_flags(0x08000000)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(helper.try_wait().unwrap().is_none());
    assert!(
        cleanup.try_wait().unwrap().is_none(),
        "cleanup returned before the installer exited"
    );
    assert!(
        job_path.is_file(),
        "active installer still needs the private cache"
    );
    helper.wait().unwrap();
    let output = cleanup.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!stage.path().exists());
    assert_eq!(
        fs::read(root.join("lom-editor.exe")).unwrap(),
        b"keep editor"
    );
}
