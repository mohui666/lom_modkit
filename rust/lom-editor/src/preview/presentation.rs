//! Preview-only stage layers. Native instructions are data, never executed.
use super::*;
use crate::native_forms::{call_name, flow_variable, raw_name};
use lom_core::native_instructions::{block_key, block_table, block_variables};

pub(super) fn enter(state: &mut Value, node: &Value) {
    if let Some(pictures) = state["official_pictures"].as_object_mut() {
        pictures.remove("march");
    }
    if let Some(map) = state.as_object_mut() {
        for name in [
            "notice",
            "screen_effect",
            "native_transition",
            "view_cover_alpha",
        ] {
            map.remove(name);
        }
        if !lom_core::codegen::keeps_think_mask(node) {
            map.remove("automatic_think_mask");
        }
    }
    if lom_core::codegen::is_think_line(node) && state["manual_think_mask"] != true {
        state["automatic_think_mask"] = json!(true);
    }
}

fn mask(s: &mut Value, visible: bool) {
    s["manual_think_mask"] = json!(visible);
    s.as_object_mut().unwrap().remove("automatic_think_mask");
}

fn focus(s: &mut Value, who: &str) {
    if s["actors"].get(who).is_none() {
        return;
    }
    if !s["focus_order"].is_array() {
        s["focus_order"] = json!([]);
    }
    let order = s["focus_order"].as_array_mut().unwrap();
    order.retain(|v| v != who);
    order.push(json!(who));
}

pub(super) fn apply_visual(s: &mut Value, n: &Value) {
    match text(n, "type") {
        "mask" => mask(s, n["show"] == true),
        "focus" => focus(s, text(n, "character")),
        "dayenv" => s["day_type"] = n["day_type"].clone(),
        "message" => s["notice"] = n["text"].clone(),
        "block" => {
            let name = text(n, "name");
            if text(n, "flowchart") != block_table(name) {
                return;
            }
            for var in n["vars"].as_array().into_iter().flatten() {
                let key = text(var, "name");
                if block_variables(name).contains(&key) {
                    s["flow_values"][key] = var["value"].clone();
                }
            }
            block(s, name);
        }
        "native_action" => {
            for op in n["operations"].as_array().into_iter().flatten() {
                if op["kind"] == "assign" {
                    let target = &op["target"];
                    if let Some(key) = flow_variable(target) {
                        let table = raw_name(&target["object"]["args"][0]);
                        if matches!(
                            (table.as_str(), key),
                            ("flowcharts.view", "ViewName")
                                | (
                                    "flowcharts.common",
                                    "FlashName"
                                        | "FlashDuration"
                                        | "ShakeDuration"
                                        | "ShockDuration"
                                        | "ShockPosition"
                                )
                        ) {
                            s["flow_values"][key] = literal(&op["value"]).clone();
                        }
                    }
                } else if op["kind"] == "call" {
                    native_call(s, &op["expression"]);
                }
            }
        }
        _ => {}
    }
}

fn literal(v: &Value) -> &Value {
    if v["kind"] == "literal" {
        &v["value"]
    } else {
        &Value::Null
    }
}
fn unwrap_wait(expr: &Value) -> &Value {
    if call_name(expr) == "runwait" {
        &expr["args"][0]
    } else {
        expr
    }
}
fn native_call(s: &mut Value, expr: &Value) {
    let expr = unwrap_wait(expr);
    if let Some(name) = block_key(expr) {
        block(s, name);
        return;
    }
    let method = call_name(expr);
    let args = &expr["args"];
    let first = literal(&args[0]);
    match method.as_str() {
        "os_mask.Show" => {
            if let Some(show) = first.as_bool() {
                mask(s, show)
            }
        }
        "topmaskgradient.Show" if first.is_boolean() => s["top_gradient"] = first.clone(),
        "movieblack.FadeIn" | "movieblack.FadeOut" => {
            s["movie_black"] = json!(if method.ends_with("In") { 1.0 } else { 0.0 });
            s["native_transition"] = json!("movie");
        }
        "transitionblack.TransitionIn" | "transitionblack.TransitionOut" if first.is_string() => {
            s["blackout"] = json!({"amount":if method.ends_with("In"){1.0}else{0.0},"dir":first});
            s["native_transition"] = json!("blackout");
        }
        "luamanager.SetGameDayEnvironment" if first == 1 || first == 2 => {
            s["day_type"] = first.clone()
        }
        "mainui.DisplayMessage" | "mainui.DisplayTitle" if first.is_string() => {
            s["notice"] = first.clone()
        }
        "setsaydialog" => {
            let mode = raw_name(&args[0]);
            s["native_mode"] = json!(mode.strip_prefix("saydialogs.").filter(|m| matches!(
                *m,
                "think" | "character" | "center" | "center2" | "narrative"
            )));
        }
        "setcharacter" => {
            let who = if call_name(&args[0]) == "characters.Get" {
                literal(&args[0]["args"][0])
            } else {
                first
            };
            s["native_speaker"] = who.clone();
        }
        "say" if first.is_string() => {
            s["dialog"] = json!({"type":"say","text":first,"mode":s["native_mode"].as_str().unwrap_or("narrative"),"character":s["native_speaker"]});
        }
        "mainui.ShowMap" | "mainui.HideMap" | "mainui.ShowFamilyTree" | "mainui.HideFamilyTree" => {
            let kind = if method.ends_with("Map") {
                "map"
            } else {
                "family"
            };
            if method.contains(".Hide") {
                if let Some(pictures) = s["official_pictures"].as_object_mut() {
                    pictures.remove(kind);
                }
            } else if first.is_string() && literal(&args[1]).is_string() {
                let mut picture = json!({"type":"cg","action":"show","kind":kind,"key":first,"key2":literal(&args[1])});
                if kind == "family" {
                    for (i, k) in [(2, "n1"), (3, "n2")] {
                        if !literal(&args[i]).is_number() {
                            return;
                        }
                        picture[k] = literal(&args[i]).clone();
                    }
                }
                s["official_pictures"][kind] = picture;
            }
        }
        "mainui.ShowBigPicture"
        | "mainui.HideBigPicture"
        | "mainui.ShowItemPicture"
        | "mainui.HideItemPicture"
        | "mainui.ShowPicture"
        | "mainui.HidePicture" => {
            let kind = if method.contains("Big") {
                "big"
            } else if method.contains("Item") {
                "item"
            } else {
                "picture"
            };
            if method.contains(".Hide") {
                if let Some(pictures) = s["official_pictures"].as_object_mut() {
                    pictures.remove(kind);
                }
            } else if first.is_string() {
                let mut picture = json!({"type":"cg","action":"show","kind":kind,"key":first});
                if kind == "big" {
                    picture["color"] = json!(literal(&args[1]).as_i64().unwrap_or(0));
                    if first == "" {
                        picture["background_only"] = json!(true);
                    }
                }
                s["official_pictures"][kind] = picture;
            }
        }
        "characters.Focus" if first.is_string() => focus(s, first.as_str().unwrap()),
        "stage.show" | "stage.hide" | "stage.showPortrait" | "characters.Focus" => {
            if let Ok(source) = lom_core::native_flow::expression(expr) {
                let (steps, _) = lom_core::lua_import::preview_nodes(&source);
                for action in steps {
                    apply_base(s, &action);
                }
            }
        }
        _ => {}
    }
}
fn block(s: &mut Value, name: &str) {
    let vars = &s["flow_values"];
    match name {
        "flash" | "shake" | "shock" | "vshock" => {
            let seconds = number(
                vars,
                match name {
                    "flash" => "FlashDuration",
                    "shake" => "ShakeDuration",
                    _ => "ShockDuration",
                },
                0.3,
            );
            s["screen_effect"] = json!({"name":name,"seconds":seconds,"color":vars["FlashName"],"position":vars["ShockPosition"],"strength":0.72});
        }
        "out" | "out_2" | "out_white" => {
            s["native_transition"] = json!("view_hide");
            s["view_cover"] = json!(if name == "out_white" {
                "white"
            } else {
                "black"
            });
        }
        "view" | "view_white" => {
            // A native reveal updates the underlying view only. The separate
            // project image stays visible until background_clear or a scene.
            if let Some(view) = vars["ViewName"].as_str().filter(|v| !v.is_empty()) {
                s["view"] = json!(view);
            }
            s["native_transition"] = json!(name);
            s["view_cover"] = Value::Null;
        }
        _ => {}
    }
}

pub(super) fn duration(n: &Value) -> Option<f64> {
    let mut s = initial_state(&Value::Null);
    if n["type"] == "native_action"
        && !n["operations"].as_array()?.iter().any(|op| {
            let expr = unwrap_wait(&op["expression"]);
            block_key(expr).is_some()
                || matches!(
                    call_name(expr).as_str(),
                    "movieblack.FadeIn"
                        | "movieblack.FadeOut"
                        | "transitionblack.TransitionIn"
                        | "transitionblack.TransitionOut"
                )
        })
    {
        return None;
    }
    apply_visual(&mut s, n);
    if s["native_transition"].is_string() {
        Some(PREVIEW_TRANSITION_SECONDS)
    } else {
        s["screen_effect"]["seconds"].as_f64().map(|t| t.max(0.1))
    }
}

pub(super) fn animate(state: &mut Value, before: &Value, node: &Value, elapsed: f64) -> bool {
    let kind = text(node, "type");
    if matches!(kind, "block" | "native_action") {
        let t = (elapsed / PREVIEW_TRANSITION_SECONDS).clamp(0.0, 1.0);
        match text(state, "native_transition") {
            "view_hide" => state["view_cover_alpha"] = json!(t),
            name @ ("view" | "view_white") if t < 1.0 => {
                state["view_cover"] = json!(if name == "view_white" {
                    "white"
                } else {
                    "black"
                });
                state["view_cover_alpha"] = json!(1.0 - t);
            }
            _ => {}
        }
        for (key, field) in [("movie", "movie_black"), ("blackout", "blackout")] {
            if state["native_transition"] == key {
                let (from, to) = if key == "movie" {
                    (number(before, field, 0.), number(state, field, 0.))
                } else {
                    (
                        number(&before[field], "amount", 0.),
                        number(&state[field], "amount", 0.),
                    )
                };
                let value = json!(from + (to - from) * t);
                if key == "movie" {
                    state[field] = value;
                } else {
                    state[field]["amount"] = value;
                }
            }
        }
        if state["screen_effect"].is_object() {
            let fx = &state["screen_effect"];
            let duration = number(fx, "seconds", 0.3);
            let gain = if duration > 0.0 {
                1.0 - (elapsed / duration).clamp(0., 1.)
            } else {
                0.0
            };
            let phase = elapsed * 70.;
            let x = phase.sin() * 12. * gain;
            let y = (phase * 0.73).cos() * 8. * gain;
            match text(fx, "name") {
                "shake" if gain > 0. && elapsed > 0. => state["screen_offset"] = json!([x, y]),
                "flash" => state["screen_effect"]["strength"] = json!(gain * 0.86),
                "shock" | "vshock" => {
                    let vertical = fx["name"] == "vshock";
                    let pos = fx["position"].as_str().unwrap_or("M").to_owned();
                    for actor in state["actors"]
                        .as_object_mut()
                        .into_iter()
                        .flatten()
                        .map(|(_, a)| a)
                    {
                        if position_key(actor_slot(actor)) == position_key(&pos) {
                            actor["preview_shock_x"] = json!(if vertical { 0. } else { x });
                            actor["preview_shock_y"] = json!(if vertical { x } else { y });
                        }
                    }
                }
                _ => {}
            }
        }
        return true;
    }
    let fade = number(node, "fade", 0.);
    if fade <= 0. || elapsed >= fade {
        return false;
    }
    let progress = (elapsed / fade).clamp(0., 1.);
    if kind == "background" {
        let previous = before["background"]
            .as_str()
            .or_else(|| before["view"].as_str())
            .unwrap_or("");
        state["fading_background"] = json!(previous);
        state["background_alpha"] = json!(1. - progress);
        return true;
    }
    if !matches!(kind, "custom_cg" | "overlay") {
        return false;
    }
    let slot = node["slot"].as_str().unwrap_or("main");
    let (image, old) = if kind == "custom_cg" {
        (&mut state[kind], &before[kind])
    } else {
        (&mut state["overlays"][slot], &before["overlays"][slot])
    };
    if node["action"] == "hide" {
        if old.is_object() {
            *image = old.clone();
            image["preview_opacity"] = json!(1. - progress);
        }
    } else if image.is_object() {
        image["preview_opacity"] = json!(progress);
    }
    true
}
pub(super) fn shaken_rect(rect: Rect, s: &Value) -> Rect {
    let v = &s["screen_offset"];
    if !v.is_array() {
        return rect;
    }
    let offset = Vec2::new(
        v[0].as_f64().unwrap_or(0.) as f32,
        v[1].as_f64().unwrap_or(0.) as f32,
    );
    rect.expand2(rect.size() * 0.008)
        .translate(offset * (rect.width() / 1920.))
}
pub(super) fn paint_environment(p: &egui::Painter, r: Rect, s: &Value) {
    if s["day_type"] == 2 {
        p.rect_filled(r, 0., Color32::from_rgba_unmultiplied(10, 23, 66, 100));
    }
    if let Some(color) = s["view_cover"].as_str() {
        let alpha = (number(s, "view_cover_alpha", 1.0) * 255.0).round() as u8;
        p.rect_filled(
            r,
            0.,
            if color == "white" {
                Color32::from_white_alpha(alpha)
            } else {
                Color32::from_black_alpha(alpha)
            },
        );
    }
}
fn gradient(p: &egui::Painter, r: Rect, top: u8, bottom: u8) {
    let mut m = egui::Mesh::default();
    for (point, alpha) in [
        (r.left_top(), top),
        (r.right_top(), top),
        (r.right_bottom(), bottom),
        (r.left_bottom(), bottom),
    ] {
        m.colored_vertex(point, Color32::from_black_alpha(alpha));
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(m);
}
pub(super) fn paint_masks(p: &egui::Painter, r: Rect, s: &Value) {
    if s["manual_think_mask"] == true || s["automatic_think_mask"] == true {
        p.rect_filled(r, 0., Color32::from_black_alpha(108));
        gradient(p, relative(r, 0., 0.55, 1., 0.45), 0, 95);
    }
    if s["top_gradient"] == true {
        gradient(p, relative(r, 0., 0., 1., 0.46), 195, 0);
    }
}
pub(super) fn paint_foreground(p: &egui::Painter, r: Rect, s: &Value) {
    if let Some(notice) = s["notice"].as_str().filter(|t| !t.is_empty()) {
        let color = Color32::from_rgb(250, 239, 208);
        let h = r.height();
        let galley = p.layout(
            notice.into(),
            FontId::proportional((h * 0.04).max(10.0)),
            color,
            r.width() * 0.72,
        );
        let size = galley.size() + Vec2::new(h * 0.14, h * 0.065);
        let center = r.center_top() + Vec2::new(0., h * 0.19);
        let banner = Rect::from_center_size(center, size);
        p.rect_filled(banner, 4., Color32::from_black_alpha(205));
        p.with_clip_rect(p.clip_rect().intersect(r)).galley(
            center - galley.size() * 0.5,
            galley,
            color,
        );
    }
    let movie = number(s, "movie_black", 0.);
    if movie > 0. {
        p.rect_filled(r, 0., Color32::from_black_alpha((movie * 255.) as u8));
    }
    let fx = &s["screen_effect"];
    if fx["name"] == "flash" {
        let alpha = (number(fx, "strength", 0.) * 255.) as u8;
        let color = match text(fx, "color") {
            "red" => Color32::from_rgba_unmultiplied(242, 23, 15, alpha),
            "black" => Color32::from_black_alpha(alpha),
            _ => Color32::from_white_alpha(alpha),
        };
        p.rect_filled(r, 0., color);
    }
}

// StoryMap.Show fades for 0.5s then moves for 1s on each call.
pub(super) const MARCH_LEG_SECONDS: f64 = 1.5;

fn march_frame(legs: usize, elapsed: Option<f64>) -> (usize, f32) {
    let seconds = elapsed.unwrap_or(1.0).max(0.);
    let leg = ((seconds / MARCH_LEG_SECONDS) as usize).min(legs - 1);
    let t = (seconds - leg as f64 * MARCH_LEG_SECONDS - 0.5).clamp(0., 1.);
    (leg, t as f32)
}

pub(super) fn diagram(p: &egui::Painter, r: Rect, n: &Value, elapsed: Option<f64>) {
    let kind = text(n, "kind");
    let family = kind == "family";
    let h = r.height();
    let panel = relative(r, 0.10, 0.26, 0.8, 0.48);
    let gold = Color32::from_rgb(228, 186, 115);
    let paper = Color32::from_rgb(255, 244, 217);
    p.rect_filled(panel, 6., Color32::from_rgba_unmultiplied(29, 27, 28, 231));
    p.rect_stroke(
        panel,
        6.,
        Stroke::new(1.0_f32, gold),
        egui::StrokeKind::Inside,
    );
    let center = r.center();
    let mut heading = crate::i18n::key(&format!("editor.preview.{kind}_diagram"));
    let mut labels = [text(n, "key"), text(n, "key2")];
    let mut t = 0.;
    if kind == "march" {
        let Ok(path) = lom_core::validate::resolved_march_path(n) else { return };
        let legs = path.len() - 1;
        let (leg, progress) = march_frame(legs, elapsed);
        labels = [path[leg], path[leg + 1]];
        t = progress;
        heading.push_str(&format!("  {} / {legs}", leg + 1));
    }
    p.text(
        center - Vec2::new(0., h * 0.142),
        egui::Align2::CENTER_CENTER,
        heading,
        FontId::proportional((h * 0.046).max(10.)),
        gold,
    );
    let dx = r.width() * 0.22;
    let a = center - Vec2::new(dx, 0.);
    let b = center + Vec2::new(dx, 0.);
    if family {
        p.line_segment(
            [center, center + Vec2::new(0., h * 0.17)],
            Stroke::new(1.0_f32, gold),
        );
    } else {
        p.arrow(a, b - a, Stroke::new((h * 0.006).max(1.), gold));
        p.circle_filled(a.lerp(b, t), h * 0.022, paper);
        p.circle_filled(a, h * 0.016, gold);
        p.circle_stroke(b, h * 0.02, Stroke::new(1.0_f32, gold));
    }
    for (at, name, v) in [(a, labels[0], "n1"), (b, labels[1], "n2")] {
        let label = if family {
            format!("{}   ·   {}", name, n[v])
        } else if kind == "march" {
            crate::march_map::label(name)
        } else {
            name.to_owned()
        };
        let region = Rect::from_center_size(
            at + Vec2::new(0., h * 0.105),
            Vec2::new(r.width() * 0.33, h * 0.16),
        );
        let galley = p.layout(
            label,
            FontId::proportional((h * 0.053).max(10.)),
            paper,
            region.width(),
        );
        p.with_clip_rect(region)
            .galley(region.center() - galley.size() * 0.5, galley, paper);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn march_frames_advance_through_automatic_stops_and_hold_at_destination() {
        let node = json!({"type":"cg","kind":"march","key":"Home","key2":"K2","auto_route":true});
        assert_eq!(playback_duration(&node), 7.5);
        assert_eq!(march_frame(4, Some(0.25)), (0, 0.0));
        assert_eq!(march_frame(4, Some(1.0)), (0, 0.5));
        assert_eq!(march_frame(4, Some(1.5)), (1, 0.0));
        assert_eq!(march_frame(4, Some(4.0)), (2, 0.5));
        assert_eq!(march_frame(4, Some(7.5)), (3, 1.0));
    }

    #[test]
    fn scene_replaces_stale_view_name_and_reveal_keeps_the_actor() {
        let mut s = initial_state(&Value::Null);
        let show = lom_core::native_instructions::preset("block:view_white").unwrap();
        let black = lom_core::native_instructions::preset("set:ViewName").unwrap();
        apply(&mut s, &black);
        apply(&mut s, &show);
        assert_eq!(s["view"], "black");
        apply(&mut s, &json!({"type":"scene","view":"backmountain"}));
        apply(
            &mut s,
            &json!({"type":"show","character":"player","position":"M"}),
        );
        let actors = s["actors"].clone();
        apply(&mut s, &show);
        assert_eq!(s["view"], "backmountain");
        apply(&mut s, &json!({"type":"scene","view":"out"}));
        assert!(s["view"].is_null());
        assert_eq!(s["view_cover"], "black");
        apply(&mut s, &show);
        assert_eq!(s["view"], "backmountain");
        assert!(s["view_cover"].is_null());
        assert_eq!(s["actors"], actors);
        apply(&mut s, &black);
        apply(
            &mut s,
            &lom_core::native_instructions::preset("block:view").unwrap(),
        );
        assert_eq!(s["view"], "black");
    }

    #[test]
    fn smoke_reveals_keep_the_project_background_until_cleared() {
        let mut s = initial_state(&Value::Null);
        apply(
            &mut s,
            &json!({"type":"parallel","actions":[
                {"type":"background","action":"set","image":"user:inn"}
            ]}),
        );
        for name in ["view_white", "view"] {
            apply(
                &mut s,
                &json!({"type":"block","flowchart":"view","name":name,
                "vars":[{"name":"ViewName","value":"center"}]}),
            );
            assert_eq!(s["background"], "user:inn");
            assert_eq!(s["view"], "center");
        }
        apply(&mut s, &json!({"type":"background","action":"clear"}));
        assert!(s["background"].is_null());
        assert_eq!(s["view"], "center");
    }

    #[test]
    fn view_covers_fade_and_release_even_without_a_known_view_name() {
        for (hide, show, color) in [
            ("out_white", "view_white", "white"),
            ("out", "view", "black"),
            ("out_2", "view", "black"),
        ] {
            let mut s = initial_state(&Value::Null);
            for (name, alpha) in [(hide, 0.25), (show, 0.75)] {
                let node = json!({"type":"block","flowchart":"view","name":name});
                let before = s.clone();
                apply(&mut s, &node);
                let mut frame = s.clone();
                let seconds = duration(&node).unwrap();
                animate(&mut frame, &before, &node, seconds * 0.25);
                assert_eq!(frame["view_cover"], color);
                assert_eq!(frame["view_cover_alpha"], alpha);
                if name == hide {
                    assert_eq!(s["view_cover"], color);
                    apply(&mut s, &json!({"type":"wait","seconds":1}));
                    assert_eq!(s["view_cover"], color);
                } else {
                    assert!(s["view_cover"].is_null());
                }
            }
        }
    }

    #[test]
    fn automatic_mask_survives_wait_and_check_but_manual_mask_owns_its_lifetime() {
        let mut s = initial_state(&Value::Null);
        let thought = json!({"type":"say","mode":"think","character":"player","text":"心声"});
        apply(&mut s, &thought);
        assert_eq!(s["automatic_think_mask"], true);
        apply(&mut s, &json!({"type":"wait","seconds":1}));
        apply(&mut s, &json!({"type":"custom_flag_check"}));
        assert_eq!(s["automatic_think_mask"], true);
        apply(
            &mut s,
            &json!({"type":"say","mode":"narrative","text":"天明"}),
        );
        assert!(s["automatic_think_mask"].is_null());
        apply(&mut s, &json!({"type":"mask","show":true}));
        apply(&mut s, &thought);
        apply(&mut s, &json!({"type":"scene","view":"center"}));
        assert_eq!(s["manual_think_mask"], true);
        apply(&mut s, &json!({"type":"mask","show":false}));
        assert_eq!(s["manual_think_mask"], false);
        assert!(s["automatic_think_mask"].is_null());
        apply(
            &mut s,
            &json!({"type":"say","mode":"think","inherit_dialog":true}),
        );
        assert!(s["automatic_think_mask"].is_null());
    }

    #[test]
    fn delayed_mask_and_picture_fades_follow_their_own_clocks() {
        let story = json!({"start":"a","nodes":[
            {"id":"a","type":"mask","show":true},
            {"id":"b","type":"parallel","actions":[
                {"type":"mask","show":false,"start_delay":0.5},
                {"type":"overlay","action":"show","slot":"sky","image":"x","fade":1.0}
            ]},
            {"id":"c","type":"overlay","action":"hide","slot":"sky","fade":2.0},
            {"id":"d","type":"wait","seconds":1}
        ]});
        let frame = |id, t| simulate_frame(&story, id, t, &Value::Null);
        let early = frame("b", 0.25);
        assert_eq!(early["manual_think_mask"], true);
        assert_eq!(early["overlays"]["sky"]["preview_opacity"], 0.25);
        assert_eq!(frame("b", 0.75)["manual_think_mask"], false);
        assert_eq!(frame("c", 1.0)["overlays"]["sky"]["preview_opacity"], 0.5);
        assert!(frame("d", 0.)["overlays"]["sky"].is_null());
    }

    #[test]
    fn split_native_flash_and_mask_preview_without_evaluating_code() {
        let mut s = initial_state(&Value::Null);
        let preset = lom_core::native_instructions::preset("block:flash").unwrap();
        let mut ops = preset["operations"].as_array().unwrap().clone();
        ops[0]["value"]["value"] = json!("red");
        ops[1]["value"]["value"] = json!(0.8);
        for op in ops {
            apply(&mut s, &json!({"type":"native_action","operations":[op]}));
        }
        assert_eq!(s["screen_effect"]["color"], "red");
        assert_eq!(s["screen_effect"]["seconds"], 0.8);
        let mut top = lom_core::native_instructions::preset("topmaskgradient.Show").unwrap();
        top["type"] = json!("native_action");
        apply(&mut s, &top);
        assert!(s["screen_effect"].is_null());
        assert_eq!(s["top_gradient"], true);
        top["operations"][0]["expression"]["args"][0] = json!({"kind":"local","name":"hidden"});
        apply(&mut s, &top);
        assert_eq!(s["top_gradient"], true);
        top["operations"][0]["expression"]["args"][0] = json!({"kind":"literal","value":false});
        apply(&mut s, &top);
        assert_eq!(s["top_gradient"], false);
    }

    #[test]
    fn transient_layers_do_not_leak_into_later_steps_or_stage_snapshots() {
        let story = json!({"start":"a","nodes":[
            {"id":"a","type":"dayenv","day_type":2},
            {"id":"b","type":"message","text":"获得一把钥匙"},
            {"id":"c","type":"cg","kind":"march","action":"show","key":"Home","key2":"A1"},
            {"id":"d","type":"wait","seconds":1}
        ]});
        assert_eq!(simulate(&story, "b")["notice"], "获得一把钥匙");
        let c = simulate(&story, "c");
        assert!(c["notice"].is_null());
        assert!(c["official_pictures"]["march"].is_object());
        let d = simulate(&story, "d");
        assert!(d["official_pictures"]["march"].is_null());
        assert_eq!(d["day_type"], 2);
        assert!(!build_playtest_prelude(&story, "d")
            .iter()
            .any(|node| node["kind"] == "march"));
    }
}
