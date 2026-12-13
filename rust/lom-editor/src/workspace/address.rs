use super::*;
use crate::i18n::key;
use lom_core::address::{render, MAX_RULES, TOKEN};

#[derive(Default, Clone)]
struct Trial {
    affinity: i64,
    history: BTreeMap<String, i64>,
}
fn trial_id(p: &Project, chapter: &str, n: &Value) -> egui::Id {
    egui::Id::new((
        "address-trial",
        p.manifest["id"].as_str(),
        chapter,
        n["id"].as_str(),
    ))
}
pub(crate) fn preview(ctx: &egui::Context, p: &Project, chapter: &str, n: &Value) -> String {
    let trial = ctx
        .data(|d| d.get_temp::<Trial>(trial_id(p, chapter, n)))
        .unwrap_or_default();
    render(n, trial.affinity, |id| {
        trial.history.get(id).copied().unwrap_or_default()
    })
}
/// Expand the address and move each subsequent cue by the length of the
/// actual word. The authored text and offsets are never touched.
pub(crate) fn resolve(ctx: &egui::Context, p: &Project, chapter: &str, n: &Value) -> Option<Value> {
    if n["type"] != "say" || !n["address"].is_object() {
        return None;
    }
    let mut out = n.clone();
    let text = preview(ctx, p, chapter, n);
    if let Some(rows) = out.get_mut("cues").and_then(Value::as_array_mut) {
        let trial = ctx
            .data(|d| d.get_temp::<Trial>(trial_id(p, chapter, n)))
            .unwrap_or_default();
        for row in rows {
            if let Some(prefix) = lom_core::cues::prefix(n, row) {
                let mut head = json!({"text":prefix,"address":n["address"]});
                head["text"] = json!(render(&head, trial.affinity, |k| trial
                    .history
                    .get(k)
                    .copied()
                    .unwrap_or_default()));
                row["at"] = json!(head["text"].as_str().unwrap_or("").chars().count());
            } else {
                row["at"] = Value::Null;
            }
        }
    }
    out["text"] = json!(text);
    Some(out)
}

impl App {
    pub(super) fn sync_trial(&mut self, ctx: &egui::Context) {
        let n = &self.story()["nodes"][self.selected];
        self.trial_line = resolve(ctx, &self.project, &self.current, n);
    }
}
fn insert(ctx: &egui::Context, n: &mut Value) {
    let mut text = n["text"].as_str().unwrap_or_default().to_owned();
    let range = crate::forms::body_range(ctx, n).unwrap_or(text.len()..text.len());
    text.replace_range(range, TOKEN);
    n["text"] = json!(text);
}
fn line(ui: &mut egui::Ui, r: &mut Value, k: &str, label: &str) -> bool {
    let mut value = r[k].as_str().unwrap_or("").to_owned();
    ui.label(key(label));
    if ui
        .add(egui::TextEdit::singleline(&mut value).desired_width(f32::INFINITY))
        .changed()
    {
        r[k] = json!(value);
        return true;
    }
    false
}
fn toggle(ui: &mut egui::Ui, r: &mut Value, k: &str, label: &str, default: Value) -> bool {
    let mut enabled = r.get(k).is_some();
    if !ui.checkbox(&mut enabled, key(label)).changed() {
        return false;
    }
    if enabled {
        r[k] = default;
    } else if let Some(row) = r.as_object_mut() {
        row.remove(k);
    }
    true
}
fn number(
    ui: &mut egui::Ui,
    row: &mut Value,
    k: &str,
    range: std::ops::RangeInclusive<i64>,
) -> bool {
    let mut v = row[k].as_i64().unwrap_or_default();
    if ui.add(egui::DragValue::new(&mut v).range(range)).changed() {
        row[k] = json!(v);
        return true;
    }
    false
}
fn rules(
    ui: &mut egui::Ui,
    c: &crate::forms::Catalog,
    p: &Project,
    group: &mut Value,
    translated_row: &mut Option<crate::forms::RowEdit>,
) -> bool {
    let mut change = line(ui, group, "name", "addr.name");
    change |= line(ui, group, "fallback", "addr.fallback");
    change |= crate::forms::pick(
        ui,
        group,
        "character",
        &key("addr.actor"),
        c.options("affinity_character", &Value::Null, &[], &[]),
    );
    ui.weak(key("addr.order"));
    let Some(rows) = group["rules"].as_array_mut() else {
        return change;
    };
    let choices = if rows.iter().any(|v| v["choice"].is_string()) {
        echo::sources(p)
    } else {
        vec![]
    };
    let mut edit = None;
    let len = rows.len();
    for (i, row) in rows.iter_mut().enumerate() {
        ui.push_id(("addr", i), |ui| {
            ui.group(|ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("#{}", i + 1));
                    if ui.add_enabled(i > 0, egui::Button::new("↑")).clicked() {
                        edit = Some((i, Some(i - 1)));
                    }
                    if ui
                        .add_enabled(i + 1 < len, egui::Button::new("↓"))
                        .clicked()
                    {
                        edit = Some((i, Some(i + 1)));
                    }
                    if ui.small_button(tr("删除")).clicked() {
                        edit = Some((i, None));
                    }
                });
                change |= line(ui, row, "text", "addr.word");
                ui.horizontal_wrapped(|ui| {
                    change |= toggle(ui, row, "min", "addr.min", json!(60));
                    if row.get("min").is_some() {
                        change |= number(ui, row, "min", 0..=100);
                    }
                });
                change |= toggle(ui, row, "choice", "addr.choice", json!(""));
                if row["choice"].is_string() {
                    let options = choices
                        .iter()
                        .map(|src| (src.id.clone(), src.caption.clone()))
                        .collect();
                    change |= crate::forms::pick(ui, row, "choice", &key("echo.when"), options);
                }
                if toggle(ui, row, "key", "addr.progress", json!("")) {
                    if row["key"].is_string() {
                        row["value"] = json!(1);
                    } else if let Some(o) = row.as_object_mut() {
                        o.remove("value");
                    }
                    change = true;
                }
                if row["key"].is_string() {
                    change |= line(ui, row, "key", "addr.save_key");
                    ui.horizontal_wrapped(|ui| {
                        ui.label(key("addr.limit"));
                        change |=
                            number(ui, row, "value", i64::from(i32::MIN)..=i64::from(i32::MAX));
                    });
                }
            })
        });
    }
    if let Some((from, to)) = edit {
        if let Some(to) = to {
            rows.swap(from, to);
            *translated_row = Some(crate::forms::RowEdit::Swap("address.rules", from, to));
        } else {
            rows.remove(from);
            *translated_row = Some(crate::forms::RowEdit::Remove("address.rules", from));
        }
        change = true;
    }
    if ui
        .add_enabled(rows.len() < MAX_RULES, egui::Button::new(key("addr.add")))
        .clicked()
    {
        rows.push(json!({"min":60,"text":""}));
        change = true;
    }
    change
}
fn trial(ui: &mut egui::Ui, p: &Project, chapter: &str, n: &Value) {
    let id = trial_id(p, chapter, n);
    let mut test = ui.data(|d| d.get_temp::<Trial>(id)).unwrap_or_default();
    ui.separator();
    ui.strong(key("addr.trial"));
    ui.add(egui::Slider::new(&mut test.affinity, 0..=100).text(key("dice.affinity")));
    let mut seen = BTreeSet::new();
    for (i, r) in n["address"]["rules"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        for k in ["choice", "key"] {
            if let Some(s) = r[k].as_str().filter(|s| !s.is_empty() && seen.insert(*s)) {
                let v = test.history.entry(s.to_owned()).or_default();
                if k == "choice" {
                    let mut mark = *v > 0;
                    if ui
                        .checkbox(&mut mark, format!("#{} · {}", i + 1, key("addr.choice")))
                        .changed()
                    {
                        *v = i64::from(mark);
                    }
                } else {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(s);
                        ui.add(
                            egui::DragValue::new(v)
                                .range(i64::from(i32::MIN)..=i64::from(i32::MAX)),
                        );
                    });
                }
            }
        }
    }
    ui.strong(render(n, test.affinity, |k| {
        test.history.get(k).copied().unwrap_or_default()
    }));
    ui.data_mut(|d| d.insert_temp(id, test));
}
pub(super) fn controls(
    ui: &mut egui::Ui,
    c: &crate::forms::Catalog,
    p: &Project,
    chapter: &str,
    n: &mut Value,
    translated_row: &mut Option<crate::forms::RowEdit>,
) -> (bool, Option<Value>) {
    if n["type"] != "say" {
        return (false, None);
    }
    let mut change = false;
    let mut sync = None;
    let id = trial_id(p, chapter, n);
    egui::CollapsingHeader::new(key("addr.panel")).id_salt(id.with("panel")).default_open(n["address"].is_object()).show(ui,|ui|{
        ui.weak(key("addr.hint"));
        if ui.button(key("addr.insert")).clicked(){
            insert(ui.ctx(),n);
            if !n["address"].is_object(){
                n["address"]=json!({"name":key("addr.default_name"),"character":"sister1","fallback":key("addr.default_word"),
                    "rules":[{"min":60,"text":key("addr.default_close")}]});
            }
            change=true;
        }
        ui.menu_button(key("addr.use"),|ui|{
            let mut names=BTreeSet::new();
            for (source,story) in &p.stories{
                for other in story["nodes"].as_array().into_iter().flatten(){
                    let Some(name)=other["address"]["name"].as_str() else{continue};
                    if name.trim().is_empty()||!names.insert((name,other["address"].to_string())){continue;}
                    let step=other["id"].as_str().unwrap_or("");
                    if ui.button(format!("{name}  ·  {source}/{step}")).clicked(){
                        if !n["text"].as_str().unwrap_or("").contains(TOKEN){insert(ui.ctx(),n);}
                        *translated_row=Some(crate::forms::RowEdit::UseAddress);
                        n["address"]=other["address"].clone();
                        change=true;
                        ui.close();
                    }
                }
            }
            if names.is_empty(){ui.weak(key("addr.none"));}
        });
        if !n["address"].is_object(){return;}
        change|=rules(ui,c,p,&mut n["address"],translated_row);
        let group=&n["address"];
        if !n["text"].as_str().unwrap_or("").contains(TOKEN){ui.colored_label(ui.visuals().warn_fg_color,key("addr.no_token"));}
        trial(ui,p,chapter,n);
        if group["name"].as_str().is_some_and(|s|!s.trim().is_empty()){
            ui.menu_button(key("addr.sync"),|ui|{
                let mut count=0;
                for (src,story) in &p.stories{
                    for other in story["nodes"].as_array().into_iter().flatten(){
                        if other["address"]["name"]==group["name"] && other["address"]!=*group && !(src==chapter && n["id"]==other["id"]){
                            ui.label(format!("{src}/{}",other["id"].as_str().unwrap_or("")));
                            count+=1;
                        }
                    }
                }
                if count>0{
                    if ui.button(format!("{} ({count})",key("addr.confirm"))).clicked(){sync=Some(group.clone());ui.close();}
                }else{ui.weak(key("addr.synced"));}
            });
        }
        if ui.button(key("addr.remove")).clicked(){
            let text=n["text"].as_str().unwrap_or("").replace(TOKEN,group["fallback"].as_str().unwrap_or(""));
            n["text"]=json!(text);
            if let Some(obj)=n.as_object_mut(){obj.remove("address");}
            *translated_row = Some(crate::forms::RowEdit::RemoveAddress);
            change=true;
        }
    });
    (change, sync)
}
// A copied group may reorder, insert and remove rules at once. Keep the
// translation of each matching term, including independently translated
// occurrences of the same word with different conditions.
pub(super) fn sync_translations(
    catalog: &mut serde_json::Map<String, Value>,
    id: &str,
    old: &Value,
    new: &Value,
) {
    let prefix = format!("{id}.address.");
    if old["fallback"] != new["fallback"] {
        catalog.remove(&format!("{prefix}fallback"));
    }
    let key = |i: usize| format!("{prefix}rules.{i}.text");
    let previous = old["rules"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let next = new["rules"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut unused: Vec<_> = previous.iter().enumerate().collect();
    let mut slots = vec![None; next.len()];
    // Reserve exact matches first so an edited rule cannot take a later
    // rule's translation. Move missing translations as empty slots, too.
    for exact in [true, false] {
        for (j, rule) in next.iter().enumerate() {
            if slots[j].is_some() {
                continue;
            }
            let matched = unused.iter().position(|(_, row)| {
                if exact {
                    *row == rule
                } else {
                    row["text"] == rule["text"]
                }
            });
            if let Some(i) = matched {
                slots[j] = Some(unused.remove(i).0);
            }
        }
    }
    let mut words: Vec<_> = (0..previous.len())
        .map(|i| catalog.remove(&key(i)))
        .collect();
    for (j, i) in slots.into_iter().enumerate() {
        if let Some(word) = i.and_then(|i| words[i].take()) {
            catalog.insert(key(j), word);
        }
    }
}

impl App {
    pub(super) fn apply_address_group(&mut self, group: &Value) {
        self.flush();
        for story in self.project.stories.values_mut() {
            let mut changed = Vec::new();
            for n in story
                .get_mut("nodes")
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
            {
                if n["type"] == "say"
                    && n["address"]["name"] == group["name"]
                    && n["address"] != *group
                {
                    let before = n.clone();
                    n["address"] = group.clone();
                    recordings::reconcile(&before, n);
                    changed.push(before);
                }
            }
            if let Some(translations) = story
                .get_mut("localization")
                .and_then(|config| config.get_mut("translations"))
                .and_then(Value::as_object_mut)
            {
                for node in changed {
                    let id = node["id"].as_str().unwrap_or_default();
                    for catalog in translations.values_mut().filter_map(Value::as_object_mut) {
                        sync_translations(catalog, id, &node["address"], group);
                    }
                }
            }
        }
        self.track();
        self.flush();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn syncing_address_groups_keeps_the_right_words_in_each_locale_and_is_undoable() {
        let mut app = App::from_context(&egui::Context::default(), None, None);
        let mut project = Project::new();
        let group = json!({"name":"小师妹","character":"sister1","fallback":"师兄",
            "rules":[{"min":70,"text":"阿活"},{"min":60,"text":"阿活"},{"min":30,"text":"师兄"}]});
        let new = json!({"name":"小师妹","character":"sister1","fallback":"师兄",
            "rules":[{"min":61,"text":"阿活"},{"min":70,"text":"阿活"}]});
        let story = json!({"story_schema":2,"id":"main","start":"line","nodes":[
        {"id":"line","type":"say","mode":"narrative","text":"【当前称呼】，请听。","address":group},
        {"id":"end","type":"end"}],
        "localization":{"translations":{
            "ja":{"line.address.rules.0.text":"一","line.address.rules.1.text":"二",
                "line.address.rules.2.text":"三","line.address.fallback":"兄上",
                "line.text":"【当前称呼】，聞いて。"},
            "ko":{"line.address.rules.1.text":"둘"}
        }}});
        project.stories.insert("main".into(), story.clone());
        app.install(project);
        app.apply_address_group(&new);
        let t = &app.story()["localization"]["translations"];
        assert_eq!(t["ja"]["line.address.rules.0.text"], "二");
        assert_eq!(t["ja"]["line.address.rules.1.text"], "一");
        assert!(t["ja"].get("line.address.rules.2.text").is_none());
        assert_eq!(t["ja"]["line.address.fallback"], "兄上");
        assert_eq!(t["ja"]["line.text"], "【当前称呼】，聞いて。");
        assert_eq!(t["ko"], json!({"line.address.rules.0.text":"둘"}));
        app.undo();
        assert_eq!(app.story(), &story);
        let mut step = story["nodes"][0].clone();
        step["address"] = new;
        step["address"]["fallback"] = json!("赵师兄");
        app.replace_authored_step(step, Some(crate::forms::RowEdit::UseAddress));
        assert!(app.story()["localization"]["translations"]["ja"]
            .get("line.address.fallback")
            .is_none());
        assert_eq!(
            app.story()["localization"]["translations"]["ja"]["line.address.rules.0.text"],
            "二"
        );
        app.undo();
        assert_eq!(app.story(), &story);
    }

    #[test]
    fn insertion_uses_unicode_selection_and_trial_is_project_scoped() {
        let ctx = egui::Context::default();
        let p = Project::new();
        let mut n = json!({"id":"line","text":"来吧，师兄。","address":{"rules":[{"min":60,"text":"阿活"}],"fallback":"师兄"}});
        ctx.data_mut(|d| {
            d.insert_temp(
                egui::Id::new("line-selection"),
                ("来吧，师兄。".to_string(), 9usize, 15usize),
            )
        });
        insert(&ctx, &mut n);
        assert_eq!(n["text"], "来吧，【当前称呼】。");
        ctx.data_mut(|d| {
            d.insert_temp(
                trial_id(&p, "main", &n),
                Trial {
                    affinity: 60,
                    ..Default::default()
                },
            )
        });
        assert_eq!(preview(&ctx, &p, "main", &n), "来吧，阿活。");
        assert_eq!(preview(&ctx, &Project::new(), "main", &n), "来吧，师兄。");
    }
}
