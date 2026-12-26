//! Headless operations that share the editor's preview and game-tool entrypoints.
use anyhow::{ensure, Context, Result};
use lom_core::{load_json, project::Project};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::{atomic::AtomicBool, Arc},
};

pub fn schema() -> Value {
    let mut schema = json!({"request":"COMMAND request.json --json; paths are relative to request.json",
        "extract-assets":{"required":["game","output"],"result":"private preview library under output"},
        "extract-story":{"required":["game"],"optional":["target"],"result":"script/translations, or chapter list if target omitted"},
        "extract-routes":{"required":["game"],"result":"official chapter routes"},
        "extract-audio":{"required":["game","kind","name","output"],"kind":["music","sound","env"],"result":"WAV file"},
        "capture-effects":{"required":["game"],"optional":["runtime","names"],"side_effect":"launches game, captures local particle previews"},
        "asset-query":{"required":[],"optional":crate::asset_query::OPTIONAL_FIELDS,"result":"filtered images, thumbnails, canvas/bounds/anchor/crop evidence; unknown framing requires visual review"},
        "preview":{"required":["project","script","node"],"optional":["library","game"],"result":"offline state and explicit simulation/rendering/asset capability assessment; no image rendered"},
        "render-preview":{"required":["project","script","node","output"],"optional":["library","game","width","height","time"],"result":"pure editor-stage PNG, actual image rendering, no human visual review or game execution"},
        "render-previews":{"required":["project","frames","output"],"optional":["library","game","width","height"],"result":"ordered PNGs, contact sheet and frames.json; one hidden graphics session, shared texture cache"},
        "video-seek":{"required":["video"],"optional":["frame","seconds","script","node","occurrence"],"result":"actual game visit, frame and notes"},
        "video-note":{"required":["video","text"],"optional":["frame","seconds","script","node","occurrence"],"side_effect":"appends a local note to the verified .lomvideo.json index"},
        "render-video":{"required":["project","game","output"],"optional":["script","node","end_node","scope","width","height","fps","auto_speed","choices","choice_hold","runtime","overwrite","background","reuse_from"],"side_effect":"renders native game frames and audio to MP4, default isolated background worker; scope=segment requires script, node and end_node; blocks until completion, progress JSON on stderr and one final result on stdout"},
        "open-editor":{"required":["project"],"optional":["output","script","node"],"side_effect":"imports optionally to output directory, opens a new editor window at script/node"},
        "preview-adjust":{"required":["project","script","node","target","x","y","output"],"optional":["scale","effect_scale"],
            "target":{"kind":["character","mood","overlay","cg","effect"],"id":"character/slot ID","node":"effect source node","action":"optional parallel child index"}},
        "prepare-playtest":{"required":["project","script","output"],"optional":["node","simulate_result"],"result":"isolated presentation-only .lommod, no game writes"},
        "prepare-event-playtest":{"required":["project","event_id","output"],"optional":["entry_mode","source_script","year","month","stage","values","include_official_events","developer_mode"],"result":"isolated event scenario .lommod, preserving conditions and priorities; no game writes or original context execution"},
        "playtest-event":{"required":["project","event_id","game"],"optional":["entry_mode","source_script","year","month","stage","values","include_official_events","developer_mode","runtime"],"side_effect":"installs a temporary event campaign and starts real scheduling; developer_mode explicitly enables in-game navigation in its isolated slot and requires original events"},
        "playtest-status":{"required":["game","request_id"],"result":"one status snapshot with execution evidence, last host observation and current process presence"},
        "playtest":{"required":["project","script","game"],"optional":["node","runtime","simulate_result"],"side_effect":"installs preview/Host and starts playback; returns a queryable request_id, not a claim of visual acceptance"}});
    schema["appearance"] = crate::workspace::appearance_cli::schema();
    schema["dev-project"] = json!({"required":["project","action"],"optional":["other","base","resolve","expected_revision","candidate_revision","edits","script","node","route","output"],
        "actions":["revision","patch","diff","merge","checks","reproduce"],
        "result":"Preview by default. Writes to a new directory require expected_revision. Merge also requires candidate_revision from a resolved preview. Edits address a story and optional node ID with a relative JSON Pointer path and value or remove=true."});
    schema.as_object_mut().unwrap().extend(lom_core::development_tools::schema().as_object().unwrap().clone());
    schema
}

pub fn run(args: &[String]) -> Option<Result<Value>> {
    let command = args.iter().find(|a| a.as_str() != "--json")?.as_str();
    if command == "automation-schema" {
        return Some(Ok(schema()));
    }
    if command == "appearance" {
        let rest: Vec<_> = args.iter().map(String::as_str).filter(|arg| *arg != "--json").skip(1).collect();
        if let Some(result) = crate::workspace::appearance_cli::simple(&rest) {
            return Some(result);
        }
    }
    if !schema().get(command).is_some_and(Value::is_object) {
        return None;
    }
    Some((|| {
        let rest: Vec<_> = args.iter().filter(|arg| arg.as_str() != "--json").collect();
        ensure!(rest.len() == 2, "{command} 需要一个请求 JSON 文件");
        let path = if command.starts_with("csharp-") {
            std::path::absolute(rest[1])?
        } else {
            Path::new(rest[1]).canonicalize()?
        };
        let request = load_json(&path)?;
        execute(command, &request, path.parent().unwrap())
    })())
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key]
        .as_str()
        .with_context(|| format!("{key} 必须是字符串"))
}
fn file(base: &Path, value: &Value, key: &str) -> Result<PathBuf> {
    Ok(base.join(text(value, key)?))
}
fn runtime(base: &Path, value: &Value) -> Result<PathBuf> {
    if value.get("runtime").is_some() {
        file(base, value, "runtime")
    } else {
        crate::components::runtime().context("当前构建未提供内置 Host；请指定 runtime")
    }
}
fn worker(game: &Path, args: &[String]) -> Result<Value> {
    let mut command = Command::new(crate::components::extractor()?);
    command.arg("--game-dir").arg(game).args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let output = command.output()?;
    let result = String::from_utf8(output.stdout)?
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|event| matches!(event["event"].as_str(), Some("result" | "error")))
        .last()
        .context("资源组件未返回结果")?;
    ensure!(
        output.status.success() && result["event"] != "error",
        "{}",
        result["message"].as_str().unwrap_or("资源读取失败")
    );
    Ok(result)
}

pub(crate) fn execute(command: &str, request: &Value, base: &Path) -> Result<Value> {
    if command.starts_with("csharp-") {
        return lom_core::development_tools::execute(command,request,base);
    }
    let contract = schema();
    let spec = contract.get(command).context("未知自动化命令")?;
    for key in request.as_object().context("请求必须是对象")?.keys() {
        ensure!(
            ["required", "optional"].iter().any(|kind| spec[*kind]
                .as_array()
                .is_some_and(|a| a.iter().any(|v| v == key))),
            "{command} 不支持字段 {key}"
        );
    }
    for key in spec["required"].as_array().unwrap() {
        ensure!(
            request.get(key.as_str().unwrap()).is_some(),
            "缺少字段 {key}"
        );
    }
    match command {
        "dev-project" => lom_core::devtools::request::execute(request, base),
        "playtest-status" => {
            let mut status = lom_core::game_tools::read_preview_status(
                &file(base, request, "game")?,
                text(request, "request_id")?,
            )?;
            status["last_confirmed_state"] = status["state"].clone();
            let running = lom_core::game_tools::is_game_running()?;
            status["game_running"] = json!(running);
            status["process_check_scope"] =
                json!("Mortal.exe process name; current scene is not polled");
            status["historical_observation"] = json!(!running);
            status["host_responded"] = json!(matches!(
                status["evidence"].as_str(),
                Some(
                    "host_request"
                        | "lua_start"
                        | "node_trace"
                        | "host_error"
                        | "original_lua_start"
                        | "event_dispatch"
                )
            ));
            status["game_execution_confirmed"] = if status["event_id"].is_string() {
                json!(status["event_entered"] == true)
            } else {
                json!(matches!(
                    status["state"].as_str(),
                    Some("chapter_entered" | "node_entered")
                ))
            };
            if status["state"] == "sent" && running {
                status["state"] = json!("game_started");
                status["evidence"] = json!("process_check");
                status["message"] = json!("已检测到游戏进程，等待 Host 确认目标章节");
            }
            status["ok"] = json!(true);
            status["visual_review_performed"] = json!(false);
            Ok(status)
        }
        "appearance" => crate::workspace::appearance_cli::execute(request, base),
        "asset-query" => crate::asset_query::query(request, base),
        "video-seek"|"video-note"=>{
            crate::video_render::timeline::locate(&file(base,request,"video")?,request,command=="video-note")
        }
        "render-video" => {
            let output = file(base, request, "output")?;
            let overwrite = request
                .get("overwrite")
                .map(|value| value.as_bool().context("overwrite 必须是布尔值"))
                .transpose()?
                .unwrap_or(false);
            crate::video_render::validate_output(&output, overwrite)?;
            let project = Project::open(&file(base, request, "project")?)?;
            let mut prepared = crate::video_render::prepare_request(&project, request)?;
            if request.get("reuse_from").is_some(){
                prepared.reuse_from=Some(file(base,request,"reuse_from")?);
            }
            crate::video_render::render(
                prepared,
                &file(base, request, "game")?,
                &runtime(base, request)?,
                &output,
                overwrite,
                Arc::new(AtomicBool::new(false)),
                |value| eprintln!("{}", json!({"event":"video_progress","progress":value})),
            )
        }
        "prepare-event-playtest" | "playtest-event" => {
            let project = Project::open(&file(base, request, "project")?)?;
            let prepared = crate::scenario_test::prepare_request(&project, request)?;
            if command == "prepare-event-playtest" {
                let output = prepared.project.export(&file(base, request, "output")?)?;
                Ok(
                    json!({"ok":true,"output":output,"event_context":prepared.context(),"game_modified":false,"game_tested":false,"original_predecessor_executed":false,"inherited_ui_checked":false,"visual_review_performed":false}),
                )
            } else {
                crate::tools_panel::play_event_tracked(
                    &prepared,
                    &file(base, request, "game")?,
                    &runtime(base, request)?,
                )
            }
        }
        "render-preview" | "render-previews" => crate::stage_export::render(command, request, base),
        "open-editor" => {
            let (path, project) = prepare_editor_open(request, base)?;
            let mut args = vec![path.clone().into_os_string()];
            for (key, flag) in [("script", "--chapter"), ("node", "--node")] {
                if request.get(key).is_some() {
                    args.push(flag.into());
                    args.push(text(request, key)?.into());
                }
            }
            let pid = spawn_editor_window(&args)?;
            Ok(json!({"ok":true,"output":path,"pid":pid,"chapters":project.stories.len()}))
        }
        "extract-assets" => crate::asset_extraction::extract(
            &crate::components::extractor()?,
            &file(base, request, "game")?,
            &file(base, request, "output")?,
            None,
            Arc::new(AtomicBool::new(false)),
            |event| eprintln!("{event}"),
        ),
        "extract-story" | "extract-routes" => {
            let args = if command == "extract-routes" {
                vec!["--story-routes".into()]
            } else if request.get("target").is_some() {
                vec!["--story-script".into(), text(request, "target")?.into()]
            } else {
                vec!["--story-list".into()]
            };
            worker(&file(base, request, "game")?, &args)
        }
        "extract-audio" => {
            let output = file(base, request, "output")?;
            ensure!(
                output.extension().and_then(|s| s.to_str()) == Some("wav") && !output.exists(),
                "音频输出须为尚不存在的 .wav 文件"
            );
            let temp = lom_core::workdir::create()?;
            let kind = text(request, "kind")?;
            ensure!(
                ["music", "sound", "env"].contains(&kind),
                "音频 kind 必须是 music/sound/env"
            );
            let result = worker(
                &file(base, request, "game")?,
                &[
                    "--audio-kind".into(),
                    kind.into(),
                    "--audio-name".into(),
                    text(request, "name")?.into(),
                    "--audio-output".into(),
                    temp.path().join("preview.wem").to_string_lossy().into(),
                ],
            )?;
            let input = if temp.path().join("preview.txtp").exists() {
                temp.path().join("preview.txtp")
            } else {
                temp.path().join("preview.wem")
            };
            let decoded = temp.path().join("preview.wav");
            let mut decoder = Command::new(crate::components::decoder()?);
            decoder.args(["-i", "-o"]).arg(&decoded).arg(input);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                decoder.creation_flags(0x08000000);
            }
            let decoded_result = decoder.output()?;
            ensure!(
                decoded_result.status.success() && decoded.is_file(),
                "音频解码失败：{}",
                String::from_utf8_lossy(&decoded_result.stderr)
            );
            lom_core::project::atomic_write(&output, &std::fs::read(decoded)?)?;
            Ok(json!({"ok":true,"output":output,"source":result}))
        }
        "capture-effects" => crate::effect_capture::capture(
            &file(base, request, "game")?,
            &runtime(base, request)?,
            request
                .get("names")
                .map(|v| serde_json::from_value(v.clone()))
                .transpose()?,
            Arc::new(AtomicBool::new(false)),
            |event| eprintln!("{event}"),
        ),
        _ => {
            let mut project = Project::open(&file(base, request, "project")?)?;
            let script = text(request, "script")?;
            let story = project.stories.get(script).context("章节不存在")?;
            let node = request
                .get("node")
                .map(|v| v.as_str().context("node 必须是字符串"))
                .transpose()?
                .unwrap_or(story["start"].as_str().context("章节缺少 start")?)
                .to_owned();
            let node = node.as_str();
            let index = story["nodes"]
                .as_array()
                .context("章节缺少 nodes")?
                .iter()
                .position(|n| n["id"] == node)
                .context("节点不存在")?;
            match command {
                "preview" => Ok(
                    json!({"ok":true,"state":crate::preview::simulate(story,node),"assessment":crate::preview_report::assessment(&project,request,base)?,"rendering_performed":false,"visual_review_performed":false,"game_tested":false}),
                ),
                "preview-adjust" => {
                    use crate::preview_layout::{Change, Target};
                    let target = &request["target"];
                    let get_id = || text(target, "id").map(str::to_owned);
                    let target = match text(target, "kind")? {
                        "character" => Target::Character(get_id()?),
                        "mood" => Target::Mood(get_id()?),
                        "overlay" => Target::Overlay(get_id()?),
                        "cg" => Target::Cg,
                        "effect" => Target::Effect {
                            node: text(target, "node")?.into(),
                            action: target
                                .get("action")
                                .map(|v| {
                                    v.as_u64()
                                        .map(|v| v as usize)
                                        .context("action 必须是非负整数")
                                })
                                .transpose()?,
                        },
                        _ => anyhow::bail!("未知预览目标类型"),
                    };
                    let number = |key| {
                        request[key]
                            .as_f64()
                            .with_context(|| format!("{key} 必须是数值"))
                    };
                    let change = Change {
                        target,
                        x: number("x")?,
                        y: number("y")?,
                        scale: request
                            .get("scale")
                            .map(|v| v.as_f64().context("scale 必须是数值"))
                            .transpose()?
                            .unwrap_or(100.0),
                        effect_scale: request
                            .get("effect_scale")
                            .map(|v| serde_json::from_value(v.clone()))
                            .transpose()?,
                    };
                    let selected = crate::preview_layout::apply(
                        project.stories.get_mut(script).unwrap(),
                        index,
                        &change,
                    )?;
                    let issues = lom_core::release::run_preflight(
                        &project,
                        lom_core::release::Profile::Editing,
                        env!("CARGO_PKG_VERSION"),
                    );
                    if issues.iter().any(|i| i.severity == "error") {
                        return Ok(json!({"ok":false,"issues":issues}));
                    }
                    project.save_to(&file(base, request, "output")?)?;
                    Ok(
                        json!({"ok":true,"output":file(base,request,"output")?,"node":project.stories[script]["nodes"][selected]["id"]}),
                    )
                }
                "prepare-playtest" => {
                    let mode = crate::playtest::Mode::from_request(request)?;
                    let preview = crate::tools_panel::prepare_preview_with_mode(
                        project, script, node, &mode,
                    )?;
                    let output = preview.export(&file(base, request, "output")?)?;
                    Ok(
                        json!({"ok":true,"output":output,"script":script,"node":node,"game_modified":false,"test_mode":mode.label()}),
                    )
                }
                "playtest" => crate::tools_panel::play_with_mode(
                    project,
                    script,
                    node,
                    &file(base, request, "game")?,
                    &runtime(base, request)?,
                    &crate::playtest::Mode::from_request(request)?,
                ),
                _ => anyhow::bail!("未知自动化操作"),
            }
        }
    }
}

#[cfg(not(windows))]
fn spawn_editor_window(args: &[std::ffi::OsString]) -> Result<u32> {
    let child = Command::new(std::env::current_exe()?)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    Ok(child.id())
}

#[cfg(windows)]
fn spawn_editor_window(args: &[std::ffi::OsString]) -> Result<u32> {
    // Do not inherit ANY handles: Rust Command's redirected stdio can still
    // leave the caller's capture pipe open in this long-lived GUI process.
    use std::{ffi::c_void, os::windows::ffi::OsStrExt, ptr};
    #[repr(C)]
    struct StartupInfo {
        size: u32,
        reserved: *mut u16,
        desktop: *mut u16,
        title: *mut u16,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        chars_x: u32,
        chars_y: u32,
        fill: u32,
        flags: u32,
        show: u16,
        reserved_len: u16,
        reserved_bytes: *mut u8,
        input: *mut c_void,
        output: *mut c_void,
        error: *mut c_void,
    }
    #[repr(C)]
    struct ProcessInfo {
        process: *mut c_void,
        thread: *mut c_void,
        pid: u32,
        tid: u32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateProcessW(
            app: *const u16,
            command: *mut u16,
            process_attributes: *mut c_void,
            thread_attributes: *mut c_void,
            inherit: i32,
            flags: u32,
            environment: *mut c_void,
            directory: *const u16,
            startup: *mut StartupInfo,
            process: *mut ProcessInfo,
        ) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    let exe = std::env::current_exe()?;
    let application: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut command = Vec::new();
    for argument in std::iter::once(exe.into_os_string()).chain(args.iter().cloned()) {
        if !command.is_empty() {
            command.push(32);
        }
        command.push(34);
        let mut slashes = 0;
        for value in argument.encode_wide() {
            ensure!(value != 0, "启动参数不能包含空字符");
            if value == 92 {
                slashes += 1;
                continue;
            }
            command.extend(std::iter::repeat_n(
                92,
                if value == 34 {
                    slashes * 2 + 1
                } else {
                    slashes
                },
            ));
            command.push(value);
            slashes = 0;
        }
        command.extend(std::iter::repeat_n(92, slashes * 2));
        command.push(34);
    }
    command.push(0);
    let mut startup: StartupInfo = unsafe { std::mem::zeroed() };
    startup.size = std::mem::size_of::<StartupInfo>() as u32;
    let mut process: ProcessInfo = unsafe { std::mem::zeroed() };
    let started = unsafe {
        CreateProcessW(
            application.as_ptr(),
            command.as_mut_ptr(),
            ptr::null_mut(),
            ptr::null_mut(),
            0,
            0x208,
            ptr::null_mut(),
            ptr::null(),
            &mut startup,
            &mut process,
        )
    };
    ensure!(
        started != 0,
        "无法打开编辑器界面：{}",
        std::io::Error::last_os_error()
    );
    unsafe {
        CloseHandle(process.thread);
        CloseHandle(process.process);
    }
    Ok(process.pid)
}

fn prepare_editor_open(request: &Value, base: &Path) -> Result<(PathBuf, Project)> {
    let path = file(base, request, "project")?.canonicalize()?;
    let mut project = Project::open(&path)?;
    let script = request
        .get("script")
        .map(|_| text(request, "script"))
        .transpose()?
        .unwrap_or_else(|| project.manifest["entry"].as_str().unwrap_or(""));
    if request.get("script").is_some() || request.get("node").is_some() {
        let story = project.stories.get(script).context("要打开的章节不存在")?;
        if request.get("node").is_some() {
            ensure!(
                story["nodes"].as_array().is_some_and(|nodes| nodes
                    .iter()
                    .any(|n| n["id"].as_str() == request["node"].as_str())),
                "要打开的节点不存在"
            );
        }
    }
    let output = if request.get("output").is_some() {
        let output = file(base, request, "output")?;
        ensure!(
            !output.is_file()
                && !matches!(
                    output.extension().and_then(|s| s.to_str()),
                    Some("json" | "lommod")
                ),
            "导入目标必须是工程目录"
        );
        project.save_to(&output)?;
        output.canonicalize()?
    } else {
        path
    };
    Ok((output, project))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn video_command_rejects_bad_requests_before_any_game_or_output_writes() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("author");
        Project::new().save_to(&source).unwrap();
        let original = std::fs::read(source.join("manifest.json")).unwrap();
        let output = temp.path().join("keep.mp4");
        std::fs::write(&output, b"existing movie").unwrap();
        let request = json!({"project":"author","game":"not-a-game","output":"keep.mp4"});
        assert!(execute("render-video", &request, temp.path())
            .unwrap_err()
            .to_string()
            .contains("overwrite=true"));
        let request = json!({"project":"author","game":"not-a-game","output":"new.mp4","scope":"step","script":"main","node":"missing"});
        assert!(execute("render-video", &request, temp.path()).is_err());
        assert!(!temp.path().join("not-a-game").exists());
        assert!(!temp.path().join("new.mp4").exists());
        assert_eq!(std::fs::read(output).unwrap(), b"existing movie");
        assert_eq!(
            std::fs::read(source.join("manifest.json")).unwrap(),
            original
        );
    }

    #[test]
    fn released_event_package_prepares_full_context_without_changing_the_author_source() {
        let root = tempfile::tempdir().unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../lom-core/tests/fixtures/released-1.5.9-scenario-modes.lommod");
        let original = std::fs::read(&fixture).unwrap();
        let mut author = Project::open(&fixture).unwrap();
        let identity =
            json!({"id":author.manifest["id"],"campaign_id":author.manifest["campaign_id"]});
        let visit = &mut author.scenario.as_mut().unwrap()["events"][1];
        assert_eq!(visit["id"], "visit");
        visit["trigger"] = json!("story_entry");
        visit.as_object_mut().unwrap().remove("position");
        visit["target"] = json!("section_01_free_03");
        visit["from"] = json!("section_01_free_start_02");
        author.manifest["description"] = json!("旧版作品编辑后检查真实前置衔接");
        // This edit adds a newer entry-hook capability to the released package.
        author.manifest["tested_host_version"] = json!(env!("CARGO_PKG_VERSION"));
        let source = root.path().join("author");
        author.save_to(&source).unwrap();
        let saved_manifest = std::fs::read(source.join("manifest.json")).unwrap();
        let saved_scenario = std::fs::read(source.join("scenario.json")).unwrap();
        let result = execute(
            "prepare-event-playtest",
            &json!({"project":"author","event_id":"visit","output":"event-preview.lommod"}),
            root.path(),
        )
        .unwrap();
        assert_eq!(result["game_modified"], false);
        assert_eq!(result["game_tested"], false);
        assert_eq!(result["event_context"]["entry_mode"], "predecessor");
        assert_eq!(result["original_predecessor_executed"], false);
        let preview = Project::open(&root.path().join("event-preview.lommod")).unwrap();
        assert_eq!(
            preview.scenario.as_ref().unwrap()["events"][0],
            author.scenario.as_ref().unwrap()["events"][1]
        );
        assert_eq!(preview.stories["side"], author.stories["side"]);
        assert!(preview.assets.same_contents(&author.assets).unwrap());
        let entry = author.stories["side"]["start"].as_str().unwrap();
        let assessment = execute(
            "preview",
            &json!({"project":"author","script":"side","node":entry}),
            root.path(),
        )
        .unwrap();
        assert_eq!(
            assessment["assessment"]["original_context"]["inherited_ui_simulated"],
            false
        );
        assert_eq!(
            assessment["assessment"]["original_context"]["story_entry_events"][0]["event_id"],
            "visit"
        );
        assert_eq!(
            std::fs::read(source.join("manifest.json")).unwrap(),
            saved_manifest
        );
        assert_eq!(
            std::fs::read(source.join("scenario.json")).unwrap(),
            saved_scenario
        );
        let exported = root.path().join("author.lommod");
        Project::open(&source).unwrap().export(&exported).unwrap();
        let reopened = Project::open(&exported).unwrap();
        assert_eq!(
            json!({"id":reopened.manifest["id"],"campaign_id":reopened.manifest["campaign_id"]}),
            identity
        );
        assert_eq!(reopened.scenario, author.scenario);
        assert_eq!(reopened.stories, author.stories);
        assert_eq!(std::fs::read(fixture).unwrap(), original);
        let mut entries = lom_core::package::read_package(&exported).unwrap();
        entries.remove("package-content.sha256");
        entries
            .get_mut("lua/main.lua")
            .unwrap()
            .extend_from_slice(b"\nerror('unrelated Lua')\n");
        let bad = root.path().join("tampered.lommod");
        lom_core::package::write_package(entries, &bad).unwrap();
        assert!(Project::open(&bad).is_err());
    }

    #[test]
    fn status_query_never_confuses_sending_with_execution_or_visual_review() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("Mortal.exe"), b"status protocol fixture").unwrap();
        std::fs::create_dir_all(temp.path().join("Mortal_Data/Managed")).unwrap();
        let id = "0123456789abcdef0123456789abcdef";
        lom_core::game_tools::write_preview_launch_status(
            temp.path(),
            "main",
            "start",
            id,
            "sent",
            "waiting",
        )
        .unwrap();
        let request = json!({"game":temp.path(),"request_id":id});
        let value = execute("playtest-status", &request, temp.path()).unwrap();
        assert_eq!(value["last_confirmed_state"], "sent");
        assert_eq!(value["game_execution_confirmed"], false);
        assert_eq!(value["host_responded"], false);
        assert_eq!(value["visual_review_performed"], false);
        lom_core::game_tools::write_preview_launch_status(
            temp.path(),
            "main",
            "start",
            id,
            "failed",
            "failure reason",
        )
        .unwrap();
        let value = execute("playtest-status", &request, temp.path()).unwrap();
        assert_eq!(value["state"], "failed");
        assert_eq!(value["message"], "failure reason");
        let status_path = PathBuf::from(value["status_file"].as_str().unwrap());
        let mut observed = lom_core::load_json(&status_path).unwrap();
        observed["state"] = json!("original_target_entered");
        observed["event_id"] = json!("visit");
        observed["event_entered"] = json!(false);
        observed["evidence"] = json!("original_lua_start");
        lom_core::project::atomic_write(&status_path, &lom_core::stable_json(&observed).unwrap())
            .unwrap();
        let value = execute("playtest-status", &request, temp.path()).unwrap();
        assert_eq!(
            value["game_execution_confirmed"], false,
            "reaching the original target is not proof that the event fired"
        );
        assert_eq!(value["host_responded"], true);
    }
    #[test]
    fn headless_mood_adjustment_and_playtest_use_the_editor_contracts() {
        let temp = tempfile::tempdir().unwrap();
        let mut project = Project::new();
        project.stories.insert(
            "main".into(),
            json!({"story_schema":2,"id":"main","start":"show","nodes":[
            {"id":"show","type":"show","character":"player","position":"M"},
            {"id":"group","type":"parallel","actions":[
                {"type":"shock","character":"player","duration":0.5},
                {"type":"mood","character":"player","enabled":true,"icon":"shock"}]},
            {"id":"end","type":"end"}]}),
        );
        project.save_to(&temp.path().join("original")).unwrap();
        let original = std::fs::read(temp.path().join("original/story/main.json")).unwrap();
        let result = execute(
            "preview",
            &json!({"project":"original","script":"main","node":"group"}),
            temp.path(),
        )
        .unwrap();
        assert_eq!(result["state"]["mood_overrides"]["player"]["icon"], "shock");
        execute("preview-adjust",&json!({"project":"original","script":"main","node":"group","target":{"kind":"mood","id":"player"},"x":42.5,"y":23,"output":"adjusted"}),temp.path()).unwrap();
        let adjusted = Project::open(&temp.path().join("adjusted")).unwrap();
        assert_eq!(
            adjusted.stories["main"]["nodes"][1]["actions"][1]["offset_x"],
            42.5
        );
        assert_eq!(
            adjusted.stories["main"]["nodes"][1]["actions"][0],
            project.stories["main"]["nodes"][1]["actions"][0]
        );
        let result = execute(
            "prepare-playtest",
            &json!({"project":"adjusted","script":"main","node":"group","output":"preview.lommod"}),
            temp.path(),
        )
        .unwrap();
        assert_eq!(result["game_modified"], false);
        let preview = Project::open(&temp.path().join("preview.lommod")).unwrap();
        assert_eq!(preview.manifest["id"], lom_core::game_tools::PREVIEW_ID);
        assert!(preview.scenario.is_none());
        assert_eq!(
            std::fs::read(temp.path().join("original/story/main.json")).unwrap(),
            original
        );
    }
    #[test]
    fn unknown_operation_fields_fail_before_output() {
        let temp = tempfile::tempdir().unwrap();
        let error = execute(
            "extract-assets",
            &json!({"game":"absent","output":"output","typo":true}),
            temp.path(),
        )
        .unwrap_err();
        assert!(error.to_string().contains("typo"));
        assert!(!temp.path().join("output").exists());
    }
    #[test]
    fn editor_import_preserves_source_and_validates_requested_location() {
        let temp = tempfile::tempdir().unwrap();
        let project = Project::new();
        let package = project.export(&temp.path().join("source.lommod")).unwrap();
        let before = std::fs::read(&package).unwrap();
        let (output, opened) = prepare_editor_open(
            &json!({"project":"source.lommod","output":"imported","script":"main","node":"say1"}),
            temp.path(),
        )
        .unwrap();
        assert_eq!(Project::open(&output).unwrap().stories, project.stories);
        assert_eq!(
            opened.manifest["campaign_id"],
            project.manifest["campaign_id"]
        );
        assert_eq!(std::fs::read(package).unwrap(), before);
        assert!(prepare_editor_open(
            &json!({"project":"source.lommod","output":"invalid","script":"missing"}),
            temp.path()
        )
        .is_err());
        assert!(!temp.path().join("invalid").exists());
    }
}
