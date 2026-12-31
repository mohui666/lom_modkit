mod editor_log;
// Existing stderr diagnostics remain visible to command-line callers.
macro_rules! eprintln {
    ($($arg:tt)*) => {{
        let message = format!($($arg)*);
        log::warn!("{}", message);
        std::eprintln!("{}", message);
    }};
}
mod activity_menu_ui;
mod asset_extraction;
mod asset_query;
mod authoring;
mod automation;
mod components;
mod editor_update;
mod effect_capture;
mod error_location;
mod error_ui;
mod feedback;
mod file_dialog;
mod forms;
mod game_flags;
mod game_setup;
mod gif_preview;
mod graph_edges;
mod help;
mod http_download;
mod i18n;
mod initial_setup;
mod json;
mod macos_window;
mod march_event;
mod march_map;
mod native_forms;
mod persistence;
mod play_bundle;
mod playtest;
mod preview;
mod preview_event_fade;
mod preview_layout;
mod preview_report;
mod route_map;
mod shell;
mod spatial;
mod stage_export;
mod standalone_smoke;
mod tool_report;
mod tools_panel;
mod vanilla_panel;
mod video_render;
mod video_worker;
mod workers;
mod workspace;

// Unit tests must not load a developer's installed libraries, preferences,
// recoveries or recent projects. Tests of real data pass explicit paths.
#[cfg(test)]
fn test_profile() -> std::path::PathBuf {
    thread_local! {
        static ROOT: tempfile::TempDir = tempfile::tempdir().expect("test profile");
    }
    ROOT.with(|dir| dir.path().to_owned())
}

#[test]
fn wgpu_renderer_has_a_native_device_backend() {
    // eframe default-features=false otherwise builds only the wgpu API.
    let enabled = wgpu::Instance::enabled_backend_features();
    #[cfg(windows)]
    assert!(enabled.contains(wgpu::Backends::DX12));
    #[cfg(target_os = "macos")]
    assert!(enabled.contains(wgpu::Backends::METAL));
    #[cfg(all(not(windows), not(target_os = "macos")))]
    assert!(enabled.contains(wgpu::Backends::VULKAN));
}

fn main() -> eframe::Result {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if matches!(args.first().map(String::as_str), Some("--help" | "-h")) {
        println!("活侠传剧情编辑器 {}\n用法：lom-editor [工程目录/JSON/lommod/ZIP/7z]\n  --renderer glow|wgpu    选择编辑器渲染后端，默认 glow\n  --cli <命令>               执行 CLI，不打开编辑器\n  --cli automation-schema    查询素材、舞台出图、试玩和开发扩展接口\n  --cli appearance [schema|list|targets|请求.json] --json   编辑器配色、贴图与主题管理\n  --cli csharp-export/csharp-build/csharp-install <请求.json> --json\n  --cli dev-project <请求.json> --json   工程差异、合并、增量编辑与复现\n  --cli sdk -o <新目录>      导出 Python SDK 和 VS Code 扩展\n  --export-recent-logs       导出最近 2 小时的脱敏编辑器日志 ZIP\n  --smoke-preview <工程>     编译、表单与离线模拟检查（不渲染画面）\n  --help / --version         显示帮助／版本", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if matches!(args.first().map(String::as_str), Some("--version" | "-V")) {
        println!("lom-editor {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args.first().is_some_and(|s| s == "--export-recent-logs") {
        match editor_log::export_previous() {
            Ok(path) => println!("{}", path.display()),
            Err(e) => {
                eprintln!("{e:#}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    let _log_guard = editor_log::start()
        .map_err(|e| std::eprintln!("Editor log: {e:#}"))
        .ok();
    let mode = match args.first().map(String::as_str) {
        Some("--cli") => "cli",
        Some("--component-task") => "component",
        Some("--standalone-smoke" | "--smoke-preview") => "smoke",
        Some("--apply-editor-update") => "update",
        _ => "gui",
    };
    crate::editor_log::operation!("mode", name = mode);
    if matches!(mode, "cli" | "component") {
        if let Some(cmd) = args
            .get(1)
            .filter(|s| s.len() <= 48 && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'))
        {
            crate::editor_log::operation!(
                "command",
                name = match cmd.as_str() {
                    "sdk" => "sdk",
                    "check" => "check",
                    "inspect" => "inspect",
                    "export" => "export",
                    "build" => "build",
                    "dev-project" => "dev-project",
                    "--self-check" => "self-check",
                    _ => "other",
                }
            );
        }
    }
    if args.first().is_some_and(|s| s == "--cli") {
        if let Some(result) = automation::run(&args[1..]) {
            match result {
                Ok(value) => {
                    println!("{value}");
                    editor_log::exit(if value["ok"] == false { 1 } else { 0 });
                }
                Err(error) => {
                    log::error!("{error:#}");
                    println!(
                        "{}",
                        serde_json::json!({"ok":false,"errors":[format!("{error:#}")]})
                    );
                    editor_log::exit(1);
                }
            }
        }
        match components::cli_task(&args[1..]) {
            Ok(code) => editor_log::exit(code),
            Err(error) => {
                if args.iter().any(|s| s == "--json") {
                    log::error!("{error:#}");
                    println!(
                        "{}",
                        serde_json::json!({"ok":false,"errors":[format!("{error:#}")],"warnings":[]})
                    );
                } else {
                    eprintln!("{error:#}");
                }
                editor_log::exit(1);
            }
        }
    }
    #[cfg(windows)]
    if args.first().is_some_and(|s| s == "--apply-editor-update") {
        let result = if args.len() == 2 {
            lom_core::editor_update::apply_job(std::path::Path::new(&args[1]))
        } else {
            Err(anyhow::anyhow!("更新助手需要安装任务文件"))
        };
        match result {
            Ok(()) => editor_log::exit(0),
            Err(error) => {
                eprintln!("{error:#}");
                editor_log::exit(1);
            }
        }
    }
    if let Err(error) = components::root() {
        eprintln!("{error:#}");
        let headless = args.iter().any(|arg| {
            matches!(
                arg.as_str(),
                "--smoke-preview" | "--standalone-smoke" | "--component-task" | "--screenshot"
            )
        });
        if !headless {
            rfd::MessageDialog::new()
                .set_title("无法准备编辑器组件")
                .set_description(format!("编辑器内置组件准备失败。\n\n{error:#}"))
                .set_level(rfd::MessageLevel::Error)
                .show();
        }
        return Err(eframe::Error::AppCreation(error.into()));
    }
    if args.first().is_some_and(|s| s == "--component-task") {
        match components::task(&args[1..]) {
            Ok(code) => editor_log::exit(code),
            Err(error) => {
                eprintln!("{error:#}");
                editor_log::exit(1);
            }
        }
    }
    if args.first().is_some_and(|s| s == "--standalone-smoke") {
        let result = if args.len() == 4 {
            standalone_smoke::run(
                std::path::Path::new(&args[1]),
                std::path::Path::new(&args[2]),
                std::path::Path::new(&args[3]),
            )
        } else {
            Err(anyhow::anyhow!("需要项目、游戏目录、输出目录"))
        };
        match result {
            Ok(()) => return Ok(()),
            Err(error) => {
                eprintln!("{error:#}");
                editor_log::exit(1);
            }
        }
    }
    workspace::run().inspect_err(|error| log::error!("editor exit: {error}"))
}
mod advanced;

mod audio;
mod character_profile_panel;
mod content_panel;
mod manifest_panel;
mod preview_audio;
mod scenario_advice;
mod scenario_panel;
mod scenario_quick;
mod scenario_settings;
mod scenario_task_states;
mod scenario_test;
