//! Dialogue actions use a scalar index and the exact selected phrase. An edit
//! must not silently move a cue to a different occurrence of a repeated word.
use anyhow::{bail, ensure, Context, Result};
use serde_json::Value;

pub const MAX: usize = 32;
fn valid_word(word: &str) -> bool {
    !word.trim().is_empty() && !word.contains(['{', '}', '<', '>', '\r', '\n'])
}

/// Single-grapheme equivalents of prefix(), in source order. The byte offset
/// locates the glyph in the source, the optional scalar offset is the "at"
/// field. Report excluded glyphs too so callers can count visible spaces.
pub fn grapheme_positions(node: &Value) -> impl Iterator<Item = (usize, &str, Option<usize>)> {
    use unicode_segmentation::UnicodeSegmentation;
    let text = node["text"].as_str().unwrap_or_default();
    let has_address = node["address"].is_object();
    let mut addresses = text.match_indices(crate::address::TOKEN).peekable();
    let last_close = text.rfind('>');
    let (mut brace, mut angle, mut scalar) = (false, false, 0);
    text.grapheme_indices(true).map(move |(byte, word)| {
        let mut reserved = false;
        if has_address {
            while addresses.peek().is_some_and(|(i, s)| i + s.len() <= byte) {
                addresses.next();
            }
            reserved = addresses
                .peek()
                .is_some_and(|(i, _)| *i < byte + word.len());
        }
        let at = scalar;
        let allowed =
            !reserved && !brace && !(angle && last_close >= Some(byte)) && valid_word(word);
        // Track the most recent delimiter, as prefix() does even for malformed
        // or unknown tags. A lone '<' is ordinary text if there is no '>' ahead.
        for ch in word.chars() {
            match ch {
                '{' => brace = true,
                '}' => brace = false,
                '<' => angle = true,
                '>' => angle = false,
                _ => {}
            }
            scalar += 1;
        }
        (byte, word, (allowed && scalar - at <= 80).then_some(at))
    })
}

pub fn prefix<'a>(node: &'a Value, row: &Value) -> Option<&'a str> {
    let text = node["text"].as_str()?;
    let index = usize::try_from(row["at"].as_u64()?).ok()?;
    let word = row["word"].as_str()?;
    let (offset, _) = text.char_indices().nth(index)?;
    let (head, tail) = text.split_at(offset);
    if (node["address"].is_object()
        && text
            .match_indices(crate::address::TOKEN)
            .any(|(i, s)| i < offset + word.len() && offset < i + s.len()))
        || !valid_word(word)
        || !tail.starts_with(word)
    {
        return None;
    }
    if head.rfind('{') > head.rfind('}') || head.rfind('<') > head.rfind('>') && tail.contains('>')
    {
        return None;
    }
    Some(head)
}
/// A translated phrase may move when its surrounding sentence changes.
/// Do not bind an ambiguous translation to its first occurrence.
pub(crate) fn align_translation(source: &Value, line: &mut Value, locale: &str) -> Result<()> {
    if line["text"] == source["text"] && line["cues"] == source["cues"] {
        return Ok(());
    }
    let id = source["id"].as_str().unwrap_or("");
    let (Some(text), Some(rows)) = (line["text"].as_str(), line["cues"].as_array()) else {
        bail!("请检查 {locale} 的 {id} 台词与词上演出");
    };
    let mut offsets = Vec::with_capacity(rows.len());
    for (i, row) in rows.iter().enumerate() {
        let word = row["word"].as_str().unwrap_or("");
        let mut matches = text
            .char_indices()
            .enumerate()
            .filter(|(_, (byte, _))| text[*byte..].starts_with(word))
            .map(|(index, _)| index);
        let offset = matches.next().with_context(|| {
            format!(
                "{locale} 的 {id} 中找不到演出词「{word}」，请检查 {id}.cues.{i}.word 及对应译文"
            )
        })?;
        ensure!(
            !word.is_empty() && matches.next().is_none(),
            "{locale} 的 {id} 中无法唯一定位演出词「{word}」，请把 {id}.cues.{i}.word 译为正文中只出现一次的词组"
        );
        offsets.push(offset);
    }
    for (i, offset) in offsets.into_iter().enumerate() {
        line["cues"][i]["at"] = Value::from(offset);
    }
    Ok(())
}

pub fn ordered(node: &Value) -> Vec<&Value> {
    let mut cues: Vec<_> = node["cues"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| prefix(node, r).is_some())
        .collect();
    cues.sort_by_key(|c| (c["at"].as_u64(), c["type"] != "pause"));
    cues
}
pub(crate) fn validate(node: &Value, catalog: &Value) -> Result<()> {
    let Some(list) = node.get("cues") else {
        return Ok(());
    };
    let cues = list.as_array().context("词上演出应为列表")?;
    ensure!(
        (1..=MAX).contains(&cues.len()),
        "每句可添加 1 至 {MAX} 个演出点"
    );
    for (index, row) in cues.iter().enumerate() {
        let i = index + 1;
        let word = row["word"].as_str().unwrap_or("");
        ensure!(
            prefix(node, row).is_some() && word.chars().count() <= 80,
            "第 {i} 个演出点「{word}」位置已失效，请在正文重新选取触发词并更新位置"
        );
        let kind = row["type"].as_str().unwrap_or("");
        let fields: &[&str] = match kind {
            "portrait" => &["character", "portrait"],
            "sound" => &["name"],
            "pause" => &["duration"],
            "shock" => &["character", "duration"],
            _ => anyhow::bail!("第 {i} 个演出点类型无效，请选择表情、停顿、音效或震动"),
        };
        ensure!(
            row.as_object().is_some_and(|o| o
                .keys()
                .all(|k| ["word", "at", "type"].contains(&k.as_str())
                    || fields.contains(&k.as_str()))),
            "第 {i} 个演出点含多余字段"
        );
        for &k in fields {
            if k == "duration" {
                ensure!(
                    row[k].as_f64().is_some_and(|n| (0.01..=60.).contains(&n)),
                    "第 {i} 个演出点时长须为 0.01 至 60 秒"
                );
            } else {
                let s = row[k].as_str().unwrap_or("");
                ensure!(
                    !s.trim().is_empty() && s.len() <= 256 && !s.chars().any(char::is_control),
                    "第 {i} 个演出点缺少有效的 {k}"
                );
                if s.starts_with("user:") {
                    crate::validate::user_ref(&row[k], k)?;
                }
                if k == "character" && !s.starts_with("user:") {
                    ensure!(
                        catalog["characters"]
                            .as_array()
                            .is_some_and(|items| items.iter().any(|a| a["id"] == s)),
                        "第 {i} 个演出点找不到人物 {s}"
                    );
                }
            }
        }
    }
    Ok(())
}
pub(crate) fn actions(story: &Value) -> impl Iterator<Item = (&Value, &Value)> {
    story["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|n| n["type"] == "say")
        .flat_map(|n| {
            n["cues"]
                .as_array()
                .into_iter()
                .flatten()
                .map(move |r| (n, r))
        })
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Project;
    use serde_json::json;
    #[test]
    fn translation_follows_the_unique_phrase_and_rejects_ambiguous_anchors() {
        use crate::localization::apply_story_locale;
        let mut p = Project::new();
        let story = p.stories.get_mut("main").unwrap();
        let line = &mut story["nodes"][0];
        let id = line["id"].as_str().unwrap().to_string();
        line["text"] = json!("铃响了，听！");
        line["cues"] = json!([{"type":"pause","at":4,"word":"听","duration":0.3}]);
        story["localization"] = json!({"default_locale":"chs","translations":{"ja":{
            (format!("{id}.text")):"🐈、聞いて！",(format!("{id}.cues.0.word")):"聞いて"
        }}});
        let jp = apply_story_locale(story, "ja").unwrap();
        assert_eq!(jp["nodes"][0]["cues"][0]["at"], 2);
        let ko = apply_story_locale(story, "ko").unwrap();
        assert_eq!(ko["nodes"][0]["cues"][0], story["nodes"][0]["cues"][0]);
        let dir = tempfile::tempdir().unwrap();
        let file = p.export(&dir.path().join("words.lommod")).unwrap();
        assert_eq!(
            Project::open(&file).unwrap().stories["main"]["localization"],
            p.stories["main"]["localization"]
        );
        let story = p.stories.get_mut("main").unwrap();
        let text_key = format!("{id}.text");
        story["localization"]["translations"]["ja"][&text_key] = json!("聞いて、聞いて");
        assert!(apply_story_locale(story, "ja")
            .unwrap_err()
            .to_string()
            .contains("唯一"));
        story["localization"]["translations"]["ja"][&text_key] = json!("猫が鳴いた");
        assert!(apply_story_locale(story, "ja")
            .unwrap_err()
            .to_string()
            .contains("找不到"));
        story["localization"]["translations"]["ja"][&text_key] = json!("あああ");
        story["localization"]["translations"]["ja"][format!("{id}.cues.0.word")] = json!("ああ");
        assert!(apply_story_locale(story, "ja").is_err());
    }
    #[test]
    fn repeated_word_unicode_and_reordered_events_are_preserved() {
        let mut p = Project::new();
        let n = &mut p.stories.get_mut("main").unwrap()["nodes"][0];
        n["text"] = json!("喂，🐈，{b}喂{/b}，回头。");
        n["cues"] = json!([{"type":"pause","at":7,"word":"喂","duration":0.3},
            {"type":"shock","character":"sister1","at":0,"word":"喂","duration":0.2},
            {"type":"portrait","character":"sister1","at":7,"word":"喂","portrait":"normal"}]);
        assert_eq!(prefix(n, &n["cues"][0]), Some("喂，🐈，{b}"));
        assert_eq!(ordered(n)[0]["type"], "shock");
        let dir = tempfile::tempdir().unwrap();
        let file = p.export(&dir.path().join("words.lommod")).unwrap();
        let mut p = Project::open(&file).unwrap();
        let lua = crate::codegen::compile_story(&p.stories["main"], None, None, None).unwrap();
        assert_eq!(lua.matches("mod_dialogue_cues(").count(), 1);
        let n = &mut p.stories.get_mut("main").unwrap()["nodes"][0];
        n["text"] = json!("喂，🐈，{b}啊{/b}，回头。");
        assert!(prefix(n, &n["cues"][0]).is_none());
        assert!(format!(
            "{:#}",
            p.export(&dir.path().join("bad.lommod")).unwrap_err()
        )
        .contains("触发词"));
    }
}
