//! Chapter-scoped workspaces. A proposal can only be applied to the revision it
//! was prepared against. All commits use the editor's ordinary undo mechanism.
pub(super) mod checks;
mod live;
mod manuscript;
mod presets;
mod reading;
mod reference;
mod retest;
mod rhythm;
mod screening;
#[cfg(test)]
mod tests;
use super::*;
use crate::i18n::key;
use crate::shell::studio::tool_tab;
use anyhow::{ensure, Result};
pub(super) use reference::References;
use unicode_segmentation::UnicodeSegmentation;

fn t(id: &str) -> String {
    key(&format!("desk.{id}"))
}
fn field<'a>(n: &'a Value, k: &str) -> &'a str {
    n[k].as_str().unwrap_or("")
}
fn nodes(s: &Value) -> &[Value] {
    s["nodes"].as_array().map(Vec::as_slice).unwrap_or_default()
}
fn mark(chapter: &str, n: &Value) -> Action {
    Action::Locate(chapter.to_owned(), field(n, "id").to_owned())
}
fn label(p: &Project, n: &Value) -> String {
    recordings::who(p, n)
}
fn duration(seconds: f64) -> String {
    let n = seconds.round().max(0.) as u64;
    format!("{:02}:{:02}", n / 60, n % 60)
}
fn scroll(ui: &mut egui::Ui, ratio: f32, body: impl FnOnce(&mut egui::Ui)) {
    egui::ScrollArea::vertical()
        .id_salt(ui.next_auto_id())
        .max_height(ui.ctx().content_rect().height() * ratio)
        .auto_shrink([false, true])
        .show(ui, body);
}
fn save_text(text: &str, filename: &str) -> Result<()> {
    if let Some(path) = crate::file_dialog::at(None)
        .set_file_name(filename)
        .save_file()
    {
        lom_core::project::atomic_write(&path, text.as_bytes())?;
    }
    Ok(())
}
enum Action {
    Stay,
    Close,
    Apply(Value),
    Locate(String, String),
    Bookmark(lom_core::story_bookmarks::Bookmark),
}
trait Panel {
    fn suspend(&mut self) {}
    fn clean(&self) -> bool {
        false
    }
    fn pending(&self) -> bool {
        false
    }
    fn draw(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<Action>;
}

pub(super) struct Window {
    chapter: String,
    rev: u64,
    kind: String,
    step: usize,
    error: Option<String>,
    page: Box<dyn Panel>,
}
const GROUPS: &[(&str, &[&str])] = &[
    ("writing", &["revision", "variants", "cast", "length"]),
    (
        "source_group",
        &["source", "voice_ref", "places", "compare", "return_check"],
    ),
    ("directing", &["live", "rhythm", "presets"]),
    ("qa", &["screen", "retest", "checks", "sync"]),
];
pub(super) fn known(s: &str) -> bool {
    GROUPS.iter().any(|(_, kinds)| kinds.contains(&s))
}
// Reserve the full hover width. The handle should be visible at rest
// without covering the last control or moving it on hover.
pub(super) fn tool_scrollbars(style: &mut egui::Style) {
    style.spacing.scroll = egui::style::ScrollStyle {
        bar_width: 7.,
        floating_allocated_width: 10.,
        floating_width: 4.,
        dormant_handle_opacity: 0.36,
        active_handle_opacity: 0.50,
        interact_handle_opacity: 0.78,
        ..egui::style::ScrollStyle::floating()
    };
}
/// The document stays unframed. Keep input edges visible at rest,
/// including in themes whose normal button fill is almost the window color.
pub(super) fn tool_controls(ui: &mut egui::Ui) {
    tool_scrollbars(ui.style_mut());
    let accent = shell::accent_for(ui.ctx());
    // egui also hits the nearest button just outside its rectangle.
    // Keep a neutral gap between adjacent controls at the current scale.
    let reach = 2. * ui.ctx().style().interaction.interact_radius;
    ui.spacing_mut().item_spacing = Vec2::new((reach + 4.).max(12.), (reach + 2.).max(8.));
    ui.spacing_mut().button_padding = Vec2::new(10., 5.);
    let v = ui.visuals_mut();
    let edge = v
        .window_fill
        .lerp_to_gamma(v.text_color(), if v.dark_mode { 0.45 } else { 0.32 });
    v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, edge);
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, accent);
    v.widgets.noninteractive.bg_stroke =
        egui::Stroke::new(1.0_f32, v.window_fill.lerp_to_gamma(edge, 0.55));
}
/// Preserve the text caret, slider and timeline cursors. Only enabled
/// click targets should show a pointing hand.
pub(super) fn tool_cursor(ctx: &egui::Context) {
    if ctx.output(|o| o.cursor_icon != egui::CursorIcon::Default) {
        return;
    }
    let hovered = ctx.interaction_snapshot(|i| i.hovered.clone());
    if hovered.iter().any(|id| {
        ctx.read_response(*id).is_some_and(|r| {
            r.enabled() && r.hovered() && r.sense.senses_click() && !r.sense.senses_drag()
        })
    }) {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}
/// Dense results use a single divider and a leading chevron, so an entire
/// row reads as one target without drawing a stack of outlined cards.
pub(super) fn list_row(
    ui: &mut egui::Ui,
    size: Vec2,
    selected: bool,
    text: String,
) -> egui::Response {
    let response = ui
        .allocate_ui_with_layout(
            size,
            egui::Layout::top_down_justified(egui::Align::Min),
            |ui| {
                ui.add(
                    egui::Button::selectable(selected, format!("›   {text}"))
                        .min_size(size)
                        .truncate(),
                )
            },
        )
        .inner;
    if ui.is_rect_visible(response.rect) {
        ui.painter().hline(
            response.rect.x_range(),
            response.rect.bottom() + ui.spacing().item_spacing.y * 0.5,
            ui.visuals().widgets.noninteractive.bg_stroke,
        );
    }
    response
}
fn primary(ui: &egui::Ui, name: &str) -> egui::Button<'static> {
    shell::studio::play_button(ui.ctx(), t(name))
}
struct Explanation(String);
impl Panel for Explanation {
    fn draw(&mut self, _: &mut App, ui: &mut egui::Ui) -> Result<Action> {
        ui.label(&self.0);
        Ok(Action::Stay)
    }
}
impl App {
    pub(super) fn desk_menu(&mut self, ui: &mut egui::Ui) {
        for &(group, kinds) in GROUPS {
            ui.menu_button(t(group), |ui| {
                for &kind in kinds {
                    if ui.button(t(kind)).clicked() {
                        ui.close();
                        self.open_desk(kind);
                    }
                }
            });
        }
        ui.separator();
    }
    pub(super) fn desk_pending(&self) -> bool {
        self.desk.as_ref().is_some_and(|w| w.page.pending())
    }
    pub(super) fn suspend_desk(&mut self) {
        if let Some(window) = &mut self.desk {
            window.page.suspend();
        }
    }
    pub(super) fn clean_screening(&self) -> bool {
        self.desk.as_ref().is_some_and(|w| {
            w.page.clean() && w.rev == self.document_revision && w.chapter == self.current
        })
    }
    pub(super) fn leave_desk(&mut self) {
        self.movie.dismiss();
        if self.desk.take().is_some() {
            self.audio.stop();
        }
    }
    pub(super) fn open_desk(&mut self, kind: &str) {
        self.movie.dismiss();
        self.sync_preview_selection();
        self.track();
        self.flush();
        self.stop_preview();
        self.audio.stop();
        let page: Result<Box<dyn Panel>> = (|| -> Result<Box<dyn Panel>> {
            Ok(match kind {
                "retest" => Box::new(retest::Retest::default()),
                "checks" => Box::new(checks::Checks::new(self)),
                "revision" => Box::new(manuscript::Revision::new(self)?),
                "variants" => Box::new(manuscript::Variants::new(self)?),
                "cast" => Box::new(reading::Cast::new(self)),
                "length" => Box::new(reading::Lengths::new(self)),
                "live" => Box::new(live::Live::new(self)?),
                "source" | "voice_ref" | "places" => Box::new(reference::Browse::new(self, kind)),
                "compare" | "screen" => Box::new(screening::Cinema::new(self, kind == "compare")?),
                "return_check" => Box::new(screening::Return::new(self)?),
                "presets" => Box::new(presets::Library::new(self)?),
                "rhythm" | "sync" => Box::new(rhythm::Rhythm::new(self, kind == "rhythm")?),
                _ => anyhow::bail!("{}", t("unknown")),
            })
        })();
        self.desk = Some(Window {
            chapter: self.current.clone(),
            rev: self.document_revision,
            page: page.unwrap_or_else(|e| Box::new(Explanation(crate::error_ui::capture(e)))),
            kind: kind.into(),
            step: self.selected,
            error: None,
        });
    }
    pub(super) fn desk_body(&mut self, ctx: &egui::Context) {
        let clean = self.clean_screening();
        let Some(mut window) = self.desk.take() else {
            return;
        };
        let mut action = Action::Stay;
        let mut reload = false;
        let background = if clean {
            Color32::BLACK
        } else {
            ctx.style().visuals.window_fill
        };
        let margin = if clean {
            egui::Margin::ZERO
        } else {
            egui::Margin::symmetric(24, 15)
        };
        let surface = egui::Frame::NONE.fill(background).inner_margin(margin);
        let back = !egui::Popup::is_any_open(ctx)
            && self.error.is_none()
            && self.pending.is_none()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        egui::CentralPanel::default()
            .frame(surface)
            .show(ctx, |ui| {
                if clean {
                    match window.page.draw(self, ui) {
                        Ok(out) => action = out,
                        Err(e) => {
                            self.error = Some(crate::error_ui::capture(e));
                            action = Action::Close;
                        }
                    }
                    return;
                }
                tool_controls(ui);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(format!("← {}", t("back")))
                        .on_hover_text("Esc")
                        .clicked()
                    {
                        action = Action::Close;
                    }
                    ui.separator();
                    ui.strong(t(match window.kind.as_str() {
                        "source" | "voice_ref" | "places" => "source_group",
                        "rhythm" | "sync" => "beat_group",
                        kind => kind,
                    }));
                    ui.weak(short(
                        self.story()["title"].as_str().unwrap_or(&window.chapter),
                        32,
                    ));
                });
                ui.separator();
                if window.rev != self.document_revision
                    || window.chapter != self.current
                    || window.step != self.selected
                {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(ui.visuals().warn_fg_color, key("writing.changed"));
                        reload = ui.button(t("reread")).clicked();
                    });
                    return;
                }
                ui.push_id(("desk", &window.kind, &window.chapter, window.step), |ui| {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            match window.page.draw(self, ui) {
                                Ok(out) => {
                                    if !matches!(action, Action::Close) {
                                        action = out
                                    }
                                }
                                Err(e) => window.error = Some(crate::error_ui::capture(e)),
                            }
                            if let Some(error) = window.error.as_ref() {
                                let mut dismiss = false;
                                ui.horizontal_wrapped(|ui| {
                                    if ui.small_button("×").clicked() {
                                        dismiss = true
                                    }
                                    ui.colored_label(
                                        ui.visuals().error_fg_color,
                                        short(error, 160),
                                    )
                                    .on_hover_text(error);
                                });
                                if dismiss {
                                    window.error = None;
                                }
                            }
                        });
                });
            });
        tool_cursor(ctx);
        if back {
            self.audio.stop();
            return;
        }
        if reload {
            self.open_desk(&window.kind);
            return;
        }
        match action {
            Action::Stay => self.desk = Some(window),
            Action::Close => self.audio.stop(),
            Action::Apply(story) => {
                if let Err(e) = self.apply_story_edit(story) {
                    window.error = Some(crate::error_ui::capture(e));
                    self.desk = Some(window);
                } else {
                    self.audio.stop();
                    self.status = t("applied");
                }
            }
            Action::Bookmark(b) => {
                self.audio.stop();
                self.open_story_bookmark(b, ctx);
            }
            Action::Locate(chapter, node) => {
                self.audio.stop();
                self.go_to_problem(
                    ctx,
                    crate::error_location::Destination::Story(chapter, Some(node)),
                );
            }
        }
    }
}

/// Place an ordinary presentation block on every incoming edge of the
/// destination. Keep original statements and segment boundaries addressable.
pub(super) fn insert_before(s: &mut Value, at: usize, mut block: Vec<Value>) -> Result<()> {
    if block.is_empty() {
        return Ok(());
    }
    let dest = field(&s["nodes"][at], "id").to_owned();
    ensure!(!dest.is_empty(), "{}", key("context.missing"));
    let mut ids = nodes(s).iter().map(|n| field(n, "id").to_owned()).collect();
    let names: Vec<_> = block
        .iter()
        .map(|_| dialogue_tools::new_id(&mut ids, "act"))
        .collect();
    let first = names[0].clone();
    for (i, n) in block.iter_mut().enumerate() {
        n["id"] = json!(names[i]);
        n["goto"] = json!(names.get(i + 1).unwrap_or(&dest));
    }
    let segment = original_context::entry(s, at);
    if let Some(head) = segment {
        let m = &s["nodes"][head]["_editor"]["segment"];
        ensure!(m.get("entry").is_none(), "{}", key("context.changed_gate"));
    }
    original_context::redirect_all(s, &BTreeMap::from([(dest.clone(), first.clone())]), None)?;
    if let Some(head) = segment {
        let editor = &mut s["nodes"][head]["_editor"];
        let members = editor["segment"]["members"]
            .as_array_mut()
            .context(key("context.missing"))?;
        let index = members
            .iter()
            .position(|v| v == &dest)
            .context(key("context.missing"))?;
        members.splice(index..index, names.into_iter().map(Value::from));
        if head == at {
            block[0]["_editor"]["segment"] =
                editor.as_object_mut().unwrap().remove("segment").unwrap();
        }
    }
    for g in s
        .get_mut("_editor")
        .and_then(|e| e.get_mut("sections"))
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        if g["start"] == dest {
            g["start"] = json!(first);
        }
    }
    s["nodes"]
        .as_array_mut()
        .context(key("context.missing"))?
        .splice(at..at, block);
    Ok(())
}
