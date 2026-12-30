//! Build the author-selected route in a draft, then commit it in one undo step.
use crate::i18n::{key, locale, tr};
use eframe::egui::{self, pos2, vec2, Color32, Pos2, Rect, Ui};
use lom_core::validate::{march_graph, march_path, march_points, resolved_march_path};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, OnceLock},
};

// Only named StoryMap points have place aliases. Home is the 唐門 map label.
fn place(id: &str) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match id {
        "Home" => ("唐门", "唐門", "tangmen tm"),
        "A" => ("江陵", "江陵", "jiangling jl"),
        "B" => ("锦香宫", "錦香宮", "jinxianggong jxg"),
        "C" => ("点苍", "點蒼", "diancang dc"),
        "D" => ("青城", "青城", "qingcheng qc"),
        "E" => ("雪山", "雪山", "xueshan xs"),
        "F" => ("崆峒", "崆峒", "kongtong kt"),
        "H" => ("六道峡", "六道峽", "liudaoxia ldx"),
        "K2" => ("卧云岗", "臥雲崗", "woyungang wyg"),
        "L" => ("襄阳", "襄陽", "xiangyang xy"),
        _ => return None,
    })
}
fn name(id: &str) -> Option<&'static str> {
    place(id).map(|(s, t, _)| if locale() == "chs" { s } else { t })
}
pub fn label(id: &str) -> String {
    name(id).map_or_else(|| id.to_owned(), |n| format!("{n} · {id}"))
}
pub fn matches(id: &str, query: &str) -> bool {
    let aliases = place(id).map_or_else(String::new, |(a, b, c)| format!("{a} {b} {c}"));
    crate::forms::resource_matches(id, &aliases, query)
}

struct Art {
    texture: egui::TextureHandle,
    points: BTreeMap<String, [f32; 2]>,
}
type Cache = Arc<OnceLock<Result<Art, String>>>;
fn load(ui: &Ui, game: PathBuf) -> Cache {
    let id = egui::Id::new(("march.art", &game));
    if let Some(cache) = ui.data(|d| d.get_temp::<Cache>(id)) {
        return cache;
    }
    let cache = Cache::default();
    let result = cache.clone();
    let ctx = ui.ctx().clone();
    std::thread::spawn(move || {
        let read = || -> anyhow::Result<Art> {
            let game = if game.as_os_str().is_empty() {
                lom_core::game_discovery::reference_games()?
                    .into_iter()
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("请先设置游戏目录"))?
            } else {
                game
            };
            let map = lom_core::game_assets::march_map(&game)?;
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [map.image.width() as _, map.image.height() as _],
                map.image.as_raw(),
            );
            let texture = ctx.load_texture("march.background", image, egui::TextureOptions::LINEAR);
            Ok(Art {
                texture,
                points: map.points,
            })
        };
        let _ = result.set(read().map_err(|e| format!("{e:#}")));
        ctx.request_repaint();
    });
    ui.data_mut(|d| d.insert_temp(id, cache.clone()));
    cache
}

#[derive(Clone, Default)]
struct Draft {
    stops: Vec<String>,
    auto: bool,
}
impl Draft {
    fn new(node: &Value) -> Self {
        let stops = march_path(node)
            .into_iter()
            .filter(|p| march_points().contains(p))
            .map(str::to_owned)
            .collect();
        Self {
            stops,
            auto: node["auto_route"] == true,
        }
    }
    fn push(&mut self, id: &str) {
        if self.stops.last().is_none_or(|s| s != id) {
            self.stops.push(id.to_owned());
        }
    }
    fn write(&self, node: &mut Value) {
        let last = self.stops.len() - 1;
        node["key"] = json!(self.stops[0]);
        node["key2"] = json!(self.stops[last]);
        node["action"] = json!("show");
        node["auto_route"] = json!(self.auto);
        if last > 1 {
            node["waypoints"] = json!(&self.stops[1..last]);
        } else {
            node.as_object_mut().unwrap().remove("waypoints");
        }
    }
}

fn canvas(ui: &mut Ui, art: &Art, draft: &mut Draft, route: &[&str], size: egui::Vec2) {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let p = ui.painter_at(rect);
    // Fit the playable region with margins for the outer town labels.
    let uv = Rect::from_min_max(pos2(0.065, 0.155), pos2(0.665, 0.795));
    p.image(art.texture.id(), rect, uv, Color32::WHITE);
    let project = |id: &str| -> Pos2 {
        let [x, y] = art.points[id];
        rect.min
            + vec2(
                (x - uv.left()) / uv.width() * rect.width(),
                (y - uv.top()) / uv.height() * rect.height(),
            )
    };
    let mut nearest = response.hover_pos().and_then(|pos| {
        art.points
            .keys()
            .map(|id| (id.as_str(), pos.distance(project(id))))
            .filter(|(_, d)| *d < 15.)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
    });
    let ink = Color32::from_rgb(61, 34, 20);
    let paper = Color32::from_rgb(255, 245, 208);
    let red = Color32::from_rgb(164, 35, 23);
    let teal = Color32::from_rgb(15, 98, 95);
    for (&a, neighbors) in march_graph() {
        for &b in neighbors {
            if a < b {
                p.line_segment(
                    [project(a), project(b)],
                    (1.7, Color32::from_black_alpha(120)),
                );
            }
        }
    }
    for pair in route.windows(2) {
        let (a, b) = (project(pair[0]), project(pair[1]));
        p.line_segment([a, b], (5., paper));
        p.line_segment([a, b], (3., red));
        let mid = a.lerp(b, 0.5);
        let dir = (b - a).normalized();
        p.arrow(mid - dir * 5., dir * 10., (2., red));
    }
    for id in art.points.keys() {
        let at = project(id);
        let order = draft.stops.iter().position(|s| s == id);
        let on_road = route.contains(&id.as_str());
        let radius = if order.is_some() {
            10.
        } else if name(id).is_some() {
            6.5
        } else {
            4.5
        };
        p.circle(
            at,
            radius,
            if order.is_some() {
                red
            } else if on_road {
                teal
            } else {
                paper
            },
            (1.5, ink),
        );
        if let Some(i) = order {
            p.text(
                at,
                egui::Align2::CENTER_CENTER,
                (i + 1).to_string(),
                egui::FontId::proportional(13.),
                Color32::WHITE,
            );
        }
        if nearest == Some(id.as_str()) {
            p.circle_stroke(at, radius + 3., (2., Color32::WHITE));
        }
        if let Some(title) = name(id) {
            let delta = match id.as_str() {
                "Home" => vec2(-28., 13.),
                "A" => vec2(30., 8.),
                "H" => vec2(-32., -19.),
                "L" => vec2(18., -18.),
                "K2" => vec2(-18., 24.),
                "B" | "C" => vec2(0., 22.),
                _ => vec2(0., -20.),
            };
            let galley = p.layout_no_wrap(title.into(), egui::FontId::proportional(14.), paper);
            let bounds = Rect::from_center_size(at + delta, galley.size());
            let badge = bounds.expand2(vec2(4., 2.));
            if nearest.is_none() && response.hover_pos().is_some_and(|pos| badge.contains(pos)) {
                nearest = Some(id.as_str());
            }
            p.rect_filled(badge, 3., ink);
            p.galley(bounds.min, galley, paper);
        }
    }
    if let Some(id) = nearest {
        if response.clicked() {
            draft.push(id);
        }
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(label(id));
    }
}

pub fn show(ui: &mut Ui, node: &mut Value, game: PathBuf) -> bool {
    let id = ui.make_persistent_id(("march.map", node["id"].as_str()));
    if ui.button(key("march.map")).clicked() {
        ui.data_mut(|d| d.insert_temp(id, Draft::new(node)));
    }
    let Some(mut draft) = ui.data_mut(|d| d.remove_temp::<Draft>(id)) else {
        return false;
    };
    let cache = load(ui, game.clone());
    let mut commit = false;
    let response = egui::Modal::new(id.with("dialog")).show(ui.ctx(), |ui| {
        let space = ui.ctx().content_rect().size();
        let ratio = 2880. / 2360. * 0.6 / 0.64;
        let w = (space.x - 60.)
            .min((space.y - 222.) * ratio)
            .clamp(280., 1040.);
        ui.set_width(w);
        ui.heading(key("march.map"));
        ui.small(key("march.instructions"));
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut draft.auto, key("march.auto"));
            if ui.button(key("march.undo")).clicked() {
                draft.stops.pop();
            }
            if ui.button(key("march.clear")).clicked() {
                draft.stops.clear();
            }
            if ui.button(key("march.reverse")).clicked() {
                draft.stops.reverse();
            }
        });
        let mut candidate = json!({});
        if draft.stops.len() > 1 {
            draft.write(&mut candidate);
        }
        let resolved = resolved_march_path(&candidate);
        match cache.get() {
            Some(Ok(art)) => canvas(
                ui,
                art,
                &mut draft,
                resolved.as_deref().unwrap_or_default(),
                vec2(w, w / ratio),
            ),
            Some(Err(error)) => {
                ui.colored_label(ui.visuals().warn_fg_color, error);
                if ui.button(key("march.retry")).clicked() {
                    ui.data_mut(|d| d.remove::<Cache>(egui::Id::new(("march.art", &game))));
                }
            }
            None => {
                ui.spinner();
                ui.label(key("march.loading"));
            }
        }
        egui::ScrollArea::horizontal()
            .id_salt("march.sequence")
            .stick_to_right(true)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_height(22.);
                    for (i, stop) in draft.stops.iter().enumerate() {
                        if i > 0 {
                            ui.label("→");
                        }
                        ui.strong(format!("{}  {}", i + 1, label(stop)));
                    }
                });
            });
        if draft.stops.len() > 1 && resolved.is_err() {
            ui.colored_label(ui.visuals().warn_fg_color, key("march.unlinked"));
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(resolved.is_ok(), egui::Button::new(key("march.apply")))
                .clicked()
            {
                commit = true;
            }
            if ui.button(tr("取消")).clicked() {
                ui.close();
            }
        });
    });
    if commit {
        draft.write(node);
    } else if !response.should_close() {
        ui.data_mut(|d| d.insert_temp(id, draft));
    }
    commit
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn march_click_sequence_keeps_revisits_and_separates_generated_stops() {
        let mut node =
            json!({"type":"cg","kind":"march","auto_route":true,"id":"go","goto":"done"});
        let mut d = Draft::new(&node);
        for id in ["Home", "Home", "K2", "Home"] {
            d.push(id);
        }
        d.write(&mut node);
        assert_eq!(node["waypoints"], json!(["K2"]));
        assert_eq!(node["goto"], "done");
        assert_eq!(
            resolved_march_path(&node).unwrap(),
            ["Home", "A1", "J3", "K1", "K2", "K1", "J3", "A1", "Home"]
        );
        let mut d = Draft::new(&node);
        d.stops.pop();
        d.stops.reverse();
        d.write(&mut node);
        assert!(node.get("waypoints").is_none());
        assert_eq!(march_path(&node), ["K2", "Home"]);
        for term in ["襄阳", "襄陽", "xiangyang", "xy", "l"] {
            assert!(matches("L", term));
        }
    }
}
