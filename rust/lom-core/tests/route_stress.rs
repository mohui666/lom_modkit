use lom_core::analysis::run_story_tests;
use serde_json::{json, Value};
use std::{collections::BTreeMap, time::Instant};

#[test]
fn return_skips_unreachable_assertions() {
    let story = json!({"id":"main","story_schema":2,"start":"ret","nodes":[
        {"id":"ret","type":"native_action","operations":[
            {"kind":"return","value":{"kind":"literal","value":null}}]},
        {"id":"never","type":"custom_flag","key":"测试","op":"set","value":9},
        {"id":"end","type":"end"}
    ]});
    lom_core::codegen::compile_story(&story, None, None, None).unwrap();
    let cases = json!([
        {"name":"unreachable","story":"main","assert":{"reaches_node":"never"}},
        {"name":"returned","story":"main","assert":{"custom_flags":{"测试":0},"reaches_ending":true}}
    ]);
    let result = run_story_tests(&BTreeMap::from([("main".into(), story)]), &cases).unwrap();
    assert_eq!(result[0]["status"], "fail");
    assert_eq!(result[1]["status"], "pass");
    assert_eq!(result[1]["visited"], json!([["main", "ret"]]));
}

#[test]
fn resume_enters_the_selected_original_node_and_allows_implicit_return() {
    let mut story = lom_core::native_flow::import(
        "setsaydialog(saydialogs.narrative)\nsay(\"one\")\nsay(\"two\")\n",
        "main",
        "test",
        "DEMO",
        &BTreeMap::new(),
    )
    .unwrap();
    let tail = story["nodes"].as_array().unwrap().last().unwrap()["id"].clone();
    let cases = json!([{"name":"resume","story":"main","assert":{"reaches_node":tail,"reaches_ending":true}}]);
    for resume in [false, true] {
        if resume {
            story["nodes"].as_array_mut().unwrap().insert(
                0,
                json!({"type":"end","id":"resume",
                "resume_original":true,"resume_node":tail}),
            );
            story["start"] = json!("resume");
        }
        lom_core::codegen::compile_story(&story, None, None, None).unwrap();
        let result =
            run_story_tests(&BTreeMap::from([("main".into(), story.clone())]), &cases).unwrap();
        assert_eq!(result[0]["status"], "pass", "{result}");
        if resume {
            assert_eq!(
                result[0]["visited"],
                json!([["main", "resume"], ["main", tail]])
            );
        }
    }
}

fn fixture(size: usize, steps: usize, count: usize) -> (BTreeMap<String, Value>, Value) {
    let mut nodes = (0..size)
        .map(|i| json!({"id": format!("n{i}"), "type":"wait", "seconds":0.2}))
        .collect::<Vec<_>>();
    nodes[size - 1] = json!({"id":"finish","type":"end"});
    nodes[0]["goto"] = json!(format!("n{}", size - steps + 1));
    let cases = (0..count)
        .map(|i| {
            json!({"name":format!("test{i}"), "story":"main",
        "assert":{"reaches_node":"finish","reaches_ending":true}})
        })
        .collect::<Vec<_>>();
    (
        BTreeMap::from([("main".into(), json!({"start":"n0","nodes":nodes}))]),
        Value::Array(cases),
    )
}

#[test]
#[ignore = "manual release performance comparison"]
fn profile_offline_routes() {
    for (size, steps, count) in [
        (100, 100, 32),
        (1000, 1000, 16),
        (10000, 900, 4),
        (20000, 4, 1),
    ] {
        let (stories, cases) = fixture(size, steps, count);
        let mut timings = Vec::new();
        for _ in 0..7 {
            let start = Instant::now();
            let result = run_story_tests(&stories, &cases).unwrap();
            timings.push(start.elapsed().as_secs_f64() * 1000.0);
            for case in result.as_array().unwrap() {
                assert_eq!(case["status"], "pass");
                let visited = case["visited"].as_array().unwrap();
                assert_eq!(visited.len(), steps);
                for (i, entry) in visited.iter().enumerate() {
                    let id = if i == 0 {
                        "n0".to_owned()
                    } else if i == steps - 1 {
                        "finish".to_owned()
                    } else {
                        format!("n{}", size - steps + i)
                    };
                    assert_eq!(entry, &json!(["main", id]));
                }
            }
        }
        timings.sort_by(f64::total_cmp);
        println!(
            "nodes={size} steps={steps} cases={count} median_ms={:.3} runs={timings:?}",
            timings[3]
        );
    }
}
