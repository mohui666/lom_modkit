//! Optional v3 media sharing. The hash covers the physical files and the map.
//! Only materialize aliases as shared Asset handles after archive verification.
use super::*;

const MAP: &str = "asset-aliases.json";
const MIN_HOST: &str = "1.8.5";
const MAP_LIMIT: usize = 1024 * 1024;

fn media_ext(name: &str) -> Option<String> {
    let (dir, file) = name.rsplit_once('/')?;
    let (kind, id) = dir.strip_prefix("assets/user/")?.split_once('/')?;
    if file.contains("..") || content::package_content_dir(kind, id).is_err() {
        return None;
    }
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "wav" | "ogg").then_some(ext)
}

pub(super) fn validate(entries: &Entries, manifest: &Value) -> Result<Vec<(String, String)>> {
    let Some(raw) = entries.get(MAP) else {
        return Ok(Vec::new());
    };
    ensure!(
        !validate::host_below(manifest, "min_host_version", MIN_HOST)?,
        "{MAP} 要求 Host {MIN_HOST}"
    );
    ensure!(raw.len() <= MAP_LIMIT, "{MAP} 超过 1 MiB");
    let pairs: Vec<(String, String)> =
        serde_json::from_slice(raw).context("asset-aliases.json 格式错误")?;
    ensure!(
        !pairs.is_empty() && entries.len() + pairs.len() <= 2048,
        "{MAP} 为空或还原后超过 2048 个条目"
    );
    check_names(
        entries
            .keys()
            .map(String::as_str)
            .chain(pairs.iter().map(|p| p.0.as_str())),
    )?;
    for (name, source) in &pairs {
        ensure!(
            media_ext(name).is_some()
                && media_ext(name) == media_ext(source)
                && entries.contains_key(source),
            "{MAP} 只能指向同格式的实际用户素材：{name} → {source}"
        );
    }
    Ok(pairs)
}

/// Share byte-identical media across content directories without changing IDs.
pub fn deduplicate(entries: &mut Entries) -> Result<usize> {
    ensure!(!entries.contains_key(MAP), "请从工程重新导出共享素材");
    let mut seen = BTreeMap::new();
    let mut pairs = Vec::new();
    for (name, data) in entries.iter() {
        let Some(ext) = media_ext(name) else { continue };
        let first = seen.entry((ext, Sha256::digest(data))).or_insert(name);
        if *first != name && entries[*first] == *data {
            pairs.push((name.clone(), (*first).clone()));
        }
    }
    if pairs.is_empty() {
        return Ok(0);
    }
    let mut manifest = read_manifest(entries)?;
    if validate::host_below(&manifest, "min_host_version", MIN_HOST)? {
        manifest["min_host_version"] = json!(MIN_HOST);
        // An older tested version is not evidence of testing the new format.
        if validate::host_below(&manifest, "tested_host_version", MIN_HOST)? {
            manifest
                .as_object_mut()
                .unwrap()
                .remove("tested_host_version");
        }
    }
    validate::validate_manifest(&manifest)?;
    for (name, _) in &pairs {
        entries.remove(name);
    }
    entries.insert("manifest.json".into(), stable_json(&manifest)?);
    entries.insert(MAP.into(), serde_json::to_vec(&pairs)?);
    validate(entries, &manifest)?;
    Ok(pairs.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_media_is_versioned_and_cannot_redirect_scripts_or_chain() {
        let manifest = json!({"min_host_version": MIN_HOST});
        let source = "assets/user/image/demo.a/a.png";
        let alias = "assets/user/image/demo.b/b.png";
        let mut entries = Entries::from([(source.to_string(), vec![1, 2, 3])]);
        entries.insert(MAP.into(), serde_json::to_vec(&[(alias, source)]).unwrap());
        assert!(validate(&entries, &manifest).is_ok());
        assert!(validate(&entries, &json!({"min_host_version":"1.8.4"})).is_err());
        for invalid in [
            json!([[source, source]]),
            json!([[alias, source], [alias, source]]),
            json!([["assets/user/image/demo.a/A.PNG", source]]),
            json!([["assets/user/../demo.a/a.png", source]]),
            json!([["lua/main.lua", source]]),
            json!([["assets/user/image/demo.b/b.ogg", source]]),
            json!([[alias, "assets/user/image/demo.c/c.png"]]),
            json!([[alias, source], ["assets/user/image/demo.c/c.png", alias]]),
        ] {
            entries.insert(MAP.into(), serde_json::to_vec(&invalid).unwrap());
            assert!(validate(&entries, &manifest).is_err(), "{invalid}");
        }
    }
}
