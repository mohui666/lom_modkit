use lom_core::{hhg, legacy_sources::Sources, project::Project};
use serde_json::json;
use std::path::PathBuf;

#[test]
fn hhg_rejects_unrelated_script_assets() {
    let mut p = Project::new();
    let temp = tempfile::tempdir().unwrap();
    let out = temp.path().join("bad.lommod");
    p.assets
        .insert(hhg::ASSET.to_string(), b"return 1".to_vec());
    assert!(p.export(&out).is_err());
    p.manifest["id"] = json!("hahuran_gongdong_417");
    p.manifest["campaign_id"] = json!("campaign_hhg_417");
    p.manifest["play_mode"] = json!("addon");
    p.manifest["hhg_module"] = json!({"version":"4.17"});
    assert!(p.export(&out).is_err());
    assert!(!out.exists());
}

#[test]
#[ignore = "requires original local 4.17 ZIP"]
fn hhg_roundtrip() -> anyhow::Result<()> {
    let path = PathBuf::from(std::env::var_os("LOM_HHG_ORIGINAL").unwrap());
    let temp = tempfile::tempdir()?;
    let mut p = Sources::open(&path)?.convert()?;
    let module = p.manifest["hhg_module"].clone();
    assert_eq!(
        module["instructions"]["剧情"].as_array().unwrap().len(),
        768
    );
    assert_eq!(
        p.manifest["legacy"]["tables"].as_array().unwrap().len(),
        708
    );
    assert_eq!(
        p.manifest["legacy"]["resources"]["sprites"]
            .as_object()
            .unwrap()
            .len(),
        135
    );
    p.stories.get_mut("main").unwrap()["title"] = json!("追加测试");
    let dest = temp.path().join("edited.lommod");
    p.export(&dest)?;
    let mut r = Project::open_for_editing(&dest)?;
    assert_eq!(r.manifest["hhg_module"], module);
    assert_eq!(r.stories["main"]["title"], "追加测试");
    assert_eq!(r.manifest["legacy"], p.manifest["legacy"]);
    r.manifest["hhg_module"]["instructions"]["剧情"][0] = json!("changed");
    assert!(r.export(&temp.path().join("invalid.lommod")).is_err());
    Ok(())
}
