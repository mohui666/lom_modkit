use super::*;
use egui::{Color32, Pos2, Rect, Stroke, Vec2};
use lom_core::portrait_alignment as alignment;

use crate::workers::{Lane, Task};
use std::sync::mpsc::TryRecvError;

struct Ready {
    texture: egui::TextureHandle,
    shape: alignment::Silhouette,
}
enum Entry {
    Decoding(Task<anyhow::Result<(egui::ColorImage, alignment::Silhouette)>>),
    Ready(Ready),
    Failed(String),
}

#[derive(Default)]
pub(super) struct Cache {
    images: BTreeMap<u64, Entry>,
    loading_frame: Option<u64>,
}

fn read(asset: &Asset, name: &str) -> anyhow::Result<image::RgbaImage> {
    anyhow::ensure!(
        asset.len() <= 256 * 1024 * 1024,
        "{}",
        crate::i18n::key("media_lab.size_limit")
    );
    let ext = std::path::Path::new(name)
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    Ok(crate::workspace::media_lab::decode_content_image(&asset.read()?, &ext)?.into_rgba8())
}

fn decode(asset: &Asset, name: &str) -> anyhow::Result<(egui::ColorImage, alignment::Silhouette)> {
    let rgba = read(asset, name)?;
    let shape = alignment::Silhouette::measure(&rgba);
    let rgba = if rgba.width().max(rgba.height()) > 1024 {
        image::DynamicImage::ImageRgba8(rgba)
            .thumbnail(1024, 1024)
            .into_rgba8()
    } else {
        rgba
    };
    Ok((
        egui::ColorImage::from_rgba_unmultiplied(
            [rgba.width() as usize, rgba.height() as usize],
            rgba.as_raw(),
        ),
        shape,
    ))
}

impl Cache {
    pub(super) fn clear(&mut self) {
        self.images.clear();
        self.loading_frame = None;
    }
    pub(super) fn pending(&self, ctx: &egui::Context) -> bool {
        self.loading_frame == Some(ctx.cumulative_frame_nr())
    }

    // The two displayed assets share one entry when aligning the reference
    // to itself. At most two RGBA textures, each at most 4 MiB, can survive.
    fn select(&mut self, ctx: &egui::Context, pair: [(&str, &Asset); 2]) {
        self.images
            .retain(|id, _| pair.iter().any(|(_, a)| *id == a.revision()));
        self.loading_frame = None;
        for (name, asset) in pair {
            let id = asset.revision();
            let entry = match self.images.get(&id) {
                Some(Entry::Decoding(task)) => match task.try_recv() {
                    Ok(Ok((pixels, shape))) => Entry::Ready(Ready {
                        texture: ctx.load_texture(
                            format!("align-{id}"),
                            pixels,
                            egui::TextureOptions::LINEAR,
                        ),
                        shape,
                    }),
                    Ok(Err(error)) => Entry::Failed(error.to_string()),
                    Err(TryRecvError::Disconnected) => {
                        Entry::Failed(crate::i18n::key("media_lab.image_invalid"))
                    }
                    Err(TryRecvError::Empty) => {
                        self.loading_frame = Some(ctx.cumulative_frame_nr());
                        continue;
                    }
                },
                Some(_) => continue,
                None => {
                    let source = asset.clone();
                    let name = name.to_owned();
                    match Lane::Images.submit(ctx, move || decode(&source, &name)) {
                        Ok(job) => {
                            self.loading_frame = Some(ctx.cumulative_frame_nr());
                            let Some(task) = job else { continue };
                            Entry::Decoding(task)
                        }
                        Err(error) => Entry::Failed(error.to_string()),
                    }
                }
            };
            self.images.insert(id, entry);
        }
    }

    fn ready(&self, source: &Asset) -> Option<&Ready> {
        match self.images.get(&source.revision())? {
            Entry::Ready(view) => Some(view),
            _ => None,
        }
    }
}

// A batch is an explicit author action. Reuse the pair already on screen,
// then read one missing asset at a time instead of copying every image.
pub(super) struct Batch {
    input: Value,
    assets: BTreeMap<String, Asset>,
    job: Option<Task<anyhow::Result<Value>>>,
}
impl ContentPanel {
    fn alignment_input(&self) -> Value {
        json!({
            "portrait_reference":alignment::reference(&self.draft),
            "portraits":self.draft["portraits"],
            "portrait_layouts":self.draft["portrait_layouts"]
        })
    }

    fn alignment_asset<'a>(&'a self, project: &'a Project, name: &str) -> Option<&'a Asset> {
        let root = self.key.strip_suffix("content.json").unwrap_or("");
        self.files
            .get(name)
            .or_else(|| project.assets.get(&format!("{root}{name}")))
    }

    fn start_alignment(&mut self, project: &Project) {
        let assets = self.draft["portraits"]
            .as_object()
            .into_iter()
            .flat_map(|v| v.values())
            .filter_map(Value::as_str)
            .filter_map(|name| {
                Some((
                    name.to_owned(),
                    self.alignment_asset(project, name)?.clone(),
                ))
            })
            .collect();
        self.aligning = Some(Batch {
            input: self.alignment_input(),
            assets,
            job: None,
        });
    }

    pub(super) fn poll_alignment(&mut self, ctx: &egui::Context, project: &Project) {
        let Some(mut batch) = self.aligning.take() else {
            return;
        };
        // Never overwrite subsequent manual adjustments, replaced files, or
        // another character. Unrelated edits (e.g. a name) remain untouched.
        if self.alignment_input() != batch.input
            || batch.assets.iter().any(|(name, a)| {
                self.alignment_asset(project, name).map(Asset::revision) != Some(a.revision())
            })
        {
            return;
        }
        if let Some(job) = &batch.job {
            match job.try_recv() {
                Ok(Ok(result)) => {
                    self.draft["portrait_reference"] = result["portrait_reference"].clone();
                    self.draft["portrait_layouts"] = result["portrait_layouts"].clone();
                    self.set_message(Ok(crate::i18n::key("common.alignment.auto_done")));
                }
                Ok(Err(error)) => self.set_message(Err(error)),
                Err(TryRecvError::Empty) => self.aligning = Some(batch),
                Err(TryRecvError::Disconnected) => self.set_message(Err(anyhow::anyhow!(
                    crate::i18n::key("media_lab.image_invalid")
                ))),
            }
            return;
        }
        match Lane::Images.submit_with(ctx, || {
            let mut input = batch.input.clone();
            let assets = batch.assets.clone();
            let mut shapes: BTreeMap<_, _> = assets
                .values()
                .filter_map(|a| Some((a.revision(), self.alignment_textures.ready(a)?.shape)))
                .collect();
            move || {
                alignment::auto_align_with(&mut input, |name| {
                    let a = assets
                        .get(name)
                        .with_context(|| format!("缺少表情图片：{name}"))?;
                    if let Some(shape) = shapes.get(&a.revision()) {
                        return Ok(*shape);
                    }
                    let shape = alignment::Silhouette::measure(&read(a, name)?);
                    shapes.insert(a.revision(), shape);
                    Ok(shape)
                })?;
                Ok(input)
            }
        }) {
            Ok(job) => {
                batch.job = job;
                self.aligning = Some(batch);
            }
            Err(error) => self.set_message(Err(error.into())),
        }
    }
}

impl ContentPanel {
    pub(super) fn alignment_controls(&mut self, ui: &mut egui::Ui, project: &Project, key: &str) {
        self.alignment_dragging = false;
        if !matches!(self.slot, 0 | 1) {
            return;
        }
        let portrait = if self.slot == 1 {
            self.portrait.clone()
        } else {
            "normal".into()
        };
        if self.draft["portraits"].get(&portrait).is_none() {
            return;
        }
        ui.collapsing(crate::i18n::key("common.alignment.section"), |ui| {
            let custom_mood = self.draft["extends"].as_str().unwrap_or("").is_empty();
            if !custom_mood {
                self.alignment_mood = false;
            }
            let mut reference = alignment::reference(&self.draft).to_owned();
            let before = reference.clone();
            crate::forms::SearchCombo::from_id_salt("portrait-reference")
                .selected_text(crate::i18n::message(
                    "common.alignment.reference_value",
                    &[("portrait", reference.clone())],
                ))
                .show_ui(ui, |ui, query| {
                    for name in self.draft["portraits"]
                        .as_object()
                        .into_iter()
                        .flat_map(|v| v.keys())
                    {
                        if !crate::forms::resource_matches(name, "", query) {
                            continue;
                        }
                        if ui
                            .selectable_value(&mut reference, name.clone(), name)
                            .clicked()
                        {
                            ui.close();
                        }
                    }
                });
            if reference != before {
                self.draft["portrait_reference"] = json!(reference);
            }
            ui.small(crate::i18n::message(
                "common.alignment.current_value",
                &[("portrait", portrait.clone())],
            ));
            let root = key.strip_suffix("content.json").unwrap_or("");
            if self.aligning.is_some() {
                ui.spinner();
            } else if ui
                .button(crate::i18n::key("common.alignment.auto_all"))
                .clicked()
            {
                self.start_alignment(project);
                self.poll_alignment(ui.ctx(), project);
            }
            let mut transform = alignment::layout(&self.draft, &portrait);
            let mut changed = false;
            ui.horizontal_wrapped(|ui| {
                for (index, label) in [(0, "横向偏移"), (1, "纵向偏移"), (2, "表情缩放（%）")]
                {
                    ui.label(tr(label));
                    let response = ui.add(
                        egui::DragValue::new(&mut transform[index]).speed(if index == 2 {
                            0.2
                        } else {
                            1.0
                        }),
                    );
                    changed |= response.changed();
                    self.alignment_dragging |=
                        response.dragged() && ui.input(|input| input.pointer.primary_down());
                }
                if ui
                    .small_button(crate::i18n::key("common.alignment.restore"))
                    .clicked()
                {
                    transform = [0.0, 0.0, 100.0];
                    if let Some(layouts) = self.draft["portrait_layouts"].as_object_mut() {
                        layouts.remove(&portrait);
                    }
                    changed = false;
                }
            });
            let filename = self.draft["portraits"][&portrait]
                .as_str()
                .unwrap_or("")
                .to_owned();
            let refname = self.draft["portraits"][&reference]
                .as_str()
                .unwrap_or("")
                .to_owned();
            let bytes = |name: &str| {
                self.files
                    .get(name)
                    .or_else(|| project.assets.get(&format!("{root}{name}")))
            };
            let (Some(current_bytes), Some(reference_bytes)) = (bytes(&filename), bytes(&refname))
            else {
                return;
            };
            self.alignment_textures.select(
                ui.ctx(),
                [(&filename, current_bytes), (&refname, reference_bytes)],
            );
            let current = self.alignment_textures.ready(current_bytes);
            let baseline = self.alignment_textures.ready(reference_bytes);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        current.is_some(),
                        egui::Button::new(crate::i18n::key("common.alignment.bottom")),
                    )
                    .clicked()
                {
                    let Some(view) = current else {
                        return;
                    };
                    match view.shape.rect(transform) {
                        Ok(bounds) => {
                            transform[1] += bounds[3] - 1080.0;
                            changed = true;
                        }
                        Err(error) => {
                            self.message_is_error = true;
                            self.message = crate::error_ui::capture(error);
                        }
                    }
                }
                if ui
                    .add_enabled(
                        custom_mood && baseline.is_some(),
                        egui::Button::new(crate::i18n::key("common.alignment.auto_bubble")),
                    )
                    .on_disabled_hover_text(crate::i18n::key("common.alignment.official_hint"))
                    .clicked()
                {
                    let transform = alignment::layout(&self.draft, &reference);
                    let Some(view) = baseline else {
                        return;
                    };
                    let geometry = view.shape.rect(transform).map(|bounds| {
                        (bounds, alignment::image_rect(view.shape.size(), transform))
                    });
                    match geometry {
                        Ok((bounds, rect)) => {
                            self.draft["mood_x"] =
                                json!((((bounds[0] + bounds[2]) / 2.0 - rect[0])
                                    / (rect[2] - rect[0])
                                    * 100.0)
                                    .round()
                                    .clamp(0.0, 100.0)
                                    as i64);
                            self.draft["mood_y"] =
                                json!(((rect[3] - bounds[1] - (bounds[3] - bounds[1]) * 0.08)
                                    / (rect[3] - rect[1])
                                    * 100.0)
                                    .round()
                                    .clamp(0.0, 100.0)
                                    as i64);
                            self.draft["portrait_reference"] = json!(reference);
                            self.message_is_error = false;
                            self.message = crate::i18n::key("common.alignment.bubble_done");
                        }
                        Err(error) => {
                            self.message_is_error = true;
                            self.message = crate::error_ui::capture(error);
                        }
                    }
                }
                ui.add_enabled(
                    custom_mood,
                    egui::Checkbox::new(
                        &mut self.alignment_mood,
                        crate::i18n::key("common.alignment.bubble_anchor"),
                    ),
                )
                .on_disabled_hover_text(crate::i18n::key("common.alignment.official_hint"));
            });
            if changed {
                self.draft["portrait_reference"] = json!(reference);
                self.draft["portrait_layouts"][&portrait] =
                    json!({"x":transform[0],"y":transform[1],"scale":transform[2]});
            }
            if let Some(message) =
                self.alignment_textures
                    .images
                    .values()
                    .find_map(|entry| match entry {
                        Entry::Failed(message) => Some(message),
                        _ => None,
                    })
            {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    crate::i18n::key("media_lab.image_invalid"),
                )
                .on_hover_text(message);
                return;
            }
            let (Some(current), Some(baseline)) = (current, baseline) else {
                ui.spinner();
                return;
            };
            ui.small(crate::i18n::key("common.alignment.hint"));
            let width = ui.available_width().min(520.0);
            let (canvas, response) =
                ui.allocate_exact_size(Vec2::new(width, width * 9.0 / 16.0), egui::Sense::drag());
            let painter = ui.painter().with_clip_rect(canvas);
            self.alignment_dragging |=
                response.dragged() && ui.input(|input| input.pointer.primary_down());
            painter.rect_filled(canvas, 3.0, Color32::from_rgb(221, 225, 230));
            let map = |rect: [f64; 4]| {
                Rect::from_min_max(
                    canvas.min
                        + Vec2::new(
                            rect[0] as f32 / 1920.0 * canvas.width(),
                            rect[1] as f32 / 1080.0 * canvas.height(),
                        ),
                    canvas.min
                        + Vec2::new(
                            rect[2] as f32 / 1920.0 * canvas.width(),
                            rect[3] as f32 / 1080.0 * canvas.height(),
                        ),
                )
            };
            let mut reference_rect = None;
            for (view, is_reference) in [(baseline, true), (current, false)] {
                let value = if is_reference {
                    alignment::layout(&self.draft, &reference)
                } else {
                    transform
                };
                let rect = map(alignment::image_rect(view.shape.size(), value));
                painter.image(
                    view.texture.id(),
                    rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::from_white_alpha(if is_reference { 65 } else { 220 }),
                );
                if is_reference {
                    reference_rect = Some(rect);
                }
            }
            if let Some(rect) = reference_rect.filter(|_| custom_mood) {
                let point = Pos2::new(
                    rect.left()
                        + rect.width() * self.draft["mood_x"].as_f64().unwrap_or(50.0) as f32
                            / 100.0,
                    rect.bottom()
                        - rect.height() * self.draft["mood_y"].as_f64().unwrap_or(90.0) as f32
                            / 100.0,
                );
                painter.circle_stroke(
                    point,
                    6.0,
                    Stroke::new(2.0_f32, Color32::from_rgb(0, 115, 200)),
                );
                painter.line_segment(
                    [point - Vec2::new(10.0, 0.0), point + Vec2::new(10.0, 0.0)],
                    Stroke::new(1.0_f32, Color32::BLUE),
                );
                if response.dragged() && self.alignment_mood {
                    if let Some(point) = response.interact_pointer_pos() {
                        self.draft["mood_x"] =
                            json!(((point.x - rect.left()) / rect.width() * 100.0)
                                .round()
                                .clamp(0.0, 100.0) as i64);
                        self.draft["mood_y"] =
                            json!(((rect.bottom() - point.y) / rect.height() * 100.0)
                                .round()
                                .clamp(0.0, 100.0) as i64);
                        self.draft["portrait_reference"] = json!(reference);
                    }
                }
            }
            if response.dragged() && !self.alignment_mood {
                let delta = ui.input(|input| input.pointer.delta());
                transform[0] += delta.x as f64 / canvas.width() as f64 * 1920.0;
                transform[1] -= delta.y as f64 / canvas.height() as f64 * 1080.0;
                self.draft["portrait_reference"] = json!(reference);
                self.draft["portrait_layouts"][&portrait] =
                    json!({"x":transform[0],"y":transform[1],"scale":transform[2]});
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn portrait(w: u32, h: u32) -> Asset {
        let mut output = std::io::Cursor::new(Vec::new());
        let mut image = image::RgbaImage::new(w, h);
        image.put_pixel(w - 1, h - 1, image::Rgba([255, 64, 8, 255]));
        image
            .write_to(&mut output, image::ImageFormat::Png)
            .unwrap();
        Asset::from(output.into_inner())
    }

    fn until(mut f: impl FnMut() -> bool) {
        let start = Instant::now();
        while !f() {
            assert!(start.elapsed() < Duration::from_secs(5), "worker not ready");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn alignment_pair_discards_replaced_images_and_suspends_without_losing_drafts() {
        let ctx = egui::Context::default();
        let mut panel = ContentPanel {
            key: "a/content.json".into(),
            draft: json!({"name":"未保存"}),
            ..Default::default()
        };
        let a = portrait(48, 77);
        let old = portrait(2, 3);
        let b = portrait(2048, 1024);
        let cache = &mut panel.alignment_textures;
        cache.select(&ctx, [("a.png", &a), ("b.png", &old)]);
        until(|| {
            cache.select(&ctx, [("a.png", &a), ("b.png", &b)]);
            !cache.pending(&ctx)
        });
        assert!(cache.ready(&old).is_none());
        assert_eq!(cache.images.len(), 2);
        assert_eq!(cache.ready(&b).unwrap().texture.size(), [1024, 512]);
        assert_eq!(cache.ready(&b).unwrap().shape.size(), [2048, 1024]);
        let texture = cache.ready(&a).unwrap().texture.id();
        cache.select(&ctx, [("a.png", &a), ("a.png", &a)]);
        assert_eq!(cache.images.len(), 1);
        assert_eq!(cache.ready(&a).unwrap().texture.id(), texture);
        let broken = Asset::from(vec![0, 1, 2]);
        until(|| {
            cache.select(&ctx, [("error.png", &broken), ("a.png", &a)]);
            !cache.pending(&ctx)
        });
        cache.select(&ctx, [("error.png", &broken), ("a.png", &a)]);
        assert!(matches!(
            cache.images.get(&broken.revision()),
            Some(Entry::Failed(_))
        ));
        panel.files.insert("a.png".into(), a);
        panel.suspend_images();
        assert!(panel.alignment_textures.images.is_empty());
        assert!(panel.has_pending());
        assert_eq!(panel.draft["name"], "未保存");
        assert_eq!(panel.files.len(), 1);
    }

    #[test]
    fn auto_alignment_honours_manual_edits_and_asset_revisions_while_working() {
        let ctx = egui::Context::default();
        let mut project = Project::new();
        let mut panel = ContentPanel {
            key: "a/content.json".into(),
            draft: json!({"portraits":{"normal":"normal.png","other":"other.png"}}),
            ..Default::default()
        };
        panel.files.insert("normal.png".into(), portrait(90, 130));
        project
            .assets
            .insert("a/other.png".into(), portrait(100, 120));
        panel.start_alignment(&project);
        panel.poll_alignment(&ctx, &project);
        panel.draft["portrait_layouts"]["other"] = json!({"x":44});
        panel.poll_alignment(&ctx, &project);
        assert!(panel.aligning.is_none());
        assert_eq!(panel.draft["portrait_layouts"], json!({"other":{"x":44}}));
        panel.start_alignment(&project);
        panel.poll_alignment(&ctx, &project);
        project
            .assets
            .insert("a/other.png".into(), portrait(35, 23));
        panel.poll_alignment(&ctx, &project);
        assert!(panel.aligning.is_none());
        assert_eq!(panel.draft["portrait_layouts"]["other"]["x"], 44);
        panel.start_alignment(&project);
        panel.draft["name"] = json!("保留");
        until(|| {
            panel.poll_alignment(&ctx, &project);
            panel.aligning.is_none()
        });
        assert!(!panel.message_is_error, "{}", panel.message);
        assert_eq!(panel.draft["name"], "保留");
        assert_eq!(panel.draft["portrait_reference"], "normal");
        let mut expected = json!({"portraits":panel.draft["portraits"]});
        alignment::auto_align(
            &mut expected,
            &BTreeMap::from([
                (
                    "normal.png".into(),
                    panel.files["normal.png"].read().unwrap().into_owned(),
                ),
                (
                    "other.png".into(),
                    project.assets["a/other.png"].read().unwrap().into_owned(),
                ),
            ]),
        )
        .unwrap();
        assert_eq!(
            panel.draft["portrait_layouts"],
            expected["portrait_layouts"]
        );
    }
}
