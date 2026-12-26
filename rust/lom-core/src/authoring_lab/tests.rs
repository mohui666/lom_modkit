use super::*;
use crate::{analysis::run_story_tests, validate::validate_story};
fn chapter() -> Value {
    json!({"story_schema":2,"id":"main","title":"主厅","start":"start","nodes":[
        {"type":"choice","id":"start","dialog":"Options","options":[
             {"text":"进去","goto":"a"},{"text":"离开","goto":"end"}]},
        {"type":"say","id":"a","mode":"narrative","text":"a"},
        {"type":"wait","id":"b","seconds":0.25},
        {"type":"end","id":"end"}
    ],"localization":{"default_locale":"chs","translations":{"ja":{"a.text":"あ"}}}})
}
fn play(story: &Value, key: i32) -> Value {
    validate_story(story).unwrap();
    let result = run_story_tests(
        &BTreeMap::from([("main".to_owned(), story.clone())]),
        &json!([{"name":"进入","initial":{"custom_flags":{"钥匙":key}},"story":"main",
            "actions":{"choices":[{"node":"start","option":0}]},
            "assert":{"reaches_ending":true}}]),
    )
    .unwrap();
    assert_eq!(result[0]["status"], "pass", "{result:#?}");
    result[0]["visited"].clone()
}
#[test]
fn wraps_only_incoming_edges_and_rejoins_both_routes() {
    let s = chapter();
    let gate = json!({"type":"custom_flag_check","key":"钥匙","op":">=","value":1});
    let alt = vec![json!({"type":"say","mode":"narrative","text":"门没开。"})];
    let out = wrap(&s, 1, 2, gate.clone(), alt, "").unwrap();
    assert_eq!(out["nodes"][0]["options"][1], s["nodes"][0]["options"][1]);
    assert_eq!(out["localization"], s["localization"]);
    assert_eq!(
        play(&out, 0),
        json!([
            ["main", "start"],
            ["main", "condition1"],
            ["main", "fallback1"],
            ["main", "end"]
        ])
    );
    assert_eq!(
        play(&out, 1),
        json!([
            ["main", "start"],
            ["main", "condition1"],
            ["main", "a"],
            ["main", "b"],
            ["main", "end"]
        ])
    );
    let mut interior = s.clone();
    interior["nodes"][0]["options"][1]["goto"] = json!("b");
    assert!(wrap(&interior, 1, 2, gate.clone(), vec![], "").is_err());
    let mut looping = s.clone();
    looping["nodes"][2]["goto"] = json!("a");
    let gated = wrap(&looping, 1, 2, gate.clone(), vec![], "end").unwrap();
    assert_eq!(gated["nodes"][3]["goto"], "a");
    let from_start = wrap(&s, 0, 2, gate, vec![], "end").unwrap();
    assert_eq!(from_start["start"], "condition1");
}
#[test]
fn disabled_ids_are_inert_for_direct_entry_and_recover_translations() {
    let s = chapter();
    let out = suspend(&s, 1, 2, "").unwrap();
    assert_eq!(disabled_ranges(&out), [("a".into(), "b".into())]);
    assert_eq!(
        play(&out, 0),
        json!([["main", "start"], ["main", "a"], ["main", "end"]])
    );
    let mut direct = out.clone();
    direct["start"] = json!("b");
    assert_eq!(play(&direct, 0), json!([["main", "b"], ["main", "end"]]));
    assert_eq!(restore(&out, 2).unwrap(), s);
    assert!(suspend(&out, 1, 2, "").is_err());
    assert!(suspend(&s, 0, 0, "").is_err());
    assert!(suspend(&s, 1, 2, "b").is_err());
    let mut project = crate::project::Project::new();
    project.stories.insert("main".to_owned(), out);
    let issues = crate::release::run_preflight(
        &project,
        crate::release::Profile::Release,
        env!("CARGO_PKG_VERSION"),
    );
    assert!(
        issues
            .iter()
            .any(|i| i.code == "disabled_steps" && i.node_id == "a"),
        "{issues:?}"
    );
}
#[test]
fn parking_preserves_distinct_incoming_choices_and_catches_stale_links() {
    let s = chapter();
    let cut = park(&s, 1, 2, "先收起来").unwrap();
    validate_story(&cut).unwrap();
    assert_eq!(cut["nodes"][0]["options"][0]["goto"], "end");
    assert_eq!(cut["nodes"][0]["options"][1]["goto"], "end");
    let (original, at) = unpark(&cut, 0).unwrap();
    assert_eq!(at, 1);
    assert_eq!(original, s);
    let mut stale = cut;
    stale["nodes"][0]["options"][0]["goto"] = json!("start");
    assert!(unpark(&stale, 0).is_err());
    assert_eq!(unpark(&park(&s, 0, 2, "").unwrap(), 0).unwrap().0, s);
}
#[test]
fn suggestions_never_remove_referenced_or_annotated_steps() {
    let mut s = chapter();
    s["nodes"]
        .as_array_mut()
        .unwrap()
        .insert(3, json!({"type":"wait","id":"extra","seconds":0.25}));
    let plan = simplifications(&s).unwrap();
    assert_eq!(plan.len(), 1);
    let clean = simplify(&s, &BTreeSet::from([3])).unwrap();
    assert_eq!(clean["nodes"][2]["seconds"], 0.5);
    s["nodes"][0]["options"][1]["goto"] = json!("extra");
    assert!(simplifications(&s).unwrap().is_empty());
    s["nodes"][0]["options"][1]["goto"] = json!("end");
    s["_editor"]["tests"] = json!([{"assert":{"reaches_node":"extra"}}]);
    assert!(simplifications(&s).unwrap().is_empty());
}

fn sample(name: &str) -> crate::project::Project {
    crate::project::Project::open(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../samples")
            .join(name),
    )
    .unwrap()
}
#[test]
fn typed_rename_covers_story_and_test_keys_without_touching_prose() {
    let mut p = sample("custom-flags");
    let src = Symbol::new(Domain::Custom, "拿到钥匙");
    let original = p.stories["main"]["nodes"][6]["text"].clone();
    let index = VariableIndex::scan(&p);
    assert!(index.all[&src].iter().any(|r| r.path.contains("assert")));
    assert!(index.all[&src]
        .iter()
        .any(|r| r.node == "check" && !r.write));
    assert!(rename_symbol(&p, &src, "尝试次数").is_err());
    let changes = rename_symbol(&p, &src, "有钥匙").unwrap();
    changes.check(&p, crate::validate::editor_data()).unwrap();
    changes.apply(&mut p);
    assert_eq!(p.stories["main"]["nodes"][6]["text"], original);
    let test = run_story_tests(&p.stories, &p.stories["main"]["_editor"]["tests"]).unwrap();
    assert!(test
        .as_array()
        .unwrap()
        .iter()
        .all(|c| c["status"] == "pass"));
    assert!(!VariableIndex::scan(&p).all.contains_key(&src));
    let impact = impact(
        &p,
        &VariableIndex::scan(&p),
        "main",
        &BTreeSet::from(["take".into()]),
    );
    assert!(!impact.outputs.is_empty());
    assert!(impact.users[&Symbol::new(Domain::Custom, "有钥匙")]
        .iter()
        .any(|s| s.node == "check"));
    assert_eq!(impact.tests.len(), 3);
}
#[test]
fn task_rename_updates_scenario_predicates_and_outcome_keys() {
    let mut p = sample("event-addon");
    p.scenario.as_mut().unwrap()["events"][1]["weight_modifiers"] = json!([{
        "add": 5,
        "when": {"any": [
            {"not": {"source":"task","key":"delivery","op":"eq","value":"locked"}},
            {"source":"variable","key":"practice_visits","op":"ge","value":1}
        ]}
    }]);
    let edits = rename_symbol(&p, &Symbol::new(Domain::Task, "delivery"), "post").unwrap();
    edits.check(&p, crate::validate::editor_data()).unwrap();
    edits.apply(&mut p);
    let list = VariableIndex::scan(&p);
    assert!(!list
        .all
        .contains_key(&Symbol::new(Domain::Task, "delivery")));
    assert!(list.all[&Symbol::new(Domain::Task, "post")]
        .iter()
        .any(|v| v.map_key));
    let var = Symbol::new(Domain::EventVar, "practice_visits");
    assert!(list.all[&var]
        .iter()
        .any(|v| v.path == "/events/1/weight_modifiers/0/when/any/1/key"));
    let edits = rename_symbol(&p, &var, "visit_count").unwrap();
    edits.check(&p, crate::validate::editor_data()).unwrap();
    edits.apply(&mut p);
    let conditions =
        &p.scenario.as_ref().unwrap()["events"][1]["weight_modifiers"][0]["when"]["any"];
    assert_eq!(conditions[0]["not"]["key"], "post");
    assert_eq!(conditions[1]["key"], "visit_count");
}

#[test]
fn batch_rules_and_renaming_are_typed_and_checked() {
    let mut p = crate::project::Project::new();
    p.stories.insert("main".to_owned(), chapter());
    p.stories.get_mut("main").unwrap()["nodes"][1]["font_size"] = json!(25);
    let q = Query {
        kind: "say".into(),
        rules: vec![Predicate {
            field: "font_size".into(),
            op: "<".into(),
            value: json!(28),
        }],
        ..Query::default()
    };
    let plan = batch(&p, &q, "font_size", &json!(30)).unwrap();
    assert_eq!(plan.len(), 1);
    let changes = apply_changes(&p, &plan).unwrap();
    changes.check(&p, crate::validate::editor_data()).unwrap();
    changes.apply(&mut p);
    assert_eq!(p.stories["main"]["nodes"][1]["font_size"], 30);
    assert!(apply_changes(&p, &plan).is_err());
    assert!(batch(&p, &q, "goto", &json!("end")).is_err());
    assert!(batch(&p, &q, "font_size", &json!(33)).unwrap().is_empty());
}
#[test]
fn nested_casting_preserves_quoted_names_and_allows_opt_out_on_affinity() {
    let mut p = crate::project::Project::new();
    p.stories.get_mut("main").unwrap()["nodes"] = json!([
        {"id":"say1","type":"say","character":"brother1","text":"brother1","portrait":"angry",
        "cues":[{"type":"portrait","character":"brother1","portrait":"other","word":"b","at":0}]},
        {"id":"multi","type":"parallel","actions":[{"type":"shock","character":"brother1","duration":0.3}]},
        {"id":"gift","type":"affinity","character":"brother1","delta":1},
        {"id":"end","type":"end"}
    ]);
    let mut cast = Casting {
        from: "brother1".into(),
        to: "sister1".into(),
        ..Casting::default()
    };
    assert_eq!(
        used_portraits(&p, "main", None, &cast),
        BTreeSet::from(["angry".into(), "other".into()])
    );
    cast.portraits.insert("angry".into(), "normal".into());
    cast.portraits.insert("other".into(), "normal".into());
    let plan = recast(&p, "main", None, &cast).unwrap();
    assert_eq!(plan.len(), 2);
    assert_eq!(plan[0].after["text"], "brother1");
    assert_eq!(plan[0].after["cues"][0]["character"], "sister1");
    assert_eq!(plan[0].after["cues"][0]["portrait"], "normal");
    assert_eq!(plan[1].after["actions"][0]["character"], "sister1");
    cast.include_affinity = true;
    assert_eq!(recast(&p, "", None, &cast).unwrap().len(), 3);
}
#[test]
fn chained_chapters_respect_custom_paths_and_generate_distinct_ids() {
    let mut p = crate::project::Project::new();
    let plan = chapters(&p, "一\n二\n三", "episode", 1, 3, "支线", true).unwrap();
    assert_eq!(plan[0].1["nodes"][1]["next_script"], "episode002");
    assert_eq!(plan[1].1["_editor"]["chapter_group"], "支线");
    assert!(plan[2].1["nodes"][1].get("next_script").is_none());
    for (_, story) in plan {
        validate_story(&story).unwrap();
    }
    p.paths.insert("main".into(), "EPISODE001.json".into());
    assert!(chapters(&p, "一", "episode", 1, 3, "", true).is_err());
    let sections = outline(&chapter()).unwrap();
    assert_eq!(sections[0].branches[0], ("进去".into(), 1));
    assert_eq!(sections[0].branches[1], ("离开".into(), 3));
}

#[test]
fn parameter_template_does_not_substitute_text_tokens_or_edges() {
    let s = chapter();
    let mut temp = Template {
        steps: fragment_content(&s, 1, 2).unwrap(),
        params: vec![
            Parameter {
                row: 0,
                key: "text".into(),
                name: "回答".into(),
            },
            Parameter {
                row: 1,
                key: "seconds".into(),
                name: "停顿".into(),
            },
        ],
    };
    let mut binding = temp.options().unwrap();
    binding.insert("回答".into(), json!("请回。"));
    binding.insert("停顿".into(), json!(1.5));
    let values = temp.bind(&binding).unwrap();
    assert_eq!(values[0]["text"], "请回。");
    assert_eq!(values[1]["seconds"], 1.5);
    temp.steps[1]["goto"] = json!("end");
    temp.params[1].key = "goto".into();
    assert!(temp.options().is_err());
}
#[test]
fn sync_linked_fragments_preserves_ids_and_detects_local_edits() {
    let mut p = crate::project::Project::new();
    let mut source = chapter();
    let key = link(&mut source, 1, 2, "门边对话", "").unwrap();
    let mut dest = chapter();
    dest["id"] = json!("after");
    let instance = link(&mut dest, 1, 2, "门边对话", &key).unwrap();
    source["nodes"][1]["text"] = json!("开门");
    p.stories.insert("main".to_owned(), source);
    p.stories.insert("after".to_owned(), dest);
    let source = fragments(&p).into_iter().find(|l| l.original()).unwrap();
    let chosen = BTreeSet::from([("after".into(), instance.clone())]);
    let plan = sync(&p, &source, &chosen).unwrap();
    plan.check(&p, crate::validate::editor_data()).unwrap();
    plan.apply(&mut p);
    assert_eq!(p.stories["after"]["nodes"][1]["text"], "开门");
    assert_eq!(p.stories["after"]["nodes"][1]["id"], "a");
    assert_eq!(
        p.stories["after"]["localization"]["translations"]["ja"]["a.text"],
        "あ"
    );
    p.stories.get_mut("after").unwrap()["nodes"][1]["text"] = json!("各走各的");
    assert!(sync(&p, &source, &chosen).is_err());
    unlink(p.stories.get_mut("after").unwrap(), &instance).unwrap();
    assert!(sync_targets(&p, &source).unwrap().is_empty());
}

#[test]
fn stage_directions_and_literal_asides_resolve_only_existing_actors() {
    let catalog = ScriptCatalog::new(crate::validate::editor_data());
    let lines=catalog.parse("赵活（笑）：你来了？\n[等待 0.5]\n小师妹（怒）：谁来看你了！\n[小师妹向左移动]\n[赵活震动]\n旁白：[写在纸上] \n【小贩】：早！").unwrap();
    assert_eq!(lines[0]["character"], "player");
    assert_eq!(lines[2]["portrait"], "angry1");
    assert_eq!(lines[3]["x"], -100.);
    assert_eq!(lines[5]["text"], "[写在纸上]");
    let mut s = chapter();
    let group = linear_block(&s, lines, "end", "inline").unwrap();
    s["nodes"].as_array_mut().unwrap().splice(3..3, group);
    validate_story(&s).unwrap();
    assert!(catalog
        .parse("赵活：你好\n[赵活发射激光]")
        .unwrap_err()
        .to_string()
        .contains("第 2 行"));
    assert!(catalog.parse("不存在的人：继续").is_err());
}
#[test]
fn inherited_fields_do_not_copy_text_voice_or_actions() {
    let previous = json!({"type":"say","character":"sister1","portrait":"angry1","font_size":30,"voice":"clip","text":"喂！","cues":[{"type":"shock"}]});
    let mut new = json!({"id":"next","type":"say","character":"player","text":""});
    inherit(
        &previous,
        &mut new,
        &BTreeSet::from(["font_size".into(), "portrait".into(), "character".into()]),
    );
    assert_eq!(
        new,
        json!({"id":"next","type":"say","character":"sister1","portrait":"angry1","font_size":30,"text":""})
    );
}

#[test]
fn released_archive_roundtrip_keeps_disabled_source_but_never_executes_it() {
    use crate::{package, project::Project};
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/released-1.5.11-render-base.lommod");
    let source = std::fs::read(&fixture).unwrap();
    let mut p = Project::open(&fixture).unwrap();
    let mut story = p.stories["main"].clone();
    let old_start = story["start"].clone();
    let original = json!({"id":"held","type":"say","mode":"narrative","text":"temporary_held_line_8473","goto":old_start});
    story["nodes"]
        .as_array_mut()
        .unwrap()
        .insert(0, original.clone());
    story["start"] = json!("held");
    let disabled = suspend(&story, 0, 0, "").unwrap();
    p.stories.insert("main".to_owned(), disabled);
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("editable");
    p.save_to(&folder).unwrap();
    let saved = Project::open(&folder).unwrap();
    let file = temp.path().join("tested.lommod");
    saved.export(&file).unwrap();
    let reopened = Project::open(&file).unwrap();
    assert_eq!(reopened.stories, saved.stories);
    assert!(reopened.assets.same_contents(&saved.assets).unwrap());
    assert_eq!(restore(&reopened.stories["main"], 0).unwrap(), story);
    assert_eq!(std::fs::read(&fixture).unwrap(), source);
    let mut entries = package::read_package(&file).unwrap();
    let lua = entries.get_mut("lua/main.lua").unwrap();
    assert!(!String::from_utf8_lossy(lua).contains("temporary_held_line_8473"));
    lua.extend_from_slice(b"\nerror('unrelated replacement')\n");
    entries.remove("package-content.sha256");
    let broken = temp.path().join("changed.lommod");
    package::write_package(entries, &broken).unwrap();
    assert!(Project::open(&broken).is_err());
}

#[test]
fn section_edges_and_an_entire_terminal_group_roundtrip() {
    let mut s = chapter();
    s["_editor"]["sections"] = json!([{"id":"whole","start":"start","end":"end","groups":[
        {"id":"g","start":"a","end":"b","collapsed":true}
    ]}]);
    let parked = park(&s, 1, 2, "group").unwrap();
    assert_eq!(parked["_editor"]["sections"][0]["groups"], json!([]));
    assert_eq!(unpark(&parked, 0).unwrap().0, s);
    let partial = park(&s, 2, 3, "tail").unwrap();
    assert_eq!(partial["_editor"]["sections"][0]["end"], "a");
    assert_eq!(partial["_editor"]["sections"][0]["groups"][0]["end"], "a");
    validate_story(&partial).unwrap();
    assert_eq!(unpark(&partial, 0).unwrap().0, s);
    let held = suspend(&s, 0, 3, "").unwrap();
    assert_eq!(held["nodes"][3]["type"], "end");
    assert!(held["nodes"].as_array().unwrap().iter().all(is_disabled));
    validate_story(&held).unwrap();
    assert_eq!(restore(&held, 3).unwrap(), s);
}

#[test]
fn terminal_selection_gets_a_real_exit_and_its_group_keeps_the_gate() {
    let mut s = chapter();
    s["_editor"]["sections"] = json!([{"id":"all","title":"全章","start":"start","end":"end","groups":[
        {"id":"all-group","title":"分支段","start":"start","end":"end"}
    ]}]);
    let gate = json!({"type":"custom_flag_check","key":"钥匙","op":">=","value":1});
    let gated = wrap(&s, 0, 3, gate, vec![], "").unwrap();
    validate_story(&gated).unwrap();
    assert_eq!(gated["nodes"][0]["failure"], "fallback_end1");
    assert_eq!(gated["nodes"][0]["success"], "start");
    assert_eq!(gated["_editor"]["sections"][0]["start"], "condition1");
    assert_eq!(
        gated["_editor"]["sections"][0]["groups"][0]["start"],
        "condition1"
    );
    let outline = outline(&gated).unwrap();
    assert_eq!(outline[0].title, "分支段");
    assert_eq!(outline.last().unwrap().start, 5);
}

#[test]
fn redundant_stage_settings_only_simplify_for_the_same_target_and_known_fields() {
    let mut s = json!({"id":"main","start":"show","nodes":[
        {"id":"show","type":"show","character":"player","position":"M"},
        {"id":"face","type":"face","character":"player","facing":"left"},
        {"id":"again","type":"face","character":"player","facing":"left"},
        {"id":"p1","type":"render_priority","target":"character","character":"player","order":1,"enabled":true},
        {"id":"p2","type":"render_priority","target":"character","character":"player","order":1,"enabled":true},
        {"id":"end","type":"end"}
    ]});
    validate_story(&s).unwrap();
    let plan = simplifications(&s).unwrap();
    assert_eq!(
        plan.iter().map(|row| row.remove).collect::<Vec<_>>(),
        vec![2, 4]
    );
    let merged = simplify(&s, &BTreeSet::from([2, 4])).unwrap();
    validate_story(&merged).unwrap();
    s["nodes"][2]["character"] = json!("sister1");
    s["nodes"][4]["wait_after"] = json!(0.4);
    assert!(simplifications(&s).unwrap().is_empty());
}

#[test]
fn group_restore_is_bounded_atomic_and_independent_of_batch_count() {
    let s = chapter();
    let together = suspend(&s, 1, 2, "end").unwrap();
    let left = restore_range(&together, 1, 1).unwrap();
    assert_eq!(left["nodes"][1], s["nodes"][1]);
    assert!(is_disabled(&left["nodes"][2]));
    assert_eq!(left["localization"], s["localization"]);
    assert_eq!(restore(&left, 2).unwrap(), s);
    let separate = suspend(&suspend(&s, 1, 1, "b").unwrap(), 2, 2, "end").unwrap();
    assert_eq!(restore_range(&separate, 1, 2).unwrap(), s);
    let mut invalid = separate.clone();
    invalid["nodes"][2]["seconds"] = json!(3);
    assert!(restore_range(&invalid, 1, 2).is_err());
    assert!(is_disabled(&invalid["nodes"][1]));
    assert!(restore_range(&separate, 1, 3).is_err());
    assert!(restore_range(&separate, usize::MAX, usize::MAX).is_err());
}

#[test]
fn twenty_lines_open_at_fifty_affinity_and_both_paths_reach_the_same_exit() {
    let mut s = chapter();
    s.as_object_mut().unwrap().remove("localization");
    s["start"] = json!("line0");
    let mut rows:Vec<_>=(0..20).map(|n|json!({"type":"say","id":format!("line{n}"),"mode":"narrative","text":format!("对白 {n}")})).collect();
    rows.push(json!({"id":"end","type":"end"}));
    s["nodes"] = Value::Array(rows);
    let out = wrap(
        &s,
        0,
        19,
        json!({"type":"affinity_check","character":"sister1","op":">=","value":50}),
        vec![json!({"type":"say","mode":"narrative","text":"备用对白"})],
        "",
    )
    .unwrap();
    validate_story(&out).unwrap();
    let tests = json!([
        {"name":"49","story":"main","initial":{"observed":{"affinity:sister1":49}},"assert":{"reaches_ending":true}},
        {"name":"50","story":"main","initial":{"observed":{"affinity:sister1":50}},"assert":{"reaches_ending":true}}
    ]);
    let result = run_story_tests(&BTreeMap::from([("main".to_owned(), out)]), &tests).unwrap();
    assert_eq!(
        result[0]["visited"],
        json!([
            ["main", "condition1"],
            ["main", "fallback1"],
            ["main", "end"]
        ])
    );
    let mut expected = vec![json!(["main", "condition1"])];
    expected.extend((0..20).map(|n| json!(["main", format!("line{n}")])));
    expected.push(json!(["main", "end"]));
    assert_eq!(result[1]["visited"], Value::Array(expected));
    assert!(result
        .as_array()
        .unwrap()
        .iter()
        .all(|r| r["status"] == "pass"));
}

#[test]
fn rename_covers_typed_test_observations_and_notes_without_crossing_namespaces() {
    let mut p = crate::project::Project::new();
    let mut s = chapter();
    s["_editor"]["tests"] = json!([{"name":"persistent:counter 是原名称","story":"main","initial":{
        "variables":{"hp":1},"game_flags":{"counter":2},
        "observed":{"persistent:counter":3,"quest:counter":"open","affinity:sister1":50,"item:manual:user:note":1,"persistent:used":12}
    }}]);
    s["_editor"]["variable_notes"] = json!({"persistent":{"counter":"第一章"}});
    let mut other = chapter();
    other["id"] = json!("other");
    other["_editor"]["variable_notes"] = json!({"persistent":{"counter":"第二章"}});
    p.stories.insert("main".into(), s);
    p.stories.insert("other".into(), other);
    let key = Symbol::new(Domain::Persistent, "counter");
    let index = VariableIndex::scan(&p);
    for (d, s) in [
        (Domain::Quest, "counter"),
        (Domain::Item, "user:note"),
        (Domain::Affinity, "sister1"),
        (Domain::Attribute, "hp"),
        (Domain::OfficialFlag, "counter"),
    ] {
        assert!(index.all.contains_key(&Symbol::new(d, s)), "{d:?} {s}");
    }
    assert!(rename_symbol(&p, &key, "used").is_err());
    rename_symbol(&p, &key, "tally").unwrap().apply(&mut p);
    let t = &p.stories["main"]["_editor"]["tests"][0];
    assert_eq!(t["name"], "persistent:counter 是原名称");
    assert_eq!(t["initial"]["observed"]["persistent:tally"], 3);
    assert_eq!(t["initial"]["observed"]["quest:counter"], "open");
    assert_eq!(t["initial"]["game_flags"]["counter"], 2);
    assert!(!VariableIndex::scan(&p).all.contains_key(&key));
    for (sid, title) in [("main", "第一章"), ("other", "第二章")] {
        assert_eq!(
            p.stories[sid]["_editor"]["variable_notes"]["persistent"]["tally"],
            title
        );
    }
    rename_symbol(&p, &Symbol::new(Domain::Quest, "counter"), "errand")
        .unwrap()
        .apply(&mut p);
    assert_eq!(
        p.stories["main"]["_editor"]["tests"][0]["initial"]["observed"]["quest:errand"],
        "open"
    );
}

#[test]
fn impact_recommends_upstream_tests_and_reports_choice_event_and_task_dependencies() {
    let mut p = crate::project::Project::new();
    let mut a = chapter();
    a["nodes"][3]["next_script"] = json!("gate");
    a["_editor"]["tests"] = json!([{"story":"main","name":"入口"},{"story":"gate","name":"直达"},{"story":"other","name":"无关"}]);
    p.stories.insert("main".into(), a);
    p.stories.insert("gate".into(),json!({"id":"gate","start":"give","nodes":[
        {"id":"give","type":"custom_flag","key":"令牌","op":"set","value":1},
        {"id":"path","type":"choice","dialog":"选择","options":[
            {"text":"留","goto":"stay","conditions":[{"type":"custom_flag_check","key":"令牌","op":">=","value":1}]},
            {"text":"走","goto":"go"}
        ]},
        {"id":"stay","type":"end"},{"id":"go","type":"end"}
    ]}));
    p.stories.insert("other".into(),json!({"id":"other","start":"exit","nodes":[{"id":"exit","type":"end","next_script":"other"}]}));
    p.scenario = Some(
        json!({"events":[{"id":"meet","script":"gate","outcomes":{"ok":{"tasks":{"errand":"done"}}}}]}),
    );
    let report = impact(
        &p,
        &VariableIndex::scan(&p),
        "gate",
        &BTreeSet::from(["give".into()]),
    );
    assert!(report.users[&Symbol::new(Domain::Custom, "令牌")]
        .iter()
        .any(|s| s.node == "path"));
    assert_eq!(report.decisions, vec![("gate".into(), "path".into())]);
    assert_eq!(report.outputs.len(), 2);
    assert_eq!(
        report.tests,
        vec![
            ("main".into(), "入口".into()),
            ("main".into(), "直达".into())
        ]
    );
    assert!(report.tasks.contains("errand") && report.events.contains("meet"));
}

#[test]
fn parked_links_follow_only_their_original_options_after_reordering() {
    let original = chapter();
    let held = park(&original, 1, 2, "选段").unwrap();
    let mut shuffled = held.clone();
    shuffled["nodes"][0]["options"]
        .as_array_mut()
        .unwrap()
        .swap(0, 1);
    // Include the same JSON round trip used by project saves.
    let shuffled = serde_json::from_slice(&crate::stable_json(&shuffled).unwrap()).unwrap();
    let restored = unpark(&shuffled, 0).unwrap().0;
    validate_story(&restored).unwrap();
    let mut expected = original.clone();
    expected["nodes"][0]["options"]
        .as_array_mut()
        .unwrap()
        .swap(0, 1);
    assert_eq!(restored, expected);

    let mut duplicate = held.clone();
    duplicate["nodes"][0]["options"][1]["text"] = json!("进去");
    let message = unpark(&duplicate, 0).unwrap_err().to_string();
    assert!(
        message.contains("start") && message.contains("唯一匹配"),
        "{message}"
    );
    let mut edited = held.clone();
    edited["nodes"][0]["options"][0]["text"] = json!("改过的入口");
    assert!(unpark(&edited, 0).is_err());
    let mut legacy = held;
    legacy["_editor"]["parked"][0]
        .as_object_mut()
        .unwrap()
        .remove("edge_keys");
    assert_eq!(unpark(&legacy, 0).unwrap().0, original);
}

#[test]
fn parked_links_identify_thresholds_dice_bands_and_each_legacy_outcome() {
    for (group, source) in [
        (
            "cases",
            json!({"id":"start","type":"branch","flag":"x","cases":[
                {"value":1,"goto":"a"},{"value":2,"goto":"end"}
            ]}),
        ),
        (
            "bands",
            json!({"id":"start","type":"dice","bands":[
                {"text":"失手","upper":24,"goto":"end"},{"text":"成功","upper":100,"goto":"a"}
            ]}),
        ),
        (
            "options",
            json!({"id":"start","type":"dice","options":[
                {"text":"甲","goto_成功":"a","goto_失败":"end","goto_大成功":"b"},
                {"text":"乙","goto_成功":"end","goto_失败":"a","goto_大成功":"end"}
            ]}),
        ),
    ] {
        let mut s = chapter();
        s["nodes"][0] = source;
        let mut held = park(&s, 1, 2, "").unwrap();
        for doc in [&mut s, &mut held] {
            doc["nodes"][0][group].as_array_mut().unwrap().swap(0, 1);
        }
        assert_eq!(unpark(&held, 0).unwrap().0, s, "{group}");
    }
}

#[test]
fn restored_direct_jump_still_passes_the_gate_added_while_disabled() {
    let s = json!({"id":"main","story_schema":2,"title":"入口","start":"A","nodes":[
        {"id":"A","type":"say","mode":"narrative","text":"开场","goto":"B"},
        {"id":"B","type":"say","mode":"narrative","text":"受条件保护","goto":"C"},
        {"id":"C","type":"end"}
    ]});
    let paused = suspend(&s, 0, 0, "").unwrap();
    let gate = json!({"type":"custom_flag_check","key":"钥匙","op":">=","value":1});
    let gated = wrap(&paused, 1, 1, gate, vec![], "").unwrap();
    assert_eq!(gated["nodes"][0]["goto"], "condition1");
    let restored = restore(&gated, 0).unwrap();
    validate_story(&restored).unwrap();
    assert_eq!(restored["nodes"][0]["goto"], "condition1");
    let visits=run_story_tests(&BTreeMap::from([("main".into(),restored)]),&json!([
        {"name":"无钥匙","story":"main","initial":{"custom_flags":{"钥匙":0}},"assert":{"reaches_ending":true}},
        {"name":"有钥匙","story":"main","initial":{"custom_flags":{"钥匙":1}},"assert":{"reaches_ending":true}}
    ])).unwrap();
    assert_eq!(
        visits[0]["visited"],
        json!([["main", "A"], ["main", "condition1"], ["main", "C"]])
    );
    assert_eq!(
        visits[1]["visited"],
        json!([
            ["main", "A"],
            ["main", "condition1"],
            ["main", "B"],
            ["main", "C"]
        ])
    );
}

#[test]
fn wrapped_entries_check_every_original_in_a_disabled_batch() {
    let mut s = chapter();
    s["nodes"][0]["options"][1]["goto"] = json!("b");
    s["nodes"][1]["goto"] = json!("b");
    let gate = json!({"type":"custom_flag_check","key":"钥匙","op":">=","value":1});
    // Only the dormant choice reaches the interior. The active bypass is
    // elsewhere, so checking the visible edges alone misses this entrance.
    let paused = suspend(&s, 0, 0, "end").unwrap();
    let error = wrap(&paused, 1, 2, gate.clone(), vec![], "")
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("start") && error.contains("内部 b"),
        "{error}"
    );

    let paused = suspend(&s, 0, 1, "end").unwrap();
    let gated = wrap(&paused, 2, 2, gate.clone(), vec![], "").unwrap();
    assert_eq!(gated["nodes"][0]["goto"], "end");
    assert_eq!(gated["nodes"][1]["goto"], "end");
    let restored = restore(&gated, 1).unwrap();
    validate_story(&restored).unwrap();
    assert_eq!(restored, wrap(&s, 2, 2, gate, vec![], "").unwrap());
    assert_eq!(restored["nodes"][0]["options"][0]["goto"], "a");
    assert_eq!(restored["nodes"][0]["options"][1]["goto"], "condition1");
    assert_eq!(restored["nodes"][1]["goto"], "condition1");
}
