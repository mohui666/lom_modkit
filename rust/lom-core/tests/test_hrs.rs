use lom_core::{game_tools, hrs, project::Project};
use serde_json::json;
use std::{fs, path::PathBuf};

#[test]
fn module_trust_is_not_controlled_by_manifest() {
    assert!(hrs::create(b"unrelated lua".to_vec()).is_err());
    let mut p = Project::new();
    let temp = tempfile::tempdir().unwrap();
    let output = temp.path().join("invalid.lommod");
    p.manifest["hrs_module"] = json!({"version":"1.3.2","instructions":{}});
    assert!(p.export(&output).is_err());
    p.assets.insert(hrs::ASSET.to_string(), vec![1u8, 2, 3]);
    assert!(p.export(&output).is_err());
    p.manifest.as_object_mut().unwrap().remove("hrs_module");
    assert!(p.export(&output).is_err());
    assert!(!output.exists());
}

#[test]
#[ignore = "requires the local HRS 1.3.2 package"]
fn hrs_roundtrip_and_installation() -> anyhow::Result<()> {
    let original = PathBuf::from(std::env::var_os("LOM_HRS_PACKAGE").unwrap());
    let temp = tempfile::tempdir()?;
    let game = temp.path();
    fs::create_dir_all(game.join("Mortal_Data/Managed"))?;
    fs::write(game.join("Mortal.exe"), "")?;
    let edited = game.join("edited.lommod");
    {
        let mut p = Project::open_for_editing(&original)?;
        assert_eq!(
            p.manifest["hrs_module"]["instructions"]["剧情"]
                .as_array()
                .unwrap()
                .len(),
            223
        );
        p.stories.get_mut("main").unwrap()["title"] = json!("追加内容测试");
        p.export(&edited)?;
        let r = Project::open(&edited)?;
        assert_eq!(r.stories["main"]["title"], "追加内容测试");
        assert_eq!(r.assets.read(hrs::ASSET)?, p.assets.read(hrs::ASSET)?);
        p.manifest["hrs_module"]["instructions"]["剧情"] = json!([]);
        assert!(p.export(&edited).is_err());
    }
    let owned = game.join("Mods/HaRyeongSeoEnhanced");
    fs::create_dir_all(&owned)?;
    assert!(game_tools::install_mod(game, &edited, true).is_err());
    fs::remove_dir(&owned)?;
    let active = game_tools::install_mod(game, &edited, true)?;
    let foreign = owned.join("user.txt");
    fs::write(&foreign, b"keep")?;
    assert!(game_tools::set_enabled(game, &active, false).is_err());
    assert_eq!(fs::read(&foreign)?, b"keep");
    fs::remove_file(foreign)?;
    let off = game_tools::set_enabled(game, &active, false)?;
    assert!(!owned.exists());
    let on = game_tools::set_enabled(game, &off, true)?;
    game_tools::remove_mod(game, &on)?;
    assert!(!owned.exists());
    assert!(!game
        .join("BepInEx/plugins/LoM.HrsCompatibility.dll")
        .exists());
    Ok(())
}
