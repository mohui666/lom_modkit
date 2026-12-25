//! Portable, data-only themes. Imported names and image keys are never paths.
use super::*;
use anyhow::{ensure, Context as _, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use lom_core::project::atomic_write;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::Path, sync::Arc};
use uuid::Uuid;

pub(super) type Rgba = [u8; 4];

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Target {
    #[default]
    Window,
    Panel(u64),
    Control {
        panel: u64,
        id: u64,
        signature: u64,
        ordinal: usize,
    },
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum State {
    #[default]
    Normal,
    Hover,
    Pressed,
    Selected,
    Disabled,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Slot {
    Background,
    Surface,
    Input,
    Faint,
    Text,
    Muted,
    Accent,
    Warning,
    Error,
    Fill,
    Ink,
    Border,
    Replace(Rgba),
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub(super) struct Rule {
    pub target: Target,
    pub state: State,
    pub slot: Slot,
    pub color: Rgba,
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub(super) struct Sticker {
    pub name: String,
    pub image: usize,
    pub target: Target,
    /// Relative to the current target, not a snapshot of screen coordinates.
    pub center: [f32; 2],
    pub size: [f32; 2],
    pub rotation: f32,
    pub opacity: u8,
    pub behind: bool,
    pub visible: bool,
    pub fit: bool,
}

impl Sticker {
    pub fn rect(&self, anchor: Rect) -> Rect {
        if self.fit {
            anchor
        } else {
            Rect::from_center_size(anchor.lerp_inside(self.center), self.size.into())
        }
    }
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Skin {
    pub version: u32,
    pub name: String,
    pub base: String,
    pub rules: Vec<Rule>,
    pub stickers: Vec<Sticker>,
    pub images: BTreeMap<usize, String>,
}

pub(super) struct Picture {
    pub texture: egui::TextureHandle,
    animation: Option<crate::gif_preview::Player>,
}

impl Picture {
    pub fn load(ctx: &egui::Context, bytes: &[u8]) -> Result<Self> {
        use image::ImageFormat;
        let max = ctx.input(|i| i.max_texture_side).min(4096) as u32;
        let (pixels, animation) = match image::guess_format(bytes)? {
            ImageFormat::Gif => {
                let (player, _) = crate::gif_preview::Player::load(bytes, max)?;
                (player.first(), Some(player))
            }
            ImageFormat::Png | ImageFormat::Jpeg => {
                let mut img = image::load_from_memory(bytes)?;
                if img.width().max(img.height()) > max {
                    img = img.thumbnail(max, max);
                }
                let rgba = img.to_rgba8();
                (
                    Arc::new(egui::ColorImage::from_rgba_unmultiplied(
                        [rgba.width() as usize, rgba.height() as usize],
                        rgba.as_raw(),
                    )),
                    None,
                )
            }
            _ => anyhow::bail!("请选择 PNG、JPG 或 GIF 图片"),
        };
        Ok(Self {
            texture: ctx.load_texture("theme-sticker", pixels, egui::TextureOptions::LINEAR),
            animation,
        })
    }

    pub fn animate(&mut self, ctx: &egui::Context) {
        if let Some(pixels) = self.animation.as_mut().and_then(|p| p.update(ctx)) {
            self.texture.set(pixels, egui::TextureOptions::LINEAR);
        }
    }
}

pub(super) type Pictures = BTreeMap<usize, Picture>;

impl Skin {
    pub fn blank(base: Theme) -> Self {
        Self {
            version: 1,
            name: "我的主题".into(),
            base: base.id().into(),
            rules: vec![],
            stickers: vec![],
            images: BTreeMap::new(),
        }
    }

    pub fn base(&self) -> Theme {
        Theme::from_id(&self.base)
    }

    pub fn set(&mut self, target: Target, state: State, slot: Slot, color: Option<Rgba>) {
        self.rules
            .retain(|r| (r.target, r.state, r.slot) != (target, state, slot));
        if let Some(color) = color {
            self.rules.push(Rule {
                target,
                state,
                slot,
                color,
            });
        }
    }

    pub fn get(&self, target: Target, state: State, slot: Slot) -> Option<Rgba> {
        self.rules
            .iter()
            .rev()
            .find(|r| (r.target, r.state, r.slot) == (target, state, slot))
            .map(|r| r.color)
    }

    pub fn add(
        &mut self,
        ctx: &egui::Context,
        pictures: &mut Pictures,
        path: &Path,
    ) -> Result<usize> {
        let bytes = fs::read(path)?;
        let data = STANDARD.encode(&bytes);
        let image = if let Some((&key, _)) = self.images.iter().find(|(_, v)| **v == data) {
            key
        } else {
            let key = (0..).find(|k| !self.images.contains_key(k)).unwrap();
            pictures.insert(key, Picture::load(ctx, &bytes).context("图片解码失败")?);
            self.images.insert(key, data);
            key
        };
        let size = pictures[&image].texture.size_vec2();
        let size = (size * (190. / size.max_elem()).min(1.)).max(egui::Vec2::splat(1.));
        self.stickers.push(Sticker {
            name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            image,
            target: Target::Window,
            center: [0.5, 0.5],
            size: size.into(),
            rotation: 0.,
            opacity: 255,
            behind: false,
            visible: true,
            fit: false,
        });
        Ok(self.stickers.len() - 1)
    }

    pub fn remove(&mut self, pictures: &mut Pictures, index: usize) {
        let key = self.stickers.remove(index).image;
        if !self.stickers.iter().any(|s| s.image == key) {
            pictures.remove(&key);
            self.images.remove(&key);
        }
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            self.version == 1 && self.base().id() == self.base,
            "主题版本或基础配色不受支持"
        );
        ensure!(
            !self.name.trim().is_empty() && !self.name.contains(char::is_control),
            "请填写有效的主题名称"
        );
        for s in &self.stickers {
            ensure!(
                self.images.contains_key(&s.image),
                "贴图「{}」缺少图片",
                s.name
            );
            ensure!(
                s.size.iter().all(|n| (1.0..=32768.).contains(n))
                    && s.center.iter().all(|n| (-10.0..=11.0).contains(n))
                    && (-360.0..=360.).contains(&s.rotation),
                "贴图「{}」位置或大小异常",
                s.name
            );
        }
        Ok(())
    }

    pub fn read(ctx: &egui::Context, path: &Path) -> Result<(Self, Pictures)> {
        let mut skin: Self =
            serde_json::from_slice(&fs::read(path)?).context("不是有效的 .lomtheme 主题")?;
        skin.validate()?;
        skin.images
            .retain(|key, _| skin.stickers.iter().any(|s| s.image == *key));
        let mut pictures = Pictures::new();
        for (key, data) in &skin.images {
            let bytes = STANDARD.decode(data).context("贴图数据损坏")?;
            pictures.insert(
                *key,
                Picture::load(ctx, &bytes)
                    .with_context(|| format!("主题内第 {key} 号图片无法读取"))?,
            );
        }
        Ok((skin, pictures))
    }

    pub fn write(&self, path: &Path) -> Result<()> {
        self.validate()?;
        atomic_write(path, &serde_json::to_vec(self)?)
    }
}

pub(super) struct Library(pub PathBuf);

impl Library {
    pub fn path(&self, id: Uuid) -> PathBuf {
        self.0.join(format!("{id}.lomtheme"))
    }
    pub fn active(&self) -> Option<Uuid> {
        Uuid::parse_str(&fs::read_to_string(self.0.join("active")).ok()?).ok()
    }
    pub fn select(&self, id: Option<Uuid>) -> Result<()> {
        atomic_write(
            &self.0.join("active"),
            id.map(|id| id.to_string()).unwrap_or_default().as_bytes(),
        )
    }
    pub fn list(&self) -> Vec<(Uuid, String)> {
        #[derive(Deserialize)]
        struct Header {
            name: String,
        }
        let mut themes: Vec<_> = fs::read_dir(&self.0)
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                if path.extension()? != "lomtheme" || path.is_symlink() {
                    return None;
                }
                let id = Uuid::parse_str(path.file_stem()?.to_str()?).ok()?;
                let name = serde_json::from_reader::<_, Header>(std::io::BufReader::new(
                    fs::File::open(path).ok()?,
                ))
                .ok()?
                .name;
                Some((id, name))
            })
            .collect();
        themes.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
        themes
    }
}
