//! Text measurements in game pixels. The dialogue canvas uses the smaller
//! screen ratio, independently of the top-anchored portrait canvas.
use super::*;
use regex::Regex;
use std::sync::LazyLock;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Pace {
    #[default]
    Editor,
    Slow,
    Standard,
    Fast,
}

impl Pace {
    pub(crate) fn controls(&mut self, ui: &mut egui::Ui) {
        let mut follows = *self != Self::Editor;
        if ui
            .checkbox(&mut follows, crate::i18n::key("timing.follow"))
            .changed()
        {
            *self = if follows {
                Self::Standard
            } else {
                Self::Editor
            };
        }
        if follows {
            for (mode, name) in [
                (Self::Slow, "timing.slow"),
                (Self::Standard, "timing.standard"),
                (Self::Fast, "timing.fast"),
            ] {
                crate::shell::studio::tool_tab(ui, self, mode, crate::i18n::key(name));
            }
        }
    }
    pub(crate) fn duration(self, node: &Value) -> f64 {
        if self == Self::Editor || node["type"] != "say" || node["auto_continue"] == true {
            return playback_duration(node);
        }
        reveal_time(node) + self.dwell(node)
    }
    pub(crate) fn dwell(self, node: &Value) -> f64 {
        let wait = number(node, "auto_wait_seconds", 0.);
        if wait > 0. {
            return wait;
        }
        let chars = visible(text(node, "text"))
            .graphemes(true)
            .filter(|c| !c.trim().is_empty())
            .count();
        self.reading_pause(chars)
    }
    fn reading_pause(self, chars: usize) -> f64 {
        (chars as f64 / 8.).max(1.2)
            * match self {
                Self::Slow => 1.35,
                Self::Fast => 0.75,
                _ => 1.,
            }
    }
}

/// Cached route estimates. All four speeds share the same visible text,
/// punctuation, explicit waits and performance cues.
#[derive(Clone, Copy, Default)]
pub(crate) struct Durations([f64; 4]);
impl Durations {
    pub(crate) fn at(self, pace: Pace) -> f64 {
        self.0[pace as usize]
    }
    pub(crate) fn add(&mut self, other: Self) {
        for (sum, value) in self.0.iter_mut().zip(other.0) {
            *sum += value.max(0.);
        }
    }
    pub(crate) fn measure(node: &Value) -> (usize, Self) {
        if node["type"] != "say" {
            return (0, Self([playback_duration(node); 4]));
        }
        let body = visible(text(node, "text"));
        let (mut chars, mut words) = (0, 0);
        for g in body.graphemes(true) {
            chars += 1;
            words += usize::from(!g.trim().is_empty());
        }
        if node["auto_continue"] == true {
            return (words, Self([playback_duration(node); 4]));
        }
        let reveal = reveal_for_count(node, chars);
        let wait = number(node, "auto_wait_seconds", 0.);
        let mut times = Self::default();
        // The editor clock counts raw scalar values on unmarked lines.
        times.0[Pace::Editor as usize] = if node.get("cues").is_some() {
            reveal + if wait > 0. { wait } else { 1.8 }
        } else {
            playback_duration(node)
        };
        for pace in [Pace::Slow, Pace::Standard, Pace::Fast] {
            times.0[pace as usize] = reveal
                + if wait > 0. {
                    wait
                } else {
                    pace.reading_pause(words)
                };
        }
        (words, times)
    }
}

// Only known markup is ignored. A literal comparison such as "x < y" or
// author text inside quotes is never removed by a broad wildcard.
pub(crate) static TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?i)(?:</?(?:b|i|size|color|material|quad|sprite|font|alpha|u|s|mark|link|align|voffset|space|cspace|mspace|nobr)(?:[=\s][^<>]*)?>|\{/?(?:b|i|size|color|c|s|w|wi|wc|wp|p|sfx|speed|wait|clear|hide|show|n|slow|fast)(?:[=\s][^{}]*)?\})"
).expect("dialogue markup")
});
pub(crate) fn visible(body: &str) -> std::borrow::Cow<'_, str> {
    TAG.replace_all(body, "")
}

fn body_font(ctx: &egui::Context, size: f32, calligraphy: bool) -> FontId {
    if calligraphy && ctx.data(|d| d.get_temp::<bool>(egui::Id::new("preview-kai")) == Some(true)) {
        return FontId::new(size, egui::FontFamily::Name("preview-kai".into()));
    }
    FontId::proportional(size)
}

/// Editor-only reading view. Preserve the full layout while the writer reveals text.
pub(super) fn readable(ui: &mut egui::Ui, rect: Rect, node: &Value, name: &str,
    title: &str, size: f32, reveal: Option<usize>) {
    let center = matches!(text(node, "mode"), "center" | "center2");
    let body = visible(text(node, "text"));
    let width = (rect.width() - 20.).max(1.);
    let mut job = egui::text::LayoutJob::simple(body.to_string(), body_font(ui.ctx(), size, node["mode"] == "center2"),
        Color32::from_rgb(246, 241, 221), width);
    if let Some((byte, _)) = reveal.and_then(|n| body.grapheme_indices(true).nth(n)) {
        let mut hidden = job.sections[0].clone();
        hidden.byte_range.start = byte;
        hidden.format.color = Color32::TRANSPARENT;
        job.sections[0].byte_range.end = byte;
        job.sections.push(hidden);
    }
    if center && node["text_align"] != "left" {
        job.halign = egui::Align::Center;
    }
    let galley = ui.painter().layout_job(job);
    let header = if name.is_empty() { 0. } else { size * 1.55 };
    let height = (galley.size().y + header + 12.).min(rect.height() * if center {1.} else {0.55});
    let mut panel = rect;
    if !center { panel.min.y = panel.bottom() - height; }
    ui.painter().rect_filled(panel, 0., Color32::from_black_alpha(206));
    let mut inner = panel.shrink2(Vec2::new(10., 6.));
    if center { inner.min.y = inner.min.y.max(rect.center().y - height / 2.); }
    if !name.is_empty() {
        let heading = if title.is_empty() { name.to_owned() } else { format!("{name}  ·  {title}") };
        ui.painter().with_clip_rect(inner).text(inner.left_top(), egui::Align2::LEFT_TOP,
            heading, FontId::proportional(size), Color32::from_rgb(239,185,120));
        inner.min.y += header;
    }
    if !inner.is_positive() { return; }
    let mut area = ui.new_child(egui::UiBuilder::new().max_rect(inner));
    area.set_clip_rect(inner.intersect(ui.clip_rect()));
    let scroll = egui::ScrollArea::vertical().id_salt(("read-dialogue", text(node, "id"), body.as_ref()))
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(&mut area, |ui| {
            let (space, _) = ui.allocate_exact_size(Vec2::new(width, galley.size().y), egui::Sense::hover());
            let mut pos = space.left_top();
            if center && node["text_align"] != "left" { pos.x += width / 2.; }
            if let Some(n) = reveal {
                let index = body.graphemes(true).take(n).map(|g| g.chars().count()).sum();
                let cursor = galley.pos_from_cursor(egui::text::CCursor::new(index));
                if galley.size().y > inner.height() {
                    ui.scroll_to_rect(cursor.translate(pos.to_vec2()), None);
                }
            }
            ui.painter().galley(pos, galley, Color32::WHITE);
        });
    let total = scroll.content_size.y;
    if total > inner.height() + 0.5 {
        let track = Rect::from_min_size(Pos2::new(inner.right() + 3., inner.top()),
            Vec2::new(3., inner.height()));
        let thumb = (track.height() * track.height() / total).clamp(1., track.height().max(1.));
        let progress = (scroll.state.offset.y / (total - track.height())).clamp(0., 1.);
        ui.painter().rect_filled(track, 1., Color32::from_white_alpha(55));
        ui.painter().rect_filled(Rect::from_min_size(
            track.min + Vec2::new(0., (track.height() - thumb) * progress),
            Vec2::new(3., thumb)), 1., Color32::from_rgb(239,185,120));
    }
}

pub(crate) struct Layout {
    pub(crate) bounds: Rect,
    pub(crate) size: f32,
    pub(crate) leading: f32,
    pub(crate) rows: Vec<String>,
    pub(crate) capacity: usize,
    pub(crate) center: bool,
    calligraphy: bool,
    pub(crate) align_center: bool,
}
/// Pauses at a word run before the other cues attached to that word, as
/// they do in the native writer. All channels share this clock.
pub(crate) fn timeline(n: &Value) -> Vec<(f64, &Value)> {
    let speed = dialogue_preview_speed(n).unwrap_or(60.);
    let mut held = 0.;
    lom_core::cues::ordered(n)
        .into_iter()
        .filter_map(|r| {
            let prefix = lom_core::cues::prefix(n, r)?;
            let t = visible(prefix).graphemes(true).count() as f64 / speed + held;
            if r["type"] == "pause" {
                held += number(r, "duration", 0.).clamp(0., 60.);
            }
            Some((t, r))
        })
        .collect()
}
pub(crate) fn typing_time(n: &Value, elapsed: f64) -> f64 {
    if n.get("cues").is_none() {
        return elapsed;
    }
    let mut result = elapsed;
    for (t, r) in timeline(n) {
        if r["type"] == "pause" {
            result -= (elapsed - t).clamp(0., number(r, "duration", 0.).clamp(0., 60.));
        }
    }
    result.max(0.)
}
pub(crate) fn reveal_time(n: &Value) -> f64 {
    reveal_for_count(n, visible(text(n, "text")).graphemes(true).count())
}
fn reveal_for_count(n: &Value, chars: usize) -> f64 {
    let pauses: f64 = timeline(n)
        .into_iter()
        .filter(|(_, r)| r["type"] == "pause")
        .map(|(_, r)| number(r, "duration", 0.).clamp(0., 60.))
        .sum();
    dialogue_preview_speed(n).map_or(0., |v| chars as f64 / v) + pauses
}

fn advance(g: &str) -> f32 {
    if g == "\t" {
        2.0
    } else if g.is_ascii() {
        match g {
            "i" | "l" | "." | "," | "!" | "'" | " " => 0.32,
            "w" | "W" | "M" | "@" => 0.9,
            _ => 0.58,
        }
    } else {
        1.
    }
}
fn rows(body: &str, width: f32) -> Vec<String> {
    let mut lines = vec![String::new()];
    let mut x = 0.;
    for g in body.graphemes(true) {
        if matches!(g, "\r\n" | "\n" | "\r") {
            lines.push(String::new());
            x = 0.;
            continue;
        }
        let w = advance(g);
        if x > 0. && x + w > width + 0.001 {
            lines.push(String::new());
            x = 0.;
        }
        if let Some(row) = lines.last_mut() {
            row.push_str(g);
        }
        x += w;
    }
    lines
}
impl Layout {
    pub(crate) fn new(node: &Value, [w, h]: [u32; 2]) -> Self {
        let (w, h) = (w as f32, h as f32);
        let unit = (w / 1920.).min(h / 1080.);
        let center = matches!(text(node, "mode"), "center" | "center2");
        let align_center = center && node["text_align"] != "left";
        let left =
            node["text_align"] == "left" && matches!(text(node, "mode"), "center" | "center2" | "narrative");
        let font = match node["font_size"].as_i64().unwrap_or_default() {
            n if n > 0 => n.min(200) as f32,
            _ if node["font_size"] == "small" => 24.,
            _ if node["font_size"] == "large" => 60.,
            _ if node["mode"] == "center2" => 50.,
            _ if center => 45.,
            _ => 28.,
        };
        let size = (font * unit).floor().max(1.);
        let line_height = (size * 1.43).round();
        let leading = (line_height * if node["mode"] == "center2" { 1.0 } else if center { 0.8 } else { 1.1 }).ceil();
        // The measured bottom frame is 1050 x 200, left 592, bottom 6
        // at 1920 x 1080. The centre dialog uses the full viewport.
        let mut bounds = if center {
            Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))
        } else {
            Rect::from_min_size(
                Pos2::new(w * 0.5 - 368. * unit, h - 206. * unit),
                Vec2::new(1050., 200.) * unit,
            )
        };
        if left {
            bounds.min.x = w * 0.05;
            bounds.max.x = w * 0.95;
        }
        let rows = rows(&visible(text(node, "text")), bounds.width().round() / size);
        let capacity = if bounds.height() + 0.01 < line_height {
            0
        } else {
            1 + ((bounds.height() - line_height) / leading).floor() as usize
        };
        Self {
            bounds,
            size,
            leading,
            rows,
            capacity,
            center,
            calligraphy: node["mode"] == "center2",
            align_center,
        }
    }
    pub(crate) fn overflows(&self) -> bool {
        self.rows.len() > self.capacity
    }
    pub(crate) fn paint(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        res: [u32; 2],
        reveal: Option<usize>,
    ) {
        let ratio = rect.width() / res[0].max(1) as f32;
        let screen = egui::emath::TSTransform::new(rect.min.to_vec2(), ratio);
        let bounds = screen.mul_rect(self.bounds);
        let painter = painter.with_clip_rect(bounds.intersect(rect));
        let mut left = reveal.unwrap_or(usize::MAX);
        let shown = self.rows.len().min(self.capacity);
        let top = if self.center {
            self.bounds.center().y - self.leading * shown as f32 / 2.
        } else {
            self.bounds.top()
        };
        for (i, row) in self.rows.iter().take(shown).enumerate() {
            let n = row.graphemes(true).count();
            let mut job = egui::text::LayoutJob::simple(
                row.clone(),
                body_font(painter.ctx(), self.size, self.calligraphy),
                Color32::from_rgb(246, 241, 221),
                f32::INFINITY,
            );
            if left < n {
                if let Some((byte, _)) = row.grapheme_indices(true).nth(left) {
                    let mut hidden = job.sections[0].clone();
                    hidden.byte_range.start = byte;
                    hidden.format.color = Color32::TRANSPARENT;
                    job.sections[0].byte_range.end = byte;
                    job.sections.push(hidden);
                }
            }
            left = left.saturating_sub(n);
            let galley = painter.layout_job(job);
            let x = if self.align_center {
                self.bounds.center().x - galley.size().x / 2.
            } else {
                self.bounds.left()
            };
            let y = top + i as f32 * self.leading + (self.leading - galley.size().y) * 0.5;
            let mut shape = egui::epaint::TextShape::new(Pos2::new(x, y), galley, Color32::WHITE);
            shape.transform(screen);
            painter.add(shape);
        }
    }
}

fn quote_depth(depth: usize, unit: &str) -> usize {
    if "“「『（《".contains(unit) {
        depth + 1
    } else if "”」』）》".contains(unit) {
        depth.saturating_sub(1)
    } else {
        depth
    }
}

/// Split on grapheme boundaries, protecting punctuation and paired formatting.
/// The result is a proposal; callers must not write it before confirmation.
pub(crate) fn propose(node: &Value, res: [u32; 2]) -> Option<Vec<String>> {
    let m = Layout::new(node, res);
    if !m.overflows() || m.capacity == 0 {
        return None;
    }
    let source = text(node, "text");
    let body = visible(source);
    let units: Vec<_> = body.graphemes(true).collect();
    let mut cuts = vec![];
    let mut start = 0;
    let max_width = m.bounds.width().round() / m.size;
    let mut depth = 0;
    while start < units.len() {
        let (mut x, mut count, mut i) = (0., 1, start);
        let mut preferred = None;
        let mut punctuation = None;
        let mut quotes = depth;
        while let Some(&c) = units.get(i) {
            let newline = matches!(c, "\r\n" | "\n" | "\r");
            let width = advance(c);
            if newline || x > 0. && x + width > max_width + 0.001 {
                count += 1;
                x = 0.;
            }
            if count > m.capacity {
                break;
            }
            if !newline {
                x += width;
            }
            quotes = quote_depth(quotes, c);
            if "。！？；…!?.，、,：”」』）》\n".contains(c) {
                punctuation = Some(i + 1);
                if quotes == 0 {
                    preferred = punctuation;
                }
            }
            i += 1;
        }
        if i == units.len() {
            break;
        }
        if i == start {
            return None;
        }
        // Keep short quotes together. Inside a quote longer than a page,
        // use its punctuation before falling back to an arbitrary word.
        let minimum = start + (i - start) / 3;
        let mut cut = preferred
            .filter(|&p| p > minimum)
            .or_else(|| punctuation.filter(|&p| p > minimum))
            .unwrap_or(i);
        while cut > start + 1
            && (units
                .get(cut)
                .is_some_and(|c| "。！？；…!?.，、：”」』）》".contains(*c))
                || "“「『（《".contains(units[cut - 1]))
        {
            cut -= 1;
        }
        for unit in &units[start..cut] {
            depth = quote_depth(depth, unit);
        }
        cuts.push(cut);
        start = cut;
    }
    let pages = split_markup(source, &cuts)?;
    if pages.len() < 2 || pages.iter().any(|s| visible(s).trim().is_empty()) {
        return None;
    }
    Some(pages)
}

fn split_markup(source: &str, cuts: &[usize]) -> Option<Vec<String>> {
    let mut result = vec![];
    let mut page = String::new();
    let mut active: Vec<(&str, String)> = vec![];
    let mut offset = 0;
    let mut count = 0;
    let mut next = cuts.iter().copied().peekable();
    for tag in TAG.find_iter(source).map(Some).chain([None]) {
        let end = tag.map_or(source.len(), |m| m.start());
        for g in source[offset..end].graphemes(true) {
            if next.peek() == Some(&count) {
                next.next();
                for (_, close) in active.iter().rev() {
                    page.push_str(close);
                }
                result.push(std::mem::take(&mut page));
                for (open, _) in &active {
                    page.push_str(open);
                }
            }
            page.push_str(g);
            count += 1;
        }
        if let Some(tag) = tag {
            offset = tag.end();
            let s = tag.as_str();
            let tag_name = s[1..s.len() - 1]
                .trim_start_matches('/')
                .split(['=', ' '])
                .next()?
                .to_lowercase();
            if matches!(
                tag_name.as_str(),
                "b" | "i"
                    | "size"
                    | "color"
                    | "c"
                    | "u"
                    | "s"
                    | "font"
                    | "mark"
                    | "link"
                    | "align"
                    | "material"
                    | "nobr"
                    | "voffset"
                    | "cspace"
                    | "mspace"
            ) {
                if s.as_bytes()[1] == b'/' {
                    if !active.pop()?.1.eq_ignore_ascii_case(s) {
                        return None;
                    }
                } else {
                    active.push((s, format!("{}/{}{}", &s[0..1], tag_name, &s[s.len() - 1..])));
                }
            }
            page.push_str(s);
        }
    }
    if !active.is_empty() || next.next().is_some() {
        return None;
    }
    result.push(page);
    Some(result)
}

#[cfg(test)]
mod tests {
    #[test]
    fn readable_preview_wraps_long_dialogue_during_reveal_without_editing_it() {
        let ctx = egui::Context::default();
        for mode in ["character", "offscreen", "think", "narrative", "center"] {
            let node = serde_json::json!({"id":"line","mode":mode,"text":"这是很长的一句话。".repeat(50)});
            let original = node.clone();
            for cursor in [Some(0), Some(2), Some(80), Some(440), None] {
                let _ = ctx.run(egui::RawInput::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let rect = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(320.,180.));
                        let name = if matches!(mode, "center" | "center2" | "narrative") { "" } else { "远处的声音" };
                        super::readable(ui, rect, &node, name, "", 18., cursor);
                    });
                });
            }
            assert_eq!(node, original);
        }
    }

    #[test]
    fn split_keeps_paired_markup_quotes_and_combining_characters() {
        let body = format!(
            "「{}」<color=red>{{b}}{}{{/b}}</color>。",
            "雨".repeat(25),
            "你说。e\u{301}".repeat(45)
        );
        for res in [[1920, 1080], [1024, 768]] {
            let mut node = json!({"type":"say","text":body,"font_size":40});
            let parts = propose(&node, res).unwrap();
            assert_eq!(visible(&parts.concat()), visible(&body));
            for part in parts {
                assert_eq!(
                    part.matches("<color").count(),
                    part.matches("</color>").count()
                );
                assert_eq!(part.matches("{b}").count(), part.matches("{/b}").count());
                node["text"] = part.into();
                assert!(!Layout::new(&node, res).overflows());
            }
        }
    }
    use super::*;
    #[test]
    fn measured_game_wrapping_is_independent_of_sidebar_width() {
        for (res, cols) in [([1920, 1080], 37), ([1024, 768], 40)] {
            for mode in ["character", "narrative", "offscreen"] {
                let mut n = json!({"type":"say","mode":mode,"text":"雨".repeat(132)});
                let l = Layout::new(&n, res);
                assert_eq!(l.rows[0].chars().count(), cols);
                assert_eq!(l.capacity, 4);
                assert!(!l.overflows());
                n["font_size"] = 40.into();
                let l = Layout::new(&n, res);
                assert_eq!(l.rows[0].chars().count(), 26);
                assert_eq!(l.capacity, 3);
                assert!(l.overflows());
            }
        }
    }
    #[test]
    fn auto_speed_obeys_wait_and_counts_only_visible_graphemes() {
        let mut n = json!({"type":"say","text":format!(" <b>{}</b> \n {{color=red}}e\u{301}{{/color}}","他".repeat(39))});
        assert_eq!(Pace::Editor.duration(&n), 1.8);
        assert_eq!(Pace::Standard.duration(&n), 5.);
        assert_eq!(Pace::Slow.duration(&n), 6.75);
        assert_eq!(Pace::Fast.duration(&n), 3.75);
        n["auto_wait_seconds"] = 2.25.into();
        assert_eq!(Pace::Fast.duration(&n), 2.25);
        n["text"] = "天".into();
        n["auto_wait_seconds"] = 0.into();
        assert_eq!(Pace::Standard.duration(&n), 1.2);
    }
}
