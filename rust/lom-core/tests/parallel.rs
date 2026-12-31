use lom_core::{codegen, parallel, project::Project, release, validate};
use serde_json::{json, Value};

fn story(actions: Value) -> Value {
    json!({"id":"main","story_schema":2,"start":"together","nodes":[
        {"id":"together","type":"parallel","actions":actions}, {"id":"done","type":"end"}
    ]})
}

#[test]
fn repeated_one_shot_sounds_accept_independent_start_times_but_not_invalid_delays() {
    let actions = json!([
        {"type":"sound","name":"same-sound","start_delay":0},
        {"type":"sound","name":"same-sound","start_delay":0.25},
        {"type":"sound","name":"same-sound","start_delay":0.5}
    ]);
    parallel::validate_group(&json!({"actions":actions})).unwrap();
    assert_eq!(parallel::start_delay(&json!({"type":"sound"})), 0.0);
    assert_eq!(parallel::start_delay(&actions[2]), 0.5);
    for value in [json!(-0.01), json!("0.5"), json!(true)] {
        let mut invalid = actions.clone();
        invalid[1]["start_delay"] = value;
        let error = parallel::validate_group(&json!({"actions":invalid})).unwrap_err();
        assert!(error.to_string().contains("第 2 个同时动作的 start_delay"));
    }
    // Independent sound starts do not turn environment/music into multivoice channels.
    assert!(parallel::validate_group(&json!({"actions":[
        {"type":"sound","kind":"env","name":"rain","start_delay":0},
        {"type":"sound","kind":"env","name":"rain","start_delay":0.5}
    ]}))
    .is_err());
}

#[test]
fn bubbles_join_visible_actor_actions_without_erasing_them_or_weakening_conflicts() {
    let bubble =
        json!({"type":"mood","character":"player","enabled":true,"icon":"shock","wait_after":0.5});
    for action in [
        json!({"type":"shock","character":"player","duration":0.5}),
        json!({"type":"move","character":"player","from":"L1","to":"R1","duration":0.5}),
        json!({"type":"portrait","character":"player","portrait":"normal","fade_out":0,"fade_in":0.2}),
        json!({"type":"face","character":"player","facing":"left"}),
        json!({"type":"offset","character":"player","x":10,"y":0,"duration":0.5}),
        json!({"type":"rotate","character":"player","angle":10,"duration":0.5}),
        json!({"type":"dim","character":"player","dimmed":false}),
    ] {
        let mut source = story(json!([action, bubble]));
        source["nodes"].as_array_mut().unwrap().insert(0, json!({"id":"enter","type":"show","character":"player","position":"L1","portrait":"normal","fadeDuration":0}));
        source["start"] = json!("enter");
        source["nodes"].as_array_mut().unwrap().insert(
            2,
            json!({"id":"line","type":"say","character":"player","text":"气泡与动作同时存在"}),
        );
        validate::validate_story(&source).unwrap();
        let lua = codegen::compile_story(&source, None, None, None).unwrap();
        assert!(lua.contains("mod_character_mood(\"player\", \"shock\")"));
        assert!(!lua.contains("mod_hide_mood()"), "{lua}");
        assert!(release::find_stage_issues(&source).is_empty());
    }
    for other in [
        bubble.clone(),
        json!({"type":"show","character":"player","position":"L1"}),
        json!({"type":"hide","character":"player"}),
        json!({"type":"mood","enabled":false}),
    ] {
        assert!(parallel::validate_group(&json!({"actions":[bubble,other]})).is_err());
    }
}

#[test]
fn rejects_flow_control_invalid_child_fields_and_competing_outputs() {
    let valid = json!([{"type":"hide","character":"player","fadeDuration":0.5},{"type":"hide","character":"brother1","fadeDuration":0.8}]);
    validate::validate_story(&story(valid.clone())).unwrap();
    for actions in [
        json!([]),
        json!([{"type":"wait","seconds":1}]),
        json!([{"type":"say","text":"no"},{"type":"wait","seconds":1}]),
        json!([{"type":"parallel","actions":[]},{"type":"wait","seconds":1}]),
        json!([{"type":"raw","code":"error('no')"},{"type":"wait","seconds":1}]),
        json!([{"type":"wait","seconds":1,"goto":"done"},{"type":"wait","seconds":1}]),
        json!([{"type":"wait","seconds":1,"id":"nested"},{"type":"wait","seconds":1}]),
        json!([{"type":"wait","seconds":-1},{"type":"wait","seconds":1}]),
        json!([{"type":"move","character":"player","from":"L","to":"R","duration":1},{"type":"hide","character":"player","fadeDuration":1}]),
        json!([{"type":"scene","view":"center"},{"type":"transition","phase":"out"}]),
        json!([{"type":"overlay","action":"hide","slot":"same"},{"type":"overlay","action":"hide","slot":"same"}]),
        json!([{"type":"show","character":"brother1","position":"M","appearance":"original"},{"type":"wait","seconds":1}]),
        json!([{"type":"show","character":"player","position":"M","appearance":"unknown"},{"type":"wait","seconds":1}]),
        json!([{"type":"hide","character":"player","appearance":"beautified"},{"type":"wait","seconds":1}]),
        Value::Array(vec![
            json!({"type":"wait","seconds":0});
            parallel::MAX_ACTIONS + 1
        ]),
    ] {
        assert!(
            validate::validate_story(&story(actions.clone())).is_err(),
            "unexpectedly accepted {actions}"
        );
    }
    let conflict =
        parallel::validate_group(&json!({"actions": [valid[0].clone(), valid[0].clone()]}))
            .unwrap_err();
    assert!(conflict.to_string().contains("第 1 和第 2"));
}

#[test]
fn player_appearance_is_selected_before_parallel_preloads_in_either_action_order() {
    for appearance in ["game", "original", "beautified"] {
        for reversed in [false, true] {
            let mut actions = vec![
                json!({"type":"show","character":"player","position":"L1","portrait":"normal","appearance":appearance}),
                json!({"type":"show","character":"brother1","position":"R1","portrait":"normal"}),
            ];
            if reversed {
                actions.reverse();
            }
            let source = story(Value::Array(actions));
            validate::validate_story(&source).unwrap();
            let lua = codegen::compile_story(&source, None, None, None).unwrap();
            let select = format!("mod_player_appearance(\"{appearance}\")");
            assert_eq!(lua.matches(&select).count(), 1, "{lua}");
            let selected = lua.find(&select).unwrap();
            let load = lua.find("runwait(characters.LoadCharacterAsset(").unwrap();
            let portrait = lua.find("characters.LoadCharacterPortrait(").unwrap();
            let start = lua.find("\t__lom_parallel({").unwrap();
            assert!(
                selected < load && load < portrait && portrait < start,
                "{lua}"
            );
            assert!(!lua[start..].contains("mod_player_appearance"));
            assert!(!lua[start..].contains("LoadCharacterAsset"));
            let mut conflict = source;
            conflict["nodes"][0]["actions"][1] = conflict["nodes"][0]["actions"][0].clone();
            assert!(validate::validate_story(&conflict).is_err());
        }
    }
}

#[test]
fn preloads_all_official_characters_before_starting_joined_branches() {
    let source = story(json!([
        {"type":"move","character":"player","from":"L","to":"M","duration":1.5},
        {"type":"hide","character":"brother1","fadeDuration":0.5}
    ]));
    let lua = codegen::compile_story(&source, None, None, None).unwrap();
    let call = lua.find("\t__lom_parallel({").unwrap();
    assert!(
        lua.find("runwait(characters.LoadCharacterAsset(\"player\"))")
            .unwrap()
            < call
    );
    assert!(
        lua.find("runwait(characters.LoadCharacterAsset(\"brother1\"))")
            .unwrap()
            < call
    );
    let body = &lua[call..];
    assert!(!body.contains("LoadCharacterAsset"));
    assert!(body.contains("wait(1.5)"));
    assert!(body.contains("wait(0.5)"));
    assert!(body.find("\t})").unwrap() < body.find("return node_done()").unwrap());
}

#[test]
fn stage_flow_and_reports_track_actions_but_navigate_to_group() {
    let mut s = story(json!([
        {"type":"show","character":"player","position":"L"},
        {"type":"show","character":"brother1","position":"R"}
    ]));
    s["nodes"].as_array_mut().unwrap().insert(
        1,
        json!({"id":"bye","type":"parallel","actions":[
            {"type":"hide","character":"player","fadeDuration":0.5},
            {"type":"hide","character":"brother1","fadeDuration":0.5}
        ]}),
    );
    assert!(release::find_stage_issues(&s).is_empty());
    s["nodes"][0]["actions"][0] = json!({"type":"wait","seconds":0.5});
    assert_eq!(
        release::find_stage_issues(&s),
        vec![("bye".into(), "player".into())]
    );
    let mut p = Project::new();
    p.stories.insert(
        "main".into(),
        story(json!([
            {"type":"show","character":"user:missing.hero","position":"L"},
            {"type":"background","action":"show","image":"user:missing.room","fade":0.5}
        ])),
    );
    let issues = release::run_preflight(&p, release::Profile::Editing, "1.2.0");
    for (code, resource) in [
        ("impossible_content_reference", "user:missing.hero"),
        ("missing_image", "user:missing.room"),
    ] {
        let mut matching = issues
            .iter()
            .filter(|i| i.code == code && i.message.contains(resource));
        let issue = matching
            .next()
            .unwrap_or_else(|| panic!("missing {code} for {resource}: {issues:?}"));
        assert_eq!(issue.severity, "error");
        assert_eq!(issue.story_id, "main");
        assert_eq!(issue.node_id, "together");
        assert!(matching.next().is_none(), "duplicate {code} for {resource}");
    }
}

#[test]
fn content_references_inside_parallel_are_used_and_package_roundtrips() {
    let mut p = Project::new();
    p.stories.insert(
        "main".into(),
        story(json!([
            {"type":"show","character":"player","position":"L"},
            {"type":"show","character":"brother1","position":"R"}
        ])),
    );
    let root = tempfile::tempdir().unwrap();
    let output = root.path().join("parallel.lommod");
    p.export(&output).unwrap();
    let restored = Project::open(&output).unwrap();
    assert_eq!(restored.stories, p.stories);
    let stories = std::collections::BTreeMap::from([(
        "main".into(),
        story(json!([
            {"type":"background","action":"show","image":"user:demo.room","fade":1},
            {"type":"sound","name":"user:demo.chime"}
        ])),
    )]);
    let assets = vec![
        "assets/user/image/demo.room/content.json".into(),
        "assets/user/audio/demo.chime/sound.wav".into(),
    ];
    assert!(release::unused_asset_paths(&stories, &assets).is_empty());
}

#[test]
fn user_images_characters_and_audio_used_only_inside_group_are_packaged() {
    let sample =
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples/showcase3");
    let mut project = Project::open(&sample).unwrap();
    project.manifest["entry"] = json!("main");
    project.stories.clear();
    project.stories.insert("main".into(), story(json!([
        {"type":"show","character":"user:showcase.lin_deng","position":"R1","portrait":"normal"},
        {"type":"background","action":"show","image":"user:showcase.courier_station","fade":0.2},
        {"type":"sound","kind":"sound","name":"user:showcase.lantern_chime"}
    ])));
    // The sample's trigger points into a chapter absent from this focused fixture.
    project.manifest["campaign"]["triggers"] = json!([]);
    project
        .manifest
        .as_object_mut()
        .unwrap()
        .remove("node_free_triggers");
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("nested-content.lommod");
    project.export(&output).unwrap();
    let entries = lom_core::package::read_package(&output).unwrap();
    for prefix in [
        "assets/user/character/showcase.lin_deng/",
        "assets/user/image/showcase.courier_station/",
        "assets/user/audio/showcase.lantern_chime/",
    ] {
        assert!(
            entries
                .keys()
                .any(|path| path.starts_with(prefix) && path.ends_with("content.json")),
            "missing {prefix}"
        );
        assert!(
            entries
                .keys()
                .any(|path| path.starts_with(prefix) && !path.ends_with("content.json")),
            "missing content bytes for {prefix}"
        );
    }
    let stats = release::calculate_project_statistics(&project.stories, None);
    assert_eq!(stats["nodes"], 2);
    assert_eq!(stats["node_types"]["parallel"], 1);
    assert_eq!(stats["parallel_actions"], 3);
    assert_eq!(stats["characters"], 1);
}

#[test]
fn official_shocks_are_independent_per_character_and_same_actor_remains_exclusive() {
    let mut actions = json!([
        {"type":"shock","character":"player","duration":0.8},
        {"type":"shock","character":"brother1","duration":1.2,"start_delay":0.15}
    ]);
    let lua = codegen::compile_story(&story(actions.clone()), None, None, None).unwrap();
    assert!(lua.contains("mod_char_shock(\"player\", 0.8)"));
    assert!(
        lua.contains("wait(0.15)\n\t\t\tmod_char_shock(\"brother1\", 1.2)"),
        "{lua}"
    );
    assert!(!lua.contains("ShockPosition"));
    actions[1]["character"] = json!("player");
    assert!(validate::validate_story(&story(actions)).is_err());
}

#[test]
fn one_shot_delay_is_emitted_inside_each_branch_and_invalid_top_level_delay_is_diagnosed() {
    let actions = json!([
        {"type":"sound","name":"Cymbal_001","start_delay":0},
        {"type":"sound","name":"Cymbal_001","start_delay":0.15},
        {"type":"sound","name":"Cymbal_001","start_delay":0.3}
    ]);
    let lua = codegen::compile_story(&story(actions), None, None, None).unwrap();
    assert_eq!(
        lua.matches("luamanager.PlaySound(\"Cymbal_001\")").count(),
        3
    );
    assert!(lua.contains("wait(0.15)\n\t\t\tluamanager.PlaySound"));
    assert!(lua.contains("wait(0.3)\n\t\t\tluamanager.PlaySound"));
    let mut invalid = story(json!([{"type":"wait","seconds":1},{"type":"wait","seconds":0}]));
    invalid["nodes"][1]["start_delay"] = json!(0.2);
    assert!(validate::validate_story(&invalid).is_err());
}
