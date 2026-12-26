//! Bundle an installable VS Code extension in the SDK without npm or a network
//! step. The extension reads schema/catalog from the selected native executable.
use anyhow::{ensure, Result};
use std::io::{Cursor, Write};
use zip::{write::SimpleFileOptions, ZipWriter};

const TYPES: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="json" ContentType="application/json"/>
  <Default Extension="js" ContentType="application/javascript"/>
  <Default Extension="md" ContentType="text/markdown"/>
  <Default Extension="txt" ContentType="text/plain"/>
  <Default Extension="vsixmanifest" ContentType="text/xml"/>
</Types>"#;

pub(super) fn bundle() -> Result<Vec<u8>> {
    let package = include_str!("../../../tools/vscode-lom/package.json");
    let mut config: serde_json::Value = serde_json::from_str(package)?;
    let version = env!("CARGO_PKG_VERSION");
    config["version"] = serde_json::json!(version);
    config.as_object_mut().unwrap().remove("scripts");
    let package = serde_json::to_string_pretty(&config)?;
    let engine = config["engines"]["vscode"].as_str().unwrap_or_default();
    ensure!(
        engine.starts_with('^') && engine[1..].chars().all(|c| c.is_ascii_digit() || c == '.'),
        "VS Code engine version"
    );
    let manifest = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<PackageManifest Version="2.0.0" xmlns="http://schemas.microsoft.com/developer/vsx-schema/2011">
  <Metadata>
    <Identity Language="zh-CN" Id="lom-modkit" Version="{version}" Publisher="lom-modkit"/>
    <DisplayName>LoM Modkit 剧情开发</DisplayName>
    <Description xml:space="preserve">剧情 JSON 补全、跳转定义、检查与编辑器定位</Description>
    <Categories>Programming Languages,Other</Categories>
    <Properties>
      <Property Id="Microsoft.VisualStudio.Code.Engine" Value="{engine}"/>
      <Property Id="Microsoft.VisualStudio.Code.ExtensionKind" Value="workspace"/>
    </Properties>
    <License>extension/LICENSE.txt</License>
  </Metadata>
  <Installation><InstallationTarget Id="Microsoft.VisualStudio.Code"/></Installation>
  <Dependencies/>
  <Assets>
    <Asset Type="Microsoft.VisualStudio.Code.Manifest" Path="extension/package.json" Addressable="true"/>
    <Asset Type="Microsoft.VisualStudio.Services.Content.Details" Path="extension/README.md" Addressable="true"/>
    <Asset Type="Microsoft.VisualStudio.Services.Content.License" Path="extension/LICENSE.txt" Addressable="true"/>
  </Assets>
</PackageManifest>"#
    );
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, body) in [
        ("[Content_Types].xml", TYPES),
        ("extension.vsixmanifest", manifest.as_str()),
        ("extension/package.json", package.as_str()),
        (
            "extension/extension.js",
            include_str!("../../../tools/vscode-lom/extension.js"),
        ),
        (
            "extension/language.js",
            include_str!("../../../tools/vscode-lom/language.js"),
        ),
        (
            "extension/project.js",
            include_str!("../../../tools/vscode-lom/project.js"),
        ),
        (
            "extension/README.md",
            include_str!("../../../tools/vscode-lom/README.md"),
        ),
        ("extension/LICENSE.txt", include_str!("../../../LICENSE")),
    ] {
        archive.start_file(
            name,
            SimpleFileOptions::default().last_modified_time(zip::DateTime::default()),
        )?;
        archive.write_all(body.as_bytes())?;
    }
    Ok(archive.finish()?.into_inner())
}
