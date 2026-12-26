//! Independent row drafts. The original row travels with a draft so an edit
//! elsewhere, an undo, or a reordered chapter cannot silently replace it.
use super::*;

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Pane {
    chapter: String,
    position: usize,
    original: Value,
    draft: Value,
}
impl Pane {
    fn load(&mut self, p: &Project, sid: &str, index: usize) {
        let Some(n) = p.stories.get(sid).and_then(|s| s["nodes"].get(index)) else {
            return;
        };
        self.chapter = sid.into();
        self.position = index;
        self.original = n.clone();
        self.draft = n.clone();
    }
    fn dirty(&self) -> bool {
        self.draft != self.original
    }
    // Session JSON is data, not a new way to submit arbitrary Story nodes.
    // Only permit the same changes as these two forms. The current document
    // is compared with the stored original again immediately before apply.
    fn recoverable(&self, shared: bool) -> bool {
        if !self.dirty() {
            return true;
        }
        let (Some(old), Some(new)) = (self.original.as_object(), self.draft.as_object()) else {
            return false;
        };
        let ty = kind(&self.original);
        if id(&self.original).is_empty()
            || lab::is_disabled(&self.original)
            || matches!(ty, "raw" | "block" | "native_action" | "native_branch")
        {
            return false;
        }
        old.keys().chain(new.keys()).all(|key| {
            if old.get(key) == new.get(key) {
                return true;
            }
            if lab::editable_scalar(ty, key) {
                return new.get(key).is_none_or(|v| !v.is_object() && !v.is_array());
            }
            if !shared {
                return false;
            }
            match (ty, key.as_str()) {
                ("choice", "options") => {
                    let (Some(a), Some(b)) =
                        (self.original[key].as_array(), self.draft[key].as_array())
                    else {
                        return false;
                    };
                    a.len() == b.len()
                        && a.iter().zip(b).all(|(from, to)| {
                            let mut allowed = from.clone();
                            if !allowed.is_object() || !to["text"].is_string() {
                                return false;
                            }
                            allowed["text"] = to["text"].clone();
                            allowed == *to
                        })
                }
                ("branch", "conditions") => {
                    self.original["source"] == "multiple" && self.draft[key].is_array()
                }
                _ => false,
            }
        })
    }
    fn change(&self, p: &Project) -> Result<lab::Change> {
        let index = locate(p, &self.chapter, id(&self.original))
            .context(crate::i18n::key("authoring.split.missing"))?;
        ensure!(
            p.stories[&self.chapter]["nodes"][index] == self.original,
            crate::i18n::message(
                "authoring.split.conflict",
                &[
                    ("v0", self.chapter.clone()),
                    ("v1", id(&self.original).to_owned())
                ]
            )
        );
        ensure!(
            !lab::is_disabled(&self.original),
            crate::i18n::key("authoring.split.restore")
        );
        let mut draft = self.draft.clone();
        recordings::reconcile(&self.original, &mut draft);
        Ok(lab::Change::from_pair(
            &self.chapter,
            index,
            &self.original,
            draft,
        ))
    }
    fn commit(&mut self, app: &mut App) -> Result<()> {
        let change = self.change(&app.project)?;
        let edits = lab::apply_changes(&app.project, [&change])?;
        commit(app, edits, &crate::i18n::key("authoring.split.saved"))?;
        self.load(&app.project, &change.chapter, change.index);
        Ok(())
    }
    fn row(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<()> {
        let dirty = self.dirty();
        let key = id(&self.original);
        if key.is_empty() {
            return Ok(());
        }
        let index = if app
            .project
            .stories
            .get(&self.chapter)
            .is_some_and(|s| id(&s["nodes"][self.position]) == key)
        {
            Some(self.position)
        } else {
            locate(&app.project, &self.chapter, key)
        };
        let mut stale = index.is_none_or(|index| {
            app.project.stories[&self.chapter]["nodes"][index] != self.original
        });
        if let Some(at) = index {
            self.position = at;
            if stale && !dirty {
                self.load(&app.project, &self.chapter.clone(), at);
                stale = false;
            }
        }
        let key = id(&self.original);
        let (write, reload, jump) = ui
            .horizontal_wrapped(|ui| {
                ui.strong(format!(
                    "{} / {} · {}",
                    self.chapter,
                    key,
                    app.catalog.node_label(&self.original)
                ));
                if dirty {
                    ui.weak(crate::i18n::key("authoring.split.draft"));
                    if ui
                        .small_button(crate::i18n::key("authoring.split.copy_draft"))
                        .clicked()
                    {
                        ui.ctx().copy_text(self.draft.to_string());
                    }
                }
                let write = ui
                    .add_enabled(
                        dirty && !stale,
                        chrome::primary(ui, crate::i18n::key("authoring.split.apply")),
                    )
                    .clicked();
                let reload = ui
                    .small_button(crate::i18n::key("authoring.split.reload"))
                    .on_hover_text(crate::i18n::key("authoring.split.reload_hint"))
                    .clicked();
                let jump = ui
                    .small_button(crate::i18n::key("authoring.split.locate"))
                    .clicked();
                (write, reload, jump)
            })
            .inner;
        if jump {
            go(app, &self.chapter, key);
        }
        if reload {
            if let Some(pos) = index {
                self.load(&app.project, &self.chapter.clone(), pos);
            } else {
                *self = Self::default();
            }
            return Ok(());
        }
        if write {
            self.commit(app)?;
        }
        if stale {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                crate::i18n::key("authoring.split.stale"),
            );
        }
        if lab::is_disabled(&self.original) {
            ui.small(crate::i18n::key("authoring.split.disabled"));
            return Ok(());
        }
        let ty = kind(&self.original);
        let mut count = 0usize;
        egui::ScrollArea::vertical()
            .id_salt(("edit", &self.chapter, id(&self.original)))
            .max_height(290.)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for f in fields(&app.catalog, ty) {
                    let Some(k) = f[0].as_str() else {
                        continue;
                    };
                    if !lab::editable_scalar(ty, k)
                        || self.draft[k].is_array()
                        || self.draft[k].is_object()
                    {
                        continue;
                    }
                    if ty == "say"
                        && matches!(k, "character" | "portrait")
                        && self.draft["mode"] != "character"
                    {
                        continue;
                    }
                    if ty == "say" && k == "speaker_name" && self.draft["mode"] != "offscreen" {
                        continue;
                    }
                    field_ui(ui, &app.catalog, &mut self.draft, k, None, f[3] == true);
                    count += 1;
                }
                if count == 0 {
                    ui.small(crate::i18n::key("authoring.split.nested"));
                }
            });
        Ok(())
    }
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Split {
    pane: Pane,
    chapter: String,
    node: String,
}
impl Split {
    pub(super) fn dirty(&self) -> bool {
        self.pane.dirty()
    }
    pub(super) fn recover(data: &Value) -> Option<Self> {
        let mut split: Self = serde_json::from_value(data.clone()).ok()?;
        if !split.dirty() || !split.pane.recoverable(false) {
            return None;
        }
        split.chapter.clone_from(&split.pane.chapter);
        split.node = id(&split.pane.original).to_owned();
        Some(split)
    }
    pub(super) fn pin(&mut self, p: &Project, sid: &str, index: usize) {
        if self.dirty() {
            return;
        }
        self.chapter = sid.into();
        self.node = p
            .stories
            .get(sid)
            .map(|s| id(&s["nodes"][index]).to_owned())
            .unwrap_or_default();
        self.pane.load(p, sid, index);
    }
    pub(super) fn show(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<()> {
        if self.chapter.is_empty() {
            self.pin(&app.project, &app.current, app.selected);
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong(crate::i18n::key("authoring.split.second"));
            if chapter_choice(ui, app, &mut self.chapter, false) {
                self.node = app
                    .project
                    .stories
                    .get(&self.chapter)
                    .map(|s| txt(s, "start").to_owned())
                    .unwrap_or_default();
            }
            step_choice(ui, app, &self.chapter, &mut self.node, "", None);
            let dirty = self.pane.dirty();
            if ui
                .add_enabled(
                    !dirty,
                    chrome::primary(ui, crate::i18n::key("authoring.split.pin")),
                )
                .clicked()
            {
                if let Some(at) = locate(&app.project, &self.chapter, &self.node) {
                    self.pane.load(&app.project, &self.chapter, at);
                }
            }
            if ui
                .add_enabled(
                    !dirty,
                    egui::Button::new(crate::i18n::key("authoring.split.current")),
                )
                .clicked()
            {
                self.pin(&app.project, &app.current, app.selected);
            }
        });
        ui.small(crate::i18n::key("authoring.split.hint"));
        let mut result = Ok(());
        ui.columns(2, |columns| {
            let (left, right) = columns.split_at_mut(1);
            let ui = &mut left[0];
            let mut pick = None;
            if let Some(s) = app.project.stories.get(&self.chapter) {
                let ns = s["nodes"].as_array().map(Vec::as_slice).unwrap_or_default();
                let row_height = list_row_height(ui);
                let height = (ui.clip_rect().bottom() - ui.cursor().top()).clamp(86., 302.);
                let mut browse = egui::ScrollArea::vertical()
                    .id_salt(("browse", &self.chapter))
                    .max_height(height);
                if self.chapter == self.pane.chapter {
                    let anchor = ui.id().with(("pinned", &self.chapter));
                    let at = self.pane.position;
                    let changed = ui.data_mut(|d| {
                        let changed = d.get_temp::<usize>(anchor) != Some(at);
                        if changed {
                            d.insert_temp(anchor, at);
                        }
                        changed
                    });
                    if changed {
                        let offset = at as f32 * (row_height + ui.spacing().item_spacing.y)
                            - (height - row_height) * 0.5;
                        browse = browse.vertical_scroll_offset(offset.max(0.));
                    }
                }
                browse.show_rows(ui, row_height, ns.len(), |ui, rows| {
                    for i in rows {
                        let n = &ns[i];
                        let name = format!("{:02}  {}", i + 1, label(app, n));
                        if ui
                            .add_enabled(
                                !self.pane.dirty(),
                                egui::Button::selectable(
                                    self.chapter == self.pane.chapter
                                        && id(n) == id(&self.pane.original),
                                    name,
                                )
                                .truncate(),
                            )
                            .clicked()
                        {
                            pick = Some(i);
                        }
                    }
                });
            }
            if let Some(i) = pick {
                self.pin(&app.project, &self.chapter.clone(), i);
            }
            result = self.pane.row(app, &mut right[0]);
        });
        result
    }
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Compare {
    chapter: String,
    gate: String,
    shared: Pane,
    arms: [usize; 2],
    panes: [Pane; 2],
    #[serde(skip)]
    routes: [Vec<usize>; 2],
    #[serde(skip)]
    revision: Option<u64>,
    #[serde(skip)]
    join: Option<usize>,
}

fn trace(s: &Value, labels: &BTreeMap<&str, usize>, start: &str, stop: usize) -> Vec<usize> {
    let mut path = Vec::new();
    let mut seen = BTreeSet::from([stop]);
    let mut next = labels.get(start).copied();
    while let Some(index) = next {
        if !seen.insert(index) {
            break;
        }
        path.push(index);
        let destinations = lom_core::analysis::successors(s, index);
        next = if let [key] = destinations.as_slice() {
            labels.get(key.as_str()).copied()
        } else {
            None
        };
    }
    path
}
fn paired_routes(
    s: &Value,
    source: usize,
    left: &str,
    right: &str,
) -> ([Vec<usize>; 2], Option<usize>) {
    let labels = s["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(i, n)| (id(n), i))
        .collect::<BTreeMap<_, _>>();
    let mut paths = [
        trace(s, &labels, left, source),
        trace(s, &labels, right, source),
    ];
    let seen = paths[1].iter().copied().collect::<BTreeSet<_>>();
    let join = paths[0].iter().copied().find(|i| seen.contains(i));
    if let Some(goal) = join {
        for path in &mut paths {
            if let Some(end) = path.iter().position(|i| *i == goal) {
                path.truncate(end);
            }
        }
    }
    (paths, join)
}
enum SideAction {
    Preview(usize),
    Copy(usize, bool),
    Swap,
    Insert(usize),
}

fn swap_exits(
    story: &Value,
    source: usize,
    a: &flow_edit::Port,
    b: &flow_edit::Port,
) -> Result<Value> {
    ensure!(
        a.target != b.target,
        crate::i18n::key("authoring.split.same")
    );
    if story["nodes"][source]["type"] == "branch" && (a.path.is_empty() || b.path.is_empty()) {
        let (default, case) = if a.path.is_empty() { (a, b) } else { (b, a) };
        // Unmatched outcomes fall through to the next physical step. Give
        // only this entrance a zero-time continuation so existing jumps
        // into the former default route still play the original text.
        let (mut next, at) = flow_edit::splice(
            story,
            source,
            default,
            vec![json!({"type":"wait","seconds":0})],
        )?;
        next["nodes"][at]["goto"] = json!(case.target);
        flow_edit::redirect(&mut next, source, case, &default.target)?;
        return Ok(next);
    }
    let mut next = story.clone();
    flow_edit::redirect(&mut next, source, a, &b.target)?;
    flow_edit::redirect(&mut next, source, b, &a.target)?;
    Ok(next)
}

impl Compare {
    pub(super) fn dirty(&self) -> bool {
        self.shared.dirty() || self.panes.iter().any(Pane::dirty)
    }
    fn missing(&mut self, ui: &mut egui::Ui) {
        if !self.dirty() {
            ui.weak(crate::i18n::key("authoring.split.lost"));
            return;
        }
        ui.colored_label(
            ui.visuals().warn_fg_color,
            crate::i18n::key("authoring.split.orphan"),
        );
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(crate::i18n::key("authoring.split.copy_draft"))
                .clicked()
            {
                let rows: Vec<_> = std::iter::once(&self.shared)
                    .chain(self.panes.iter())
                    .filter(|p| p.dirty())
                    .map(|p| &p.draft)
                    .collect();
                ui.ctx().copy_text(json!(rows).to_string());
            }
            ui.menu_button(crate::i18n::key("authoring.split.reload"), |ui| {
                if ui
                    .button(crate::i18n::key("authoring.split.discard"))
                    .clicked()
                {
                    *self = Self::default();
                    ui.close();
                }
            });
        });
    }
    pub(super) fn recover(data: &Value) -> Option<Self> {
        let state: Self = serde_json::from_value(data.clone()).ok()?;
        if state.gate.is_empty()
            || state.arms[0] == state.arms[1]
            || !state.dirty()
            || state.chapter != state.shared.chapter
            || state.gate != id(&state.shared.original)
            || !state.shared.recoverable(true)
            || state
                .panes
                .iter()
                .any(|p| p.dirty() && (p.chapter != state.chapter || !p.recoverable(false)))
        {
            return None;
        }
        Some(state)
    }
    pub(super) fn use_current(&mut self, app: &App) -> Result<()> {
        ensure!(
            !self.shared.dirty() && !self.panes.iter().any(Pane::dirty),
            crate::i18n::key("authoring.split.dirty")
        );
        let gate = &app.story()["nodes"][app.selected];
        ensure!(
            flow_edit::ports(app.story(), app.selected).len() >= 2,
            crate::i18n::key("authoring.split.gate")
        );
        *self = Self {
            chapter: app.current.clone(),
            gate: id(gate).into(),
            arms: [0, 1],
            ..Default::default()
        };
        Ok(())
    }
    fn copy(
        &self,
        app: &mut App,
        which: usize,
        whole: bool,
        source: usize,
        ports: &[flow_edit::Port],
    ) -> Result<()> {
        let rows = if whole {
            self.routes[which].clone()
        } else {
            vec![
                locate(&app.project, &self.chapter, id(&self.panes[which].original))
                    .context(crate::i18n::key("authoring.split.pick"))?,
            ]
        };
        ensure!(!rows.is_empty(), crate::i18n::key("authoring.split.empty"));
        let mut block = vec![];
        for i in rows {
            block.extend(lab::fragment_content(app.story(), i, i)?);
        }
        let (next, _) =
            flow_edit::splice(app.story(), source, &ports[self.arms[1 - which]], block)?;
        app.apply_story_edit(next)?;
        message(app, crate::i18n::key("authoring.split.copied"));
        Ok(())
    }
    pub(super) fn show(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<()> {
        let dirty = self.shared.dirty() || self.panes.iter().any(Pane::dirty);
        if self.gate.is_empty() && flow_edit::ports(app.story(), app.selected).len() >= 2 {
            self.use_current(app)?;
        }
        if ui
            .horizontal_wrapped(|ui| {
                let pick = ui
                    .add_enabled(
                        !dirty,
                        egui::Button::new(crate::i18n::key("authoring.split.compare")),
                    )
                    .clicked();
                ui.small(crate::i18n::key("authoring.split.compare_hint"));
                if !self.gate.is_empty() {
                    ui.strong(format!("{}/{}", self.chapter, self.gate));
                }
                pick
            })
            .inner
        {
            self.use_current(app)?;
        }
        if self.gate.is_empty() {
            ui.label(crate::i18n::key("authoring.split.prompt"));
            return Ok(());
        }
        if self.chapter != app.current {
            if locate(&app.project, &self.chapter, &self.gate).is_none() {
                self.missing(ui);
                return Ok(());
            }
            if ui
                .button(crate::i18n::key("authoring.split.return"))
                .clicked()
            {
                go(app, &self.chapter, &self.gate);
            }
            return Ok(());
        }
        let source = if id(&app.story()["nodes"][self.shared.position]) == self.gate {
            self.shared.position
        } else if let Some(index) = locate(&app.project, &self.chapter, &self.gate) {
            index
        } else {
            self.missing(ui);
            return Ok(());
        };
        let gate = &app.story()["nodes"][source];
        if !self.shared.dirty() && self.shared.original != *gate {
            self.shared.load(&app.project, &self.chapter, source);
        }
        let compact = branch::GATES.contains(&kind(gate))
            && (kind(gate) != "branch" || gate["source"] == "multiple");
        if self.shared.dirty() && (!compact || kind(gate) != kind(&self.shared.original)) {
            self.missing(ui);
            return Ok(());
        }
        let heading = crate::i18n::message(
            "authoring.extra.common",
            &[
                ("v0", (app.catalog.node_label(gate)).to_string()),
                ("v1", (self.gate).to_string()),
            ],
        );
        let mut edit = None;
        egui::CollapsingHeader::new(heading)
            .default_open(self.shared.dirty())
            .show(ui, |ui| {
                if compact {
                    branch::condition(ui, &app.catalog, &mut self.shared.draft);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(
                                self.shared.dirty(),
                                chrome::primary(ui, crate::i18n::key("authoring.extra.apply")),
                            )
                            .clicked()
                        {
                            edit = Some(true);
                        }
                        if ui
                            .small_button(crate::i18n::key("authoring.split.reload"))
                            .clicked()
                        {
                            edit = Some(false);
                        }
                        if self.shared.dirty()
                            && ui
                                .small_button(crate::i18n::key("authoring.split.copy_draft"))
                                .clicked()
                        {
                            ui.ctx().copy_text(self.shared.draft.to_string());
                        }
                    });
                }
                if ui
                    .small_button(crate::i18n::key("authoring.split.locate"))
                    .clicked()
                {
                    go(app, &self.chapter, &self.gate);
                }
            });
        if let Some(apply) = edit {
            if apply {
                self.shared.commit(app)?;
            } else {
                self.shared.load(&app.project, &self.chapter, source);
            }
        }
        let ports = flow_edit::ports(app.story(), source);
        if ports.len() < 2 {
            if self.dirty() {
                self.missing(ui);
            } else {
                ui.label(crate::i18n::key("authoring.split.short"));
            }
            return Ok(());
        }
        if self.arms.iter().any(|i| *i >= ports.len()) {
            self.arms = [0, 1];
            self.revision = None;
        }
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            for side in 0..2 {
                ui.add_enabled_ui(!dirty, |ui| {
                    egui::ComboBox::from_id_salt(("arm", side))
                        .selected_text(short(&ports[self.arms[side]].label, 22))
                        .show_ui(ui, |ui| {
                            for (i, p) in ports.iter().enumerate() {
                                if i != self.arms[1 - side]
                                    && ui
                                        .selectable_value(
                                            &mut self.arms[side],
                                            i,
                                            format!("{} → {}", p.label, p.target),
                                        )
                                        .changed()
                                {
                                    self.revision = None;
                                    self.panes[side] = Pane::default();
                                }
                            }
                        });
                });
            }
            if ui
                .add_enabled(
                    !dirty,
                    egui::Button::new(crate::i18n::key("authoring.split.swap")),
                )
                .clicked()
            {
                action = Some(SideAction::Swap);
            }
        });
        if self.revision != Some(app.document_revision) {
            (self.routes, self.join) = paired_routes(
                app.story(),
                source,
                &ports[self.arms[0]].target,
                &ports[self.arms[1]].target,
            );
            self.revision = Some(app.document_revision);
            for side in 0..2 {
                let pane = &mut self.panes[side];
                if pane.dirty() {
                    continue;
                }
                if let Some(index) = self.routes[side]
                    .iter()
                    .copied()
                    .find(|i| id(&app.story()["nodes"][*i]) == id(&pane.original))
                    .or_else(|| self.routes[side].first().copied())
                {
                    pane.load(&app.project, &self.chapter, index);
                } else {
                    *pane = Pane::default();
                }
            }
        }
        if let Some(join) = self.join {
            ui.small(crate::i18n::message(
                "authoring.split.join",
                &[
                    ("v0", (join + 1).to_string()),
                    ("v1", (label(app, &app.story()["nodes"][join])).to_string()),
                ],
            ));
        }
        ui.columns(2, |cols| -> Result<()> {
            for side in 0..2 {
                cols[side]
                    .push_id(("side", side), |ui| -> Result<()> {
                        let pane = &mut self.panes[side];
                        let path = &self.routes[side];
                        ui.horizontal_wrapped(|ui| {
                            ui.strong(short(&ports[self.arms[side]].label, 22));
                            if ui
                                .small_button(crate::i18n::key("authoring.split.preview"))
                                .clicked()
                            {
                                action = Some(SideAction::Preview(side));
                            }
                            ui.add_enabled_ui(!dirty, |ui| {
                                if ui
                                    .small_button(crate::i18n::key("authoring.split.insert"))
                                    .clicked()
                                {
                                    action = Some(SideAction::Insert(side));
                                }
                                if !path.is_empty() {
                                    if ui
                                        .small_button(crate::i18n::key("authoring.split.copy"))
                                        .clicked()
                                    {
                                        action = Some(SideAction::Copy(side, false));
                                    }
                                    if ui
                                        .small_button(crate::i18n::key("authoring.split.all"))
                                        .clicked()
                                    {
                                        action = Some(SideAction::Copy(side, true));
                                    }
                                }
                            });
                        });
                        if path.is_empty() {
                            ui.small(crate::i18n::key("authoring.split.loop"));
                        }
                        let row_height = list_row_height(ui);
                        egui::ScrollArea::vertical()
                            .id_salt(("branch-list", side))
                            .max_height(128.)
                            .show_rows(ui, row_height, path.len(), |ui, range| {
                                for row in range {
                                    let i = path[row];
                                    let n = &app.story()["nodes"][i];
                                    let button = egui::Button::selectable(
                                        id(n) == id(&pane.original),
                                        format!("{:02}  {}", i + 1, label(app, n)),
                                    )
                                    .truncate();
                                    if ui.add_enabled(!pane.dirty(), button).clicked() {
                                        pane.load(&app.project, &self.chapter, i);
                                    }
                                }
                            });
                        pane.row(app, ui)
                    })
                    .inner?;
            }
            Ok(())
        })?;
        match action {
            Some(SideAction::Preview(i)) => {
                let target = &ports[self.arms[i]].target;
                ensure!(
                    go(app, &self.chapter, target),
                    crate::i18n::key("authoring.split.preview_lost")
                );
                app.view = View::Stage;
                app.preview.choose_route(
                    &app.project.stories[&self.chapter],
                    app.document_revision,
                    &self.gate,
                    Some(target),
                );
                app.preview.prefer_incoming(
                    &app.project.stories[&self.chapter],
                    app.document_revision,
                    &self.gate,
                    target,
                );
                app.toggle_preview();
            }
            Some(SideAction::Swap) => {
                let (a, b) = (&ports[self.arms[0]], &ports[self.arms[1]]);
                let next = swap_exits(app.story(), source, a, b)?;
                app.apply_story_edit(next)?;
                message(app, crate::i18n::key("authoring.split.swapped"));
            }
            Some(SideAction::Copy(i, all)) => self.copy(app, i, all, source, &ports)?,
            Some(SideAction::Insert(side)) => {
                let (next, index) = flow_edit::splice(
                    app.story(),
                    source,
                    &ports[self.arms[side]],
                    vec![json!({"type":"say","mode":"narrative","text":"……"})],
                )?;
                app.apply_story_edit(next)?;
                self.panes[side].load(&app.project, &self.chapter, index);
            }
            None => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> App {
        let mut app = super::super::tests::app(&egui::Context::default());
        let mut p = app.project.clone();
        let s = p.stories.get_mut("main").unwrap();
        s["start"] = json!("pick");
        s["nodes"] = json!([
            {"id":"pick","type":"choice","dialog":"Options","options":[{"text":"左","goto":"l"},{"text":"右","goto":"r"}]},
            {"id":"l","type":"say","mode":"narrative","text":"左边","goto":"end1"},
            {"id":"r","type":"say","mode":"narrative","text":"右边","goto":"end1"},
            {"id":"end1","type":"end"}
        ]);
        app.install(p);
        app.select_step(0, false, false);
        let dock = &mut app.authoring_lab;
        dock.split.pin(&app.project, "main", 1);
        dock.split.pane.draft["text"] = json!("左边的修改");
        dock.branch.compare = Compare {
            chapter: "main".into(),
            gate: "pick".into(),
            arms: [0, 1],
            ..Default::default()
        };
        let compare = &mut dock.branch.compare;
        compare.shared.load(&app.project, "main", 0);
        compare.shared.draft["options"][0]["text"] = json!("向左");
        compare.panes[1].load(&app.project, "main", 2);
        compare.panes[1].draft["text"] = json!("右边的修改");
        app
    }

    #[test]
    fn drafts_recover_independently_without_overwriting_concurrent_edits() {
        let mut app = fixture();
        assert!(app.has_dev_draft());
        assert!(!app.dev_ready_to_write());
        let drafts = app.authoring_recovery();
        assert!(drafts["compare"].get("routes").is_none());
        app.authoring_lab = AuthoringLab::default();
        assert!(app.authoring_recovery().is_null());
        app.restore_authoring(&drafts);
        assert_eq!(app.authoring_recovery(), drafts);
        app.authoring_lab.split.pin(&app.project, "main", 2);
        assert_eq!(app.authoring_lab.split.node, "l");
        let mut doc = app.story().clone();
        doc["nodes"][1]["text"] = json!("别人修改的版本");
        app.apply_story_edit(doc).unwrap();
        let mut dock = std::mem::take(&mut app.authoring_lab);
        assert!(dock.split.pane.commit(&mut app).is_err());
        assert!(dock.split.dirty());
        assert_eq!(app.story()["nodes"][1]["text"], "别人修改的版本");
        app.undo();
        dock.split.pane.commit(&mut app).unwrap();
        assert!(!dock.split.dirty());
        assert_eq!(app.story()["nodes"][1]["text"], "左边的修改");
        app.authoring_lab = dock;
        assert!(!app.dev_ready_to_write());
        assert_eq!(app.authoring_lab.branch.mode, 1);
        let mut dock = std::mem::take(&mut app.authoring_lab);
        dock.branch.compare.shared.commit(&mut app).unwrap();
        dock.branch.compare.panes[1].commit(&mut app).unwrap();
        app.authoring_lab = dock;
        assert!(app.dev_ready_to_write());
        assert!(app.authoring_recovery().is_null());
        let saved = app.story().clone();
        assert_eq!(saved["nodes"][0]["options"][0]["text"], "向左");
        assert_eq!(saved["nodes"][2]["text"], "右边的修改");
        app.undo();
        assert_eq!(app.story()["nodes"][2]["text"], "右边");
        app.redo();
        assert_eq!(app.story(), &saved);
    }

    #[test]
    fn draft_recovery_refuses_cross_project_or_hidden_script_and_route_edits() {
        let mut app = fixture();
        let original = app.story().clone();
        let mut drafts = app.authoring_recovery();
        app.authoring_lab = AuthoringLab::default();
        let mut other = drafts.clone();
        other["campaign"] = json!("other");
        app.restore_authoring(&other);
        assert!(!app.has_authoring_draft());
        drafts["split"]["pane"]["draft"]["type"] = json!("raw");
        drafts["split"]["pane"]["draft"]["code"] = json!("return");
        drafts["compare"]["shared"]["draft"]["options"][0]["goto"] = json!("r");
        app.restore_authoring(&drafts);
        assert!(!app.has_authoring_draft());
        assert_eq!(app.story(), &original);
    }
    #[test]
    fn swapping_fallthrough_keeps_the_old_text_and_its_other_entrances() {
        let mut app = fixture();
        app.authoring_lab = AuthoringLab::default();
        let mut story = app.story().clone();
        story["nodes"][0] = json!({"id":"pick","type":"branch","source":"mod","flag":"mark",
            "cases":[{"value":1,"goto":"r"}]});
        app.apply_story_edit(story.clone()).unwrap();
        let ports = flow_edit::ports(&story, 0);
        assert_eq!(ports.len(), 2);
        for (a, b) in [(0, 1), (1, 0)] {
            let next = swap_exits(&story, 0, &ports[a], &ports[b]).unwrap();
            assert_eq!(next["nodes"][0]["cases"][0]["goto"], "l");
            assert_eq!(next["nodes"][1]["type"], "wait");
            assert_eq!(next["nodes"][1]["seconds"], 0);
            assert_eq!(next["nodes"][1]["goto"], "r");
            assert_eq!(
                &next["nodes"].as_array().unwrap()[2..],
                &story["nodes"].as_array().unwrap()[1..]
            );
            app.apply_story_edit(next.clone()).unwrap();
            app.undo();
            assert_eq!(app.story(), &story);
            app.redo();
            assert_eq!(app.story(), &next);
            app.undo();
        }
    }

    #[test]
    fn route_columns_stop_before_merge_and_at_cycles() {
        let story = json!({"nodes":[
            {"id":"p","type":"choice"},{"id":"a","type":"wait","goto":"x"},
            {"id":"b","type":"wait","goto":"x"},{"id":"x","type":"wait","goto":"x"}
        ]});
        assert_eq!(
            paired_routes(&story, 0, "a", "b"),
            ([vec![1], vec![2]], Some(3))
        );
        assert_eq!(
            paired_routes(&story, 0, "x", "x"),
            ([vec![], vec![]], Some(3))
        );
        assert_eq!(
            paired_routes(&story, 0, "p", "a"),
            ([vec![], vec![1, 3]], None)
        );
    }
}
