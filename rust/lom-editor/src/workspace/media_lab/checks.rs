//! Compare identical story paths on multiple canvas sizes. Reuse the ordinary
//! framing pass, including its work limits, instead of approximating a letterbox.
use super::*;
use desk::checks::Checks;

type Size = [u32; 2];
const PRESETS: [(Size, &str); 3] = [
    ([1920, 1080], "16∶9"),
    ([1920, 1200], "16∶10"),
    ([2520, 1080], "21∶9"),
];
fn label(s: Size) -> String {
    format!("{} × {}", s[0], s[1])
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Focus {
    at: usize,
    choices: Vec<(usize, usize)>,
}
impl Focus {
    fn current(app: &mut App) -> Self {
        let mut focus = Self {
            at: app.selected,
            ..Default::default()
        };
        if let Some(story) = app.project.stories.get(&app.current) {
            let cache = app.preview.sync_routes(story, app.document_revision);
            focus
                .choices
                .extend(cache.choices().iter().filter_map(|(source, dest)| {
                    Some((cache.node_index(source)?, cache.node_index(dest)?))
                }));
        }
        focus
    }
}
struct Issue {
    focus: Focus,
    kind: &'static str,
    size: Size,
    detail: String,
    route: String,
    approx: bool,
}

struct Scan {
    revision: u64,
    chapter: String,
    resolutions: Vec<Size>,
    checks: Option<Checks>,
    completed: usize,
    issues: Vec<Issue>,
    counts: Vec<usize>,
    limited: bool,
    estimated: bool,
    work: usize,
}
impl Scan {
    fn start(app: &App, resolutions: Vec<Size>) -> Self {
        Self {
            revision: app.document_revision,
            chapter: app.current.clone(),
            resolutions,
            checks: None,
            completed: 0,
            issues: Vec::new(),
            counts: Vec::new(),
            limited: false,
            estimated: false,
            work: 0,
        }
    }
    fn valid(&self, app: &App) -> bool {
        self.revision == app.document_revision && self.chapter == app.current
    }
    fn tick(&mut self, app: &App, ctx: &egui::Context) {
        if !self.valid(app) {
            self.checks = None;
            return;
        }
        let Some(&size) = self.resolutions.get(self.completed) else {
            return;
        };
        let check = self
            .checks
            .get_or_insert_with(|| Checks::at_size(app, size));
        if check.poll(app, ctx) {
            let (work, estimated, limited) = check.flags();
            self.work += work;
            self.estimated |= estimated;
            self.limited |= limited;
            let before = self.issues.len();
            self.issues.extend(check.framing_issues().map(
                |(at, kind, detail, route, choices, approx)| Issue {
                    focus: Focus {
                        at,
                        choices: choices.to_vec(),
                    },
                    kind,
                    size,
                    detail: detail.into(),
                    route: route.into(),
                    approx,
                },
            ));
            self.counts.push(self.issues.len() - before);
            self.completed += 1;
            if let Some(size) = self.resolutions.get(self.completed) {
                check.next_size(app, *size);
            } else {
                self.checks = None;
            }
        }
        ctx.request_repaint();
    }
    fn done(&self) -> bool {
        self.completed == self.resolutions.len()
    }
}

pub(super) struct Sizes {
    enabled: [bool; 4],
    custom: Size,
    scan: Option<Scan>,
    selected: Option<usize>,
    view: Option<Preview>,
    rendered: Option<(String, u64, Focus)>,
    enlarged: Option<Size>,
}
impl Default for Sizes {
    fn default() -> Self {
        Self {
            enabled: [true, true, true, false],
            custom: [1280, 1024],
            scan: None,
            selected: None,
            view: None,
            rendered: None,
            enlarged: None,
        }
    }
}
impl Sizes {
    pub(super) fn suspend(&mut self) {
        self.view = None;
        self.rendered = None;
        if let Some(checks) = self.scan.as_mut().and_then(|scan| scan.checks.as_mut()) {
            checks.suspend_images();
        }
    }
    fn sizes(&self) -> Vec<Size> {
        let mut out: Vec<_> = PRESETS
            .iter()
            .enumerate()
            .filter_map(|(i, (size, _))| self.enabled[i].then_some(*size))
            .collect();
        if self.enabled[3] && !out.contains(&self.custom) {
            out.push(self.custom)
        }
        out
    }
    pub(super) fn ui(&mut self, ui: &mut egui::Ui, app: &mut App) -> Result<()> {
        let mut start = false;
        let compact = ui.available_width() < 996.;
        if compact {
            ui.spacing_mut().item_spacing.y = 6.;
            ui.spacing_mut().interact_size.y = 21.;
        }
        ui.horizontal_wrapped(|ui| {
            if !compact {
                chrome::title(ui, key_ref("media_lab.dimensions"))
                    .on_hover_text(key_ref("media_lab.size_help"));
            }
            for (i, (s, ratio)) in PRESETS.iter().enumerate() {
                let caption = if compact {
                    (*ratio).to_owned()
                } else {
                    format!("{}  {}", ratio, label(*s))
                };
                ui.checkbox(&mut self.enabled[i], caption)
                    .on_hover_text(label(*s));
            }
            ui.checkbox(&mut self.enabled[3], key_ref("media_lab.custom"));
            for (i, n) in self.custom.iter_mut().enumerate() {
                if i != 0 {
                    ui.label("×");
                }
                if ui.add(egui::DragValue::new(n).range(160..=7680)).changed() {
                    self.enabled[3] = true;
                }
            }
            if self.scan.as_ref().is_some_and(|r| !r.done()) {
                if ui.button(key_ref("media_lab.stop")).clicked() {
                    self.scan = None;
                    self.selected = None;
                }
            } else {
                start = ui
                    .add_enabled(
                        self.enabled.iter().any(|&on| on),
                        chrome::primary(ui, key_ref("media_lab.check_chapter")),
                    )
                    .clicked();
            }
            if self.selected.is_some() && ui.button(key_ref("media_lab.follow")).clicked() {
                self.selected = None;
            }
            if compact {
                ui.weak("ⓘ").on_hover_text(key_ref("media_lab.size_help"));
            }
        });
        let sizes = self.sizes();
        if sizes.is_empty() {
            ui.label(key_ref("media_lab.size_required"));
            return Ok(());
        }
        if self
            .scan
            .as_ref()
            .is_some_and(|r| !r.valid(app) || r.resolutions != sizes)
        {
            self.scan = None;
            self.selected = None;
        }
        if start {
            self.scan = Some(Scan::start(app, sizes.clone()));
            self.selected = None;
        }
        let mut target = Focus::current(app);
        if let Some(run) = &mut self.scan {
            run.tick(app, ui.ctx());
            ui.horizontal_wrapped(|ui| {
                if !run.done() {
                    ui.spinner();
                }
                ui.label(format!(
                    "{} {}/{} · {} {} · {} {}",
                    key_ref("media_lab.sizes"),
                    run.completed,
                    sizes.len(),
                    run.work,
                    key_ref("media_lab.scanned_steps"),
                    run.issues.len(),
                    key_ref("media_lab.to_review")
                ));
                for (size, count) in sizes.iter().zip(&run.counts) {
                    ui.label(format!("{}  ·  {}", label(*size), count));
                }
            });
            if run.estimated {
                ui.weak(crate::i18n::key("desk.approx_note"));
            }
            if run.limited {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    crate::i18n::key("desk.audit_partial"),
                );
            }
            if run.done() && run.issues.is_empty() {
                ui.label(key_ref("media_lab.no_layout_issues"));
            }
            if !run.issues.is_empty() {
                let width = ui.available_width();
                egui::ScrollArea::vertical()
                    .id_salt("sizes-issues")
                    .max_height(134.)
                    .auto_shrink([false, true])
                    .show_rows(ui, 28., run.issues.len(), |ui, range| {
                        for row in range {
                            let item = &run.issues[row];
                            let node = &app.story()["nodes"][item.focus.at];
                            let kind = crate::i18n::key(&format!("desk.{}", item.kind));
                            let guess = if item.approx {
                                key_ref("media_lab.estimate")
                            } else {
                                ""
                            };
                            let text = format!(
                                "{}   ·   #{} {}    {} {}   {}",
                                label(item.size),
                                item.focus.at + 1,
                                short(&app.catalog.node_label(node), 18),
                                kind,
                                item.detail,
                                guess
                            );
                            if ui
                                .add_sized(
                                    [width, 28.],
                                    egui::Button::selectable(self.selected == Some(row), text)
                                        .truncate(),
                                )
                                .on_hover_text(format!(
                                    "{}   {}\n{}",
                                    field(node, "id"),
                                    item.detail,
                                    item.route
                                ))
                                .clicked()
                            {
                                self.selected = Some(row);
                            }
                        }
                    });
                if let Some(issue) = self.selected.and_then(|i| run.issues.get(i)) {
                    target = issue.focus.clone();
                    if !issue.route.is_empty() {
                        ui.weak(format!(
                            "{} · {}",
                            key_ref("media_lab.incoming"),
                            issue.route
                        ));
                    }
                }
            }
        }
        let Some(n) = nodes(app.story()).get(target.at) else {
            return Ok(());
        };
        let id = field(n, "id").to_owned();
        let chapter = app.current.clone();
        let title = short(&app.catalog.node_label(n), 38);
        ui.horizontal_wrapped(|ui| {
            chrome::note(
                ui,
                format!(
                    "{}   ·   #{}   {}",
                    short(&chapter, 26),
                    target.at + 1,
                    title
                ),
            );
            if ui.link(key_ref("media_lab.locate")).clicked() {
                goto(app, ui, &chapter, &id);
            }
        });
        let view = self.view.get_or_insert_with(|| still(app));
        view.prepare_images(&app.last.assets, app.screenshot.is_none());
        let key = (chapter, app.document_revision, target);
        if self.rendered.as_ref() != Some(&key) {
            view.reset_routes();
            for (from, to) in &key.2.choices {
                let s = app.story();
                view.choose_route(
                    s,
                    key.1,
                    field(&s["nodes"][*from], "id"),
                    Some(field(&s["nodes"][*to], "id")),
                );
            }
            self.rendered = Some(key.clone());
        }
        if self.enlarged.is_some_and(|r| !sizes.contains(&r)) {
            self.enlarged = None;
        }
        let display = self.enlarged.map_or(sizes, |s| vec![s]);
        let per_row = ((ui.available_width() / 201.) as usize)
            .max(1)
            .min(display.len());
        let preview_height = (ui.clip_rect().height() - 207.).clamp(120., 250.);
        for chunk in display.chunks(per_row) {
            ui.columns(per_row, |columns| {
                for (ui, size) in columns.iter_mut().zip(chunk) {
                    let big = self.enlarged == Some(*size);
                    ui.push_id(size, |ui| {
                        let name = if big {
                            key_ref("media_lab.comparison")
                        } else {
                            key_ref("media_lab.zoom")
                        };
                        ui.horizontal_wrapped(|ui| {
                            ui.strong(label(*size));
                            if ui.link(name).clicked() {
                                self.enlarged = (!big).then_some(*size);
                            }
                        });
                        view.resolution = *size;
                        stage(
                            ui,
                            view,
                            &app.project,
                            app.story(),
                            (key.2.at, None),
                            key.1,
                            if big { 600. } else { preview_height },
                        );
                    });
                }
            });
        }
        if ui.clip_rect().height() > 385. {
            chrome::note(ui, key_ref("media_lab.size_help"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duplicate_custom_resolution_is_not_processed_twice() {
        let mut s = Sizes::default();
        s.enabled[3] = true;
        s.custom = [1920, 1080];
        assert_eq!(s.sizes().len(), 3);
        s.custom = [1800, 600];
        assert_eq!(s.sizes().len(), 4);
    }
    #[test]
    fn comparison_follows_each_branch_to_same_line_and_invalidates_on_edit() {
        let ctx = egui::Context::default();
        let mut app = super::super::tests::fixture(&ctx);
        let story = json!({"id":"main","start":"pick","nodes":[
            {"type":"choice","id":"pick","options":[{"text":"A","goto":"l"},{"text":"B","goto":"r"}]},
            {"type":"wait","id":"l","seconds":1,"goto":"talk"},
            {"type":"wait","id":"r","seconds":0.5,"goto":"talk"},
            {"type":"say","id":"talk","mode":"narrative","text":"甲".repeat(860)},
            {"type":"end","id":"finish"}]});
        app.project.stories.insert("main".into(), story);
        app.track();
        let mut sizes = Sizes::default();
        sizes.enabled[3] = true;
        sizes.custom = [1280, 1024];
        let mut scan = Scan::start(&app, sizes.sizes());
        for _ in 0..25 {
            if scan.done() {
                break;
            }
            scan.tick(&app, &ctx);
        }
        assert!(scan.done());
        assert_eq!(scan.counts, vec![2, 2, 2, 2]);
        assert_eq!(scan.issues[0].kind, "text_clip");
        assert_ne!(scan.issues[0].focus.choices, scan.issues[1].focus.choices);
        app.preview.choose_route(
            &app.project.stories["main"],
            app.document_revision,
            "pick",
            Some("r"),
        );
        app.selected = 3;
        assert_eq!(
            Focus::current(&mut app),
            Focus {
                at: 3,
                choices: vec![(0, 2)]
            }
        );
        app.project.stories.get_mut("main").unwrap()["nodes"][3]["text"] = json!("短句");
        app.track();
        assert!(!scan.valid(&app));
    }
}
