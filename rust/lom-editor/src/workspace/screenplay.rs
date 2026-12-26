//! Temporary reading position and open action cards are specific to the tab.
//! Following a link never changes saved chapter sections.
use super::*;
use crate::i18n::key;
use std::sync::Arc;

#[derive(Clone)]
struct Location {
    chapter: String,
    id: String,
    query: String,
    offset: f32,
    open: BTreeSet<(String, String)>,
}
#[derive(Default)]
pub(super) struct Reading {
    back: Vec<Location>,
    open: BTreeSet<(String, String)>,
    pub(super) offset: Option<f32>,
    pub(super) last_scroll: f32,
    forced: Option<(String, String)>,
    cache: Option<(u64, String, Arc<Vec<authoring::Row>>)>,
}
impl Reading {
    pub(super) fn expanded(&self, chapter: &str, n: &Value) -> bool {
        self.open
            .contains(&(chapter.into(), n["id"].as_str().unwrap_or("").into()))
    }
    pub(super) fn toggle(&mut self, chapter: &str, n: &Value) {
        let k = (
            chapter.to_owned(),
            n["id"].as_str().unwrap_or("").to_owned(),
        );
        if !self.open.remove(&k) {
            self.open.insert(k);
        }
        self.cache = None;
    }
    pub(super) fn has_back(&self) -> bool {
        !self.back.is_empty()
    }
    pub(super) fn rows(
        &mut self,
        chapter: &str,
        story: &Value,
        rev: u64,
        base: &[authoring::Row],
    ) -> Option<Arc<Vec<authoring::Row>>> {
        let force = self.forced.as_ref().filter(|k| k.0 == chapter);
        if self.open.is_empty() && force.is_none() {
            return None;
        }
        if let Some((r, c, rows)) = &self.cache {
            if *r == rev && chapter == c {
                return Some(rows.clone());
            }
        }
        let focus = force.and_then(|(_, id)| {
            story["nodes"]
                .as_array()?
                .iter()
                .position(|n| n["id"] == *id)
        });
        let source = focus.map(|i| authoring::section_rows_for(story, Some(i)));
        let mut rows = vec![];
        for row in source.as_deref().unwrap_or(base) {
            rows.push(row.clone());
            if let authoring::Row::Node { index, depth } = *row {
                let n = &story["nodes"][index];
                if !self.expanded(chapter, n) {
                    continue;
                }
                let len = if n["type"] == "parallel" {
                    n["actions"].as_array().map_or(0, Vec::len)
                } else {
                    flow_edit::ports(story, index).len()
                };
                for item in 0..len {
                    rows.push(authoring::Row::Detail {
                        index,
                        depth: depth + 1,
                        item,
                    });
                }
            }
        }
        let rows = Arc::new(rows);
        self.cache = Some((rev, chapter.into(), rows.clone()));
        Some(rows)
    }
    pub(super) fn leave_forced(&mut self) {
        self.forced = None;
        self.cache = None;
    }
}
pub(super) fn line(p: &Project, n: &Value) -> String {
    let speaker = if n["mode"] == "offscreen" {
        n["speaker_name"].as_str().unwrap_or("").to_owned()
    } else if n["mode"] == "narrative" {
        tr("旁白")
    } else {
        n["character"]
            .as_str()
            .map(|cid| preview::character_display_name(p, cid))
            .unwrap_or_default()
    };
    let text = n["text"].as_str().unwrap_or("");
    if speaker.is_empty() {
        text.into()
    } else {
        format!("{speaker}  {text}")
    }
}
pub(super) fn summary(story: &Value, index: usize) -> Option<String> {
    let n = &story["nodes"][index];
    if !matches!(
        n["type"].as_str(),
        Some(
            "choice"
                | "goto"
                | "dice"
                | "combat"
                | "battle"
                | "battle_result"
                | "branch"
                | "affinity_check"
                | "stat_check"
                | "talent_check"
                | "flag_check"
                | "item_check"
                | "quest_check"
                | "persistent_check"
                | "custom_flag_check"
                | "native_branch"
        )
    ) {
        return None;
    }
    let links = flow_edit::ports(story, index);
    (!links.is_empty()).then(|| {
        links
            .into_iter()
            .map(|p| format!("{} → {}", p.label, p.target))
            .collect::<Vec<_>>()
            .join("  /  ")
    })
}
impl App {
    fn push_reading(&mut self, chapter: String, id: String, offset: f32) {
        if self.reading.back.len() >= 80 {
            self.reading.back.remove(0);
        }
        self.reading.back.push(Location {
            chapter,
            id,
            query: self.search.clone(),
            offset,
            open: self.reading.open.clone(),
        });
    }
    pub(super) fn open_hit(&mut self, chapter: &str, index: usize, offset: f32) {
        let Some(id) = self.project.stories[chapter]["nodes"][index]["id"]
            .as_str()
            .map(str::to_owned)
        else {
            return;
        };
        self.push_reading(chapter.into(), id.clone(), offset);
        self.search.clear();
        self.current = chapter.to_owned();
        self.needs_compile = true;
        self.reveal_for_reading(index, id);
    }
    pub(super) fn reveal_for_reading(&mut self, index: usize, id: String) {
        self.select_step(index, false, false);
        self.reading.cache = None;
        self.reading.forced = Some((self.current.clone(), id));
        self.scroll_selection = (String::new(), usize::MAX);
    }
    pub(super) fn read_link(&mut self, index: usize, target: &str) {
        let Some(to) = self.story()["nodes"]
            .as_array()
            .and_then(|ns| ns.iter().position(|n| n["id"] == target))
        else {
            self.status = key("restore.bad");
            return;
        };
        let from = self.story()["nodes"][index]["id"]
            .as_str()
            .unwrap_or("")
            .to_owned();
        self.push_reading(self.current.clone(), from.clone(), self.reading.last_scroll);
        self.preview.prefer_incoming(
            &self.project.stories[&self.current],
            self.document_revision,
            &from,
            target,
        );
        self.reveal_for_reading(to, target.into());
    }
    pub(super) fn read_back(&mut self) {
        let Some(saved) = self.reading.back.pop() else {
            return;
        };
        let Some(index) = self
            .project
            .stories
            .get(&saved.chapter)
            .and_then(|s| s["nodes"].as_array())
            .and_then(|ns| ns.iter().position(|n| n["id"] == saved.id))
        else {
            self.status = key("review.changed");
            return;
        };
        self.current = saved.chapter;
        self.search = saved.query;
        self.select_step(index, false, false);
        self.reading.cache = None;
        self.reading.open = saved.open;
        self.reading.forced = Some((self.current.clone(), saved.id));
        self.reading.offset = Some(saved.offset);
        self.needs_compile = true;
    }
    pub(super) fn subline(
        &mut self,
        ui: &mut egui::Ui,
        index: usize,
        item: usize,
        depth: usize,
        height: f32,
    ) {
        let n = &self.story()["nodes"][index];
        let action = n["type"] == "parallel";
        let target = if action {
            None
        } else {
            flow_edit::ports(self.story(), index).into_iter().nth(item)
        };
        let label = if action {
            let a = &n["actions"][item];
            let who = a["character"]
                .as_str()
                .map(|id| preview::character_display_name(&self.project, id))
                .unwrap_or_else(|| a["name"].as_str().unwrap_or("").to_string());
            format!(
                "{}  {}  {}  ·  {:.2} – {:.2} s",
                item + 1,
                self.catalog.node_label(a),
                who,
                lom_core::parallel::start_delay(a),
                preview::parallel_action_duration(a)
            )
        } else if let Some(p) = &target {
            format!("{} → {}", p.label, p.target)
        } else {
            return;
        };
        let response = ui
            .horizontal(|ui| {
                ui.set_min_height(height);
                ui.add_space(11. * depth as f32);
                let avatar = if action {
                    crate::forms::gallery::step_avatar(
                        ui,
                        &n["actions"][item],
                        egui::vec2(30., height),
                        egui::Sense::click(),
                    )
                } else {
                    None
                };
                let mut response = ui.add_sized(
                    [ui.available_width(), height],
                    egui::Button::new(&label).frame(false).truncate(),
                );
                if let Some(avatar) = avatar {
                    response |= avatar;
                }
                response.on_hover_text(&label)
            })
            .inner;
        if response.clicked() {
            if let Some(p) = target {
                self.read_link(index, &p.target);
            } else {
                let id = n["id"].as_str().unwrap_or("").to_string();
                self.select_step(index, false, false);
                crate::forms::reveal_parallel_action(ui.ctx(), &id, item);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identical_search_hits_and_expanded_groups_return_to_stable_source_without_dirtying() {
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = App::new(&cc, None, None);
        app.current = "main".into();
        let s = json!({"id":"main","start":"q","nodes":[
            {"id":"q","type":"choice","options":[{"text":"梦","goto":"dream"},{"text":"现实","goto":"truth"}]},
            {"id":"dream","type":"say","mode":"narrative","text":"伞还你","goto":"meet"},
            {"id":"truth","type":"say","mode":"narrative","text":"伞还你"},
            {"id":"group","type":"parallel","actions":[{"type":"wait","seconds":1},{"type":"face","character":"player","facing":"left"}]},
            {"id":"meet","type":"end"}],
            "_editor":{"sections":[{"id":"s","start":"dream","end":"truth","collapsed":true}]}
        });
        app.project.stories.insert("main".into(), s.clone());
        app.track();
        app.flush();
        app.mark_saved();
        app.search = "伞还你".into();
        let results = app.step_search(&app.search.clone());
        assert_eq!(results.len(), 2);
        app.open_hit(&results[1].0, results[1].1, 31.0);
        assert_eq!(app.selected, 2);
        app.reading.toggle("main", &s["nodes"][3]);
        app.reading.last_scroll = 88.;
        let rows = app
            .reading
            .rows("main", &s, 42, &authoring::section_rows(&s))
            .unwrap();
        assert!(rows
            .iter()
            .any(|r| matches!(r, authoring::Row::Node { index: 2, .. })));
        assert_eq!(
            rows.iter()
                .filter(|r| matches!(r, authoring::Row::Detail { index: 3, .. }))
                .count(),
            2
        );
        assert!(summary(&s, 0).unwrap().contains("现实 → truth"));
        app.read_link(0, "truth");
        app.read_back();
        assert_eq!(app.selected, 0);
        assert_eq!(app.reading.offset, Some(88.));
        assert!(app.reading.expanded("main", &s["nodes"][3]));
        app.read_back();
        assert_eq!(app.search, "伞还你");
        assert_eq!(app.selected, 2);
        assert_eq!(app.reading.offset, Some(31.));
        app.track();
        assert_eq!(app.story(), &s);
        assert!(!app.dirty());
    }
    #[test]
    fn incoming_stage_remembers_branch_through_merge_and_never_installs_a_cycle() {
        let s = json!({"id":"main","start":"q","nodes":[
            {"id":"q","type":"choice","options":[{"text":"A","goto":"empty"},{"text":"B","goto":"present"}]},
            {"id":"empty","type":"wait","seconds":1,"goto":"t"},
            {"id":"present","type":"show","character":"girl5_9","portrait":"normal","position":"L","goto":"t"},
            {"id":"t","type":"say","mode":"narrative","text":"伞还你","goto":"q"}]});
        let mut preview = Preview::new(Path::new("."));
        assert!(preview.state_before_versioned(&s, "t", 1)["actors"]
            .get("girl5_9")
            .is_none());
        preview.prefer_incoming(&s, 1, "present", "t");
        assert!(preview.state_before_versioned(&s, "t", 1)["actors"]["girl5_9"].is_object());
        preview.prefer_incoming(&s, 1, "t", "q");
        assert_eq!(preview.state_versioned(&s, "q", 1)["steps"], 1);
        preview.prefer_incoming(&s, 1, "empty", "t");
        assert!(preview.state_before_versioned(&s, "t", 1)["actors"]
            .get("girl5_9")
            .is_none());
    }
}
