//! Named local performance presets. A preset contains no raw original scripts,
//! dialogue, textures, or game variables. Every insertion gets fresh node IDs.
use super::*;
use serde::{Deserialize, Serialize};
use std::fs;
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Take {
    name: String,
    source: String,
    steps: Vec<Value>,
}
fn portable(n: &Value) -> bool {
    extraction::presentation(n)
        && n["type"] != "say"
        && [
            "id",
            "goto",
            "_editor",
            "operations",
            "condition",
            "code",
            "lua",
            "raw",
            "resume_node",
        ]
        .iter()
        .all(|k| n.get(*k).is_none())
        && n["actions"]
            .as_array()
            .is_none_or(|v| v.iter().all(portable))
}
fn positions(n: &Value, slots: &mut BTreeMap<String, String>) {
    for k in ["position", "from", "to"] {
        if let Some(v) = n[k].as_str().filter(|s| !s.is_empty()) {
            slots.entry(v.into()).or_insert_with(|| v.into());
        }
    }
    for v in n["actions"].as_array().into_iter().flatten() {
        positions(v, slots);
    }
}
fn bind(n: &mut Value, slots: &BTreeMap<String, String>) {
    for k in ["position", "from", "to"] {
        if let Some(v) = n[k].as_str().and_then(|v| slots.get(v)) {
            n[k] = json!(v);
        }
    }
    for v in n
        .get_mut("actions")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        bind(v, slots);
    }
}
fn shelf() -> PathBuf {
    lom_core::content::default_repository_root()
        .with_file_name("rust")
        .join("story-presets.json")
}
fn read(path: &Path) -> Result<Vec<Take>> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.into()),
    };
    ensure!(
        meta.is_file() && meta.len() < 8 * 1024 * 1024,
        "{}",
        t("limit")
    );
    let takes: Vec<Take> = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(
        takes.len() <= 256
            && takes.iter().all(|t| !t.steps.is_empty()
                && t.steps.len() <= 256
                && t.steps.iter().all(portable)),
        "{}",
        t("bad_preset")
    );
    Ok(takes)
}
fn save(path: &Path, takes: &[Take]) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(takes)?;
    ensure!(
        takes.len() <= 256 && bytes.len() < 8 * 1024 * 1024,
        "{}",
        t("limit")
    );
    fs::create_dir_all(path.parent().context(t("bad_preset"))?)?;
    lom_core::project::atomic_write(path, &bytes)
}
fn capture(s: &Value, start: usize, end: usize) -> Result<(Vec<Value>, Vec<String>)> {
    ensure!(end >= start && end - start < 256, "{}", t("choose_range"));
    let seq = extraction::prepare(s, start, end)?;
    let mut skipped = seq.dependencies;
    let mut steps = vec![];
    for n in seq.actions {
        if portable(&n) {
            steps.push(n);
        } else if n["type"] != "say" {
            skipped.push(field(&n, "type").to_owned());
        }
    }
    ensure!(
        !steps.is_empty() && steps.len() <= 256,
        "{}",
        t("bad_preset")
    );
    Ok((steps, skipped))
}
#[derive(Default)]
struct Draft {
    label: String,
    steps: Vec<Value>,
    slots: BTreeMap<String, String>,
    cast: extraction::Casting,
    warnings: Vec<String>,
    ack: bool,
}
impl Draft {
    fn set(&mut self, steps: Vec<Value>, warnings: Vec<String>, label: String) {
        *self = Self {
            label,
            steps,
            warnings,
            ..Default::default()
        };
        for n in &self.steps {
            positions(n, &mut self.slots);
        }
    }
    fn result(&self) -> Vec<Value> {
        let mut block = self.steps.clone();
        for n in &mut block {
            self.cast.apply(n);
            bind(n, &self.slots);
        }
        block
    }
}
pub(super) struct Library {
    takes: Vec<Take>,
    name: String,
    start: usize,
    end: usize,
    labels: Vec<String>,
    draft: Draft,
    feedback: String,
    filter: String,
    remove: Option<usize>,
}
impl Library {
    pub(super) fn new(a: &App) -> Result<Self> {
        let ids = a.selected_indices();
        let start = ids.iter().min().copied().unwrap_or(a.selected);
        let end = ids.iter().max().copied().unwrap_or(a.selected);
        let labels = nodes(a.story())
            .iter()
            .map(|n| format!("{}  {}", field(n, "id"), a.catalog.node_label(n)))
            .collect();
        let mut draft = Draft::default();
        if let Ok((steps, warnings)) = capture(a.story(), start, end) {
            draft.set(steps, warnings, origin(a.story(), start, end));
        }
        Ok(Self {
            takes: read(&shelf())?,
            name: String::new(),
            start,
            end,
            labels,
            draft,
            feedback: String::new(),
            filter: String::new(),
            remove: None,
        })
    }
}
fn origin(s: &Value, start: usize, end: usize) -> String {
    let source = lom_core::vanilla_import::target(s).unwrap_or_else(|| field(s, "id"));
    format!(
        "{} · {} → {}",
        source,
        field(&s["nodes"][start], "id"),
        field(&s["nodes"][end], "id")
    )
}
impl Panel for Library {
    fn draw(&mut self, a: &mut App, ui: &mut egui::Ui) -> Result<Action> {
        ui.label(t("preset_note"));
        let mut capture_now = false;
        let mut delete = None;
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            ui.push_id("first", |ui| {
                extraction::picker(ui, "desk.range_start", &self.labels, &mut self.start)
            });
            ui.push_id("last", |ui| {
                extraction::picker(ui, "desk.range_end", &self.labels, &mut self.end)
            });
            capture_now = ui.button(t("collect")).clicked();
            let ui = &mut cols[1];
            ui.horizontal_wrapped(|ui| {
                ui.strong(t("favorites"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.filter)
                        .desired_width(150.)
                        .hint_text(t("find")),
                );
            });
            scroll(ui, 0.18, |ui| {
                for (i, item) in self.takes.iter().enumerate().filter(|(_, x)| {
                    x.name.contains(&self.filter) || x.source.contains(&self.filter)
                }) {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(&item.name).on_hover_text(&item.source).clicked() {
                            self.draft
                                .set(item.steps.clone(), vec![], item.source.clone());
                            self.feedback.clear();
                        }
                        if self.remove == Some(i) {
                            if ui.button(t("confirm_remove")).clicked() {
                                delete = Some(i);
                            }
                        } else if ui.small_button("×").clicked() {
                            self.remove = Some(i);
                        }
                    });
                }
                if self.takes.is_empty() {
                    ui.weak(t("favorites_empty"));
                }
            });
        });
        if let Some(i) = delete {
            let mut fresh = read(&shelf())?;
            ensure!(fresh.get(i).is_some_and(|v|v.name==self.takes[i].name&&v.steps==self.takes[i].steps),"{}",key("writing.changed"));
            fresh.remove(i);
            save(&shelf(), &fresh)?;
            self.takes = fresh;
            self.remove = None;
        }
        if capture_now {
            self.draft = Draft::default();
            let (rows, warnings) = capture(a.story(), self.start, self.end)?;
            self.draft
                .set(rows, warnings, origin(a.story(), self.start, self.end));
            self.feedback.clear();
        }
        let d = &mut self.draft;
        if d.steps.is_empty() {
            ui.label(t("bad_preset"));
            return Ok(Action::Stay);
        }
        ui.separator();
        ui.strong(&d.label);
        if !d.warnings.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, d.warnings.join(" · "));
            ui.checkbox(&mut d.ack, t("skip_ok"));
        }
        let mut valid = d.ack || d.warnings.is_empty();
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            ui.strong(t("recast"));
            scroll(ui, 0.25, |ui| {
                valid &= extraction::cast_ui(
                    ui,
                    &a.catalog,
                    &mut d.cast,
                    &d.steps.iter().collect::<Vec<_>>(),
                )
                .1;
                for (old, new) in &mut d.slots {
                    let mut row = json!({"type":"show","position":new});
                    let opts = a.catalog.options("position", &row, &[], &[]);
                    ui.push_id(old, |ui| {
                        if crate::forms::pick(ui, &mut row, "position", &format!("{old} →"), opts)
                        {
                            *new = field(&row, "position").into();
                        }
                    });
                }
            });
            let ui = &mut cols[1];
            ui.strong(t("actions"));
            scroll(ui, 0.25, |ui| {
                for n in d.result() {
                    ui.label(a.catalog.node_label(&n));
                }
            });
        });
        let mut favorite = false;
        let mut apply = false;
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.name)
                    .hint_text(t("preset_name"))
                    .char_limit(80),
            );
            favorite = ui
                .add_enabled(
                    valid && !self.name.trim().is_empty(),
                    egui::Button::new(t("star")),
                )
                .clicked();
            apply = ui.add_enabled(valid, primary(ui, "insert")).clicked();
            ui.weak(&self.feedback);
        });
        if favorite {
            let mut fresh = read(&shelf())?;
            let name = self.name.trim().to_owned();
            ensure!(
                fresh.iter().all(|t| t.name != name),
                "{}",
                t("duplicate_name")
            );
            fresh.push(Take {
                name,
                source: d.label.clone(),
                steps: d.result(),
            });
            save(&shelf(), &fresh)?;
            self.takes = fresh;
            self.name.clear();
            self.feedback = t("saved");
        }
        if apply {
            let mut story = a.story().clone();
            insert_before(&mut story, a.selected, d.result())?;
            return Ok(Action::Apply(story));
        }
        Ok(Action::Stay)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn captures_only_performance_and_rebinds_nested_slots() {
        let s = json!({"id":"a","start":"start","nodes":[
            {"id":"start","type":"show","position":"L1","character":"player"},
            {"id":"say","type":"say","text":"line"},
            {"id":"play","type":"parallel","actions":[{"type":"move","character":"player","from":"L1","to":"R1"}]},
            {"id":"reward","type":"reward","name":"money"}]});
        let (steps, warnings) = capture(&s, 0, 3).unwrap();
        assert_eq!(steps.len(), 2);
        assert!(!warnings.is_empty());
        let mut d = Draft::default();
        d.set(steps, warnings, String::new());
        d.slots.insert("L1".into(), "L3".into());
        let r = d.result();
        assert_eq!(r[0]["position"], "L3");
        assert_eq!(r[1]["actions"][0]["from"], "L3");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shelf");
        save(
            &path,
            &[Take {
                name: "x".into(),
                source: "a".into(),
                steps: r.clone(),
            }],
        )
        .unwrap();
        assert_eq!(read(&path).unwrap()[0].steps, r);
        assert!(!portable(&json!({"type":"raw","lua":"discard"})));
    }
}
