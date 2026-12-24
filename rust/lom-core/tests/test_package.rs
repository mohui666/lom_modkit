use lom_core::package::{self, Entries};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path};

fn bytes(value: &Value) -> Vec<u8> {
    if let Some(text) = value["utf8"].as_str() {
        return text.as_bytes().to_vec();
    }
    if let Some(hex) = value["hex"].as_str() {
        return hex
            .as_bytes()
            .chunks_exact(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect();
    }
    vec![value["repeat_byte"].as_u64().unwrap() as u8; value["count"].as_u64().unwrap() as usize]
}
fn materialize(root: &Path, files: &Value) {
    let Some(files) = files.as_object() else {
        return;
    };
    fs::create_dir_all(root).unwrap();
    for (name, value) in files {
        let target = root.join(name);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        if value["directory"] == true {
            fs::create_dir_all(target).unwrap();
            continue;
        }
        #[cfg(any(unix, windows))]
        if value.get("symlink_outside").is_some() || value.get("symlink_inside").is_some() {
            let source = if let Some(relative) = value["symlink_inside"].as_str() {
                root.join(relative)
            } else {
                let path = root.parent().unwrap().join("outside-symlink-target");
                fs::write(&path, bytes(&value["symlink_outside"])).unwrap();
                path
            };
            #[cfg(unix)]
            std::os::unix::fs::symlink(source, target).unwrap();
            #[cfg(windows)]
            std::os::windows::fs::symlink_file(source, target).unwrap();
            continue;
        }
        fs::write(target, bytes(value)).unwrap();
    }
}
#[test]
fn legacy_pack_acceptance_and_reviewed_entry_bytes_match() {
    let fixtures: Value = serde_json::from_str(include_str!("test_package_fixtures.json")).unwrap();
    assert_eq!(fixtures["test_failures"], 0);
    assert_eq!(fixtures["test_errors"], 0);
    let mut mismatches = vec![];
    let mut valid = 0;
    let mut invalid = 0;
    let mut compared_entries = 0;
    for (index, case) in fixtures["cases"].as_array().unwrap().iter().enumerate() {
        let dir = tempfile::tempdir().unwrap();
        let root = if let Some(project) = case["source_project"].as_str() {
            let source = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(project);
            let frozen = dir.path().join("legacy-source");
            // Showcase is still an actively maintained authoring sample. Replay
            // the immutable legacy JSON captured in this golden fixture rather
            // than silently changing expected hashes when the sample gains a
            // new node type. Binary artwork is reused only after a hash check.
            for (name, entry) in case["entries"].as_object().unwrap() {
                if name != "manifest.json"
                    && !name.starts_with("story/")
                    && !name.starts_with("assets/")
                {
                    continue;
                }
                let bytes = if let Some(text) = entry["utf8"].as_str() {
                    text.as_bytes().to_vec()
                } else {
                    fs::read(source.join(name)).unwrap()
                };
                assert_eq!(bytes.len() as u64, entry["size"].as_u64().unwrap());
                assert_eq!(
                    format!("{:x}", Sha256::digest(&bytes)),
                    entry["sha256"].as_str().unwrap(),
                    "legacy source asset changed: {name}"
                );
                let target = frozen.join(name);
                fs::create_dir_all(target.parent().unwrap()).unwrap();
                fs::write(target, bytes).unwrap();
            }
            frozen
        } else {
            let root = dir.path().join(case["root_name"].as_str().unwrap());
            materialize(&root, &case["files"]);
            root
        };
        let output = dir.path().join("native.lommod");
        let result = package::pack_mod(&root, Some(&output));
        let expected = case["valid"].as_bool().unwrap();
        if expected {
            valid += 1;
        } else {
            invalid += 1;
        }
        if result.is_ok() != expected {
            mismatches.push(format!(
                "case {index} {} expected valid={expected}, result={result:?}",
                case["test"]
            ));
            continue;
        }
        if !expected {
            assert!(
                !output.exists(),
                "failed package must not produce a destination"
            );
            continue;
        }
        let entries = package::read_package(&output).unwrap();
        let expected_entries = case["entries"].as_object().unwrap();
        if entries.len() != expected_entries.len() {
            mismatches.push(format!(
                "case {index}: entry count {} != {}",
                entries.len(),
                expected_entries.len()
            ));
        }
        for (name, entry) in expected_entries {
            // Keep the Python capture immutable. Reviewed visual-call fixes and
            // the v1.4.3 character layout Host requirement have newer baselines,
            // including only their dependent integrity entries.
            let entry = case
                .get("current_entries")
                .and_then(|entries| entries.get(name))
                .unwrap_or(entry);
            compared_entries += 1;
            let Some(data) = entries.get(name) else {
                mismatches.push(format!("case {index}: missing {name}"));
                continue;
            };
            let hash = format!("{:x}", Sha256::digest(data));
            if hash != entry["sha256"].as_str().unwrap()
                || data.len() as u64 != entry["size"].as_u64().unwrap()
            {
                let detail = if let Some(expected) = entry["utf8"].as_str() {
                    let actual = String::from_utf8_lossy(data);
                    let line = actual
                        .lines()
                        .zip(expected.lines())
                        .position(|(a, b)| a != b)
                        .unwrap_or(actual.lines().count().min(expected.lines().count()));
                    format!(
                        " first differing line {} Rust {:?} Python {:?}",
                        line + 1,
                        actual.lines().nth(line),
                        expected.lines().nth(line)
                    )
                } else {
                    String::new()
                };
                mismatches.push(format!(
                    "case {index} {}: {name} differs;{detail}",
                    case["test"]
                ));
            }
        }
        let second = dir.path().join("native-repeat.lommod");
        package::pack_mod(&root, Some(&second)).unwrap();
        assert_eq!(
            fs::read(output).unwrap(),
            fs::read(second).unwrap(),
            "native package must be byte-stable"
        );
    }
    eprintln!("package parity: {valid} accepted, {invalid} rejected, {compared_entries} entry bytes compared");
    assert!(valid >= 21 && invalid >= 18);
    assert!(
        mismatches.is_empty(),
        "{} mismatches:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}
#[test]
fn rejects_ambiguous_cross_platform_archive_names() {
    for name in [
        "",
        "/root",
        "../evil",
        "x/../evil",
        "x//y",
        "x/./y",
        "C:/evil",
        "C:evil",
        "a\\b",
        "a\0b",
        "a.txt:ads",
        "x. /y",
        "a.",
        "a ",
        "CON",
        "con.txt",
        "assets/AUX.png",
        "x/COM1.json",
        "x/lpt9.bin",
    ] {
        assert!(package::canonical_archive_name(name).is_err(), "{name:?}");
    }
    for name in [
        "console.txt",
        "com10.json",
        "auxiliary.png",
        "story/main.json",
        "中文目录/图片.png",
    ] {
        assert_eq!(package::canonical_archive_name(name).unwrap(), name);
    }
}
#[test]
fn writer_rejects_casefold_and_file_directory_collisions() {
    for names in [
        vec!["A", "a"],
        vec!["Straße", "STRASSE"],
        vec!["assets", "assets/image.png"],
        vec!["assets", "assets/"],
    ] {
        let entries: Entries = names.iter().map(|name| ((*name).into(), vec![])).collect();
        let dir = tempfile::tempdir().unwrap();
        assert!(
            package::write_package(entries, &dir.path().join("bad.lommod")).is_err(),
            "{names:?}"
        );
    }
}
fn basic_project(root: &Path, manifest_extra: Value, story: Value) {
    fs::create_dir_all(root.join("story")).unwrap();
    let mut manifest = json!({"format":3,"id":"test","campaign_id":"test","name":"测试","version":"1.0.0","author":"作者","description":"说明","entry":"main","campaign":{"new_game":true}});
    for (key, value) in manifest_extra.as_object().unwrap() {
        manifest[key] = value.clone();
    }
    fs::write(
        root.join("manifest.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    fs::write(
        root.join("story/main.json"),
        serde_json::to_vec(&story).unwrap(),
    )
    .unwrap();
}
#[test]
fn appearance_requires_release_host_and_compatible_tested_version() {
    let story = json!({"id":"main","start":"n1","nodes":[{"id":"n1","type":"show","character":"player","position":"left","appearance":"beautified"},{"id":"end","type":"end"}]});
    for extra in [
        json!({"min_host_version":"1.1.2-beta.1"}),
        json!({"tested_host_version":"1.1.1"}),
    ] {
        let dir = tempfile::tempdir().unwrap();
        basic_project(dir.path(), extra, story.clone());
        assert!(package::pack_mod(dir.path(), Some(&dir.path().join("output.lommod"))).is_err());
    }
}
#[test]
fn default_package_name_preserves_directory_suffix() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("my.mod.v1");
    basic_project(
        &root,
        json!({}),
        json!({"id":"main","start":"end","nodes":[{"id":"end","type":"end"}]}),
    );
    assert_eq!(
        package::pack_mod(&root, None).unwrap(),
        dir.path().join("my.mod.v1.lommod")
    );
}
#[test]
fn stopped_user_audio_still_requires_referenced_content() {
    let dir = tempfile::tempdir().unwrap();
    basic_project(
        dir.path(),
        json!({}),
        json!({"id":"main","start":"music","nodes":[{"id":"music","type":"music","name":"user:test.missing","op":"stop"},{"id":"end","type":"end"}]}),
    );
    assert!(package::pack_mod(dir.path(), Some(&dir.path().join("output.lommod"))).is_err());
}

#[test]
fn writer_accepts_many_entries_and_rejects_explicit_directory_records() {
    let dir = tempfile::tempdir().unwrap();
    let many: Entries = (0..2048).map(|i| (format!("{i}.bin"), vec![])).collect();
    package::write_package(many, &dir.path().join("many.lommod")).unwrap();
    assert!(package::write_package(
        Entries::from([("folder/".into(), vec![])]),
        &dir.path().join("folder.lommod")
    )
    .is_err());
}

#[test]
fn project_reopens_large_shared_index_and_many_physical_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("many.lommod");
    let mut project = lom_core::project::Project::new();
    project.manifest["min_host_version"] = json!("1.8.5");
    project.export(&path).unwrap();
    let mut entries = package::read_package(&path).unwrap();
    entries.remove("package-content.sha256");
    for i in 0..2500 {
        entries.insert(format!("assets/test{i}.bin"), vec![1]);
    }
    let source = "assets/user/image/demo.a/a.png";
    entries.insert(source.into(), vec![1]);
    let pairs: Vec<_> = (0..16000)
        .map(|i| (format!("assets/user/image/demo.b/alias{i}.png"), source))
        .collect();
    let index = serde_json::to_vec(&pairs).unwrap();
    assert!(index.len() > 1024 * 1024);
    entries.insert("asset-aliases.json".into(), index);
    package::write_package(entries, &path).unwrap();
    let reopened = lom_core::project::Project::open(&path).unwrap();
    assert_eq!(reopened.assets.len(), 18501);
    assert_eq!(reopened.assets[&pairs.last().unwrap().0].read().unwrap().as_ref(), &[1u8]);
}

#[test]
#[ignore = "writes a large temporary archive"]
fn loose_streams_over_one_gib_and_thousands_of_entries() {
    use lom_core::legacy_sources::Sources;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("source");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("StringTable.csv"), "Story/A,Test").unwrap();
    let size=1024 * 1024 * 1024 + 1;
    fs::File::create(root.join("probe.png")).unwrap().set_len(size).unwrap();
    let mut sources=Sources::open(&root).unwrap();
    for i in 0..9000 { sources.replace(format!("meta/{i}.json"),b"{}".to_vec()); }
    let path = dir.path().join("out.zip");
    sources.save(&path).unwrap();
    let opened=Sources::open(&path).unwrap();
    assert_eq!(opened.files["probe.png"], size);
    assert_eq!(opened.files.len(),9002);
    let mut zip=zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    assert_eq!(std::io::copy(&mut zip.by_name("probe.png").unwrap(),&mut std::io::sink()).unwrap(),size);
}

#[test]
fn large_entries_and_physical_archives_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let baseline = dir.path().join("baseline.lommod");
    lom_core::project::Project::new().export(&baseline).unwrap();
    let mut entries = package::read_package(&baseline).unwrap();
    entries.remove("package-content.sha256");
    let asset = "assets/large.bin";
    let size = 161 * 1024 * 1024;
    entries.insert(asset.into(), vec![0xA5; size]);
    let exported = dir.path().join("exported.lommod");
    package::write_package(entries, &exported).unwrap();
    let entries = package::read_package(&exported).unwrap();
    assert_eq!(entries[asset].len(), size);

    let stored = dir.path().join("stored.lommod");
    let mut zip = zip::ZipWriter::new(fs::File::create(&stored).unwrap());
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, bytes) in entries {
        zip.start_file(name, options).unwrap();
        zip.write_all(&bytes).unwrap();
    }
    zip.finish().unwrap();
    assert!(fs::metadata(&stored).unwrap().len() > 160 * 1024 * 1024);
    let reopened = lom_core::project::Project::open(&stored).unwrap();
    assert_eq!(reopened.assets[asset].len(), size as u64);
    assert_eq!(reopened.assets[asset].read().unwrap()[size - 1], 0xA5);
}
#[test]
fn incomplete_free_trigger_does_not_weaken_month_condition() {
    assert!(package::free_trigger_from_node(
        &json!({"type":"free_trigger","position":"Center","script":"main","when_month":"garbage"})
    )
    .is_none());
    assert_eq!(
        package::free_trigger_from_node(
            &json!({"type":"free_trigger","position":"Center","script":"main","when_month":3})
        )
        .unwrap()["when_month"],
        3
    );
}
#[cfg(unix)]
#[test]
fn story_symlink_within_project_preserves_author_filename() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    basic_project(
        &root,
        json!({}),
        json!({"id":"main","start":"end","nodes":[{"id":"end","type":"end"}]}),
    );
    fs::rename(root.join("story/main.json"), root.join("source.json")).unwrap();
    std::os::unix::fs::symlink(root.join("source.json"), root.join("story/main.json")).unwrap();
    let package = package::pack_mod(&root, Some(&dir.path().join("output.lommod"))).unwrap();
    assert!(package::read_package(&package)
        .unwrap()
        .contains_key("story/main.json"));
}
#[test]
fn archive_reader_rejects_symbolic_links_before_integrity_loading() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("link.lommod");
    let mut writer = zip::ZipWriter::new(fs::File::create(&path).unwrap());
    writer
        .add_symlink(
            "assets/link",
            "/outside",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
    writer.finish().unwrap();
    assert!(package::read_package(&path)
        .unwrap_err()
        .to_string()
        .contains("符号链接"));
}
#[test]
fn integrity_rejects_tampered_story_and_unlinked_lua() {
    let dir = tempfile::tempdir().unwrap();
    basic_project(
        dir.path(),
        json!({}),
        json!({"id":"main","start":"end","nodes":[{"id":"end","type":"end"}]}),
    );
    let path = package::pack_mod(dir.path(), Some(&dir.path().join("good.lommod"))).unwrap();
    let original = package::read_package(&path).unwrap();
    let mut tampered = original.clone();
    tampered.insert("story/main.json".into(), b"{}".to_vec());
    assert!(package::verify_integrity(&tampered).is_err());
    let mut unlinked = original;
    unlinked.insert("lua/injected.lua".into(), b"return nil\n".to_vec());
    unlinked.remove("package-content.sha256");
    let hash = package::content_hash(&unlinked);
    unlinked.insert(
        "package-content.sha256".into(),
        format!("algorithm=lom-entry-sha256-v1\nsha256={hash}\n").into_bytes(),
    );
    assert!(package::verify_integrity(&unlinked).is_err());
}

#[test]
fn archive_reader_rejects_duplicate_central_directory_names() {
    let dir = tempfile::tempdir().unwrap();
    basic_project(
        dir.path(),
        json!({}),
        json!({"id":"main","start":"end","nodes":[{"id":"end","type":"end"}]}),
    );
    let original = package::pack_mod(dir.path(), Some(&dir.path().join("good.lommod"))).unwrap();
    let mut bytes = fs::read(original).unwrap();
    let end = bytes.windows(4).rposition(|v| v == b"PK\x05\x06").unwrap();
    let u16_at = |offset: usize| u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap());
    let u32_at = |offset: usize| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
    let count = u16_at(end + 10);
    let directory_size = u32_at(end + 12);
    let directory = u32_at(end + 16) as usize;
    assert_eq!(&bytes[directory..directory + 4], b"PK\x01\x02");
    let entry_size = 46
        + usize::from(u16_at(directory + 28))
        + usize::from(u16_at(directory + 30))
        + usize::from(u16_at(directory + 32));
    let duplicate = bytes[directory..directory + entry_size].to_vec();
    bytes.splice(end..end, duplicate);
    let new_end = end + entry_size;
    bytes[new_end + 8..new_end + 10].copy_from_slice(&(count + 1).to_le_bytes());
    bytes[new_end + 10..new_end + 12].copy_from_slice(&(count + 1).to_le_bytes());
    bytes[new_end + 12..new_end + 16]
        .copy_from_slice(&(directory_size + entry_size as u32).to_le_bytes());
    let malicious = dir.path().join("duplicate.lommod");
    fs::write(&malicious, bytes).unwrap();
    let error = package::read_package(&malicious).unwrap_err();
    assert!(error.to_string().contains("重复路径"), "{error:#}");
}

// Recompute every declared hash like a hostile package author can. Only the
// independent compiler comparison can then detect substituted executable Lua.
fn rewritten_hashes(mut entries: Entries, path: &Path) -> Entries {
    entries.remove("package-content.sha256");
    let mut pairs = String::from("algorithm=lom-story-lua-sha256-v1\n");
    for (lua, data) in entries
        .iter()
        .filter(|(name, _)| name.starts_with("lua/") && name.ends_with(".lua"))
    {
        let stem = Path::new(lua).file_stem().unwrap().to_str().unwrap();
        let source = format!("story/{stem}.json");
        let source = if entries.contains_key(&source) {
            source
        } else {
            "story/main.json".into()
        };
        pairs.push_str(&format!(
            "{source}\t{:X}\t{lua}\t{:X}\n",
            Sha256::digest(&entries[&source]),
            Sha256::digest(data)
        ));
    }
    entries.insert("story-lua.sha256".into(), pairs.into_bytes());
    package::write_package(entries.clone(), path).unwrap();
    let hash = package::content_hash(&entries);
    entries.insert(
        "package-content.sha256".into(),
        format!("algorithm=lom-entry-sha256-v1\nsha256={hash}\n").into_bytes(),
    );
    package::verify_integrity(&entries).unwrap();
    entries
}

#[test]
fn released_1_4_14_packages_open_edit_export_and_reopen_without_rewriting_the_source() {
    let captured: Value =
        serde_json::from_str(include_str!("fixtures/released_1_4_14_packages.json")).unwrap();
    for case in captured["cases"].as_array().unwrap() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old.lommod");
        let mut zip = zip::ZipWriter::new(fs::File::create(&old).unwrap());
        for (name, value) in case["entries"].as_object().unwrap() {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(value.as_str().unwrap().as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        let original_bytes = fs::read(&old).unwrap();
        let mut project = lom_core::project::Project::open(&old)
            .unwrap_or_else(|error| panic!("{}: {error:#}", case["name"]));
        let authored: Value =
            serde_json::from_str(case["entries"]["story/chapter1.json"].as_str().unwrap()).unwrap();
        assert_eq!(
            project.stories["chapter1"], authored,
            "{}: opening must preserve authored values",
            case["name"]
        );
        let old_entries = package::read_package(&old).unwrap();
        assert_eq!(
            &*project.assets["assets/user/image/test.marker/pixel.png"].read().unwrap(),
            b"authored resource"
        );
        let story = project.stories.get_mut("chapter1").unwrap();
        if case["name"] == "blank_effect" {
            assert!(lom_core::validate::validate_story(story)
                .unwrap_err()
                .to_string()
                .contains("特效名称不能为空"));
            story["nodes"][1]["name"] = json!("Hit_001");
        }
        if case["name"] == "event_book" {
            assert!(story["nodes"][1].get("fade_in").is_none());
            story["nodes"][1]["fade_in"] = json!(0.8);
        }
        story["nodes"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|node| node["id"] == "say1")
            .unwrap()["text"] = json!("修改后继续创作");
        let saved = dir.path().join("edited");
        project.save_to(&saved).unwrap();
        let reopened = lom_core::project::Project::open(&saved).unwrap();
        assert_eq!(reopened.stories, project.stories);
        let exported = dir.path().join("updated.lommod");
        reopened.export(&exported).unwrap();
        let updated = lom_core::project::Project::open(&exported).unwrap();
        assert_eq!(updated.stories, project.stories);
        assert!(updated.assets.same_contents(&project.assets).unwrap());
        let entries = package::read_package(&exported).unwrap();
        if case["name"] == "event_book" {
            let lua = std::str::from_utf8(&entries["lua/chapter1.lua"]).unwrap();
            assert!(lua.contains("mod_event_picture_show_fade(\"girlroom_work_002\""));
            let mut no_fade_substitution = entries.clone();
            no_fade_substitution.insert(
                "lua/chapter1.lua".into(),
                old_entries["lua/chapter1.lua"].clone(),
            );
            let substituted = dir.path().join("fade-removed.lommod");
            rewritten_hashes(no_fade_substitution, &substituted);
            assert!(package::read_package(&substituted)
                .unwrap_err()
                .to_string()
                .contains("不是由对应"));
        }
        if case["name"] == "audio_and_mood" {
            let lua = std::str::from_utf8(&entries["lua/chapter1.lua"]).unwrap();
            for call in [
                "luamanager.PlaySound(\"Cymbal_001\")",
                "luamanager.PlayMusic(\"主題_001\")",
                "mod_set_mood(true)",
                "mod_character_mood(\"player\", \"shock\", 12, 0)",
                "mod_dialogue_mood(\"player\", \"laugh1\")",
            ] {
                assert!(
                    lua.contains(call),
                    "missing preserved audio/mood call: {call}"
                );
            }
        }
        if case["name"] != "blank_effect" {
            let lua = std::str::from_utf8(&entries["lua/chapter1.lua"]).unwrap();
            let lines: Vec<_> = lua.lines().collect();
            let shock = lines
                .iter()
                .position(|line| {
                    line.trim()
                        == if case["name"] == "parallel_shock" {
                            "mod_char_shock(\"player\", 0.5)"
                        } else {
                            "runblock(flowcharts.common, \"shock\")"
                        }
                })
                .unwrap();
            assert_eq!(lines[shock + 1].trim(), "wait(0.5)");
        }
        assert_eq!(
            fs::read(&old).unwrap(),
            original_bytes,
            "opening/exporting must preserve the old file"
        );
        let mut substituted = old_entries;
        substituted
            .get_mut("lua/chapter1.lua")
            .unwrap()
            .extend_from_slice(b"\nreturn 'substituted'\n");
        let bad = dir.path().join("substituted.lommod");
        rewritten_hashes(substituted, &bad);
        assert!(package::read_package(&bad)
            .unwrap_err()
            .to_string()
            .contains("不是由对应"));
    }
}

#[test]
fn new_multi_actor_shocks_cannot_claim_a_historical_shared_flowchart_emitter() {
    let mut project = lom_core::project::Project::new();
    project.stories.clear();
    project.manifest["entry"] = json!("main");
    project.stories.insert(
        "main".into(),
        json!({"id":"main","story_schema":2,"start":"group","nodes":[
            {"id":"group","type":"parallel","actions":[
                {"type":"shock","character":"player","duration":0.5},
                {"type":"shock","character":"brother1","duration":0.5}
            ]}, {"id":"done","type":"end"}
        ]}),
    );
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("new.lommod");
    project.export(&path).unwrap();
    let mut entries = package::read_package(&path).unwrap();
    let mut lua = String::from_utf8(entries["lua/main.lua"].clone()).unwrap();
    for character in ["player", "brother1"] {
        let current = format!("mod_char_shock(\"{character}\", 0.5)");
        assert!(lua.contains(&current));
        lua = lua.replace(&current, &format!("getvar(flowcharts.common, \"ShockPosition\").value = characters.Get(\"{character}\").State.holder.gameObject\n\t\t\tgetvar(flowcharts.common, \"ShockDuration\").value = 0.5\n\t\t\trunblock(flowcharts.common, \"shock\")"));
    }
    entries.insert("lua/main.lua".into(), lua.into_bytes());
    let substituted = directory.path().join("invalid-historical.lommod");
    rewritten_hashes(entries, &substituted);
    assert!(package::read_package(&substituted).is_err());
}

#[test]
fn previous_visual_calls_can_be_imported_and_reexported_without_rewriting_raw_code() {
    let dir = tempfile::tempdir().unwrap();
    basic_project(
        dir.path(),
        json!({}),
        json!({"id":"main","start":"dim","nodes":[
        {"id":"dim","type":"dim","character":"player","dimmed":true},
        {"id":"picture","type":"cg","action":"show","kind":"big","key":"big_fight_001"},
        {"id":"raw","type":"raw","code":"\tmod_char_dim(\"player\", false)"},
        {"id":"end","type":"end"}]}),
    );
    let current = package::pack_mod(dir.path(), Some(&dir.path().join("current.lommod"))).unwrap();
    let mut entries = package::read_package(&current).unwrap();
    let lua = String::from_utf8(entries["lua/main.lua"].clone())
        .unwrap()
        .replacen(
            "\tmod_char_dim(\"player\", true)",
            "\tstage.SetDimmed(characters.Get(\"player\"), true)",
            1,
        )
        .replace(
            "mainui.ShowBigPicture(\"big_fight_001\", 0)",
            "mainui.ShowBigPicture(\"big_fight_001\")",
        );
    entries.insert("lua/main.lua".into(), lua.into_bytes());
    let legacy = dir.path().join("legacy.lommod");
    let legacy_entries = rewritten_hashes(entries, &legacy);
    package::read_package(&legacy).unwrap();
    let project = lom_core::project::Project::open(&legacy).unwrap();
    let upgraded = dir.path().join("upgraded.lommod");
    project.export(&upgraded).unwrap();
    let upgraded = package::read_package(&upgraded).unwrap();
    let lua = String::from_utf8(upgraded["lua/main.lua"].clone()).unwrap();
    assert!(lua.contains("\tmod_char_dim(\"player\", true)"));
    assert!(lua.contains("mainui.ShowBigPicture(\"big_fight_001\", 0)"));
    assert!(lua.contains("\tmod_char_dim(\"player\", false)"));
    let mut tampered = legacy_entries;
    let lua = String::from_utf8(tampered["lua/main.lua"].clone())
        .unwrap()
        .replace(
            "\tmod_char_dim(\"player\", false)",
            "\tstage.SetDimmed(characters.Get(\"player\"), false)",
        );
    tampered.insert("lua/main.lua".into(), lua.into_bytes());
    let tampered_path = dir.path().join("raw-substitution.lommod");
    rewritten_hashes(tampered, &tampered_path);
    assert!(package::read_package(&tampered_path).is_err());
}

#[test]
fn released_dialogue_portraits_remain_editable_and_reexport_with_current_behavior() {
    let directory = tempfile::tempdir().unwrap();
    let released = directory.path().join("released.lommod");
    let bytes = include_bytes!("fixtures/released-1.6.22-dialogue-portraits.lommod");
    fs::write(&released, bytes).unwrap();
    let entries = package::read_package(&released).unwrap();
    let mut project = lom_core::project::Project::open(&released).unwrap();
    let nodes = project.stories.get_mut("main").unwrap()["nodes"]
        .as_array_mut()
        .unwrap();
    assert_eq!(nodes[10]["portrait"], "normal");
    assert_eq!(nodes[7]["portrait"], "shy");
    assert!(nodes[4].get("portrait").is_none());
    nodes[4]["text"] = json!("编辑后仍沿用表情。");

    let saved = directory.path().join("edited-project");
    project.save_to(&saved).unwrap();
    let saved = lom_core::project::Project::open(&saved).unwrap();
    let exported = directory.path().join("exported.lommod");
    saved.export(&exported).unwrap();
    assert_eq!(
        lom_core::project::Project::open(&exported).unwrap().stories,
        saved.stories
    );
    let generated = package::read_package(&exported).unwrap();
    let lua = std::str::from_utf8(&generated["lua/main.lua"]).unwrap();
    assert!(lua.contains("setcharacter(actor, current and current.name)"));
    assert!(lua.contains("mod_char_portrait_transition(\"player\", \"shy\", 0, true)"));
    assert!(lua.contains("characters.GetPortrait(\"player\", \"normal\")"));
    assert_eq!(fs::read(&released).unwrap(), bytes);

    let mut substituted = entries;
    substituted
        .get_mut("lua/main.lua")
        .unwrap()
        .extend_from_slice(b"\nreturn false\n");
    let invalid = directory.path().join("substituted.lommod");
    rewritten_hashes(substituted, &invalid);
    let (report, opened) = package::inspect_package_with_project(&invalid).unwrap();
    assert_eq!(report["integrity_verified"], true);
    assert_eq!(report["source_lua_match"], false);
    assert!(opened.is_none());
}

#[test]
fn released_per_line_think_masks_open_and_reexport_as_continuous() {
    let directory = tempfile::tempdir().unwrap();
    let released = directory.path().join("released.lommod");
    let bytes = include_bytes!("fixtures/released-1.6.22-think-mask.lommod");
    fs::write(&released, bytes).unwrap();
    let mut entries = package::read_package(&released).unwrap();
    let lua = std::str::from_utf8(&entries["lua/main.lua"]).unwrap();
    assert_eq!(lua.matches("os_mask.Show(false)").count(), 2);

    let mut project = lom_core::project::Project::open(&released).unwrap();
    project.stories.get_mut("main").unwrap()["nodes"][0]["text"] = json!("编辑第一句");
    let saved = directory.path().join("saved");
    project.save_to(&saved).unwrap();
    let saved = lom_core::project::Project::open(&saved).unwrap();
    assert_eq!(saved.stories, project.stories);
    let exported = directory.path().join("exported.lommod");
    saved.export(&exported).unwrap();
    assert_eq!(
        lom_core::project::Project::open(&exported).unwrap().stories,
        saved.stories
    );
    let generated = package::read_package(&exported).unwrap();
    let lua = std::str::from_utf8(&generated["lua/main.lua"]).unwrap();
    assert_eq!(lua.matches("\t__lom_begin_think_mask()\n").count(), 2);
    assert_eq!(lua.matches("os_mask.Show(false)").count(), 1);
    assert_eq!(fs::read(&released).unwrap(), bytes);

    entries
        .get_mut("lua/main.lua")
        .unwrap()
        .extend_from_slice(b"\n-- substituted\n");
    let substituted = directory.path().join("substituted.lommod");
    rewritten_hashes(entries, &substituted);
    let (report, project) = package::inspect_package_with_project(&substituted).unwrap();
    assert_eq!(report["integrity_verified"], true);
    assert_eq!(report["source_lua_match"], false);
    assert!(project.is_none());
}

#[test]
fn released_lua_helper_line_endings_keep_exact_story_ownership() {
    let directory = tempfile::tempdir().unwrap();
    basic_project(
        directory.path(),
        json!({}),
        json!({"id":"main","start":"group","nodes":[
            {"id":"group","type":"parallel","actions":[
                {"type":"wait","seconds":0.5},
                {"type":"wait","seconds":0.25}
            ]},
            {"id":"done","type":"end"}
        ]}),
    );
    let current = directory.path().join("current.lommod");
    package::pack_mod(directory.path(), Some(&current)).unwrap();
    assert_helper_line_endings(&current, include_str!("../data/parallel.lua"));
}

#[test]
fn imported_duel_helper_line_endings_keep_exact_story_ownership() {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/vanilla-import.json")).unwrap();
    let mut story = lom_core::vanilla_import::import(
        fixture["source"].as_str().unwrap(),
        "main",
        "Duel continuation",
        "DEMO",
        &serde_json::from_value(fixture["translations"].clone()).unwrap(),
    )
    .unwrap();
    let nodes = story["nodes"].as_array_mut().unwrap();
    let next = nodes[1]["id"].clone();
    nodes.insert(
        1,
        json!({"id":"duel","type":"combat","character":"brother3","win":next,"lose":next}),
    );
    let dir = tempfile::tempdir().unwrap();
    let current = dir.path().join("duel.lommod");
    let mut project = lom_core::project::Project::new_vanilla_patch("DEMO").unwrap();
    project.stories.insert("main".into(), story);
    project.manifest["entry"] = json!("main");
    project.export(&current).unwrap();
    assert_helper_line_endings(&current, include_str!("../data/vanilla_duel.lua"));

    let mut shake = lom_core::native_instructions::preset("block:shake").unwrap();
    shake["id"] = json!("shake");
    project.stories.get_mut("main").unwrap()["nodes"]
        .as_array_mut()
        .unwrap()
        .insert(1, shake);
    let effects = dir.path().join("duel-effects.lommod");
    project.export(&effects).unwrap();
    assert_helper_line_endings(&effects, include_str!("../data/vanilla_duel.lua"));
}

fn assert_helper_line_endings(current: &Path, template: &str) {
    let directory = tempfile::tempdir().unwrap();
    let mut entries = package::read_package(current).unwrap();
    let lua = std::str::from_utf8(&entries["lua/main.lua"]).unwrap();
    assert!(lua.contains(template));
    let alternate = if template.contains("\r\n") {
        template.replace("\r\n", "\n")
    } else {
        template.replace('\n', "\r\n")
    };
    let historical = lua.replacen(template, &alternate, 1);
    entries.insert("lua/main.lua".into(), historical.as_bytes().to_vec());
    let released = directory.path().join("released.lommod");
    let released_entries = rewritten_hashes(entries, &released);
    package::read_package(&released).unwrap();

    let mut substituted = released_entries;
    substituted
        .get_mut("lua/main.lua")
        .unwrap()
        .extend_from_slice(b"\nreturn false\n");
    let invalid = directory.path().join("substituted.lommod");
    rewritten_hashes(substituted, &invalid);
    let error = package::read_package(&invalid).unwrap_err();
    assert!(error.to_string().contains("不是由对应"), "{error:#}");
}

#[test]
fn regenerated_hashes_cannot_hide_lua_or_manifest_substitution() {
    let dir = tempfile::tempdir().unwrap();
    basic_project(
        dir.path(),
        json!({}),
        json!({"id":"main","start":"end","nodes":[{"id":"end","type":"end"}]}),
    );
    let source = package::pack_mod(dir.path(), Some(&dir.path().join("source.lommod"))).unwrap();
    let original = package::read_package(&source).unwrap();
    for field in ["lua", "manifest"] {
        let mut entries = original.clone();
        if field == "lua" {
            entries.insert("lua/main.lua".into(), b"return 'substituted'\n".to_vec());
        } else {
            let mut manifest: Value = serde_json::from_slice(&entries["manifest.json"]).unwrap();
            manifest["author"] = json!("替换后的作者");
            entries.insert(
                "manifest.json".into(),
                lom_core::stable_json(&manifest).unwrap(),
            );
        }
        let target = dir.path().join(format!("{field}.lommod"));
        rewritten_hashes(entries, &target);
        let error = package::read_package(&target).unwrap_err();
        assert!(error.to_string().contains("不是由对应"), "{error:#}");
    }
}

#[test]
fn localized_lua_requires_correct_translation_and_supported_path() {
    let dir = tempfile::tempdir().unwrap();
    basic_project(
        dir.path(),
        json!({}),
        json!({"id":"main","start":"say","localization":{"default_locale":"chs","fallback_locale":"chs","translations":{"ja":{"say.text":"こんにちは"}}},"nodes":[{"id":"say","type":"message","text":"你好"},{"id":"end","type":"end"}]}),
    );
    let source = package::pack_mod(dir.path(), Some(&dir.path().join("localized.lommod"))).unwrap();
    let original = package::read_package(&source).unwrap();
    assert_ne!(original["lua/ja/main.lua"], original["lua/main.lua"]);
    for bad_path in [
        "lua/ja/main.lua",
        "lua/en/main.lua",
        "lua/ja/nested/main.lua",
        "lua/unknown.lua",
    ] {
        let mut entries = original.clone();
        entries.insert(bad_path.into(), entries["lua/main.lua"].clone());
        let target = dir.path().join("bad.lommod");
        rewritten_hashes(entries, &target);
        assert!(package::read_package(&target).is_err(), "{bad_path}");
    }
    let mut missing_default = original.clone();
    missing_default.remove("lua/main.lua");
    let target = dir.path().join("missing-default.lommod");
    rewritten_hashes(missing_default, &target);
    assert!(package::read_package(&target)
        .unwrap_err()
        .to_string()
        .contains("缺少对应 Lua"));
    let mut alias = original;
    let bytes = alias.remove("lua/chs/main.lua").unwrap();
    alias.insert("lua/zh-CN/main.lua".into(), bytes);
    let target = dir.path().join("alias.lommod");
    rewritten_hashes(alias, &target);
    package::read_package(&target).unwrap();
}

#[test]
fn character_intro_recompilation_uses_only_bundled_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("source");
    basic_project(
        &root,
        json!({}),
        json!({"id":"main","start":"intro","nodes":[{"id":"intro","type":"intro","intro_source":"character","character":"user:test.actor"},{"id":"end","type":"end"}]}),
    );
    let folder = root.join("assets/user/character/test.actor");
    fs::create_dir_all(&folder).unwrap();
    let metadata = json!({"schema":1,"id":"test.actor","type":"character","name":"测试人物","files":{"main":"portrait.png"},"portraits":{"normal":"portrait.png"},"intro":{"title":"侠客","name":"测试人物","text":"包内介绍。","image":"portrait.png"}});
    fs::write(
        folder.join("content.json"),
        lom_core::stable_json(&metadata).unwrap(),
    )
    .unwrap();
    fs::write(folder.join("portrait.png"), b"test image bytes").unwrap();
    let source = package::pack_mod(&root, Some(&dir.path().join("intro.lommod"))).unwrap();
    fs::remove_dir_all(&root).unwrap();
    let original = package::read_package(&source).unwrap();
    let metadata_path = "assets/user/character/test.actor/content.json";
    let mut entries = original.clone();
    let mut metadata: Value = serde_json::from_slice(&entries[metadata_path]).unwrap();
    metadata["intro"]["text"] = json!("篡改后的介绍。");
    entries.insert(
        metadata_path.into(),
        lom_core::stable_json(&metadata).unwrap(),
    );
    let target = dir.path().join("changed-metadata.lommod");
    rewritten_hashes(entries, &target);
    assert!(package::read_package(&target)
        .unwrap_err()
        .to_string()
        .contains("不是由对应"));
    let mut entries = original;
    entries.remove(metadata_path);
    let target = dir.path().join("missing-metadata.lommod");
    rewritten_hashes(entries, &target);
    assert!(package::read_package(&target).is_err());
}
