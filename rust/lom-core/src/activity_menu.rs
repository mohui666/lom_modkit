use crate::codegen::lua_str;
use crate::vanilla_patch::{tokens, Token};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const MIN_HOST: &str = "1.6.15";
pub const MAX_COST: i32 = i32::MAX;
pub const MAX_ROWS: usize = 31;
pub const KINDS: &[&str] = &[
    "event", "default", "talk", "combat", "battle", "shop", "move", "change", "exit",
];

const SKINS: &[&str] = &["Talk", "Meet", "Door", "SectionFree01", "SectionFree02"];

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MenuEdit {
    pub find: String,
    pub occurrence: usize,
    pub skin: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "Appearance::is_empty")]
    pub appearance: Appearance,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rows: BTreeMap<usize, OriginalRowEdit>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub additions: Vec<AddedRow>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct OriginalRowEdit {
    pub original: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AddedRow {
    pub text: String,
    pub kind: String,
    pub action: i32,
    pub contribution: i32,
    pub script: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Appearance {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub background: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub character: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub portrait: String,
}

impl Appearance {
    pub fn from_choice(node: &Value) -> Result<Self> {
        node.get("menu_appearance").map_or_else(
            || Ok(Self::default()),
            |appearance| {
                serde_json::from_value(appearance.clone()).context("议题面板的背景或人物格式无效")
            },
        )
    }

    pub fn is_empty(&self) -> bool {
        self.background.is_empty() && self.character.is_empty() && self.portrait.is_empty()
    }

    pub(crate) fn validate(&self, catalog: &Value) -> Result<()> {
        if self.background.starts_with("user:") {
            crate::validate::user_ref(&json!(self.background), "议题面板背景")?;
        } else if !self.background.is_empty() {
            ensure!(
                catalog["views"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|item| item == &self.background || item["id"] == self.background),
                "议题面板的原版背景不存在：{}",
                self.background
            );
        }
        if self.character.starts_with("user:") {
            crate::validate::user_ref(&json!(self.character), "议题面板人物")?;
        } else if !self.character.is_empty() {
            let info = catalog["characters"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|item| item["id"] == self.character)
                .with_context(|| format!("议题面板的原版人物不存在：{}", self.character))?;
            if !self.portrait.is_empty() {
                ensure!(
                    info["portraits"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|item| item == &self.portrait),
                    "议题面板的人物表情不存在：{}/{}",
                    self.character,
                    self.portrait
                );
            }
        } else {
            ensure!(self.portrait.is_empty(), "请先选择议题面板人物");
        }
        Ok(())
    }

    pub(crate) fn show_lua(&self, dialog: &str, condition: &str) -> String {
        if self.is_empty() {
            return String::new();
        }
        let call = format!(
            "runwait(mod_activity_appearance({dialog}, {}, {}, {}))",
            lua_str(&self.background),
            lua_str(&self.character),
            lua_str(&self.portrait),
        );
        if condition.is_empty() {
            call
        } else {
            format!("if {condition} then {call} end")
        }
    }

    fn content_nodes(&self, label: &str, nodes: &mut Vec<Value>) {
        if self.background.starts_with("user:") {
            nodes.push(
                json!({"id":label, "type":"background", "action":"show", "image":self.background}),
            );
        }
        if !self.character.is_empty() {
            nodes.push(json!({"id":label,"type":"show","character":self.character,"portrait":self.portrait}));
        }
    }
}

pub(crate) fn content_nodes(story: &Value) -> Result<Vec<Value>> {
    let mut nodes = Vec::new();
    for node in story["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|node| is_activity(node))
    {
        Appearance::from_choice(node)?.content_nodes(node["id"].as_str().unwrap_or(""), &mut nodes);
    }
    if let Some(patch) = crate::vanilla_patch::parse(story)? {
        for (i, menu) in patch.menus.iter().enumerate() {
            menu.appearance
                .content_nodes(&format!("议题面板 {}", i + 1), &mut nodes);
        }
    }
    Ok(nodes)
}

#[derive(Clone, Debug)]
pub struct MenuSite {
    pub find: String,
    pub occurrence: usize,
    pub skin: String,
    pub rows: BTreeMap<usize, String>,
}

impl MenuSite {
    pub fn matches(&self, edit: &MenuEdit) -> bool {
        self.find == edit.find && self.occurrence == edit.occurrence && self.skin == edit.skin
    }
}

pub fn is_activity(node: &Value) -> bool {
    node["type"] == "choice" && node["dialog"] == "Talk"
}

pub fn uses_feature(story: &Value) -> bool {
    story["vanilla_patch"]["menus"]
        .as_array()
        .is_some_and(|menus| !menus.is_empty())
        || story["nodes"].as_array().into_iter().flatten().any(|node| {
            node["type"] == "choice"
                && (is_activity(node)
                    || node.get("menu_title").is_some()
                    || node.get("menu_appearance").is_some()
                    || node["options"].as_array().into_iter().flatten().any(|row| {
                        ["kind", "action", "contribution"]
                            .iter()
                            .any(|field| row.get(field).is_some())
                    }))
        })
}

pub(crate) fn validate_chapters(stories: &BTreeMap<String, Value>) -> Result<()> {
    for (id, story) in stories {
        if let Some(patch) = crate::vanilla_patch::parse(story)? {
            for menu in patch.menus {
                for row in menu.additions {
                    ensure!(
                        stories
                            .get(&row.script)
                            .is_some_and(|target| target.get("vanilla_patch").is_none()),
                        "章节 {id} 的议题「{}」须指向本作品的可演出章节：{}",
                        row.text,
                        row.script
                    );
                }
            }
        }
    }
    Ok(())
}

pub fn cost(row: &Value, field: &str) -> i32 {
    row[field].as_i64().unwrap_or_default() as i32
}

pub fn kind(row: &Value) -> &str {
    row["kind"].as_str().unwrap_or("event")
}

fn valid_row(kind: &str, action: i32, contribution: i32) -> bool {
    KINDS.contains(&kind)
        && (0..=MAX_COST).contains(&action)
        && (0..=MAX_COST).contains(&contribution)
}

pub(crate) fn validate_choice(node: &Value, catalog: &Value) -> Result<()> {
    Appearance::from_choice(node)?.validate(catalog)?;
    if let Some(title) = node.get("menu_title") {
        ensure!(
            title.as_str().is_some_and(|title| title.len() <= 1024),
            "面板标题必须是长度不超过 1024 字节的文本"
        );
    }
    let rows = node["options"].as_array().context("缺少选项")?;
    for (index, row) in rows.iter().enumerate() {
        ensure!(
            row.get("kind").is_none_or(Value::is_string)
                && ["action", "contribution"].into_iter().all(|field| {
                    row.get(field).is_none_or(|value| {
                        value
                            .as_i64()
                            .is_some_and(|value| (0..=i64::from(MAX_COST)).contains(&value))
                    })
                })
                && valid_row(kind(row), cost(row, "action"), cost(row, "contribution")),
            "第 {} 项的议题类型或消耗无效",
            index + 1
        );
        if is_activity(node) {
            ensure!(
                row["text"]
                    .as_str()
                    .is_some_and(|text| !text.trim().is_empty()),
                "第 {} 项必须填写议题标题",
                index + 1
            );
        }
    }
    if is_activity(node) {
        ensure!(
            rows.iter()
                .any(|row| cost(row, "action") == 0 && cost(row, "contribution") == 0),
            "议题面板至少要有一项不消耗行动或贡献，让玩家随时可以选择"
        );
    }
    Ok(())
}

fn token_is(token: &Token, value: &str) -> bool {
    !token.string && token.value == value
}

fn identifier(token: &Token) -> bool {
    !token.string
        && token
            .value
            .bytes()
            .next()
            .is_some_and(|c| c == b'_' || c.is_ascii_alphabetic())
        && token
            .value
            .bytes()
            .all(|c| c == b'_' || c.is_ascii_alphanumeric())
}

fn choose_statement(statement: &[Token]) -> Option<(&str, &str)> {
    let [local, result, eq, choose, open, table, close] = statement else {
        return None;
    };
    (token_is(local, "local")
        && identifier(result)
        && token_is(eq, "=")
        && token_is(choose, "choose")
        && token_is(open, "(")
        && identifier(table)
        && token_is(close, ")"))
    .then_some((&result.value, &table.value))
}

/// Confirmed BreakOptionButton input format. The original key may be a literal
/// label in the installed game, so only the field boundaries and costs matter.
pub fn row_parts(row: &str) -> Option<(&str, &str, i32, i32)> {
    let mut fields = row.split('+');
    let kind = fields.next()?;
    let key = fields.next()?;
    let action = fields.next()?.parse::<i32>().ok()?;
    let contribution = fields.next()?.parse::<i32>().ok()?;
    if fields.next().is_some() || key.is_empty() || kind.is_empty() {
        return None;
    }
    Some((kind, key, action, contribution))
}

pub fn menu_sites(source: &str) -> Vec<MenuSite> {
    let lexed = tokens(source);
    let mut menus = Vec::new();
    let mut start = None;
    for (i, token) in lexed.iter().enumerate() {
        if token_is(token, "setmenudialog") {
            start = lexed.get(i + 1..i + 6).and_then(|call| {
                let [open, menus, dot, skin, close] = call else {
                    return None;
                };
                (token_is(open, "(")
                    && token_is(menus, "menudialogs")
                    && token_is(dot, ".")
                    && identifier(skin)
                    && SKINS.contains(&skin.value.as_str())
                    && token_is(close, ")"))
                .then_some((i + 6, skin.value.as_str()))
            });
        }
        let Some((from, skin)) = start else { continue };
        if i < from || !token_is(token, "local") {
            continue;
        }
        let Some(statement) = lexed.get(i..i + 7) else {
            break;
        };
        let Some((_, table)) = choose_statement(statement) else {
            continue;
        };
        let last = statement.last().unwrap().end;
        // The replacement must be a complete statement, never the prefix of a
        // larger expression or another assignment on the same line.
        let tail = source[last..].lines().next().unwrap_or("").trim();
        if !tail.is_empty() && !tail.starts_with("--") {
            continue;
        }
        let mut rows = BTreeMap::new();
        let mut ambiguous = BTreeSet::new();
        for window in lexed[from..i].windows(5) {
            let [name, open, number, close, eq] = window else {
                unreachable!()
            };
            if !token_is(name, table)
                || !token_is(open, "[")
                || !token_is(close, "]")
                || !token_is(eq, "=")
            {
                continue;
            }
            let Ok(index) = number.value.parse::<usize>() else {
                continue;
            };
            if number.string || index == 0 {
                continue;
            }
            let end = source[eq.end..]
                .find('\n')
                .map_or(source.len(), |at| eq.end + at);
            let mut options = lexed
                .iter()
                .skip(lexed.partition_point(|part| part.start <= eq.start))
                .take_while(|part| part.start < end)
                .filter(|part| part.string && row_parts(&part.value).is_some());
            if let Some(row) = options.next() {
                if options.next().is_some() || rows.insert(index, row.value.clone()).is_some() {
                    ambiguous.insert(index);
                }
            }
        }
        rows.retain(|index, _| !ambiguous.contains(index));
        if rows.is_empty() {
            continue;
        }
        let find = &source[token.start..last];
        menus.push(MenuSite {
            find: find.into(),
            occurrence: source[..token.start].matches(find).count() + 1,
            skin: skin.into(),
            rows,
        });
        start = None;
    }
    menus
}

impl MenuEdit {
    pub fn is_empty(&self) -> bool {
        self.title.is_empty()
            && self.appearance.is_empty()
            && self.rows.is_empty()
            && self.additions.is_empty()
    }

    fn statement(&self) -> Result<(String, String)> {
        let lexed = tokens(&self.find);
        let (result, table) = choose_statement(&lexed).context("议题面板的原版选项定位无效")?;
        ensure!(
            self.find.len() <= 256
                && self.occurrence > 0
                && lexed[0].start == 0
                && lexed[6].end == self.find.len()
                && !self.find.contains(['\n', '\r'])
                && !result.starts_with("__lom_activity_")
                && !table.starts_with("__lom_activity_")
                && SKINS.contains(&self.skin.as_str()),
            "议题面板定位或样式无效"
        );
        Ok((result.into(), table.into()))
    }

    pub(crate) fn validate(&self) -> Result<()> {
        self.statement()?;
        ensure!(self.title.len() <= 1024, "议题面板标题过长");
        ensure!(
            self.rows.len() <= 128 && self.additions.len() <= MAX_ROWS,
            "议题面板行数超出上限"
        );
        for (&index, row) in &self.rows {
            ensure!(
                (1..=128).contains(&index)
                    && row.original.len() <= 1024
                    && row_parts(&row.original).is_some()
                    && row.text.len() <= 4096,
                "原版议题第 {index} 项定位或标题无效"
            );
        }
        for (index, row) in self.additions.iter().enumerate() {
            ensure!(
                !row.text.trim().is_empty()
                    && row.text.len() <= 4096
                    && valid_row(&row.kind, row.action, row.contribution)
                    && crate::validate::valid_script_id(&row.script),
                "新增议题第 {} 项需要有效的标题、类型、消耗和目标章节",
                index + 1
            );
        }
        Ok(())
    }

    pub(crate) fn replacement(&self, prefix: &str) -> Result<String> {
        let (result, table) = self.statement()?;
        let title = title_key(prefix, &self.title);
        let dialog = format!("menudialogs.{}", self.skin);
        let appearance = self.appearance.show_lua(&dialog, "__lom_activity_panel");
        let appearance = if appearance.is_empty() {
            appearance
        } else {
            format!("{appearance}\n")
        };
        let changes = self
            .rows
            .iter()
            .map(|(&index, row)| {
                let key = if row.text.is_empty() {
                    String::new()
                } else {
                    format!("{prefix}_original_{index}")
                };
                format!(
                    "[{index}]={{{},{},{}}}",
                    lua_str(&row.original),
                    row.hidden,
                    lua_str(&key)
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let additions = self
            .additions
            .iter()
            .enumerate()
            .map(|(index, row)| {
                wire_row(
                    &format!("{prefix}_row_{}", index + 1),
                    &row.kind,
                    row.action,
                    row.contribution,
                    &row.script,
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        Ok(format!(
            "local {result}\ndo\n\
             local __lom_activity_panel = mod_activity_menu({dialog}, {}, {table}, {}, {{{changes}}}, {{{additions}}})\n\
             {appearance}local __lom_activity_selected = choose(__lom_activity_panel and __lom_activity_panel.options or {table})\n\
             local __lom_activity_row = __lom_activity_panel and __lom_activity_panel.rows[__lom_activity_selected]\n\
             if __lom_activity_row and __lom_activity_row.chapter then\n\
                 {dialog}.SetActive(false)\n\
                 luamanager.SetNextScript(mod_activity_select(__lom_activity_row))\n\
                 luamanager.Init()\n\
                 return\n\
             end\n\
             {result} = __lom_activity_row and __lom_activity_row.index or __lom_activity_selected\n\
             end",
            lua_str(&self.skin),
            lua_str(&title),
        ))
    }
}

pub(crate) fn text_prefix(mod_id: &str, story_id: &str, slot: &str) -> String {
    format!("MOD_{mod_id}_{story_id}_activity.{slot}")
}

pub(crate) fn title_key(prefix: &str, title: &str) -> String {
    if title.trim().is_empty() {
        String::new()
    } else {
        format!("{prefix}_title")
    }
}

pub(crate) fn wire_row(
    key: &str,
    kind: &str,
    action: i32,
    contribution: i32,
    chapter: &str,
) -> String {
    format!(
        "{{kind={},key={},action={action},contribution={contribution},chapter={}}}",
        lua_str(kind),
        lua_str(key),
        if chapter.is_empty() {
            "nil".into()
        } else {
            lua_str(chapter)
        },
    )
}

pub(crate) fn custom_texts(story: &Value, mod_id: &str) -> BTreeMap<String, String> {
    let mut texts = BTreeMap::new();
    let story_id = story["id"].as_str().unwrap_or("");
    for node in story["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|node| is_activity(node))
    {
        let prefix = text_prefix(
            mod_id,
            story_id,
            &format!("node_{}", node["id"].as_str().unwrap_or("")),
        );
        let title = node["menu_title"].as_str().unwrap_or("");
        if !title.trim().is_empty() {
            texts.insert(title_key(&prefix, title), title.into());
        }
        for (index, row) in node["options"].as_array().into_iter().flatten().enumerate() {
            if let Some(text) = row["text"].as_str() {
                texts.insert(format!("{prefix}_row_{}", index + 1), text.into());
            }
        }
    }
    texts
}
