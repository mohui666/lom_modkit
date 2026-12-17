use super::*;

#[test]
fn restored_rotations_and_parallel_mood_compile_without_replaying_timing() {
    for (mode, setup) in [
        ("bare", json!({})),
        ("initial", json!({"initial_x":12})),
        ("absolute", json!({})),
        ("relative", json!({})),
        ("scale", json!({"scale":110})),
    ] {
        for angle in [0, 1, 45, 90, 180, 270, 355, 360] {
            let mut actor = json!({"type":"show","id":"show","character":"player","position":"M","portrait":"normal"});
            actor
                .as_object_mut()
                .unwrap()
                .extend(setup.as_object().unwrap().clone());
            let movement = if matches!(mode, "absolute" | "relative") {
                json!({"id":"move","type":"offset","character":"player","absolute":mode=="absolute","x":12,"y":24,"duration":0.25})
            } else {
                json!({"id":"move","type":"wait","seconds":0.1})
            };
            let story = json!({"id":"main","story_schema":2,"start":"show","nodes":[actor,movement,
                {"id":"turn","type":"rotate","character":"player","angle":angle,"duration":0.5},
                {"id":"bubble","type":"parallel","actions":[
                    {"type":"mood","character":"player","icon":"laugh1","enabled":true,"wait_after":3,"start_delay":0.3},
                    {"type":"wait","seconds":0.1}
                ]},
                {"id":"next","type":"say","mode":"narrative","text":"继续"},
                {"id":"end","type":"end"}]});
            lom_core::codegen::compile_story(&story, None, None, None).unwrap();
            let mut p = Project::new();
            p.stories.insert("main".into(), story.clone());
            let prepared = crate::tools_panel::prepare_preview(&p, "main", "next").unwrap();
            let ready = &prepared.stories["main"];
            lom_core::codegen::compile_story(ready, None, None, None).unwrap();
            let after = simulate(ready, "next");
            let before = simulate(&story, "next");
            let original = &before["actors"]["player"];
            let restored = &after["actors"]["player"];
            for key in ["rotation", "offset_x", "offset_y", "layout_scale"] {
                assert_eq!(
                    original[key].as_f64(),
                    restored[key].as_f64(),
                    "{mode} {angle} {key}"
                );
            }
            for key in ["position", "portrait", "facing", "dimmed", "holder_slot"] {
                assert_eq!(original[key], restored[key], "{mode} {angle} {key}");
            }
            let mood = &after["mood_overrides"]["player"];
            assert_eq!(mood["icon"], "laugh1");
            assert!(mood.get("wait_after").is_none() && mood.get("start_delay").is_none());
        }
    }
}

#[test]
fn restore_day_and_focus() {
    let story = json!({"id":"main","story_schema":2,"start":"time","nodes":[
        {"id":"time","type":"dayenv","day_type":2},
        {"id":"a","type":"show","character":"player","position":"M","portrait":"normal"},
        {"id":"b","type":"show","character":"brother3","position":"R1","portrait":"normal"},
        {"id":"focus","type":"focus","character":"player"},
        {"id":"next","type":"wait","seconds":2},
        {"id":"end","type":"end"}
    ]});
    let mut p = Project::new();
    p.stories.insert("main".into(), story.clone());
    let q = crate::tools_panel::prepare_preview(&p, "main", "next").unwrap();
    let ready = &q.stories["main"];
    lom_core::codegen::compile_story(ready, None, None, None).unwrap();
    let after = simulate(ready, "next");
    assert_eq!(after["day_type"], 2);
    assert_eq!(after["focus_order"], json!(["player"]));
}

#[test]
#[ignore = "manual full sample F5 compilation matrix"]
fn every_showcase_entry_compiles() {
    let project =
        Project::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/showcase3"))
            .unwrap();
    let mut failures = Vec::new();
    let mut checked = 0;
    for (chapter, story) in &project.stories {
        for node in story["nodes"].as_array().unwrap() {
            let id = node["id"].as_str().unwrap();
            let prepared = crate::tools_panel::prepare_preview(&project, chapter, id).unwrap();
            let target = &prepared.stories[chapter];
            if let Err(err) = lom_core::codegen::compile_story_with_assets(
                target,
                Some(&prepared.manifest),
                None,
                &prepared.assets,
            ) {
                failures.push(format!("{chapter}/{id}: {err:#}"));
            }
            checked += 1;
        }
    }
    println!("F5 checks={checked} failed={}", failures.len());
    assert!(
        !project.stories.is_empty() && checked > 0 && failures.is_empty(),
        "{failures:#?}"
    );
}
