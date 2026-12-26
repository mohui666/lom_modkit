use super::*;

/// LOM_RELEASED_PROJECT points to a showcase3 package created by the released
/// editor. Never synthesize the input with the compiler under test.
#[test]
#[ignore = "requires a released showcase3 .lommod"]
fn released_project_edit_export_and_unrelated_lua_rejection() -> Result<()> {
    use crate::package;
    let fixture = std::path::PathBuf::from(
        std::env::var_os("LOM_RELEASED_PROJECT").context("LOM_RELEASED_PROJECT")?,
    );
    let original = std::fs::read(&fixture)?;
    let before = Project::open(&fixture)?;
    let editable = Project::open_for_editing(&fixture)?;
    assert_eq!(editable.stories, before.stories);
    assert!(editable.assets.same_contents(&before.assets)?);
    let text = "旧包增量编辑，保留其他章节、事件和资源。";
    let edit: Edit = serde_json::from_value(json!({
        "story":"gameplay","node":"letter_reply","path":"/text","value":text
    }))?;
    let mut changed = apply_edits(&editable, &[edit])?;
    let mut expected = before.stories.clone();
    let node = expected.get_mut("gameplay").context("gameplay")?["nodes"]
        .as_array_mut()
        .context("nodes")?
        .iter_mut()
        .find(|node| node["id"] == "letter_reply")
        .context("letter_reply")?;
    assert_ne!(node["text"], text);
    node["text"] = json!(text);
    let output = tempfile::tempdir()?;
    let directory = output.path().join("editable");
    save_new(&mut changed, &directory)?;
    let saved = Project::open(&directory)?;
    let exported = saved.export(&output.path().join("converted.lommod"))?;
    let reopened = Project::open(&exported)?;
    for p in [&changed, &saved, &reopened] {
        assert_eq!(p.stories, expected);
        assert_eq!(p.scenario, before.scenario);
        for field in ["id", "campaign_id", "name", "version", "entry", "author"] {
            assert_eq!(
                p.manifest[field], before.manifest[field],
                "manifest/{field}"
            );
        }
        assert!(p.assets.same_contents(&before.assets)?);
    }
    let mut entries = package::read_package(&exported)?;
    let table: Value = serde_json::from_slice(entries.get("texts.json").context("texts.json")?)?;
    assert!(table.to_string().contains(text));
    let lua = entries
        .get_mut("lua/gameplay.lua")
        .context("gameplay.lua")?;
    assert!(String::from_utf8_lossy(lua).contains("MOD_showcase3_gameplay_letter_reply"));
    let previous_digest = format!("{:X}", Sha256::digest(&*lua));
    lua.extend_from_slice(b"\nerror('unrelated replacement')\n");
    let digest = format!("{:X}", Sha256::digest(&*lua));
    let record = std::str::from_utf8(&entries["story-lua.sha256"])?;
    let updated = record.replace(&previous_digest, &digest);
    entries.insert("story-lua.sha256".into(), updated.into_bytes());
    entries.remove("package-content.sha256");
    let unrelated = output.path().join("unrelated.lommod");
    package::write_package(entries, &unrelated)?;
    package::verify_integrity(&package::read_archive(&mut std::fs::File::open(
        &unrelated,
    )?)?)?;
    let rejection = package::read_package(&unrelated).unwrap_err().to_string();
    assert!(
        rejection.contains("lua/gameplay.lua") && rejection.contains("story/gameplay.json"),
        "{rejection}"
    );
    assert!(Project::open(&unrelated).is_err());
    assert!(Project::open_for_editing(&unrelated).is_err());
    assert_eq!(std::fs::read(&fixture)?, original);
    println!(
        "{} chapters, {} assets, {} bytes unchanged",
        before.stories.len(),
        before.assets.len(),
        original.len()
    );
    Ok(())
}

fn main(p: &mut Project) -> &mut Value {
    p.stories.get_mut("main").unwrap()
}
fn story(p: &mut Project, nodes: Value) {
    let st = main(p);
    st["start"] = nodes[0]["id"].clone();
    st["nodes"] = nodes;
}
#[test]
fn patch_by_id_is_transactional_validated_and_preserves_source() {
    let p = Project::new();
    let before = revision(&p).unwrap();
    let command = json!({"story":"main","node":"say1","path":"/text","value":"新文字"});
    let e: Edit = serde_json::from_value(command).unwrap();
    let patched = apply_edits(&p, std::slice::from_ref(&e)).unwrap();
    assert_ne!(revision(&patched).unwrap(), before);
    assert_eq!(patched.stories["main"]["nodes"][0]["text"], "新文字");
    for key in [
        "/id",
        "/type",
        "/../id",
        "/_editor/suspended",
        "/bad~val",
        "/text/0",
    ] {
        let mut invalid = e.clone();
        invalid.path = key.into();
        assert!(apply_edits(&p, &[e.clone(), invalid]).is_err(), "{key}");
    }
    let mut invalid = e.clone();
    invalid.value = Some(json!(2));
    assert!(apply_edits(&p, &[e, invalid]).is_err());
    assert_eq!(revision(&p).unwrap(), before);
    let mut tampered = p.stories["main"]["nodes"][0].clone();
    tampered["type"] = json!("raw");
    assert!(replace_node(&p, "main", "say1", tampered).is_err());
}
#[test]
fn independent_changes_merge_by_id_and_conflicts_require_choices() {
    let base = Project::new();
    let mut a = base.clone();
    let mut b = base.clone();
    main(&mut a)["nodes"][0]["text"] = json!("甲");
    main(&mut b)["nodes"][0]["font_size"] = json!(30);
    main(&mut b)["nodes"]
        .as_array_mut()
        .unwrap()
        .insert(1, json!({"type":"wait","id":"pause","seconds":0.5}));
    let c = merge(&base, &a, &b, &BTreeMap::new()).unwrap();
    let p = c.candidate.unwrap();
    assert_eq!(p.stories["main"]["nodes"][0]["text"], "甲");
    assert_eq!(p.stories["main"]["nodes"][0]["font_size"], 30);
    assert_eq!(p.stories["main"]["nodes"][1]["id"], "pause");
    main(&mut b)["nodes"][0]["text"] = json!("乙");
    let c = merge(&base, &a, &b, &BTreeMap::new()).unwrap();
    assert!(c.candidate.is_none());
    assert_eq!(c.conflicts.len(), 1);
    let key = "/stories/main/nodes/say1/text";
    assert_eq!(c.conflicts[0].path, key);
    let c = merge(
        &base,
        &a,
        &b,
        &BTreeMap::from([(key.into(), "theirs".into())]),
    )
    .unwrap();
    assert_eq!(
        c.candidate.unwrap().stories["main"]["nodes"][0]["text"],
        "乙"
    );
    main(&mut a)["nodes"].as_array_mut().unwrap().remove(0);
    let c = merge(&base, &a, &b, &BTreeMap::new()).unwrap();
    assert!(c.conflicts.iter().any(|c| c.path == "/stories/main/order"));
}
#[test]
fn parked_and_disabled_conflicts_keep_entry_edges_and_remain_reversible() {
    use crate::authoring_lab as lab;
    let mut base = Project::new();
    main(&mut base)["nodes"].as_array_mut().unwrap().insert(
        1,
        json!({"id":"next","type":"say","mode":"narrative","text":"second"}),
    );
    let mut theirs = base.clone();
    main(&mut theirs)["nodes"][0]["text"] = json!("changed");
    for (disabled, modified, path) in [
        (
            false,
            lab::park(&base.stories["main"], 0, 0, "draft").unwrap(),
            "/stories/main",
        ),
        (
            true,
            lab::suspend(&base.stories["main"], 0, 0, "").unwrap(),
            "/stories/main/nodes/say1",
        ),
    ] {
        let mut ours = base.clone();
        *main(&mut ours) = modified;
        check_project(&ours).unwrap();
        let conflict = merge(&base, &ours, &theirs, &BTreeMap::new()).unwrap();
        assert!(conflict.candidate.is_none());
        assert_eq!(conflict.conflicts.len(), 1);
        assert_eq!(conflict.conflicts[0].path, path);
        for (side, expected) in [("ours", &ours), ("theirs", &theirs), ("base", &base)] {
            let p = merge(
                &base,
                &ours,
                &theirs,
                &BTreeMap::from([(path.into(), side.into())]),
            )
            .unwrap()
            .candidate
            .unwrap();
            check_project(&p).unwrap();
            let result = &p.stories["main"];
            assert_eq!(result, &expected.stories["main"], "{side}");
            if side == "ours" {
                let restored = if disabled {
                    lab::restore(result, 0).unwrap()
                } else {
                    lab::unpark(result, 0).unwrap().0
                };
                assert_eq!(restored, base.stories["main"]);
            }
        }
    }
}
#[test]
fn single_translated_suspension_and_simultaneous_new_ids_are_atomic_conflicts() {
    fn assert_chapter_choices(base: &Project, a: &Project, b: &Project) {
        for (ours, theirs) in [(a, b), (b, a)] {
            let p = merge(base, ours, theirs, &BTreeMap::new()).unwrap();
            assert!(p.candidate.is_none());
            assert_eq!(p.conflicts.len(), 1);
            assert_eq!(p.conflicts[0].path, "/stories/main");
            for (side, expected) in [("ours", ours), ("theirs", theirs), ("base", base)] {
                let p = merge(
                    base,
                    ours,
                    theirs,
                    &BTreeMap::from([("/stories/main".into(), side.into())]),
                )
                .unwrap()
                .candidate
                .unwrap();
                check_project(&p).unwrap();
                assert_eq!(p.stories["main"], expected.stories["main"], "{side}");
            }
        }
    }
    let mut base = Project::new();
    main(&mut base)["localization"] =
        json!({"default_locale":"chs","translations":{"ja":{"say1.text":"あ"}}});
    let mut alternate = base.clone();
    main(&mut alternate)["nodes"][0]["text"] = json!("edited");
    let mut disabled = base.clone();
    *main(&mut disabled) = crate::authoring_lab::suspend(&base.stories["main"], 0, 0, "").unwrap();
    assert_chapter_choices(&base, &disabled, &alternate);
    let mut ours = base.clone();
    main(&mut ours)["nodes"].as_array_mut().unwrap().insert(
        1,
        json!({"id":"x","type":"say","mode":"narrative","text":"one"}),
    );
    let mut theirs = ours.clone();
    main(&mut theirs)["nodes"][1]["text"] = json!("two");
    assert_chapter_choices(&base, &ours, &theirs);
    main(&mut theirs)["nodes"]
        .as_array_mut()
        .unwrap()
        .insert(2, json!({"id":"y","type":"wait","seconds":0.5}));
    assert_chapter_choices(&base, &ours, &theirs);
}
#[test]
fn choosing_a_structure_keeps_its_entry_edges_and_reversible_ranges_together() {
    let mut base = Project::new();
    story(
        &mut base,
        json!([
            {"id":"a","type":"say","mode":"narrative","text":"first","goto":"b"},
            {"id":"b","type":"say","mode":"narrative","text":"second","goto":"done"},
            {"id":"done","type":"end"}
        ]),
    );
    let mut edit = base.clone();
    main(&mut edit)["nodes"][1]["text"] = json!("keep me");
    let mut removed = base.clone();
    main(&mut removed)["nodes"]
        .as_array_mut()
        .unwrap()
        .remove(1);
    main(&mut removed)["nodes"][0]["goto"] = json!("done");
    let mut disabled = base.clone();
    let s = crate::authoring_lab::suspend(&base.stories["main"], 0, 1, "").unwrap();
    disabled.stories.insert("main".into(), s);
    for alternative in [&removed, &disabled] {
        let preview = merge(&base, alternative, &edit, &BTreeMap::new()).unwrap();
        assert!(preview.candidate.is_none());
        assert_eq!(preview.conflicts.len(), 1);
        assert_eq!(preview.conflicts[0].path, "/stories/main");
        for (side, expected) in [("theirs", &edit), ("ours", alternative), ("base", &base)] {
            let p = merge(
                &base,
                alternative,
                &edit,
                &BTreeMap::from([("/stories/main".into(), side.into())]),
            )
            .unwrap()
            .candidate
            .unwrap();
            assert_eq!(p.stories, expected.stories);
        }
    }
    let mut start = base.clone();
    main(&mut start)["start"] = json!("b");
    let report = merge(&base, &removed, &start, &BTreeMap::new()).unwrap();
    assert_eq!(report.conflicts[0].path, "/stories/main");
    let mut replacement = base.clone();
    main(&mut replacement)["nodes"][0]["goto"] = json!("done");
    let mut drop = removed.clone();
    main(&mut drop)["nodes"][0]["text"] = json!("changed");
    let report = merge(&replacement, &drop, &base, &BTreeMap::new()).unwrap();
    assert!(report.candidate.is_none());
}

#[test]
fn merge_write_verifies_reviewed_versions_even_for_changes_by_others() {
    let mut base = Project::new();
    let (mut ours, mut theirs) = (base.clone(), base.clone());
    main(&mut ours)["nodes"][0]["text"] = json!("ours");
    main(&mut theirs)["nodes"][0]["text"] = json!("reviewed");
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for (name, p) in [
        ("base", &mut base),
        ("ours", &mut ours),
        ("theirs", &mut theirs),
    ] {
        p.save_to(&dir.join(name)).unwrap();
    }
    let mut q = json!({"action":"merge","project":"ours","base":"base","other":"theirs","resolve":{"/stories/main/nodes/say1/text":"theirs"}});
    let preview = request::execute(&q, dir).unwrap();
    q["expected_revision"] = preview["revision"].clone();
    q["output"] = json!("result");
    assert!(request::execute(&q, dir).is_err());
    q["candidate_revision"] = preview["candidate_revision"].clone();
    main(&mut theirs)["nodes"][0]["text"] = json!("unreviewed");
    theirs.save_to(&dir.join("theirs")).unwrap();
    assert!(request::execute(&q, dir).is_err());
    assert!(!dir.join("result").exists());
    main(&mut theirs)["nodes"][0]["text"] = json!("reviewed");
    theirs.save_to(&dir.join("theirs")).unwrap();
    let written = request::execute(&q, dir).unwrap();
    assert_eq!(written["output_revision"], preview["candidate_revision"]);
}
#[test]
fn development_templates_quest_conditions_and_event_reads_are_save_sensitive() {
    let mut p = Project::new();
    p.manifest["development_library"] =
        json!({"weapon":{"name":"刀","template":"new_Melee","money":1,"points":10,"sect":1}});
    main(&mut p)["nodes"][0] = json!({"id":"say1","type":"choice","options":[{"text":"1","conditions":[{"type":"quest_check","quest":"old","state":"active"}],"goto":"end1"},{"text":"2","goto":"end1"}]});
    p.scenario = Some(
        json!({"events":[{"id":"first","when":{"not":{"source":"variable","key":"history","op":"ge","value":1}}}]}),
    );
    let mut q = p.clone();
    q.manifest["development_library"]["weapon"]["template"] = json!("new_Poison");
    main(&mut q)["nodes"][0]["options"][0]["conditions"][0]["quest"] = json!("new");
    q.scenario.as_mut().unwrap()["events"][0]["when"]["not"]["key"] = json!("other");
    let risks = save_risks(&p, &q).unwrap();
    for path in [
        "/development/weapon",
        "/quest/old",
        "/event-variable/history",
    ] {
        assert!(risks.iter().any(|row| row.path == path), "{risks:?}");
    }
}
#[test]
fn branch_result_codes_do_not_leak_into_multiple_predicates() {
    for source in ["mod", "condition"] {
        let n = json!({"id":"branch","type":"branch","source":source,"flag":"x",
            "cases":[{"value":1,"goto":"a"},{"value":2,"goto":"b"}]});
        let result = node_probes("main", &n);
        let details = result
            .cases
            .iter()
            .map(|p| (p.value.as_i64().unwrap(), p.outcome.unwrap()))
            .collect::<Vec<_>>();
        assert_eq!(details, [(1, true), (2, false), (1, false), (2, true)]);
        let n = json!({"id":"branch","type":"branch","source":"multiple","match":"all",
            "conditions":[{"source":source,"flag":"x","invert":true}]});
        let result = node_probes("main", &n);
        assert_eq!(
            result
                .cases
                .iter()
                .map(|p| p.value.as_i64().unwrap())
                .collect::<Vec<_>>(),
            [0, 1]
        );
    }
}
#[test]
fn recurring_event_reaches_linear_rewards_across_chapters_without_counting_dead_steps() {
    let mut p = Project::new();
    story(
        &mut p,
        json!([
            {"id":"entry","type":"say","mode":"narrative","text":"first","goto":"pay"},
            {"id":"unreachable","type":"stat","key":"mental","delta":5},
            {"id":"pay","type":"stat","key":"money","delta":5},
            {"id":"end","type":"end","next_script":"other"}
        ]),
    );
    p.stories.insert(
        "other".into(),
        json!({"story_schema":2,"id":"other","start":"bonus","nodes":[
            {"id":"bonus","type":"item","category":"misc","item":"book","amount":1},
            {"id":"exit","type":"end"}
        ]}),
    );
    let event = json!({"id":"training","script":"main","once":false,"enabled":true,"chance":100,
        "outcomes":{"completed":{"actions":[{"type":"stat","op":"add","key":"money","value":1}]}}});
    p.scenario = Some(json!({"events":[event]}));
    let work = plan(&p);
    let awarded = work
        .findings
        .iter()
        .filter(|v| v.code == "recurring_story_reward")
        .map(|v| (v.story.as_str(), v.node.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(awarded, [("main", "pay"), ("other", "bonus")]);
    assert!(work
        .findings
        .iter()
        .any(|v| v.code == "recurring_event_reward"));
    for (k, v) in [
        ("once", json!(true)),
        ("chance", json!(0)),
        ("enabled", json!(false)),
    ] {
        let mut changed = event.clone();
        changed[k] = v;
        p.scenario = Some(json!({"events":[changed]}));
        assert!(
            !plan(&p)
                .findings
                .iter()
                .any(|v| v.code.starts_with("recurring_")),
            "{k}"
        );
    }
}
#[test]
fn multi_checkpoint_uses_explicit_op_and_activity_only_rewards_repeatable_outcomes() {
    let n = json!({"id":"say1","type":"branch","source":"multiple","match":"all","conditions":[{"source":"game","flag":"A","op":">=","value":2},{"source":"game","flag":"A","op":"<=","value":5}]});
    let result = node_probes("main", &n);
    assert!(result.findings.is_empty());
    assert_eq!(result.cases[2].outcome, Some(true));
    let mut p = Project::new();
    main(&mut p)["nodes"][0] = json!({"id":"say1","type":"activity","kind":"training","stat":"mental","op":">=","value":51,
        "success_rewards":[{"kind":"stat","key":"mental","amount":1}],
        "failure_rewards":[{"kind":"stat","key":"money","amount":1}],"success":"say1","failure":"end1"});
    let result = plan(&p);
    assert_eq!(
        result
            .cases
            .iter()
            .map(|row| row.value.as_i64().unwrap())
            .collect::<Vec<_>>(),
        [50, 51, 52]
    );
    assert!(result.findings.iter().any(|f| f.code == "repeat_reward"
        && f.message.contains("mental")
        && !f.message.contains("money")));
    main(&mut p)["nodes"][0]["success_rewards"] = json!([]);
    assert!(plan(&p).findings.iter().all(|f| f.code != "repeat_reward"));
}
#[test]
fn task_transition_and_weight_modifiers_inherit_their_entry_conditions() {
    let mut p = Project::new();
    p.scenario = Some(json!({
        "tasks":[{"id":"ticket","states":["paid","unpaid"],"transitions":[
            {"from":"unpaid","to":"paid","when":{"source":"task","key":"ticket","op":"eq","value":"paid"}}]}],
        "events":[{"id":"gift","script":"main","when":{"source":"time","key":"month","op":"ge","value":5},
            "weight_modifiers":[{"when":{"source":"time","key":"month","op":"lt","value":5},"add":10}]}]
    }));
    let result = plan(&p);
    assert_eq!(
        result
            .findings
            .iter()
            .filter(|row| row.code == "contradiction")
            .count(),
        2
    );
}
#[test]
fn asset_and_save_identity_changes_are_visible_and_conflict_safe() {
    let mut p = Project::new();
    let k = "assets/user/image/key/test.png";
    p.assets.insert(k.into(), vec![1, 2]);
    let mut a = p.clone();
    let mut b = p.clone();
    a.assets.insert(k.into(), vec![1, 3]);
    b.assets.insert(k.into(), vec![1, 4]);
    let c = merge(&p, &a, &b, &BTreeMap::new()).unwrap();
    assert!(c.candidate.is_none());
    assert_eq!(
        c.conflicts[0].path,
        "/assets/assets~1user~1image~1key~1test.png"
    );
    b.manifest["campaign_id"] = json!("other");
    assert!(merge(&p, &a, &b, &BTreeMap::new()).is_err());
    let result = compare(&a, &b).unwrap();
    assert!(result
        .risks
        .iter()
        .any(|r| r.path == "/manifest/campaign_id"));
    assert_ne!(revision(&a).unwrap(), revision(&b).unwrap());
}
#[test]
fn predicates_boundary_exclusions_and_no_false_locked_paths() {
    let n = json!({"id":"menu","type":"choice","options":[
        {"text":"甲","conditions":[{"type":"affinity_check","character":"sister1","op":">=","value":50},{"type":"affinity_check","character":"sister1","op":"<","value":50}]},
        {"text":"乙","conditions":[{"type":"item_check","category":"misc","item":"key"}]}
    ]});
    let plan = node_probes("main", &n);
    assert_eq!(plan.cases[0].value, 49);
    assert_eq!(plan.cases[1].value, 50);
    assert_eq!(plan.cases[2].value, 51);
    assert_eq!(plan.cases[1].outcome, Some(true));
    assert!(plan.findings.iter().any(|f| f.code == "contradiction"));
    assert!(plan
        .findings
        .iter()
        .any(|f| f.code == "all_locked" && f.witness["item:misc:key"] == 0));
    let mut n = n;
    n["options"][0]["match"] = json!("any");
    assert!(node_probes("main", &n).findings.is_empty());
    n["options"][0]["conditions"] = json!([{"type":"other"}]);
    assert!(node_probes("main", &n)
        .findings
        .iter()
        .all(|f| f.code == "undetermined"));
}
#[test]
fn cyclic_reward_is_distinct_from_post_loop_reward() {
    let mut p = Project::new();
    story(
        &mut p,
        json!([
            {"type":"item","id":"grant","kind":"misc","item":"2001","count":1},
            {"type":"choice","id":"again","options":[{"text":"再来","goto":"grant"},{"text":"结束","goto":"another"}]},
            {"type":"stat","key":"money","delta":1,"id":"another"},
            {"id":"end","type":"end"}
        ]),
    );
    let result = plan(&p);
    let issues: Vec<_> = result
        .findings
        .iter()
        .filter(|f| f.code == "repeat_reward")
        .collect();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].node, "grant");
}
#[test]
fn reduced_project_uses_new_identity_real_prerequisites_and_explicit_exits() {
    let p =
        Project::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/custom-flags"))
            .unwrap();
    let mut r = reproduce(&p, "main", "check", &[]).unwrap();
    assert_ne!(r.project.manifest["campaign_id"], p.manifest["campaign_id"]);
    assert!(r.route.iter().any(|v| v == "door"));
    assert!(!r.exits.is_empty());
    assert!(r.assets > 0);
    assert!(
        r.project.stories["main"]["nodes"].as_array().unwrap().len()
            < p.stories["main"]["nodes"].as_array().unwrap().len()
    );
    let tmp = tempfile::tempdir().unwrap();
    let copy = tmp.path().join("copy");
    save_new(&mut r.project, &copy).unwrap();
    assert!(save_new(&mut r.project, &copy).is_err());
    r.project.export(&tmp.path().join("copy.lommod")).unwrap();
    assert!(reproduce(&p, "main", "check", &["arrive".into(), "check".into()]).is_err());
}
