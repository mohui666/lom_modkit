//! Visible thumbnails share the stage's asset loader, with a separate size key.
//! A single player is dedicated to list auditions, never the story mixer.
use super::*;
use crate::{audio::Player, i18n::key, preview::Preview};
use lom_core::project::Project;

#[derive(Clone)]
struct Image {
    layer: egui::LayerId,
    clip: egui::Rect,
    rect: egui::Rect,
    id: String,
    face: Option<String>,
    icon: bool,
}
#[derive(Default, Clone)]
struct Batch {
    images: Vec<Image>,
    sound_open: bool,
    play: Option<(String, String)>,
}
#[derive(Default, Clone)]
struct Feedback {
    state: String,
}
#[derive(Default)]
pub(crate) struct Gallery {
    audio: Player,
    name: String,
    error: Option<String>,
}
fn batch() -> egui::Id {
    egui::Id::new("visible-resources")
}
fn enabled_id() -> egui::Id {
    egui::Id::new("resource-workspace")
}
pub(super) fn enabled(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(enabled_id()).unwrap_or(false))
}
// Only rows referring to one specific actor have a portrait. Avoid carrying
// stale character fields from a narration or a global action into the list.
pub(crate) fn step_face(n: &Value) -> Option<(&str, &str)> {
    let id = n["character"].as_str()?.trim();
    if id.is_empty() {
        return None;
    }
    let kind = n["type"].as_str()?;
    let actor = match kind {
        "say" if matches!(n["mode"].as_str(), Some("character" | "think") | None) => id,
        "show" if id == "player" && n["appearance"] == "beautified" => "player_beautified",
        "intro" if n["intro_source"] != "custom" => id,
        "dim" if n["all"] != true => id,
        "render_priority" if n["target"] == "character" => id,
        "show" | "move" | "portrait" | "hide" | "face" | "rotate" | "offset" | "shock"
        | "focus" | "mood" | "character_title" | "character_profile" | "affinity"
        | "affinity_check" | "combat" => id,
        _ => return None,
    };
    let face = n["portrait"]
        .as_str()
        .filter(|p| !p.is_empty())
        .unwrap_or("normal");
    Some((actor, face))
}

pub(crate) fn step_avatar(
    ui: &mut Ui,
    n: &Value,
    size: egui::Vec2,
    sense: egui::Sense,
) -> Option<egui::Response> {
    let (id, face) = step_face(n)?;
    let (slot, mut response) = ui.allocate_exact_size(size, sense);
    let rect = egui::Rect::from_center_size(slot.center(), egui::Vec2::splat(size.min_elem()));
    thumbnail(ui, rect, id, Some(face), true);
    if sense.senses_click() {
        response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    Some(response)
}

pub(crate) fn thumbnail(ui: &Ui, rect: egui::Rect, id: &str, portrait: Option<&str>, icon: bool) {
    if !ui.is_rect_visible(rect) || id.is_empty() {
        return;
    }
    ui.painter()
        .rect_filled(rect, 3, ui.visuals().extreme_bg_color);
    let layer = ui.layer_id();
    let clip = ui.clip_rect();
    ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<Batch>(batch())
            .images
            .push(Image {
                layer,
                rect,
                clip,
                id: id.into(),
                face: portrait.map(str::to_string),
                icon,
            });
    });
}
pub(super) fn sound_list(ui: &mut Ui) {
    let state = ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<Batch>(batch()).sound_open = true;
        d.get_temp::<Feedback>(batch()).unwrap_or_default().state
    });
    if !state.is_empty() {
        ui.add(egui::Label::new(&state).truncate())
            .on_hover_text(state);
    }
}
pub(super) fn audition(ui: &Ui, node: &Value, id: &str) {
    let kind = if node["type"] == "music" {
        "music"
    } else if node["kind"] == "env" {
        "env"
    } else {
        "sound"
    };
    ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<Batch>(batch()).play = Some((kind.into(), id.into()))
    });
    ui.ctx().request_repaint();
}
impl Gallery {
    pub(crate) fn stop(&mut self) {
        self.audio.stop();
        self.name.clear();
        self.error = None;
    }
    pub(crate) fn begin(&mut self, ctx: &egui::Context) {
        if let Err(e) = self.audio.update() {
            self.error = Some(crate::error_ui::capture(e));
        }
        let state = if let Some(e) = &self.error {
            e.clone()
        } else if self.name.is_empty() {
            String::new()
        } else {
            let k = if self.audio.preparing() {
                "editor.audio.preparing"
            } else if self.audio.playing() {
                "grid.playing"
            } else {
                "grid.ended"
            };
            format!("{} · {}", self.name, key(k))
        };
        ctx.data_mut(|d| {
            d.insert_temp(batch(), Batch::default());
            d.insert_temp(batch(), Feedback { state });
            d.insert_temp(enabled_id(), true);
        });
    }
    pub(crate) fn finish(
        &mut self,
        ctx: &egui::Context,
        preview: &mut Preview,
        p: &Project,
        game: &std::path::Path,
        playing: bool,
    ) {
        let events = ctx
            .data_mut(|d| d.remove_temp::<Batch>(batch()))
            .unwrap_or_default();
        for image in events.images {
            let Some((tex, mut uv)) = preview.thumbnail(ctx, p, &image.id, image.face.as_deref())
            else {
                if image.icon && image.face.is_some() {
                    let painter = ctx
                        .layer_painter(image.layer)
                        .with_clip_rect(image.clip.intersect(image.rect));
                    crate::shell::studio::icon(
                        &painter,
                        image.rect.center(),
                        "character",
                        ctx.style().visuals.weak_text_color(),
                    );
                }
                continue;
            };
            let px = tex.size_vec2();
            if image.icon {
                let height = (uv.width() * px.x / px.y)
                    .min(uv.height())
                    .min(uv.height() * 0.50);
                let width = (height * px.y / px.x).min(uv.width());
                uv = egui::Rect::from_center_size(
                    egui::pos2(uv.center().x, uv.top() + height * 0.5),
                    egui::vec2(width, height),
                );
            }
            let ratio = (uv.size() * px).max(egui::Vec2::splat(0.01));
            let scale = (image.rect.width() / ratio.x).min(image.rect.height() / ratio.y);
            let dest = egui::Rect::from_center_size(image.rect.center(), ratio * scale);
            ctx.layer_painter(image.layer)
                .with_clip_rect(image.clip.intersect(image.rect))
                .image(tex.id(), dest, uv, egui::Color32::WHITE);
        }
        if !events.sound_open || playing {
            if !self.name.is_empty() {
                self.stop();
            }
            return;
        }
        if let Some((kind, name)) = events.play {
            // Killing and joining the decoder before starting the next one
            // keeps an older, slow preparation from reclaiming the player.
            self.stop();
            self.name = name.clone();
            let result = (|| -> anyhow::Result<()> {
                if name.starts_with("user:") {
                    self.audio.play_content(p, &name)
                } else {
                    self.audio.play_official(
                        game,
                        &kind,
                        &name,
                        &crate::components::extractor()?,
                        &crate::components::decoder()?,
                    )
                }
            })();
            if let Err(e) = result {
                self.error = Some(crate::error_ui::capture(e));
            }
        }
        if self.audio.playing() || self.audio.preparing() {
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        }
    }
}
fn stage_key() -> egui::Id {
    egui::Id::new("active-character-snapshot")
}
pub(crate) fn set_stage(ctx: &egui::Context, actors: &Value) {
    ctx.data_mut(|d| d.insert_temp(stage_key(), actors.clone()));
}
pub(super) fn actors(ctx: &egui::Context) -> Value {
    ctx.data(|d| d.get_temp(stage_key()).unwrap_or(Value::Null))
}
pub(super) fn place(id: &str, label: &str) -> Option<String> {
    // Group only explicit time/weather suffixes. Do not merge numbered
    // locations or assume that identical translated labels are the same set.
    let raw = if id.starts_with("user:") {
        label
    } else {
        lom_core::validate::editor_data()["views"]
            .as_array()?
            .iter()
            .find(|v| v["id"] == id)?["name"]
            .as_str()?
    };
    let (base, suffix) = raw.rsplit_once(['_', '·', '-'])?;
    let base = base.trim();
    if base.is_empty()
        || !matches!(
            suffix.trim(),
            "白天"
                | "早上"
                | "黃昏"
                | "黄昏"
                | "夜晚"
                | "雨天"
                | "夜雨"
                | "白昼"
                | "日景"
                | "夜景"
                | "雨景"
                | "日"
                | "夜"
                | "雨"
                | "晴天"
                | "陰天"
                | "阴天"
        )
    {
        return None;
    }
    Some(base.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn character_steps_share_dialogue_portraits_and_respect_the_selected_face() {
        for kind in [
            "show",
            "say",
            "move",
            "face",
            "offset",
            "rotate",
            "hide",
            "focus",
            "shock",
            "mood",
            "dim",
            "character_title",
            "character_profile",
            "intro",
            "affinity",
            "affinity_check",
            "combat",
        ] {
            let node = json!({"type":kind,"character":"user:lin"});
            assert_eq!(step_face(&node), Some(("user:lin", "normal")), "{kind}");
        }
        let player =
            json!({"type":"show","character":"player","appearance":"beautified","portrait":"shy"});
        assert_eq!(step_face(&player), Some(("player_beautified", "shy")));
        let change = json!({"type":"portrait","character":"player","portrait":"angry1"});
        assert_eq!(step_face(&change), Some(("player", "angry1")));
        let priority = json!({"type":"render_priority","target":"character","character":"player"});
        assert_eq!(step_face(&priority), Some(("player", "normal")));
    }

    #[test]
    fn global_and_anonymous_steps_never_borrow_a_stale_avatar() {
        for node in [
            json!({"type":"say","mode":"offscreen","character":"player"}),
            json!({"type":"say","mode":"narrative","character":"player"}),
            json!({"type":"say","mode":"center2","character":"player"}),
            json!({"type":"dim","all":true,"character":"player"}),
            json!({"type":"hide_all","character":"player"}),
            json!({"type":"intro","intro_source":"custom","character":"player"}),
            json!({"type":"render_priority","target":"effect","character":"player"}),
            json!({"type":"show","character":"  "}),
            json!({"type":"shock"}),
            json!({"type":"music","character":"player"}),
        ] {
            assert_eq!(step_face(&node), None, "{node}");
        }
    }

    #[test]
    fn weather_group_requires_an_explicit_label_and_unknown_views_are_still_available() {
        for id in ["temple_day", "temple_night", "temple_night_rainy"] {
            assert_eq!(place(id, "").as_deref(), Some("破廟"));
        }
        assert_eq!(
            place("user:one", "廊下_夜景"),
            place("user:two", "廊下_日景")
        );
        assert_ne!(
            place("user:one", "廊下_夜景"),
            place("user:two", "廊下2_日景")
        );
        assert!(place("user:other", "廊下手绘").is_none());
        assert!(place("white", "").is_none());
    }
    #[test]
    fn rapid_list_auditions_keep_only_last_pending_request() {
        let mut g = Gallery::default();
        let ctx = egui::Context::default();
        g.begin(&ctx);
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default()
                .show(ctx, |ui| {
                    sound_list(ui);
                    for name in ["rain1", "rain2", "rain3"] {
                        audition(ui, &json!({"type":"sound","kind":"env"}), name);
                    }
                })
                .inner
        });
        let b = ctx.data(|d| d.get_temp::<Batch>(batch())).unwrap();
        assert_eq!(b.play, Some(("env".into(), "rain3".into())));
        g.begin(&ctx);
        assert!(
            !ctx.data(|d| d.get_temp::<Batch>(batch()))
                .unwrap()
                .sound_open
        );
    }
}
