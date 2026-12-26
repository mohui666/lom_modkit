//! Embedded screenplay insertion: resolve only unambiguous, existing assets.
//! Keep ambiguous names in the source for review instead of inventing IDs.
use super::*;
use crate::text_mod::{known_actor, known_portrait};

pub const INHERIT: &[(&str, &str)] = &[
    ("character", "人物"),
    ("portrait", "表情"),
    ("mode", "对白模式"),
    ("font_size", "字号"),
    ("text_speed", "字速"),
    ("auto_continue", "自动继续"),
    ("auto_wait_seconds", "播完停留"),
    ("text_align", "对齐"),
];
pub fn inherit(old: &Value, new: &mut Value, fields: &BTreeSet<String>) {
    if old["type"] != "say" || new["type"] != "say" || fields.is_empty() {
        return;
    }
    let Some(obj) = new.as_object_mut() else {
        return;
    };
    for &(key, _) in INHERIT {
        if !fields.contains(key) {
            continue;
        }
        if let Some(value) = old.get(key) {
            obj.insert(key.into(), value.clone());
        } else {
            obj.remove(key);
        }
    }
    if fields.contains("mode") && old["mode"] == "offscreen" {
        if let Some(name) = old.get("speaker_name") {
            obj.insert("speaker_name".into(), name.clone());
        }
    }
    let mode = obj
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("character");
    match mode {
        "offscreen" | "narrative" | "center" | "center2" => {
            if mode != "offscreen" {
                obj.remove("speaker_name");
            }
            obj.remove("character");
            obj.remove("portrait");
        }
        _ => {
            if obj.get("character").is_none() {
                obj.insert("character".into(), json!("player"));
            }
            obj.remove("speaker_name");
            obj.remove("text_align");
            if obj.get("character") != old.get("character") {
                obj.remove("portrait");
            }
        }
    }
}

#[derive(Default)]
struct Resources<'a> {
    ids: BTreeMap<&'a str, &'a Value>,
    names: BTreeMap<&'a str, Vec<&'a str>>,
}
impl<'a> Resources<'a> {
    fn new(catalog: &'a Value, key: &str) -> Self {
        let mut r = Self::default();
        for row in catalog[key].as_array().into_iter().flatten() {
            let key = id(row);
            if key.is_empty() {
                continue;
            }
            r.ids.insert(key, row);
            if let Some(name) = row["name"].as_str().filter(|s| !s.is_empty()) {
                r.names.entry(name).or_default().push(key);
            }
        }
        r
    }
    fn one(&self, name: &str, actor: bool) -> Result<&'a Value> {
        let name = name.trim();
        if let Some(&row) = self.ids.get(name) {
            return Ok(row);
        }
        let candidates = self.names.get(name).map_or(&[][..], Vec::as_slice);
        if let [key] = candidates {
            return self.ids.get(key).copied().context("找不到资源。");
        }
        if actor && !candidates.iter().any(|k| k.starts_with("user:")) {
            if let Some(&row) = known_actor(name).and_then(|key| self.ids.get(key)) {
                return Ok(row);
            }
        }
        if candidates.is_empty() {
            bail!("未找到「{name}」，请使用现有名称或内部编号。");
        }
        bail!("「{name}」有多个匹配，请改用编号 {}", candidates.join("、"));
    }
}
fn number(s: &str, max: f64) -> Result<f64> {
    let n = s
        .trim()
        .trim_end_matches(['秒', 's'])
        .trim()
        .parse::<f64>()
        .context("请填写数字。")?;
    ensure!((0.0..=max).contains(&n), "数值范围是 0–{max}。");
    Ok(n)
}
pub struct ScriptCatalog<'a> {
    actors: Resources<'a>,
    music: Resources<'a>,
    sounds: Resources<'a>,
    env: Resources<'a>,
    views: Resources<'a>,
}
impl<'a> ScriptCatalog<'a> {
    pub fn new(catalog: &'a Value) -> Self {
        Self {
            actors: Resources::new(catalog, "characters"),
            music: Resources::new(catalog, "music"),
            sounds: Resources::new(catalog, "sounds"),
            env: Resources::new(catalog, "env_sounds"),
            views: Resources::new(catalog, "views"),
        }
    }
    fn direction(&self, command: &str) -> Result<Value> {
        let command = command.trim();
        let (verb, arg) = command
            .split_once(|ch: char| ch.is_whitespace() || ch == '：' || ch == ':')
            .map_or((command, ""), |(v, a)| (v, a.trim()));
        match verb {
            "等待" | "停顿" | "停頓" => {
                return Ok(json!({"type":"wait","seconds":number(arg,3600.)?}))
            }
            "音乐" | "音樂" => {
                return Ok(
                    json!({"type":"music","op":"play","name":id(self.music.one(arg,false)?)}),
                )
            }
            "音效" | "环境音" | "環境音" => {
                let (kind, r) = if verb == "音效" {
                    ("sound", &self.sounds)
                } else {
                    ("env", &self.env)
                };
                return Ok(
                    json!({"type":"sound","op":"play","kind":kind,"name":id(r.one(arg,false)?)}),
                );
            }
            "背景" | "场景" | "場景" => {
                return Ok(json!({"type":"scene","view":id(self.views.one(arg,false)?)}))
            }
            _ => {}
        }
        let mut tokens = arg.split_whitespace();
        for (suffix, dx, dy) in [
            ("向左移动", -1, 0),
            ("向右移动", 1, 0),
            ("向上移动", 0, 1),
            ("向下移动", 0, -1),
            ("向左移動", -1, 0),
            ("向右移動", 1, 0),
            ("向上移動", 0, 1),
            ("向下移動", 0, -1),
        ] {
            if let Some(actor) = verb.strip_suffix(suffix) {
                let count = number(tokens.next().unwrap_or("100"), 10000.)?;
                let duration = number(tokens.next().unwrap_or("0.5"), 3600.)?;
                ensure!(
                    tokens.next().is_none(),
                    "请使用「人物向左移动 距离 秒数」。"
                );
                return Ok(
                    json!({"type":"offset","character":id(self.actors.one(actor,true)?),"x":dx as f64*count,"y":dy as f64*count,"duration":duration}),
                );
            }
        }
        for suffix in [
            "震动",
            "震動",
            "退场",
            "退場",
            "登场",
            "登場",
            "换表情",
            "換表情",
        ] {
            if let Some(who) = verb.strip_suffix(suffix) {
                let row = self.actors.one(who, true)?;
                let character = id(row);
                let n = match suffix {
                    "震动" | "震動" => {
                        json!({"type":"shock","character":character,"duration":number(if arg.is_empty(){"0.5"}else{arg},3600.)?})
                    }
                    "退场" | "退場" => {
                        json!({"type":"hide","character":character,"fadeDuration":number(if arg.is_empty(){"0.3"}else{arg},3600.)?})
                    }
                    "换表情" | "換表情" => {
                        json!({"type":"portrait","character":character,"portrait":known_portrait(row,arg).with_context(||format!("人物没有表情「{arg}」。"))?,"fade_in":0.3,"fade_out":0.2})
                    }
                    _ => {
                        json!({"type":"show","character":character,"portrait":row["default_portrait"].as_str().unwrap_or("normal"),
                        "position":match arg {""|"中"|"中间"|"中間"=>"M","左"=>"L1","右"=>"R1",other=>other},"facing":"right","fadeDuration":0.3,"moveDuration":0})
                    }
                };
                return Ok(n);
            }
        }
        bail!("未识别的演出说明「{command}」。保留原句时请在行首先写「旁白：」。")
    }
    fn line(&self, raw: &str) -> Result<Value> {
        for (left, right) in [('[', ']'), ('［', '］'), ('【', '】')] {
            if let Some(command) = raw.strip_prefix(left).and_then(|s| s.strip_suffix(right)) {
                return self.direction(command);
            }
        }
        let split = if let Some(rest) = raw.strip_prefix("user:") {
            rest.find(['：', ':']).map(|offset| offset + 5)
        } else {
            raw.find(['：', ':'])
        };
        let (by, words) = if let Some(i) = split {
            let (speaker, rest) = raw.split_at(i);
            (speaker.trim(), rest.trim_start_matches(['：', ':']).trim())
        } else {
            ("旁白", raw)
        };
        ensure!(!words.is_empty(), "对白不能为空。");
        if matches!(by, "旁白" | "叙述" | "敘述" | "") {
            return Ok(json!({"type":"say","mode":"narrative","text":words}));
        }
        if let Some(name) = by.strip_prefix('【').and_then(|s| s.strip_suffix('】')) {
            ensure!(!name.trim().is_empty(), "请填写画外音姓名。");
            return Ok(json!({"type":"say","mode":"offscreen","speaker_name":name,"text":words}));
        }
        let (who, expression) = if let Some((name, rest)) = by.split_once(['（', '(']) {
            (
                name.trim(),
                rest.strip_suffix(['）', ')'])
                    .context("表情标注缺少右括号。")?
                    .trim(),
            )
        } else {
            (by, "")
        };
        let row = self.actors.one(who, true)?;
        let mut n = json!({"type":"say","mode":"character","character":id(row),"text":words});
        if !expression.is_empty() {
            let portrait = known_portrait(row, expression).with_context(|| {
                format!(
                    "「{who}」没有表情「{expression}」。可用表情有 {}",
                    row["portraits"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .take(15)
                        .collect::<Vec<_>>()
                        .join("、")
                )
            })?;
            n["portrait"] = json!(portrait);
        }
        Ok(n)
    }
    pub fn parse(&self, script: &str) -> Result<Vec<Value>> {
        ensure!(
            script.len() <= 2 * 1024 * 1024,
            "请将超过 2 MiB 的稿件分段插入。"
        );
        let mut nodes = vec![];
        for (index, raw) in script.trim_start_matches('\u{feff}').lines().enumerate() {
            let raw = raw.trim();
            if raw.is_empty() {
                continue;
            }
            let n = self
                .line(raw)
                .with_context(|| format!("原稿第 {} 行", index + 1))?;
            nodes.push(n);
        }
        ensure!(!nodes.is_empty(), "请先写至少一句对白或演出说明。");
        Ok(nodes)
    }
}
