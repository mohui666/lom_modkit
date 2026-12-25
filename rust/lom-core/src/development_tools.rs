//! Explicit local C# development operations. No plugin code runs on project import or export.
use crate::{development::extension_id, game_tools, project::atomic_write};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};

pub fn export_plugin(parent: &Path, id: &str) -> Result<PathBuf> {
    ensure!(extension_id(id), "请填写有效的扩展编号");
    fs::create_dir_all(parent)?;
    let folder = parent.join(format!("LoM.Development.{id}"));
    std::fs::create_dir(&folder)
        .map_err(|e| anyhow::anyhow!("无法新建 {}，请选择空位置。{e}", folder.display()))?;
    for (name, text) in [
        (
            "Project.cs",
            include_str!("../../../samples/development-csharp/Project.cs"),
        ),
        (
            "Development.csproj",
            include_str!("../../../samples/development-csharp/Development.csproj"),
        ),
        (
            "README.md",
            include_str!("../../../samples/development-csharp/README.md"),
        ),
    ] {
        std::fs::write(folder.join(name), text.replace("example.rain", id))?;
    }
    Ok(folder)
}

pub fn schema() -> Value {
    json!({
        "csharp-export":{"required":["extension","output"],"result":"new LoM.Development.<extension> C# project inside output; never overwrites"},
        "csharp-build":{"required":["extension","project","game"],"side_effect":"runs dotnet build on a trusted C# project with installed Host >= 1.8.9; returns dll and sha256, no install"},
        "csharp-install":{"required":["extension","project","game"],"optional":["replace","sha256"],"side_effect":"installs the built DLL into BepInEx/plugins with the game stopped; replace defaults to false"}
    })
}

pub fn execute(command: &str, request: &Value, base: &Path) -> Result<Value> {
    let contract = schema();
    let spec = contract.get(command).context("未知 C# 命令")?;
    for key in request.as_object().context("请求必须是对象")?.keys() {
        ensure!(
            ["required", "optional"].iter().any(|k| spec[k]
                .as_array()
                .is_some_and(|a| a.iter().any(|v| v == key))),
            "{command} 不支持字段 {key}"
        );
    }
    let string = |key: &str| {
        request[key]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .with_context(|| format!("{key} 必须是非空字符串"))
    };
    let path = |key: &str| -> Result<PathBuf> { Ok(std::path::absolute(base.join(string(key)?))?) };
    let id = string("extension")?;
    ensure!(
        extension_id(id),
        "扩展编号只能含字母、数字、下划线和点，示例 author.blade"
    );
    if command == "csharp-export" {
        let folder = export_plugin(&path("output")?, id)?;
        return Ok(json!({"ok":true,"extension":id,"project":folder}));
    }
    let project = path("project")?;
    let game = path("game")?;
    let csproj = project.join("Development.csproj");
    ensure!(
        csproj.is_file(),
        "请选择包含 Development.csproj 的 C# 工程目录，当前为 {}",
        project.display()
    );
    game_tools::validate_root(&game)?;
    let host = game_tools::confined(
        &game,
        Path::new("BepInEx/plugins/MortalModHost/MortalModHost.dll"),
    )?;
    ensure!(
        host.is_file(),
        "请先在游戏目录安装 MortalModHost 1.8.9 或更高版本"
    );
    #[cfg(windows)]
    {
        let version = game_tools::host_file_version(&host)?;
        let parts = version
            .split('.')
            .take(3)
            .map(str::parse::<u32>)
            .collect::<std::result::Result<Vec<_>, _>>()?;
        ensure!(
            parts.as_slice() >= &[1, 8, 9],
            "当前 Host 为 {version}，请先更新至 1.8.9 或更高版本"
        );
    }
    let name = format!("LoM.Development.{id}.dll");
    let dll = game_tools::confined(&project, &Path::new("bin/Release/net48").join(&name))?;
    let bytes = if command == "csharp-build" {
        let bytes = build(&project, &game, &name)?;
        atomic_write(&dll, &bytes)?;
        bytes
    } else {
        fs::read(&dll)
            .with_context(|| format!("未找到 {}，请先运行 csharp-build", dll.display()))?
    };
    let hash = format!("{:x}", Sha256::digest(&bytes));
    let mut result = json!({"ok":true,"extension":id,"project":project,"dll":dll,"sha256":hash,"installed":false});
    if command == "csharp-install" {
        let replace = request
            .get("replace")
            .map(|v| v.as_bool().context("replace 必须为布尔值"))
            .transpose()?
            .unwrap_or(false);
        if request.get("sha256").is_some() {
            ensure!(
                hash.eq_ignore_ascii_case(string("sha256")?),
                "DLL 与指定的 SHA-256 不符，请重新编译并核对"
            );
        }
        ensure!(
            bytes.starts_with(b"MZ") && bytes.windows(4).any(|w| w == b"BSJB"),
            "无法识别 .NET 程序集，请重新编译"
        );
        ensure!(
            !game_tools::is_game_running()?,
            "请退出游戏后再安装 C# 扩展"
        );
        let target = game_tools::confined(&game, &Path::new("BepInEx/plugins").join(&name))?;
        result["changed"] = json!(install(&target, &bytes, replace)?);
        result["installed"] = json!(true);
        result["target"] = json!(target);
    }
    Ok(result)
}

fn build(project: &Path, game: &Path, name: &str) -> Result<Vec<u8>> {
    // A fresh output directory prevents stale binaries satisfying a changed extension ID.
    let output = tempfile::tempdir()?;
    let mut cmd = Command::new("dotnet");
    cmd.current_dir(project)
        .args([
            "build",
            "Development.csproj",
            "-c",
            "Release",
            "--nologo",
            "-o",
        ])
        .arg(output.path())
        .arg(format!("-p:GameRoot={}", game.display()))
        .env("DOTNET_CLI_UI_LANGUAGE", "en-US");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let report = cmd.output().context("无法启动 dotnet，请安装 .NET SDK")?;
    ensure!(
        report.status.success(),
        "C# 编译失败\n{}{}",
        String::from_utf8_lossy(&report.stdout),
        String::from_utf8_lossy(&report.stderr)
    );
    fs::read(output.path().join(name)).with_context(|| {
        format!("没有生成 {name}，请核对扩展编号与 Development.csproj 的 AssemblyName")
    })
}

fn install(target: &Path, bytes: &[u8], replace: bool) -> Result<bool> {
    if target.try_exists()? {
        if fs::read(target)? == bytes {
            return Ok(false);
        }
        ensure!(
            replace,
            "已安装同名的不同插件 {}，确认更新时传入 replace=true",
            target.display()
        );
        atomic_write(target, bytes)?;
    } else {
        let mut staged = tempfile::NamedTempFile::new_in(target.parent().context("安装路径无效")?)?;
        staged.write_all(bytes)?;
        staged.persist_noclobber(target)?;
    }
    Ok(true)
}
