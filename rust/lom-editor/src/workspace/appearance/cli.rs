//! Headless appearance operations use the same theme reader and image decoder as the editor.
use super::*;
use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;

mod targets;

pub(crate) fn schema() -> Value {
    json!({
        "required":["action"],
        "optional":["library","id","name","base","colors","stickers","apply","input","output","overwrite","project","script","node","width","height","query","settings"],
        "actions":{
            "list":"List local themes and the active id",
            "get":"Read a theme by id/name (active if omitted), without embedded image data",
            "targets":"List selectable panel and control tokens for the editor layout. Optional project, script, node, base, width, height, query, settings.",
            "create":"Create a theme with name, optional base, colors, stickers, apply",
            "edit":"Edit id using name, base, colors, stickers, apply. Validate the full batch before writing.",
            "copy":"Copy id to name with optional edits",
            "apply":"Use id on next editor launch",
            "reset":"Return to built-in theme and keep the library",
            "delete":"Delete one inactive theme by explicit id",
            "import":"Validate input .lomtheme and create an independent copy, optional name, apply",
            "export":"Write id to output .lomtheme. Existing file requires overwrite=true",
            "check":"Validate input .lomtheme including images, without saving"
        },
        "builtin":Theme::ALL.iter().map(|t|json!({"id":t.id(),"name":t.label()})).collect::<Vec<_>>(),
        "panels":targets::panels().map(|(k,n)|json!({"target":k,"name":n})).collect::<Vec<_>>(),
        "colors":{"target":"window (default), panel key or a token from targets","state":["normal","hover","pressed","selected","disabled"],
             "state_slots":["fill","ink","border"],"normal_slots":["background","surface","input","faint","text","muted","accent","warning","error","replace:#RRGGBBAA"],
             "color":"#RRGGBB, #RRGGBBAA or inherit"},
        "stickers":{"op":["add","set","copy","move","remove"],"index":"zero-based, processed in order, 0 is backmost",
            "path":"required for add, PNG/JPG/GIF","to":"move destination index","target":"window, panel key or control token",
            "center":"[x,y] relative to target, [0.5,0.5] is center","size":"[width,height] in logical points",
            "rotation":"degrees -360..360","opacity":"0..255","layer":["front","back"],"visible":"boolean","fit":"stretch to target"},
        "example":{"action":"create","name":"青竹","base":"mist","colors":[{"target":"commands","slot":"fill","state":"hover","color":"#83B6A3"}],
            "stickers":[{"op":"add","path":"lantern.gif","target":"preview","center":[0.8,0.2],"opacity":180}],"apply":true},
        "result":"JSON, no MOD or game writes. New themes are not activated unless apply=true."
    })
}

pub(crate) fn simple(args: &[&str]) -> Option<Result<Value>> {
    let request = match args {
        [] | ["schema" | "--help" | "-h"] => return Some(Ok(schema())),
        [op @ ("list" | "get" | "targets" | "reset")] => json!({"action":op}),
        [op @ ("get" | "apply"), id] => json!({"action":op,"id":id}),
        _ => return None,
    };
    Some(execute(&request, Path::new(".")))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PaintEdit {
    target: Option<String>,
    #[serde(default)]
    state: State,
    slot: String,
    color: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StickerEdit {
    op: String,
    index: Option<usize>,
    to: Option<usize>,
    path: Option<PathBuf>,
    target: Option<String>,
    center: Option<[f32; 2]>,
    size: Option<[f32; 2]>,
    rotation: Option<f32>,
    opacity: Option<u8>,
    layer: Option<String>,
    visible: Option<bool>,
    fit: Option<bool>,
}

fn rgba(s: &str) -> Result<Rgba> {
    editor::parse(s).with_context(|| format!("无效颜色 {s}，请用 #RRGGBB 或 #RRGGBBAA"))
}

impl PaintEdit {
    fn apply(self, skin: &mut Skin) -> Result<()> {
        let target = targets::parse(self.target.as_deref().unwrap_or("window"))?;
        let slot = if let Some(from) = self.slot.strip_prefix("replace:") {
            Slot::Replace(rgba(from)?)
        } else {
            serde_json::from_value::<Slot>(Value::String(self.slot))?
        };
        ensure!(
            self.state == State::Normal || matches!(slot, Slot::Ink | Slot::Fill | Slot::Border),
            "只有 fill、ink、border 可设置控件状态"
        );
        let value = if self.color == "inherit" {
            None
        } else {
            Some(rgba(&self.color)?)
        };
        skin.set(target, self.state, slot, value);
        Ok(())
    }
}

impl StickerEdit {
    fn apply(
        self,
        ctx: &egui::Context,
        skin: &mut Skin,
        images: &mut Pictures,
        base: &Path,
    ) -> Result<()> {
        let count = skin.stickers.len();
        ensure!(self.to.is_none() || self.op == "move", "只有 move 支持 to");
        let index = if self.op == "add" {
            ensure!(self.index.is_none(), "add 无需 index");
            let path = base.join(self.path.context("add 需要 path")?);
            skin.add(ctx, images, &path)
                .with_context(|| format!("无法加载 {}", path.display()))?
        } else {
            ensure!(self.path.is_none(), "只有 add 支持 path");
            let i = self.index.context("请提供贴图 index，从 0 开始")?;
            ensure!(i < count, "贴图 index={i} 超出范围，当前有 {count} 张");
            match self.op.as_str() {
                "set" => i,
                "copy" => {
                    skin.stickers.push(skin.stickers[i].clone());
                    count
                }
                "move" | "remove" => {
                    ensure!(
                        self.target.is_none()
                            && self.center.is_none()
                            && self.size.is_none()
                            && self.rotation.is_none()
                            && self.opacity.is_none()
                            && self.layer.is_none()
                            && self.visible.is_none()
                            && self.fit.is_none(),
                        "move/remove 不能同时修改贴图，请另加一条 set"
                    );
                    if self.op == "remove" {
                        skin.remove(images, i);
                    } else {
                        let to = self.to.context("move 需要 to")?;
                        ensure!(to < count, "目标图层 to={to} 超出范围");
                        let moved = skin.stickers.remove(i);
                        skin.stickers.insert(to, moved);
                    }
                    return Ok(());
                }
                _ => bail!("未知贴图操作 {}", self.op),
            }
        };
        let s = &mut skin.stickers[index];
        if let Some(t) = self.target {
            s.target = targets::parse(&t)?;
        }
        if let Some(v) = self.center {
            s.center = v;
        }
        if let Some(v) = self.size {
            s.size = v;
        }
        if let Some(v) = self.rotation {
            s.rotation = v;
        }
        if let Some(v) = self.opacity {
            s.opacity = v;
        }
        if let Some(v) = self.visible {
            s.visible = v;
        }
        if let Some(v) = self.fit {
            s.fit = v;
        }
        if let Some(v) = self.layer {
            s.behind = match v.as_str() {
                "back" => true,
                "front" => false,
                _ => bail!("layer 需要 front 或 back"),
            };
        }
        Ok(())
    }
}

fn describe(skin: &Skin) -> Value {
    let colors=skin.rules.iter().map(|r| {
        let slot=if let Slot::Replace(c)=r.slot {json!(format!("replace:{}",editor::hex(c)))}else{json!(r.slot)};
        json!({"target":targets::key(r.target),"slot":slot,"state":r.state,"color":editor::hex(r.color)})
    }).collect::<Vec<_>>();
    let stickers=skin.stickers.iter().enumerate().map(|(index,s)|json!({
        "index":index,"name":s.name,"image":s.image,"target":targets::key(s.target),"center":s.center,"size":s.size,
        "rotation":s.rotation,"opacity":s.opacity,"layer":if s.behind{"back"}else{"front"},"visible":s.visible,"fit":s.fit,
    })).collect::<Vec<_>>();
    json!({"name":skin.name,"base":skin.base,"colors":colors,"stickers":stickers,"image_count":skin.images.len()})
}

fn ident(lib: &Library, request: &Value, active_ok: bool) -> Result<Uuid> {
    let Some(v) = request.get("id") else {
        ensure!(active_ok, "请提供主题 id");
        return lib.active().context("没有正在使用的自定义主题，请指定 id");
    };
    let query = v.as_str().context("id 需要主题 UUID 或唯一名称")?;
    if let Ok(id) = Uuid::parse_str(query) {
        if lib.path(id).is_file() {
            return Ok(id);
        }
    }
    let matches: Vec<_> = lib
        .list()
        .into_iter()
        .filter(|(_, name)| name == query)
        .collect();
    ensure!(!matches.is_empty(), "找不到主题「{query}」");
    ensure!(matches.len() == 1, "存在同名主题，请改用 UUID");
    Ok(matches[0].0)
}

fn path(root: &Path, r: &Value, k: &str) -> Result<PathBuf> {
    let name = r[k]
        .as_str()
        .filter(|v| !v.is_empty())
        .with_context(|| format!("需要路径 {k}"))?;
    Ok(root.join(name))
}

fn flag(r: &Value, k: &str) -> Result<bool> {
    r.get(k).map_or(Ok(false), |v| {
        v.as_bool()
            .with_context(|| format!("{k} 需要 true 或 false"))
    })
}

pub(crate) fn execute(r: &Value, base: &Path) -> Result<Value> {
    let action = r["action"]
        .as_str()
        .context("请提供 action，使用 appearance schema 查看示例")?;
    let fields: &[&str] = match action {
        "list" | "reset" => &[],
        "get" | "apply" | "delete" => &["id"],
        "targets" => &[
            "project", "script", "node", "width", "height", "query", "settings", "base", "id",
        ],
        "create" => &["name", "base", "colors", "stickers", "apply"],
        "edit" | "copy" => &["id", "name", "base", "colors", "stickers", "apply"],
        "import" => &["input", "name", "apply"],
        "export" => &["id", "output", "overwrite"],
        "check" => &["input"],
        _ => bail!("未知外观操作 {action}，使用 appearance schema 查看操作列表"),
    };
    for k in r.as_object().unwrap().keys() {
        ensure!(
            matches!(k.as_str(), "action" | "library") || fields.contains(&k.as_str()),
            "{action} 不支持字段 {k}"
        );
    }
    let lib = Library(if r.get("library").is_some() {
        path(base, r, "library")?
    } else {
        super::super::user_root().join("rust/appearance")
    });
    let ctx = egui::Context::default();
    let active = lib.active();
    match action {
        "list" => {
            return Ok(
                json!({"ok":true,"library":lib.0,"active":active.map(|id|id.to_string()),
            "themes":lib.list().iter().map(|(id,n)|json!({"id":id.to_string(),"name":n,"active":Some(*id)==active})).collect::<Vec<_>>()}),
            )
        }
        "targets" => return targets::list(&ctx, r, base, &lib),
        "reset" => {
            lib.select(None)?;
            return Ok(json!({"ok":true,"active":null,"next_launch":true}));
        }
        "delete" => {
            let id = ident(&lib, r, false)?;
            ensure!(Some(id) != active, "该主题正在使用，请先切换或 reset");
            std::fs::remove_file(lib.path(id))?;
            return Ok(json!({"ok":true,"deleted":id.to_string()}));
        }
        _ => {}
    }
    let new = matches!(action, "create" | "copy" | "import");
    let (id, mut skin, mut pictures) = match action {
        "create" => (Uuid::new_v4(), Skin::blank(Theme::Mist), Pictures::new()),
        "import" | "check" => {
            let from = path(base, r, "input")?;
            let (s, images) = Skin::read(&ctx, &from)
                .with_context(|| format!("读取主题失败 {}", from.display()))?;
            if action == "check" {
                return Ok(json!({"ok":true,"theme":describe(&s)}));
            }
            (Uuid::new_v4(), s, images)
        }
        _ => {
            let id = ident(&lib, r, matches!(action, "get" | "export"))?;
            let (s, images) = Skin::read(&ctx, &lib.path(id))?;
            (if new { Uuid::new_v4() } else { id }, s, images)
        }
    };
    let mut result = json!({"ok":true,"id":id.to_string()});
    match action {
        "get" => {}
        "export" => {
            let out = path(base, r, "output")?;
            ensure!(
                out.extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("lomtheme")),
                "output 需要 .lomtheme 扩展名"
            );
            ensure!(
                flag(r, "overwrite")? || !out.try_exists()?,
                "导出文件已存在，如需覆盖请传 overwrite=true"
            );
            skin.write(&out)?;
            result["output"] = json!(out);
        }
        "apply" => {
            lib.select(Some(id))?;
        }
        _ => {
            let apply = flag(r, "apply")?;
            if r.get("name").is_some() || matches!(action, "create" | "copy") {
                skin.name = r["name"]
                    .as_str()
                    .context("请填写主题名称 name")?
                    .trim()
                    .to_owned();
            }
            if let Some(v) = r.get("base") {
                skin.base = v.as_str().context("base 需要内置主题 ID")?.into();
            }
            if let Some(v) = r.get("colors") {
                for (i, edit) in v.as_array().context("colors 需要数组")?.iter().enumerate() {
                    serde_json::from_value::<PaintEdit>(edit.clone())
                        .map_err(anyhow::Error::from)
                        .and_then(|op| op.apply(&mut skin))
                        .with_context(|| format!("colors[{i}]"))?;
                }
            }
            if let Some(v) = r.get("stickers") {
                for (i, edit) in v
                    .as_array()
                    .context("stickers 需要数组")?
                    .iter()
                    .enumerate()
                {
                    serde_json::from_value::<StickerEdit>(edit.clone())
                        .map_err(anyhow::Error::from)
                        .and_then(|op| op.apply(&ctx, &mut skin, &mut pictures, base))
                        .with_context(|| format!("stickers[{i}]"))?;
                }
            }
            if action == "import" && r.get("name").is_none() {
                let names = lib.list();
                let old = skin.name.clone();
                let mut n = 2;
                while names.iter().any(|(_, name)| name == &skin.name) {
                    skin.name = format!("{old} ({n})");
                    n += 1;
                }
            }
            skin.write(&lib.path(id))?;
            if apply {
                lib.select(Some(id))?;
            }
        }
    }
    result["active"] = json!(lib.active() == Some(id));
    result["theme"] = describe(&skin);
    Ok(result)
}
