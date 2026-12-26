use super::*;

fn change(p: &mut Project, from: &str, to: &str) {
    let edits = rename_symbol(p, &Symbol::new(Flag, from), to).unwrap();
    edits.check(p, crate::validate::editor_data()).unwrap();
    edits.apply(p);
}

#[test]
fn showcase_trigger_rename_survives_reexport_and_later_deletion() {
    let fixture: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../samples/showcase3/story/finale.json"
    )))
    .unwrap();
    let mut trigger = fixture["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["type"] == "free_trigger")
        .unwrap()
        .clone();
    let old = "SHOWCASE3_FREE_TRIGGER";
    assert_eq!(trigger["when_flag_set"], old);
    trigger["script"] = json!("main");
    let mut p = Project::new();
    let chapter = p.stories.get_mut("main").unwrap();
    chapter["nodes"] = json!([
        {"type":"flag","id":"say1","flag":old}, {"type":"end","id":"end1"}, trigger
    ]);
    p.manifest["campaign"]["triggers"] = json!([
        {"type":"position","position":"Center","script":"main","when_flag_clear":old}
    ]);
    let dir = tempfile::tempdir().unwrap();
    let original = p.export(&dir.path().join("original.lommod")).unwrap();
    let mut p = Project::open_read_only(&original).unwrap();
    let index = VariableIndex::scan(&p);
    let key = Symbol::new(Flag, old);
    assert!(index.shares_story_key(&key));
    assert_eq!(index.all[&key].len(), 4);
    assert!(index.all[&Symbol::new(Affinity, "brother4")]
        .iter()
        .any(|site| site.path.ends_with("/when_affinity")));
    p.stories.get_mut("main").unwrap()["nodes"][2]["when_flag_set"] = json!(format!("  {old}  "));
    change(&mut p, old, "renamed");
    assert_eq!(p.stories["main"]["nodes"][2]["note"], trigger["note"]);
    assert_eq!(p.stories["main"]["nodes"][2]["when_flag_set"], "renamed");
    assert_eq!(
        p.manifest["campaign"]["triggers"][0]["when_flag_clear"],
        "renamed"
    );
    assert_eq!(
        p.manifest["campaign"]["triggers"][1],
        p.manifest["node_free_triggers"][0]
    );
    let updated = p.export(&dir.path().join("renamed.lommod")).unwrap();
    let mut p = Project::open_read_only(&updated).unwrap();
    assert_eq!(
        p.manifest["campaign"]["triggers"].as_array().unwrap().len(),
        2
    );
    assert_eq!(
        p.manifest["node_free_triggers"][0]["when_flag_set"],
        "renamed"
    );
    p.stories.get_mut("main").unwrap()["nodes"]
        .as_array_mut()
        .unwrap()
        .pop();
    let removed = p.export(&dir.path().join("removed.lommod")).unwrap();
    let p = Project::open_read_only(&removed).unwrap();
    assert_eq!(
        p.manifest["campaign"]["triggers"].as_array().unwrap().len(),
        1
    );
    assert_eq!(
        p.manifest["campaign"]["triggers"][0]["when_flag_clear"],
        "renamed"
    );
    assert!(p.manifest.get("node_free_triggers").is_none());
    assert_eq!(
        Project::open_read_only(&original).unwrap().stories["main"]["nodes"][0]["flag"],
        old
    );
}

#[test]
fn combined_story_keys_follow_nested_events_without_renaming_other_state() {
    let mut p = Project::new_scenario("addon");
    let chapter = p.stories.get_mut("main").unwrap();
    chapter["nodes"] = json!([
        {"id":"say1","type":"flag","flag":"token"},
        {"id":"number","type":"custom_flag","op":"add","key":"token","value":1},
        {"id":"end1","type":"end"}
    ]);
    chapter["_editor"]["variable_notes"] =
        json!({"flag":{"token":"local"},"story":{"token":"player"}});
    let event = &mut p.scenario.as_mut().unwrap()["events"][0];
    event["when"] = json!({"any":[
        {"not":{"source":"flag","key":"token","op":"eq","value":1}},
        {"source":"game_flag","key":"token","op":"eq","value":1},
        {"source":"flag","key":"taken","op":"eq","value":0}
    ]});
    event["outcomes"]["completed"]["actions"] = json!([{"type":"flag","key":"token"}]);
    let index = VariableIndex::scan(&p);
    let key = Symbol::new(Flag, "token");
    assert_eq!(index.all[&key].len(), 3);
    assert!(index.all.contains_key(&Symbol::new(EventFlag, "taken")));
    let effects = impact(&p, &index, "main", &BTreeSet::from(["say1".into()]));
    assert!(effects.users[&key]
        .iter()
        .any(|s| s.doc == Document::Scenario));
    assert!(rename_symbol(&p, &key, "taken").is_err());
    assert!(rename_symbol(&p, &key, "非事件编号").is_err());
    change(&mut p, "token", "new_token");
    let event = &p.scenario.as_ref().unwrap()["events"][0];
    assert_eq!(event["when"]["any"][0]["not"]["key"], "new_token");
    assert_eq!(event["when"]["any"][1]["key"], "token");
    assert_eq!(
        event["outcomes"]["completed"]["actions"][0]["key"],
        "new_token"
    );
    assert_eq!(p.stories["main"]["nodes"][1]["key"], "token");
    let notes = &p.stories["main"]["_editor"]["variable_notes"];
    assert_eq!(notes["flag"]["new_token"], "local");
    assert_eq!(notes["story"]["new_token"], "player");
}

#[test]
fn rewards_shops_and_trigger_collisions_use_their_actual_sources() {
    let mut p = Project::new();
    p.stories.get_mut("main").unwrap()["nodes"] = json!([
        {"id":"say1","type":"reward","entries":[{"kind":"flag","key":"token"}]},
        {"id":"shop","type":"custom_shop","discount":0,"items":[
            {"category":"misc","item":"2001","count":1,"condition":{"source":"mod","key":"token"}},
            {"category":"book","item":"1010","count":1,"condition":{"source":"condition","key":"token"}}
        ]},
        {"id":"end1","type":"end"},
        {"id":"gate","type":"free_trigger","position":"Center","script":"main","when_flag_set":"taken","when_flag_clear":"token"}
    ]);
    assert!(rename_symbol(&p, &Symbol::new(Flag, "token"), "taken").is_err());
    change(&mut p, "token", "moved");
    let rows = &p.stories["main"]["nodes"];
    assert_eq!(rows[0]["entries"][0]["key"], "moved");
    assert_eq!(rows[1]["items"][0]["condition"]["key"], "moved");
    assert_eq!(rows[1]["items"][1]["condition"]["key"], "token");
    assert_eq!(rows[3]["when_flag_clear"], "moved");
    assert_eq!(rows[3]["when_flag_set"], "taken");
}

#[test]
fn local_test_values_and_checks_alone_do_not_take_over_player_records() {
    let mut p = Project::new();
    let chapter = p.stories.get_mut("main").unwrap();
    chapter["_editor"]["tests"] = json!([{"initial":{"flags":{"token":true}}}]);
    chapter["nodes"] = json!([
        {"id":"say1","type":"flag_check","source":"mod","flag":"token","success":"end1","failure":"end1"},
        {"id":"end1","type":"end"},
        {"id":"gate","type":"free_trigger","position":"Center","script":"main","when_flag_set":"token"}
    ]);
    let index = VariableIndex::scan(&p);
    assert!(!index.shares_story_key(&Symbol::new(Flag, "token")));
    assert!(index.all.contains_key(&Symbol::new(EventFlag, "token")));
    let edits = rename_symbol(&p, &Symbol::new(Flag, "token"), "renamed").unwrap();
    let chapter = &edits.stories["main"];
    assert_eq!(chapter["nodes"][0]["flag"], "renamed");
    assert_eq!(
        chapter["_editor"]["tests"][0]["initial"]["flags"]["renamed"],
        true
    );
    assert_eq!(chapter["nodes"][2]["when_flag_set"], "token");
}
