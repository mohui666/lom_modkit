use super::*;
use crate::workspace::{tabs, App};

pub(super) fn panels() -> impl Iterator<Item = (&'static str, &'static str)> {
    scene::PANELS
        .iter()
        .copied()
        .chain([("central_panel", "主工作区")])
}

/// Use text tokens so that JSON consumers with 53-bit numeric precision can round-trip IDs.
pub(super) fn key(target: Target) -> String {
    match target {
        Target::Window => "window".into(),
        Target::Panel(id) => panels()
            .find(|(s, _)| egui::Id::new(*s).value() == id)
            .map(|(s, _)| s.to_string())
            .unwrap_or_else(|| format!("panel:{id:x}")),
        Target::Control {
            panel,
            id,
            signature,
            ordinal,
        } => format!("control:{panel:x}:{id:x}:{signature:x}:{ordinal}"),
    }
}

pub(super) fn parse(s: &str) -> Result<Target> {
    if let Some((key, _)) = panels().find(|(key, _)| s == *key) {
        return Ok(Target::Panel(egui::Id::new(key).value()));
    }
    let number =
        |s: &str| u64::from_str_radix(s, 16).context("目标 ID 无效，请用 appearance targets 查询");
    Ok(match s.split(':').collect::<Vec<_>>().as_slice() {
        ["window"] => Target::Window,
        ["panel", id] => Target::Panel(number(id)?),
        ["control", p, i, s, n] => Target::Control {
            panel: number(p)?,
            id: number(i)?,
            signature: number(s)?,
            ordinal: n.parse()?,
        },
        _ => bail!("找不到目标 {s}，请用 appearance targets 查询"),
    })
}

pub(super) fn list(ctx: &egui::Context, r: &Value, base: &Path, lib: &Library) -> Result<Value> {
    let text = |key: &str| -> Result<Option<&str>> {
        r.get(key)
            .map(|v| v.as_str().with_context(|| format!("{key} 需要字符串")))
            .transpose()
    };
    let extent = |key: &str, default: u64| -> Result<f32> {
        let value = r
            .get(key)
            .map_or(Some(default), Value::as_u64)
            .filter(|v| (320..=16384).contains(v))
            .with_context(|| format!("{key} 需要 320 至 16384 的整数"))?;
        Ok(value as f32)
    };
    let size = egui::vec2(extent("width", 1660)?, extent("height", 980)?);
    let project = text("project")?.map(|s| base.join(s));
    let mut app = App::from_context(ctx, project, Some(PathBuf::new()));
    if let Some(error) = app.error.take() {
        bail!("{error}")
    }
    ensure!(
        app.project_choice.is_none() && app.source_browser.is_none(),
        "请指定单个可编辑工程或 .lommod 文件"
    );
    if let Some(chapter) = text("script")? {
        ensure!(
            app.project.stories.contains_key(chapter),
            "找不到章节 {chapter}"
        );
        app.current = chapter.into();
        app.selected = 0;
    }
    if let Some(node) = text("node")? {
        app.selected = app.story()["nodes"]
            .as_array()
            .and_then(|nodes| nodes.iter().position(|n| n["id"] == node))
            .with_context(|| format!("当前章节找不到步骤 {node}"))?;
    }
    let query = text("query")?.unwrap_or("").to_lowercase();
    let id = if r.get("id").is_some() {
        Some(ident(lib, r, false)?)
    } else {
        lib.active()
    };
    if let Some(base) = text("base")? {
        ensure!(r.get("id").is_none(), "base 和 id 请选择其一");
        app.theme = Theme::from_id(base);
        ensure!(base == app.theme.id(), "无效的基础主题 {base}");
    } else if let Some(id) = id {
        app.theme = Skin::read(ctx, &lib.path(id))?.0.base();
    }
    let theme = app.theme;
    shell::apply_theme(ctx, theme);
    app.auto_save_project = false;
    app.preview_sound = false;
    app.recovery_candidates.clear();
    app.settings_open = flag(r, "settings")?;
    let mut workspace = tabs::Workspace::new(ctx, app, false);
    ctx.enable_accesskit();
    let mut rows = vec![];
    // Resolve the native editor layout without launching a viewport or polling game/preview jobs.
    for _ in 0..3 {
        let _=ctx.run(egui::RawInput{screen_rect:Some(Rect::from_min_size(Pos2::ZERO,size)),..Default::default()},|ctx|{
            workspace.appearance_frame(ctx);
            let scene=Scene::read(ctx,true);
            rows.clear();
            for element in std::iter::once(&scene.window).chain(scene.panels.iter()).chain(scene.controls.iter()) {
                let token=key(element.target);
                if !element.name.to_lowercase().contains(&query) && !token.contains(&query){continue}
                let bounds=element.clip;
                let panel=if let Target::Control{panel,..}=element.target {Some(key(Target::Panel(panel)))}else{None};
                rows.push(json!({"target":token,"name":element.name,"state":element.state,"panel":panel,
                    "rect":[bounds.left(),bounds.top(),bounds.width(),bounds.height()]}));
            }
        });
    }
    Ok(
        json!({"ok":true,"base":theme.id(),"width":size.x,"height":size.y,"targets":rows,"layout_only":true}),
    )
}
