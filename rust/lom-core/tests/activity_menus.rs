use lom_core::{activity_menu, package, project::Project, validate, vanilla_patch};
use serde_json::{json, Value};

const SOURCE: &str = r#"
-- local selected = choose(rows)
setmenudialog(menudialogs.Talk)
local rows = {}
rows[1] = "exit+O_DEMO_001+0+0"
rows[2] = eligible and "event+O_DEMO_002+1+2" or "~x"
local selected = choose(rows)
menudialogs.Talk.SetActive(false)
if selected == 1 then keep_original_progression() end
"#;

#[test]
fn project_roundtrip_keeps_native_menu_edits_and_custom_button_costs() {
    let [site]: [_; 1] = activity_menu::menu_sites(SOURCE).try_into().unwrap();
    assert_eq!(site.occurrence, 2);
    assert_eq!(site.rows[&2], "event+O_DEMO_002+1+2");

    let mut project = Project::new_vanilla_patch("DEMO").unwrap();
    project.manifest["id"] = json!("menu_demo");
    project.manifest["tested_host_version"] = json!("1.6.14");
    project.stories.get_mut("main").unwrap()["vanilla_patch"]["menus"] = json!([{
        "find": site.find, "occurrence": site.occurrence, "skin": site.skin,
        "title": "议事堂",
        "appearance": {"background":"room","character":"sister1","portrait":"normal"},
        "rows": {
            "1": {"original": site.rows[&1], "text": "留待下回"},
            "2": {"original": site.rows[&2], "hidden": true}
        },
        "additions": [{"text":"新行+标题", "kind":"event", "action":1, "contribution":2, "script":"custom"}]
    }]);
    let custom = json!({
        "story_schema": 2, "id": "custom", "title": "自写剧情", "start": "menu",
        "localization": {
            "default_locale": "chs",
            "translations": {"ja": {"menu.menu_title": "休憩処", "menu.options.0.text": "手合わせ"}}
        },
        "nodes": [
            {"id":"menu", "type":"choice", "dialog":"Talk", "menu_title":"歇脚",
                "menu_appearance":{"background":"user:menu.backdrop","character":"brother4","portrait":"normal"},
                "options":[
                    {"text":"切磋", "kind":"event", "action":1, "contribution":2, "goto":"end"},
                    {"text":"离开", "kind":"exit", "goto":"end"}
                ]},
            {"id":"end", "type":"end"}
        ]
    });
    project.stories.insert("custom".into(), custom);
    project.assets.insert("assets/user/image/menu.backdrop/content.json".into(), serde_json::to_vec(&json!({
        "schema":1, "type":"image", "id":"menu.backdrop", "name":"面板背景", "files":{"main":"backdrop.png"}
    })).unwrap());
    project.assets.insert("assets/user/image/menu.backdrop/backdrop.png".into(),
        include_bytes!("../../../samples/showcase3/assets/user/character/showcase.liang_profile/profile_sample.png").to_vec());
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("project");
    project.save_to(&folder).unwrap();
    let reopened = Project::open(&folder).unwrap();
    assert_eq!(project.stories, reopened.stories);
    let archive = root.path().join("menu.lommod");
    reopened.export(&archive).unwrap();
    let entries = package::read_package(&archive).unwrap();
    assert!(entries.contains_key("assets/user/image/menu.backdrop/backdrop.png"));
    let manifest: Value = serde_json::from_slice(&entries["manifest.json"]).unwrap();
    assert_eq!(manifest["min_host_version"], activity_menu::MIN_HOST);
    assert!(manifest.get("tested_host_version").is_none());
    let texts: Value = serde_json::from_slice(&entries["texts.json"]).unwrap();
    assert_eq!(
        texts["MOD_menu_demo_main_activity.original_0_row_1"],
        "新行+标题"
    );
    assert_eq!(
        texts["MOD_menu_demo_custom_activity.node_menu_title"],
        "歇脚"
    );
    let japanese: Value = serde_json::from_slice(&entries["texts/ja.json"]).unwrap();
    assert_eq!(
        japanese["MOD_menu_demo_custom_activity.node_menu_title"],
        "休憩処"
    );
    assert_eq!(
        japanese["MOD_menu_demo_custom_activity.node_menu_row_1"],
        "手合わせ"
    );
    let wrapper = String::from_utf8(entries["lua/main.lua"].clone()).unwrap();
    assert!(
        wrapper.contains("mod_activity_menu") && !wrapper.contains("keep_original_progression")
    );
    assert!(wrapper.contains("mod_activity_appearance"));
    let custom_lua = String::from_utf8(entries["lua/custom.lua"].clone()).unwrap();
    assert!(custom_lua.contains("mod_activity_appearance(menudialogs.Talk, \"user:menu.backdrop\", \"brother4\", \"normal\")"));

    let imported = Project::open(&archive).unwrap();
    assert_eq!(
        imported.stories["main"]["vanilla_patch"],
        project.stories["main"]["vanilla_patch"]
    );
    let mut removed = reopened;
    removed.stories.remove("custom");
    let message = format!(
        "{:#}",
        removed
            .export(&root.path().join("invalid.lommod"))
            .unwrap_err()
    );
    assert!(message.contains("须指向本作品的可演出章节"), "{message}");
}

#[test]
fn rejects_all_paid_custom_choices_and_unsafe_vanilla_anchors() {
    let no_exit = json!({"id":"custom","start":"menu","nodes":[
        {"id":"menu","type":"choice","dialog":"Talk","options":[{"text":"付费","action":1,"goto":"end"}]},
        {"id":"end","type":"end"}
    ]});
    assert!(format!("{:#}", validate::validate_story(&no_exit).unwrap_err()).contains("不消耗"));
    let mut patch = vanilla_patch::new_story("main", "DEMO").unwrap();
    patch["vanilla_patch"]["menus"] = json!([{
        "find":"local selected = choose(rows); run_something()", "occurrence":1, "skin":"Talk", "title":"无效"
    }]);
    assert!(vanilla_patch::parse(&patch).is_err());
}
