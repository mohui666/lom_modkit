use anyhow::{bail, Context, Result};
use lom_core::{
    codegen, load_json, localization, package, project::Project, stable_json, validate,
};
use serde_json::json;
use std::{env, fs, path::PathBuf};
mod authoring;
mod vscode;

fn run() -> Result<i32> {
    let mut args: Vec<String> = env::args().skip(1).collect();
    #[cfg(windows)]
    if args.first().map(String::as_str) == Some("--apply-editor-update") {
        anyhow::ensure!(args.len() == 2, "更新助手需要安装任务文件");
        lom_core::editor_update::apply_job(&PathBuf::from(&args[1]))?;
        return Ok(0);
    }
    if args.is_empty() || args.iter().any(|s| s == "--help" || s == "-h") {
        println!("文本生成 MOD: lomc text-mod <剧本.txt> -o <新文件.lommod> [--title 作品名] [--plain] [--json]");
        println!("开发者工具  lomc dev-project <请求.json> --json\n导出 Python SDK 和 VS Code 扩展  lomc sdk -o <新目录> --json");
        println!(concat!("lomc ", env!("CARGO_PKG_VERSION"), " — Rust 活侠传剧情工具\n\n用法: lomc <check|build|compile|pack|inspect|new-story> <路径> [-o 输出] [--json] [--locale chs|cht|ja|ko]\n水印: lomc detect-watermark <图片> [--json]\n      lomc detect-watermark-video <视频> [--ffmpeg 路径] [--interval 秒] [--max-frames 数量] [--json]\n\ncheck 校验剧情；build/compile 生成 Lua；pack 生成 v3 .lommod；inspect 验证完整性与源码/Lua一致性。\n扩展: analyze/test/statistics/preflight <项目> [--profile editing|release]\n      release <项目> -o <输出目录>\n      migrate <JSON> [--kind story|manifest|content]\n      content-inspect/content-import <.lomcontent> [--library 目录]\n      author <请求.json> [-o 输出.json]\n      edit <story.json> --operations <操作数组.json> [-o 输出.json]"));
        println!("游玩包: play-bundle <项目> -o <输出.zip 或 .exe> --runtime-dir <宿主目录> --loader-x86 <加载器.zip> --loader-x64 <加载器.zip>\n        install-play-bundle <解压目录或安装.exe> [--game <游戏目录>]");
        println!("对象创作: schema <nodes|catalog|forms|defaults|project> [-o JSON] [--summary]\n          schema catalog [--filter 关键词]\n          sdk -o <Python接口目录>\n          csharp-export/csharp-build/csharp-install <请求.json> --json\n          project <工程请求.json> -o <编辑器工程目录>\n          project-read <工程或包> [-o JSON] [--summary]\n          export <工程或包> -o <.lommod>\n          texts <章节.json> [-o JSON] [--summary]\n--summary 配合 -o 只在标准输出显示简短摘要，文件仍保存完整内容。\n单文件编辑器: lom-editor.exe --cli <以上命令>");
        return Ok(0);
    }
    if args[0] == "--version" {
        println!("lomc {} (Rust)", env!("CARGO_PKG_VERSION"));
        return Ok(0);
    }
    let as_json = args.iter().any(|s| s == "--json");
    args.retain(|s| s != "--json");
    let command = args.remove(0);
    let path = if command == "sdk" {
        PathBuf::new()
    } else {
        PathBuf::from(args.first().context("缺少输入路径")?.clone())
    };
    if command != "sdk" {
        args.remove(0);
    }
    let mut output = None;
    let mut title = None;
    let mut plain = false;
    let mut kind = "story".to_owned();
    let mut profile = "editing".to_owned();
    let mut library = lom_core::content::default_repository_root();
    let mut locale = None;
    let mut index = 0;
    let mut ffmpeg = None;
    let mut interval = 2.0;
    let mut max_frames = 12;
    let mut runtime_dir = None;
    let mut game_dir = None;
    let mut loader_archives = std::collections::BTreeMap::new();
    let mut operations = None;
    let mut filter = None;
    let mut summary = false;
    while index < args.len() {
        match args[index].as_str() {
            "--filter" if command == "schema" => {
                index += 1;
                filter = Some(args.get(index).context("缺少筛选关键词")?.clone());
            }
            "--summary" => summary = true,
            "--runtime-dir" => {
                index += 1;
                runtime_dir = Some(PathBuf::from(args.get(index).context("缺少运行时目录")?));
            }
            "--game" => {
                index += 1;
                game_dir = Some(PathBuf::from(args.get(index).context("缺少游戏目录")?));
            }
            "--loader-x86" | "--loader-x64" => {
                let architecture = args[index].strip_prefix("--loader-").unwrap().to_owned();
                index += 1;
                loader_archives.insert(
                    architecture,
                    PathBuf::from(args.get(index).context("缺少加载组件 ZIP")?),
                );
            }
            "--operations" => {
                index += 1;
                operations = Some(PathBuf::from(args.get(index).context("缺少操作文件")?));
            }
            "--kind" => {
                index += 1;
                kind = args.get(index).context("缺少迁移类型")?.clone();
            }
            "--profile" => {
                index += 1;
                profile = args.get(index).context("缺少检查模式")?.clone();
            }
            "--library" => {
                index += 1;
                library = PathBuf::from(args.get(index).context("缺少内容库目录")?);
            }
            "--plain" if command == "text-mod" => plain = true,
            "--title" if matches!(command.as_str(), "new-story" | "text-mod") => {
                index += 1;
                title = Some(args.get(index).context("缺少标题")?.clone());
            }
            "-o" | "--output" => {
                index += 1;
                output = Some(PathBuf::from(args.get(index).context("缺少输出路径")?));
            }
            "--locale" => {
                index += 1;
                locale = Some(args.get(index).context("缺少 locale")?.clone());
            }
            "--ffmpeg" => {
                index += 1;
                ffmpeg = Some(PathBuf::from(args.get(index).context("缺少 FFmpeg 路径")?));
            }
            "--interval" => {
                index += 1;
                interval = args.get(index).context("缺少 interval")?.parse()?;
            }
            "--max-frames" => {
                index += 1;
                max_frames = args.get(index).context("缺少 max-frames")?.parse()?;
            }
            other => bail!("未知参数: {other}"),
        }
        index += 1;
    }
    let summary_output = if summary {
        anyhow::ensure!(
            matches!(
                command.as_str(),
                "schema" | "project-read" | "texts" | "author" | "edit"
            ),
            "--summary 仅用于 schema/project-read/texts/author/edit 的 JSON 文件输出"
        );
        Some(output.clone().context("--summary 需要 -o 输出文件")?)
    } else {
        None
    };
    let mut result = match command.as_str() {
        "schema" => {
            let result = authoring::filtered_schema(
                path.to_str().context("schema 分类无效")?,
                filter.as_deref(),
            )?;
            if let Some(output) = output {
                lom_core::project::atomic_write(&output, &stable_json(&result)?)?;
            }
            result
        }
        "dev-project" => {
            anyhow::ensure!(args.is_empty(), "dev-project 只接受请求 JSON 和 --json");
            let file = std::path::absolute(&path)?;
            lom_core::devtools::request::execute(
                &load_json(&file)?,
                file.parent().context("缺少请求目录")?,
            )?
        }
        "csharp-export" | "csharp-build" | "csharp-install" => {
            anyhow::ensure!(args.is_empty(), "{command} 只接受请求 JSON 和 --json");
            let file = std::path::absolute(&path)?;
            lom_core::development_tools::execute(&command,&load_json(&file)?,file.parent().context("缺少请求目录")?)?
        }
        "sdk" => authoring::sdk(&output.context("sdk 需要 -o 输出目录")?)?,
        "project" => authoring::build(&path, &output.context("project 需要 -o 工程目录")?)?,
        "project-read" => {
            let result = authoring::read(&path)?;
            if let Some(output) = output {
                lom_core::project::atomic_write(&output, &stable_json(&result)?)?;
            }
            result
        }
        "text-mod" => {
            let output = output.context("text-mod 需要 -o 新文件.lommod")?;
            let text = lom_core::text_mod::read(&path)?;
            let draft = lom_core::text_mod::generate(&text, title.as_deref().unwrap_or(""), plain)
                .with_context(|| path.display().to_string())?;
            let output = draft.export(&output)?;
            json!({"ok":true, "output":output, "name":draft.project.manifest["name"],
                "chapters":draft.project.stories.len(), "lines":draft.lines,
                "choices":draft.choices, "cast":draft.cast, "offscreen":draft.offscreen, "review":draft.review,
                "view_substitutions":draft.view_substitutions})
        }
        "export" => {
            let project = if path.is_file() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip") || e.eq_ignore_ascii_case("7z")) {
                lom_core::legacy_sources::Sources::open(&path)?.convert()?
            } else {
                Project::open_read_only(&path)?
            };
            let output = project.export(&output.context("export 需要 -o .lommod 输出路径")?)?;
            json!({"ok":true,"output":output})
        }
        "texts" => {
            let result =
                json!({"ok":true,"texts":localization::iter_localizable_texts(&load_json(&path)?)});
            if let Some(output) = output {
                lom_core::project::atomic_write(&output, &stable_json(&result)?)?;
            }
            result
        }
        "install-play-bundle" => {
            let game = if let Some(game) = game_dir {
                game
            } else {
                let games = lom_core::game_discovery::installed_games()?;
                if games.len() == 1 {
                    games[0].clone()
                } else {
                    use std::io::Write;
                    print!("请输入《活侠传》游戏目录（包含 Mortal.exe）：");
                    std::io::stdout().flush()?;
                    let mut input = String::new();
                    std::io::stdin().read_line(&mut input)?;
                    let input = input.trim().trim_matches('"');
                    anyhow::ensure!(!input.is_empty(), "未指定游戏目录，安装未执行");
                    PathBuf::from(input)
                }
            };
            lom_core::release::install_play_bundle(&path, &game)?
        }
        "play-bundle" => {
            let project = Project::open_read_only(&path)?;
            let runtime = runtime_dir.context("完整游玩包需要 --runtime-dir 目录")?;
            let version =
                lom_core::game_tools::host_file_version(&runtime.join("MortalModHost.dll"))?;
            let output = output.context("完整游玩包需要 -o 输出文件")?;
            let cli = env::current_exe()?;
            let single_file = output.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
            let result = if single_file {
                anyhow::ensure!(cfg!(windows), "一键安装包请在 Windows 导出");
                lom_core::release::build_play_installer(
                    &project, &output, &runtime, &cli.with_file_name("lom-install.exe"),
                    &loader_archives, &version,
                )?
            } else {
                lom_core::release::build_play_bundle(
                    &project, &output, &runtime, &cli, &loader_archives, &version,
                )?
            };
            serde_json::to_value(result)?
        }
        "author" => {
            let request = load_json(&path)?;
            let response = lom_core::story_api::execute(
                request["op"].as_str().context("缺少 op")?,
                request.get("params").unwrap_or(&request),
            )?;
            if let Some(output) = output {
                lom_core::project::atomic_write(&output, &stable_json(&response)?)?;
            }
            json!({"ok":true,"result":response["result"],"after":response["after"]})
        }
        "edit" => {
            let story = load_json(&path)?;
            let ops = load_json(operations.context("需要 --operations JSON 文件")?)?;
            let next = lom_core::story_api::apply(&story, &ops)?;
            let target = output.unwrap_or(path.clone());
            lom_core::project::atomic_write(&target, &stable_json(&next)?)?;
            json!({"ok":true,"output":target,"story":next})
        }
        "analyze" => {
            let project = Project::open_read_only(&path)?;
            lom_core::analysis::analyze_project(&project.stories, &project.manifest)
        }
        "test" => {
            let project = Project::open_read_only(&path)?;
            let tests = project
                .stories
                .values()
                .flat_map(|s| {
                    s["_editor"]["tests"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                })
                .collect::<Vec<_>>();
            anyhow::ensure!(!tests.is_empty(), "项目尚未定义离线测试");
            let results = lom_core::analysis::run_story_tests(&project.stories, &json!(tests))?;
            json!({"ok":results.as_array().is_some_and(|rows|rows.iter().all(|row|row["status"]=="pass")),"results":results})
        }
        "statistics" => {
            let project = Project::open_read_only(&path)?;
            let assets = project.assets.keys().cloned().collect::<Vec<_>>();
            json!({"statistics":lom_core::release::statistics_with_manifest(&project.stories,&project.manifest,Some(&assets)),"voice":lom_core::release::calculate_voice_coverage(&project.stories)})
        }
        "preflight" => {
            let project = Project::open_read_only(&path)?;
            anyhow::ensure!(
                ["editing", "release"].contains(&profile.as_str()),
                "profile 必须是 editing 或 release"
            );
            let issues = lom_core::release::run_preflight(
                &project,
                if profile == "release" {
                    lom_core::release::Profile::Release
                } else {
                    lom_core::release::Profile::Editing
                },
                env!("CARGO_PKG_VERSION"),
            );
            json!({"ok":!issues.iter().any(|i|i.severity=="error"),"issues":issues})
        }
        "release" => {
            let project = Project::open_read_only(&path)?;
            let target = output.context("发布构建需要 -o 输出目录")?;
            serde_json::to_value(lom_core::release::build_release_directory(
                &project,
                &target,
                env!("CARGO_PKG_VERSION"),
            )?)?
        }
        "migrate" => {
            let (result, backup) = lom_core::migration::migrate_json_file(&path, &kind, None)?;
            json!({"ok":true,"changed":result.changed,"steps":result.steps,"backup":backup})
        }
        "content-inspect" => serde_json::to_value(
            lom_core::content_library::inspect_content_pack(&library, &path)?,
        )?,
        "content-import" => serde_json::to_value(lom_core::content_library::import_content_pack(
            &library, &path,
        )?)?,
        "check" | "build" | "compile" => {
            let mut story = load_json(&path)?;
            if let Some(locale) = locale {
                story = localization::apply_story_locale(&story, &locale)?;
            }
            let story_dir = path.parent().unwrap_or_else(|| std::path::Path::new("."));
            let content_root = if story_dir.file_name().and_then(|s| s.to_str()) == Some("story") {
                story_dir.parent().unwrap_or(story_dir)
            } else {
                story_dir
            };
            let warnings = validate::validate_story_with_content_root(&story, content_root)?;
            if command == "check" {
                json!({"ok":true,"errors":[],"warnings":warnings})
            } else {
                let source = path.to_string_lossy();
                let lua = codegen::compile_story(&story, None, Some(&source), Some(content_root))?;
                let target = output.unwrap_or_else(|| path.with_extension("lua"));
                lom_core::project::atomic_write(&target, lua.as_bytes())?;
                json!({"ok":true,"output":target,"warnings":warnings})
            }
        }
        "pack" => {
            let target = package::pack_mod(&path, output.as_deref())?;
            json!({"ok":true,"output":target})
        }
        "inspect" => package::inspect_package(&path)?,
        "detect-watermark" => {
            lom_core::watermark::detect_image(&path, lom_core::watermark::DEFAULT_SCALE_FACTORS)?
        }
        "detect-watermark-video" => lom_core::watermark::detect_video(
            &path,
            ffmpeg.as_deref(),
            interval,
            max_frames,
            lom_core::watermark::DEFAULT_SCALE_FACTORS,
        )?,
        "new-story" => {
            let mut project = Project::new();
            let id = path.file_stem().and_then(|s| s.to_str()).unwrap_or("main");
            anyhow::ensure!(
                !id.is_empty()
                    && id.len() <= 64
                    && id
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-'),
                "剧情脚本 id 非法: {id}（规则 [a-zA-Z0-9_-]{{1,64}}）"
            );
            let mut story = project.stories.remove("main").unwrap();
            story["id"] = json!(id);
            if let Some(title) = title {
                story["title"] = json!(title);
            }
            let target = output.unwrap_or(path.clone());
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            lom_core::project::atomic_write(&target, &stable_json(&story)?)?;
            json!({"ok":true,"output":target})
        }
        _ => bail!("未知命令: {command}"),
    };
    if let Some(output) = summary_output {
        if result.get("ok") != Some(&json!(false)) && result.get("passed") != Some(&json!(false)) {
            result = authoring::output_summary(&command, &result, &output);
            if command == "schema" {
                result["section"] = json!(path);
            }
        }
    }
    if as_json {
        println!("{}", serde_json::to_string(&result)?);
    } else if summary {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else if let Some(output) = result.get("output") {
        println!("已生成 {}", output.as_str().unwrap_or(""));
    } else {
        println!("{}", serde_json::to_string_pretty(&result)?);
    }
    Ok(
        if result.get("ok") == Some(&json!(false)) || result.get("passed") == Some(&json!(false)) {
            1
        } else if result.get("detected") == Some(&json!(false)) {
            2
        } else {
            0
        },
    )
}
fn main() {
    match run() {
        Ok(code) => std::process::exit(code),
        Err(error) => {
            if env::args().any(|s| s == "--json") {
                println!(
                    "{}",
                    json!({"ok":false,"errors":[format!("{error:#}")],"warnings":[]})
                );
            } else {
                eprintln!("错误: {error:#}");
            }
            std::process::exit(1);
        }
    }
}
