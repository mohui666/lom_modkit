//! Offline screenplay import. Emit ordinary editable Story v2 nodes only.
use crate::{project::Project, validate::editor_data};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::{Path, PathBuf},
    sync::LazyLock,
};
use unicode_segmentation::UnicodeSegmentation;

const LIMIT: usize = 2 * 1024 * 1024;
pub fn read(path: &Path) -> Result<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take((LIMIT + 1) as u64)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= LIMIT, "文本超过 2 MiB，请拆成几部作品。");
    String::from_utf8(bytes).context("请将文本另存为 UTF-8 再导入。")
}

#[derive(Default)]
pub struct Options {
    pub title: String,
    pub author: String,
    pub plain: bool,
    /// Source label -> catalog ID. Empty ID explicitly selects offscreen dialogue.
    pub roles: BTreeMap<String, String>,
    /// Empty uses the opening narration to choose a view.
    pub view: String,
}

#[derive(Debug)]
pub struct Draft {
    pub project: Project,
    pub lines: usize,
    pub choices: usize,
    pub cast: BTreeMap<String, String>,
    pub offscreen: BTreeSet<String>,
    pub chapters: Vec<String>,
    pub review: BTreeMap<usize, BTreeSet<String>>,
    /// Chapter/node -> [requested view, exported view]. Kept outside the Story schema.
    pub view_substitutions: BTreeMap<String, [String; 2]>,
}

impl Draft {
    /// A new generation always owns a fresh save identity. Never replace a previous work.
    pub fn export(&self, output: &Path) -> Result<PathBuf> {
        ensure!(
            output.extension().is_some_and(|e| e == "lommod"),
            "请使用 .lommod 扩展名。"
        );
        ensure!(
            !output.try_exists()?,
            "文件已存在，请选择新文件名。更新已有作品请直接打开原包编辑。"
        );
        let dir = output
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir)?;
        let tmp = tempfile::NamedTempFile::new_in(dir)?.into_temp_path();
        self.project.export(&tmp)?;
        tmp.persist_noclobber(output)?;
        Ok(output.to_owned())
    }
}

fn items(key: &str) -> &'static [Value] {
    editor_data()[key]
        .as_array()
        .expect("embedded resource catalog")
}

static ACTORS: LazyLock<BTreeMap<&str, &'static Value>> = LazyLock::new(|| {
    let mut by_name = BTreeMap::new();
    let mut actors = BTreeMap::new();
    for row in items("characters") {
        let id = row["id"].as_str().unwrap();
        let name = row["name"].as_str().unwrap();
        actors.insert(id, row);
        by_name.entry(name).or_insert_with(Vec::new).push(row);
    }
    for (name, rows) in by_name {
        // A single base form plus costume/age variants is unambiguous.
        let base: Vec<_> = rows
            .iter()
            .filter(|r| !r["id"].as_str().unwrap().contains('_'))
            .collect();
        if rows.len() == 1 {
            actors.entry(name).or_insert(rows[0]);
        } else if let [row] = base.as_slice() {
            let prefix = format!("{}_", row["id"].as_str().unwrap());
            if rows
                .iter()
                .all(|r| r["id"] == row["id"] || r["id"].as_str().unwrap().starts_with(&prefix))
            {
                actors.entry(name).or_insert(row);
            }
        }
    }
    for (alias, id) in [
        ("赵活", "player"),
        ("趙活", "player"),
        ("阿活", "player"),
        ("小师妹", "sister1"),
        ("小師妹", "sister1"),
        ("唐默鈴", "sister1"),
        ("大师兄", "brother1"),
        ("大師兄", "brother1"),
        ("二师兄", "brother2"),
        ("二師兄", "brother2"),
        ("三师兄", "brother3"),
        ("三師兄", "brother3"),
        ("四师兄", "brother4"),
        ("四師兄", "brother4"),
    ] {
        if let Some(&row) = actors.get(id) {
            actors.insert(alias, row);
        }
    }
    actors
});

const VIEWS: &[(&str, &str, &str)] = &[
    ("校场", "center", "center_night"),
    ("校場", "center", "center_night"),
    ("客栈", "inn1", "inn1_night"),
    ("客棧", "inn1", "inn1_night"),
    ("树林", "forest", "forest_night"),
    ("樹林", "forest", "forest_night"),
    ("正心堂", "tang_mall", "tang_mall_night"),
    ("后山", "backmountain", "backmountain2_night"),
    ("後山", "backmountain", "backmountain2_night"),
    ("杏花林", "blossom", "blossom_night"),
    ("炼丹房", "alchemy", "alchemy_night"),
    ("煉丹房", "alchemy", "alchemy_night"),
    ("唐门大门", "tang_door1", "tang_door_night1"),
    ("唐門大門", "tang_door1", "tang_door_night1"),
    ("唐门门口", "tang_door1", "tang_door_night1"),
    ("唐門門口", "tang_door1", "tang_door_night1"),
    ("外堡", "fortress", "fortress_night"),
    ("悬崖", "cliff", "cliff_night"),
    ("懸崖", "cliff", "cliff_night"),
    ("峭壁", "cliff", "cliff_night"),
];

/// These three shipped textures contain identical paper artwork. Resolve only
/// during text import, so the preview and Lua agree without remapping old works.
pub fn replacement_view(id: &str) -> Option<&'static str> {
    match id {
        "tang_door1" => Some("fortress"),
        "tang_door_night1" => Some("fortress_night"),
        "cliff" => Some("mountain1"),
        _ => None,
    }
}

fn resource(key: &str, name: &str) -> Result<&'static str> {
    let rows = items(key);
    let name = if key == "views" {
        let location = name
            .trim_end_matches("夜晚")
            .trim_end_matches("白天")
            .trim_end_matches(['_', ' ']);
        VIEWS
            .iter()
            .find(|r| r.0 == location)
            .map(|&(_, day, night)| if name.ends_with("夜晚") { night } else { day })
            .unwrap_or(name)
    } else {
        name
    };
    let mut matches = rows.iter().filter(|r| r["name"] == name);
    let row = rows
        .iter()
        .find(|r| r["id"] == name)
        .or_else(|| {
            let row = matches.next()?;
            matches.next().is_none().then_some(row)
        })
        .with_context(|| format!("找不到唯一的素材「{name}」，请填写素材库中的 {key} 编号。"))?;
    Ok(row["id"].as_str().unwrap())
}

fn setting(opening: &str) -> &'static str {
    let night = ["夜", "月光", "月色", "天黑", "更鼓"]
        .iter()
        .any(|s| opening.contains(s));
    let (_, day, dark) = VIEWS
        .iter()
        .copied()
        .filter_map(|v| opening.find(v.0).map(|i| (i, v)))
        .min_by_key(|v| v.0)
        .map(|v| v.1)
        .unwrap_or(("", "center", "center_night"));
    if night {
        dark
    } else {
        day
    }
}

// Keep grapheme clusters and markup intact. Prefer complete sentences over a hard cut.
fn pages(text: &str) -> Vec<&str> {
    if text.contains(['<', '{']) {
        return vec![text];
    }
    let mut result = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let mut sentence = None;
        let mut pause = None;
        let mut end = rest.len();
        for (i, (byte, g)) in rest.grapheme_indices(true).enumerate() {
            if i >= 96 {
                end = sentence.or(pause).unwrap_or(byte);
                break;
            }
            if i >= 39 {
                match g {
                    "。" | "！" | "？" | "!" | "?" | "…" | "」" | "”" | "』" => {
                        sentence = Some(byte + g.len())
                    }
                    "，" | "；" | "、" | "," | " " | "." => pause = Some(byte + g.len()),
                    _ => {}
                }
            }
        }
        let (page, tail) = rest.split_at(end);
        if page.trim().is_empty() || (!tail.is_empty() && tail.trim().is_empty()) {
            result.push(rest);
            break;
        }
        result.push(page);
        rest = tail;
    }
    result
}

mod recognize;

// Reuse the same checked aliases when adding a short script to an open
// chapter. The caller still resolves IDs against the project's live catalog.
pub(crate) fn known_actor(name: &str) -> Option<&'static str> {
    ACTORS.get(name)?.get("id")?.as_str()
}
pub(crate) fn known_portrait<'a>(actor: &'a Value, hint: &str) -> Option<&'a str> {
    recognize::portrait(actor, hint)
}

#[derive(Default)]
struct Chapter {
    line: usize,
    title: String,
    nodes: Vec<Value>,
    exits: Vec<(usize, String, String)>,
}

fn split_arrow(s: &str) -> Option<(&str, &str)> {
    s.split_once("->").or_else(|| s.split_once('→'))
}

impl Chapter {
    fn append(&mut self, line: usize, s: &str, options: &Options, draft: &mut Draft) -> Result<()> {
        if !options.plain {
            if let Some((label, target)) = s.strip_prefix("- ").and_then(split_arrow) {
                ensure!(
                    !label.trim().is_empty() && !target.trim().is_empty(),
                    "请填写选项文字和目标章节。"
                );
                ensure!(
                    self.exits.iter().all(|e| !e.1.is_empty()) && self.exits.len() < 4,
                    "每组可写 2～4 个选项，请勿和直接跳转混用。"
                );
                self.exits
                    .push((line, label.trim().into(), target.trim().into()));
                return Ok(());
            }
            ensure!(
                self.exits.is_empty(),
                "跳转后还有正文，请用「# 章节名」另起一章，或将跳转移到章末。"
            );
            if let Some(target) = s.strip_prefix("->").or_else(|| s.strip_prefix('→')) {
                ensure!(!target.trim().is_empty(), "请在箭头后填章节名或「结束」。");
                self.exits.push((line, String::new(), target.trim().into()));
                return Ok(());
            }
            if let Some(command) = s.strip_prefix('@') {
                let (key, name) = command
                    .split_once([' ', ':', '：'])
                    .unwrap_or((command, ""));
                let name = name.trim();
                let node = match key {
                    "场景" | "場景" | "背景" => resource("views", name)
                        .ok()
                        .map(|id| json!({"type":"scene","view":id})),
                    "音乐" | "音樂" => resource("music", name)
                        .ok()
                        .map(|id| json!({"type":"music","name":id})),
                    "音效" => resource("sounds", name)
                        .ok()
                        .map(|id| json!({"type":"sound","name":id})),
                    _ => None,
                };
                if let Some(node) = node {
                    self.nodes.push(node);
                    return Ok(());
                }
            }
        }
        recognize::write(self, line, s, options, draft);
        Ok(())
    }
}

// Place a solo speaker in the centre. For conversations retain two slots and
// replace the least recent speaker, so a returning character never overlaps.
fn stage(nodes: Vec<Value>, view: &str) -> Vec<Value> {
    let mut out = Vec::new();
    if nodes.first().is_none_or(|n| n["type"] != "scene") {
        out.push(json!({"type":"scene","view":view}));
    }
    let mut slots = [None, None];
    let mut next = 0;
    let mut solo = true;
    for (i, n) in nodes.iter().enumerate() {
        if n["type"] == "scene" {
            if slots.iter().any(Option::is_some) {
                out.push(json!({"type":"hide_all"}));
            }
            slots = [None, None];
            next = 0;
        }
        if let Some(id) = n["character"].as_str() {
            if slots == [None, None] {
                solo = !nodes[i + 1..]
                    .iter()
                    .take_while(|n| n["type"] != "scene")
                    .filter_map(|n| n["character"].as_str())
                    .any(|other| other != id);
            }
            if let Some(slot) = slots.iter().position(|&s| s == Some(id)) {
                next = 1 - slot;
            } else {
                if let Some(previous) = slots[next] {
                    out.push(json!({"type":"hide","character":previous,"fadeDuration":0.15,"wait_for_completion":true}));
                }
                let position = if solo { "M" } else { ["L1", "R1"][next] };
                out.push(json!({"type":"show","character":id,"portrait":n["portrait"],"position":position,
                    "facing":(["right","left"][next]),"fadeDuration":0.2,"wait_for_completion":true}));
                slots[next] = Some(id);
                next = 1 - next;
            }
        }
        out.push(n.clone());
    }
    out
}

pub fn generate(text: &str, title: &str, plain: bool) -> Result<Draft> {
    build(
        text,
        &Options {
            title: title.into(),
            plain,
            ..Default::default()
        },
    )
}

pub fn build(text: &str, options: &Options) -> Result<Draft> {
    ensure!(text.len() <= LIMIT, "文本超过 2 MiB，请拆成几部作品。");
    ensure!(
        !text.contains('\0'),
        "文本中含空字符，请使用 UTF-8 纯文本。"
    );
    let mut draft = Draft {
        project: Project::new_scenario("sandbox"),
        lines: 0,
        choices: 0,
        cast: BTreeMap::new(),
        offscreen: BTreeSet::new(),
        chapters: Vec::new(),
        review: BTreeMap::new(),
        view_substitutions: BTreeMap::new(),
    };
    let mut chapters = Vec::new();
    let mut current = Chapter::default();
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let rows: Vec<_> = text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .collect();
    let mut skip = 0;
    for (i, &s) in rows.iter().enumerate() {
        if i < skip {
            continue;
        }
        ensure!(
            i < 50_000,
            "第 {} 行：单次最多导入五万行，请分卷制作。",
            i + 1
        );

        if s.is_empty() {
            continue;
        }
        let line = i + 1;
        if let Some(title) = recognize::heading(s).filter(|_| !options.plain) {
            if current.line > 0 {
                chapters.push(current)
            }

            ensure!(
                title != "结束" && title != "結束" && title.chars().count() <= 80,
                "第 {line} 行：章节名最多 80 字，「结束」是保留字。"
            );
            current = Chapter {
                title: title.into(),
                line,
                ..Default::default()
            };
            continue;
        }
        if current.line == 0 {
            current.line = line
        }
        if !options.plain && current.exits.is_empty() {
            if let Some(name) = recognize::standalone(s, options) {
                if let Some(&next) = rows.get(i + 1).filter(|&&n| {
                    !n.is_empty()
                        && !n.starts_with(['@', '#', '-', '→'])
                        && recognize::heading(n).is_none()
                        && recognize::number(n).is_none()
                        && !recognize::has_speaker(n, options)
                }) {
                    recognize::write(
                        &mut current,
                        line,
                        &format!("{name}：{next}"),
                        options,
                        &mut draft,
                    );
                    skip = i + 2;
                    continue;
                }
            }
            if recognize::number(s).is_some_and(|(n, _)| n == 1) {
                let list: Vec<_> = rows[i..]
                    .iter()
                    .take(5)
                    .map_while(|r| recognize::number(r))
                    .enumerate()
                    .take_while(|(j, (n, _))| j + 1 == *n)
                    .map(|(_, (_, label))| label)
                    .collect();
                if (2..=4).contains(&list.len()) {
                    let next = rows[i + list.len()..].iter().find(|r| !r.is_empty());
                    if next.is_none_or(|next| recognize::heading(next).is_some()) {
                        for (j, label) in list.iter().enumerate() {
                            let (label, target) = split_arrow(label).unwrap_or((label, ""));
                            ensure!(
                                !label.trim().is_empty(),
                                "第 {} 行：请填写选项文字。",
                                line + j
                            );
                            current.exits.push((
                                line + j,
                                label.trim().into(),
                                target.trim().into(),
                            ));
                        }
                        skip = i + list.len();
                        continue;
                    }
                    draft.review.entry(line).or_default().insert(
                        "编号列表后还有正文，已按旁白保留。若是分支，请移至章末并指定去向。".into(),
                    );
                }
            }
        }
        current
            .append(line, s, options, &mut draft)
            .with_context(|| format!("第 {line} 行"))?;
    }
    ensure!(current.line != 0, "请先输入剧情文本。");
    chapters.push(current);
    let mut names = BTreeMap::new();
    for (i, ch) in chapters.iter_mut().enumerate() {
        if ch.title.is_empty() {
            ch.title = "开篇".into()
        }
        ensure!(
            names.insert(ch.title.clone(), i).is_none(),
            "第 {} 行：章节名「{}」重复，请改名。",
            ch.line,
            ch.title
        );
        ensure!(
            ch.nodes.iter().any(|n| n["type"] == "say") || ch.exits.len() >= 2,
            "第 {} 行：「{}」缺少内容，请补充对白或旁白。",
            ch.line,
            ch.title
        );
        draft.chapters.push(if i == 0 {
            "main".into()
        } else {
            format!("chapter{:04}", i + 1)
        });
    }
    let title = options.title.trim();
    let name = if !title.is_empty() {
        title
    } else if chapters[0].title != "开篇" {
        &chapters[0].title
    } else {
        "未命名剧本"
    };
    draft.project.manifest["name"] = json!(name);
    if !options.author.trim().is_empty() {
        draft.project.manifest["author"] = json!(options.author.trim());
    }
    crate::validate::validate_manifest(&draft.project.manifest)?;
    let mut links = vec![Vec::new(); chapters.len()];
    let mut returns = vec![Vec::new(); chapters.len()];
    let mut endings = Vec::new();
    let titles: Vec<_> = chapters.iter().map(|c| c.title.clone()).collect();
    let mut lines = Vec::new();
    for (i, ch) in chapters.into_iter().enumerate() {
        lines.push(ch.line);
        let id = &draft.chapters[i];
        let opening = ch
            .nodes
            .iter()
            .filter(|n| n["type"] == "say" && n["mode"] == "narrative")
            .filter_map(|n| n["text"].as_str())
            .take(3)
            .collect::<Vec<_>>()
            .join(" ");
        let view = if options.view.is_empty() {
            setting(&opening)
        } else {
            resource("views", &options.view)?
        };
        let mut nodes = stage(ch.nodes, view);
        let mut exits = ch.exits;
        if exits.is_empty() {
            exits.push((
                ch.line,
                String::new(),
                titles.get(i + 1).cloned().unwrap_or_else(|| "结束".into()),
            ));
        }
        if exits.len() == 1 {
            ensure!(
                exits[0].1.is_empty(),
                "第 {} 行：选项至少要有两个，直接跳转请写「-> 章节名」。",
                exits[0].0
            );
        } else {
            let start = nodes.len() + 2;
            let options: Vec<_> = exits
                .iter()
                .enumerate()
                .map(|(j, (_, label, _))| json!({"text":label,"goto":format!("n{}",start+j)}))
                .collect();
            nodes.push(json!({"type":"choice","options":options}));
            draft.choices += 1;
        }
        for (line, label, mut target) in exits {
            if target.is_empty() {
                if names.get(&label).is_some_and(|&to| to != i) {
                    target = label.clone();
                } else {
                    target = titles.get(i + 1).cloned().unwrap_or_else(|| "结束".into());
                    draft.review.entry(line).or_default().insert(format!(
                        "选项「{label}」未指定去向，暂接「{target}」。可在行尾添加 → 章名。"
                    ));
                }
            }
            if matches!(target.as_str(), "结束" | "結束") {
                endings.push(i);
                nodes.push(json!({"type":"goto_scene","scene":"Title"}));
            } else {
                let &j = names.get(&target).with_context(|| {
                    format!(
                        "第 {line} 行：找不到章节「{target}」，请补上「# {target}」或修改跳转。"
                    )
                })?;
                links[i].push(j);
                returns[j].push(i);
                nodes.push(json!({"type":"end","next_script":draft.chapters[j]}));
            }
        }
        for (j, n) in nodes.iter_mut().enumerate() {
            n["id"] = json!(format!("n{}", j + 1));
            if let Some(view) = n["view"].as_str() {
                if let Some(actual) = replacement_view(view) {
                    draft.view_substitutions.insert(
                        format!("{id}/n{}", j + 1),
                        [view.to_owned(), actual.to_owned()],
                    );
                    n["view"] = json!(actual);
                }
            }
        }
        draft.project.stories.insert(
            id.clone(),
            json!({"story_schema":2,"id":id,"title":ch.title,"start":"n1","nodes":nodes}),
        );
    }
    fn reachable(links: &[Vec<usize>], mut stack: Vec<usize>) -> BTreeSet<usize> {
        let mut seen = BTreeSet::new();
        while let Some(i) = stack.pop() {
            if seen.insert(i) {
                stack.extend(links[i].iter().copied());
            }
        }
        seen
    }
    let seen = reachable(&links, vec![0]);
    let can_finish = reachable(&returns, endings);
    for (i, name) in titles.iter().enumerate() {
        ensure!(
            seen.contains(&i),
            "第 {} 行：从开场无法到达「{name}」，请检查上一章的跳转或添加指向它的选项。",
            lines[i]
        );
        ensure!(
            can_finish.contains(&i),
            "第 {} 行：「{name}」的路线没有出口，请增加通向结局的选项或「-> 结束」。",
            lines[i]
        );
    }
    Ok(draft)
}
