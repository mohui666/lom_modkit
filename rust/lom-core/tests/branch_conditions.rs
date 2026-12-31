use lom_core::{analysis, codegen, validate};
use serde_json::json;
use std::collections::BTreeMap;

#[test]
fn mixed_conditions_short_circuit_and_use_both_branch_targets() {
    let mut story = json!({"id":"main","start":"gate","nodes":[
        {"id":"gate","type":"branch","source":"multiple","match":"any","conditions":[
            {"source":"mod","flag":"blocked","invert":true},
            {"source":"stat","stat":"morale","op":">=","value":30}
        ],"success":"yes","failure":"no"},
        {"id":"yes","type":"end"},
        {"id":"no","type":"end"}
    ]});
    let lua = codegen::compile_story(&story, None, None, None).unwrap();
    assert!(lua.contains(
        r#"if (not (modflags["blocked"])) or (luamanager.GetStatData("morale", 1) >= 30) then"#
    ));
    assert_eq!(analysis::successors(&story, 0), ["no", "yes"]);
    let cases = json!([
        {"name":"first true skips stat","story":"main","assert":{"reaches_node":"yes"}},
        {"name":"both false","story":"main","initial":{"flags":{"blocked":true},"variables":{"morale":20}},
         "assert":{"reaches_node":"no"}}
    ]);
    let result =
        analysis::run_story_tests(&BTreeMap::from([("main".into(), story.clone())]), &cases)
            .unwrap();
    let rows = result.as_array().unwrap();
    assert_eq!(rows.len(), 2, "{result}");
    for (row, target) in rows.iter().zip(["yes", "no"]) {
        assert_eq!(row["status"], "pass", "{row}");
        assert_eq!(row["visited"], json!([["main", "gate"], ["main", target]]));
    }
    story["nodes"][0]["match"] = json!("all");
    let lua = codegen::compile_story(&story, None, None, None).unwrap();
    assert!(lua.contains(
        r#"(not (modflags["blocked"])) and (luamanager.GetStatData("morale", 1) >= 30)"#
    ));
    story["nodes"][0]["conditions"][1]["op"] = json!("invalid");
    assert!(format!("{:#}", validate::validate_story(&story).unwrap_err()).contains("第 2 条条件"));
}
