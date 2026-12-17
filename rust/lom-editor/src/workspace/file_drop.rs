//! Drop targets only register on the active canvas and visible dialogue rows.
//! Read and validate the private copy before applying bindings in one edit.
use super::*;
use crate::i18n::key;
use anyhow::{ensure, Result};
use lom_core::{
    content,
    project::{Asset, Assets},
};
use sha2::{Digest, Sha256};

pub(super) struct File {
    pub(super) name: String,
    pub(super) audio: bool,
    digest: String,
    data: Asset,
}
impl File {
    pub(super) fn load(path: &Path) -> Result<Self> {
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .context("文件名无效")?
            .to_string();
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let audio = matches!(ext.as_str(), "wav" | "ogg");
        ensure!(
            audio || content::IMAGE_EXTENSIONS.contains(&ext.as_str()),
            "{}  {name}",
            key("drop.unsupported")
        );
        ensure!(path.is_file(), "{}  {name}", key("drop.unsupported"));
        let data = std::fs::read(path)?;
        ensure!(!data.is_empty(), "{}", key("drop.unsupported"));
        if audio {
            let decoder = rodio::Decoder::try_from(std::io::Cursor::new(data.clone()))?;
            // Pull a sample so a header without an audio stream cannot become a binding.
            let mut decoder = decoder;
            ensure!(decoder.next().is_some(), "{}", key("drop.unsupported"));
        } else {
            let fmt = image::guess_format(&data)?;
            ensure!(
                image::ImageFormat::from_extension(&ext) == Some(fmt),
                "{}",
                key("drop.unsupported")
            );
            image::load_from_memory_with_format(&data, fmt)?;
        }
        let digest = format!("{:x}", Sha256::digest(&data));
        let data = Asset::stage(&name, data)?;
        Ok(Self {
            name,
            audio,
            digest,
            data,
        })
    }
    pub(super) fn conflict(&self, assets: &Assets) -> bool {
        assets.iter().any(|(k, v)| {
            k.starts_with("assets/user/")
                && k.rsplit('/')
                    .next()
                    .is_some_and(|n| n.eq_ignore_ascii_case(&self.name))
                && (v.len() != self.data.len()
                    || v.read().map_or(true, |b| {
                        format!("{:x}", Sha256::digest(b.as_ref())) != self.digest
                    }))
        })
    }
    pub(super) fn attach(&self, assets: &mut Assets) -> Result<String> {
        let kind = if self.audio { "audio" } else { "image" };
        let mut id = format!("{kind}.{}", &self.digest[..24]);
        let mut root = content::package_content_dir(kind, &id)?;
        for i in 1.. {
            let key = format!("{root}/content.json");
            if let Some(old) = assets.get(&key) {
                let meta = old.json()?;
                if meta["id"] == id
                    && meta["type"] == kind
                    && meta["character"].as_str().is_none_or(str::is_empty)
                {
                    if let Some(item) = meta["files"]["main"]
                        .as_str()
                        .and_then(|file| assets.get(&format!("{root}/{file}")))
                    {
                        if item.len() == self.data.len()
                            && format!("{:x}", Sha256::digest(item.read()?.as_ref())) == self.digest
                        {
                            return Ok(format!("user:{id}"));
                        }
                    }
                }
            } else if !assets.contains_key(&format!("{root}/{}", self.name)) {
                break;
            }
            id = format!("{kind}.{}_{}", &self.digest[..24], i);
            root = content::package_content_dir(kind, &id)?;
        }
        lom_core::project::check_local_asset_count(assets.len() + 2)?;
        let path = format!("{root}/{}", self.name);
        lom_core::package::canonical_archive_name(&path)?;
        let name = Path::new(&self.name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&self.name)
            .chars()
            .take(80)
            .collect::<String>();
        let mut meta = json!({"schema":1,"content_schema":1,"id":id,"type":kind,"name":name,"files":{"main":self.name}});
        if self.audio {
            meta["audio_kind"] = json!("sound");
        }
        let meta = content::content_metadata_payload(&content::normalize_content_metadata(&meta)?);
        assets.insert(
            format!("{root}/content.json"),
            lom_core::stable_json(&meta)?,
        );
        assets.insert(path, self.data.clone());
        Ok(format!("user:{id}"))
    }
}
#[derive(Clone, Copy, Default)]
struct Landing {
    at: usize,
    stage: bool,
}
pub(super) fn zone(ui: &egui::Ui, rect: egui::Rect, at: usize, stage: bool) {
    let rect = rect.intersect(ui.clip_rect());
    if !rect.is_positive() || !ui.is_enabled() {
        return;
    }
    let ctx = ui.ctx();
    let (active, drop, hover) = ctx.input(|i| {
        (
            !i.raw.hovered_files.is_empty(),
            !i.raw.dropped_files.is_empty(),
            i.pointer.latest_pos(),
        )
    });
    if !active && !drop {
        return;
    }
    let over =
        hover.is_some_and(|pos| rect.contains(pos) && ctx.layer_id_at(pos) == Some(ui.layer_id()));
    if active {
        let color = crate::shell::accent_for(ctx);
        let p = ui.painter();
        p.rect_stroke(
            rect,
            4,
            egui::Stroke::new(if over { 3.0_f32 } else { 1.0_f32 }, color),
            egui::StrokeKind::Inside,
        );
        if stage || over {
            let msg = key(if stage { "drop.stage" } else { "drop.line" });
            let box_size = egui::vec2(rect.width().min(330.), rect.height().min(40.));
            p.rect_filled(
                egui::Rect::from_center_size(rect.center(), box_size),
                4,
                egui::Color32::from_rgb(32, 53, 93),
            );
            p.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                msg,
                egui::FontId::proportional(14.),
                egui::Color32::WHITE,
            );
        }
    }
    if over && drop {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("media-drop"), Landing { at, stage }));
    }
}
pub(super) struct Dialog {
    rev: u64,
    chapter: String,
    at: usize,
    file: File,
    conflict: bool,
    usage: usize,
    overwrite: bool,
}
fn image_step(story: &mut Value, at: usize, kind: &str, reference: &str) -> Result<usize> {
    let target = &story["nodes"][at];
    if target["type"] == kind {
        let n = &mut story["nodes"][at];
        n["image"] = json!(reference);
        n["action"] = json!(if kind == "overlay" { "show" } else { "set" });
        return Ok(at);
    }
    ensure!(
        story.get("vanilla_patch").is_none() && story.get("vanilla_import").is_none(),
        "{}",
        key("drop.original")
    );
    let target = target["id"].as_str().context("无效的步骤")?.to_string();
    let ns = story["nodes"].as_array().context("缺少步骤")?;
    let ids = ns
        .iter()
        .filter_map(|n| n["id"].as_str())
        .collect::<BTreeSet<_>>();
    let id = (1..)
        .map(|i| format!("{kind}{i}"))
        .find(|k| !ids.contains(k.as_str()))
        .context("缺少编号")?;
    let mut node = json!({"type":kind,"id":id,"action":"set","image":reference,"goto":target});
    if kind == "overlay" {
        let slots = lom_core::parallel::story_actions(story)
            .filter_map(|(_, n)| n["slot"].as_str())
            .collect::<BTreeSet<_>>();
        let slot = (1..)
            .map(|i| format!("picture{i}"))
            .find(|v| !slots.contains(v.as_str()))
            .context("缺少插图槽位")?;
        node["action"] = json!("show");
        node["slot"] = json!(slot);
        node["position"] = json!("center");
    }
    let map = BTreeMap::from([(target.clone(), id.clone())]);
    if story["start"] == target {
        story["start"] = json!(id);
    }
    let ns = story["nodes"].as_array_mut().context("缺少步骤")?;
    for n in ns.iter_mut() {
        retarget(n, &map);
    }
    ns.insert(at, node);
    Ok(at)
}
impl App {
    pub(super) fn media_edit(
        &mut self,
        chapter: &str,
        rev: u64,
        story: Value,
        assets: Assets,
    ) -> Result<()> {
        ensure!(
            chapter == self.current && rev == self.document_revision,
            "{}",
            key("review.changed")
        );
        let data = lom_core::validate::catalog_with_assets(&assets)?;
        lom_core::validate::validate_story_with_catalog(&story, &data)?;
        self.track();
        self.flush();
        self.stop_preview();
        self.project.assets = assets;
        self.asset_dirty = true;
        self.project.stories.insert(chapter.into(), story);
        self.track();
        self.flush();
        self.status = key("drop.done");
        Ok(())
    }
    fn commit_drop(&mut self, d: &Dialog) -> Result<()> {
        let mut assets = self.project.assets.clone();
        let mut story = self.story().clone();
        let reference = d.file.attach(&mut assets)?;
        let node = &mut story["nodes"][d.at];
        if d.file.audio {
            ensure!(
                node["type"] == "say" && (!recordings::voiced(node) || d.overwrite),
                "{}",
                key("record.overwrite")
            );
            node["voice"] = json!(reference);
            recordings::acknowledge(node);
        } else {
            let kind = if d.usage == 0 {
                "background"
            } else {
                "overlay"
            };
            ensure!(
                node["type"] != kind || !node["image"].is_string() || d.overwrite,
                "{}",
                key("record.overwrite")
            );
            image_step(&mut story, d.at, kind, &reference)?;
        }
        self.media_edit(&d.chapter, d.rev, story, assets)?;
        self.select_step(d.at, false, false);
        Ok(())
    }
    pub(super) fn file_drop_dialog(&mut self, ctx: &egui::Context) {
        let landing = ctx.data_mut(|d| d.remove_temp::<Landing>(egui::Id::new("media-drop")));
        let paths = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.clone())
                .collect::<Vec<_>>()
        });
        if let [path] = paths.as_slice() {
            if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("txt") || e.eq_ignore_ascii_case("md"))
                && self.file_drop.is_none() && self.pending.is_none() && self.error.is_none()
            {
                self.text_mod.import(path);
                return;
            }
        }
        if self.text_mod.open { return; }
        if !paths.is_empty()
            && self.file_drop.is_none()
            && self.recordings.is_none()
            && self.apply_pending_drafts()
        {
            self.track();
            self.flush();
            if let Some(target) = landing {
                if paths.len() > 1 {
                    if paths.iter().all(|p| {
                        p.extension().is_some_and(|s| {
                            s.eq_ignore_ascii_case("wav") || s.eq_ignore_ascii_case("ogg")
                        })
                    }) {
                        self.begin_recordings(paths);
                    } else {
                        self.error = Some(key("drop.single"));
                    }
                } else {
                    match File::load(&paths[0]) {
                        Ok(file)
                            if file.audio && self.story()["nodes"][target.at]["type"] == "say"
                                || !file.audio && target.stage =>
                        {
                            let conflict = file.conflict(&self.project.assets);
                            self.file_drop = Some(Dialog {
                                rev: self.document_revision,
                                chapter: self.current.clone(),
                                at: target.at,
                                file,
                                conflict,
                                usage: 0,
                                overwrite: false,
                            });
                        }
                        Ok(_) => self.error = Some(key("drop.place")),
                        Err(e) => self.error = Some(crate::error_ui::capture(e)),
                    }
                }
            } else {
                self.status = key("drop.place");
            }
        }
        let Some(mut d) = self.file_drop.take() else {
            return;
        };
        if d.chapter != self.current || d.rev != self.document_revision {
            self.status = key("review.changed");
            return;
        }
        let mut open = true;
        let mut commit = false;
        egui::Window::new(key("drop.open"))
            .id(egui::Id::new("file-drop-confirm"))
            .open(&mut open)
            .default_width(465.)
            .show(ctx, |ui| {
                let n = &self.story()["nodes"][d.at];
                ui.strong(&d.file.name);
                ui.label(format!(
                    "{} / {} · {}",
                    d.chapter,
                    d.at + 1,
                    self.catalog.node_label(n)
                ));
                if d.conflict {
                    ui.colored_label(ui.visuals().warn_fg_color, key("drop.conflict"));
                }
                let replacing = if d.file.audio {
                    ui.label(format!(
                        "{} · {}",
                        key("writing.voice"),
                        n["text"].as_str().unwrap_or("")
                    ));
                    recordings::voiced(n).then_some(&n["voice"])
                } else {
                    ui.horizontal(|ui| {
                        for (i, k) in ["node.background", "node.overlay"].iter().enumerate() {
                            if ui.selectable_value(&mut d.usage, i, key(k)).changed() {
                                d.overwrite = false;
                            }
                        }
                    });
                    let k = if d.usage == 0 {
                        "background"
                    } else {
                        "overlay"
                    };
                    if n["type"] == k {
                        n.get("image")
                    } else {
                        ui.label(key("drop.before"));
                        None
                    }
                };
                if let Some(old) = replacing {
                    ui.checkbox(
                        &mut d.overwrite,
                        format!("{}  {old}", key("record.overwrite")),
                    );
                }
                commit = ui
                    .add_enabled(
                        replacing.is_none() || d.overwrite,
                        egui::Button::new(key("drop.accept")),
                    )
                    .clicked();
            });
        if commit {
            match self.commit_drop(&d) {
                Ok(()) => open = false,
                Err(e) => self.error = Some(crate::error_ui::capture(e)),
            }
        }
        if open {
            self.file_drop = Some(d);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_drop_events_require_the_right_landing_and_confirmation_then_undo_once() {
        let temp = tempfile::tempdir().unwrap();
        let picture = temp.path().join("雨夜.png");
        image::RgbaImage::from_pixel(20, 12, image::Rgba([24, 45, 85, 255]))
            .save(&picture)
            .unwrap();
        let clip = Path::new(env!("CARGO_MANIFEST_DIR")).join(
            "../../samples/showcase3/assets/user/audio/showcase.lin_greeting/lin_greeting.wav",
        );
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::new(&cc, None, None);
        app.install(Project::new());
        let before = app.story().clone();
        let draw = |app: &mut App, stage: bool, file: Option<&Path>, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(980., 650.),
                    )),
                    dropped_files: file
                        .into_iter()
                        .map(|path| egui::DroppedFile {
                            path: Some(path.to_path_buf()),
                            ..Default::default()
                        })
                        .collect(),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        zone(ui, ui.max_rect(), 0, stage);
                    });
                    app.file_drop_dialog(ctx);
                },
            )
        };
        let hover = || vec![egui::Event::PointerMoved(egui::pos2(42., 42.))];
        draw(&mut app, false, None, hover());
        draw(&mut app, false, Some(&picture), hover());
        assert!(app.file_drop.is_none());
        assert_eq!(app.error.take(), Some(key("drop.place")));
        for (path, stage) in [(picture.as_path(), true), (clip.as_path(), false)] {
            draw(&mut app, stage, None, hover());
            draw(&mut app, stage, Some(path), hover());
            assert!(app.file_drop.is_some(), "{:?}", app.error);
            assert_eq!(app.story(), &before);
            assert!(app.project.assets.is_empty());
            let result = draw(&mut app, stage, None, vec![]);
            let accept = key("drop.accept");
            let target = result
                .platform_output
                .accesskit_update
                .unwrap()
                .nodes
                .into_iter()
                .find(|(_, widget)| widget.label() == Some(accept.as_str()))
                .unwrap()
                .0;
            draw(
                &mut app,
                stage,
                None,
                vec![egui::Event::AccessKitActionRequest(
                    egui::accesskit::ActionRequest {
                        action: egui::accesskit::Action::Click,
                        target,
                        data: None,
                    },
                )],
            );
            assert!(app.file_drop.is_none(), "{:?}", app.error);
            assert!(!app.project.assets.is_empty());
            if stage {
                assert_eq!(app.story()["nodes"][0]["type"], "background");
                assert_eq!(app.story()["nodes"][1]["id"], "say1");
            } else {
                assert!(recordings::voiced(&app.story()["nodes"][0]));
                assert_eq!(app.story()["nodes"][0]["text"], before["nodes"][0]["text"]);
            }
            app.undo();
            assert_eq!(app.story(), &before);
            assert!(app.project.assets.is_empty());
        }
    }

    #[test]
    fn image_drop_checks_names_and_survives_moving_the_source_and_preserves_links() {
        let root = tempfile::tempdir().unwrap();
        let mut p = Project::new();
        let path = root.path().join("rain.png");
        let raster = |i: u8| {
            image::RgbaImage::from_pixel(9, 7, image::Rgba([i, 0, 0, 255]))
                .save(&path)
                .unwrap()
        };
        raster(100);
        let first = File::load(&path).unwrap();
        assert!(!first.conflict(&p.assets));
        assert!(p.assets.is_empty());
        let img = first.attach(&mut p.assets).unwrap();
        assert!(!first.conflict(&p.assets));
        assert_eq!(first.attach(&mut p.assets).unwrap(), img);
        raster(140);
        let second = File::load(&path).unwrap();
        assert!(second.conflict(&p.assets));
        let replacement = second.attach(&mut p.assets).unwrap();
        assert_ne!(replacement, img);
        let s = p.stories.get_mut("main").unwrap();
        image_step(s, 0, "background", &img).unwrap();
        image_step(s, 1, "overlay", &replacement).unwrap();
        assert_eq!(s["nodes"][0]["goto"], s["nodes"][1]["id"]);
        assert_eq!(s["nodes"][1]["goto"], "say1");
        std::fs::rename(&path, root.path().join("moved.png")).unwrap();
        let dest = root.path().join("saved");
        p.save_to(&dest).unwrap();
        let reopened = Project::open(&dest).unwrap();
        assert_eq!(reopened.assets.len(), 4);
        assert_eq!(reopened.stories["main"]["nodes"][1]["image"], replacement);
        let out = root.path().join("demo.lommod");
        p.save_to(&out).unwrap();
        Project::open(&out).unwrap();
        let unknown = root.path().join("rain.txt");
        std::fs::write(&unknown, "bad").unwrap();
        assert!(File::load(&unknown).is_err());
        assert_eq!(p.assets.len(), 4);
    }
}
