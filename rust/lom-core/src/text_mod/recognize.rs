//! Segment dialogue without interpreting punctuation inside quotations as commands.
use super::*;
use regex::Regex;

const QUOTES: &[(char, char)] = &[
    ('“', '”'),
    ('「', '」'),
    ('『', '』'),
    ('"', '"'),
    ('‘', '’'),
];
fn close(c: char) -> Option<char> {
    QUOTES.iter().find(|pair| pair.0 == c).map(|pair| pair.1)
}
fn quoted(s: &str) -> Option<(&str, &str)> {
    let first = s.chars().next()?;
    let last = close(first)?;
    let mut depth = 1;
    for (i, c) in s.char_indices().skip(1) {
        if c == last {
            depth -= 1;
            if depth == 0 {
                return Some((&s[first.len_utf8()..i], &s[i + c.len_utf8()..]));
            }
        } else if c == first {
            depth += 1
        }
    }
    None
}

pub(super) fn number(s: &str) -> Option<(usize, &str)> {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:[（(]([1-9])[）)]|([1-9])(?:[、．)）]|\.\s+))\s*(.+)$").unwrap()
    });
    let caps = NUMBER.captures(s)?;
    Some((
        caps.get(1).or_else(|| caps.get(2))?.as_str().parse().ok()?,
        caps.get(3)?.as_str().trim(),
    ))
}

pub(super) fn heading(s: &str) -> Option<&str> {
    static CHAPTER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^第[一二三四五六七八九十百千零〇两兩0-9]+[章节章節幕回](?:[ ：:　·-].*)?$")
            .unwrap()
    });
    s.strip_prefix("## ")
        .or_else(|| s.strip_prefix("# "))
        .map(str::trim)
        .or_else(|| CHAPTER.is_match(s).then_some(s))
}

fn metadata(s: &str) -> bool {
    matches!(
        s,
        "时间"
            | "時間"
            | "日期"
            | "地点"
            | "地點"
            | "场景"
            | "場景"
            | "人物"
            | "角色"
            | "背景"
            | "环境"
            | "環境"
            | "旁白"
            | "作者"
            | "标题"
            | "標題"
            | "章节"
            | "章節"
            | "提示"
            | "备注"
            | "備註"
            | "注意"
            | "说明"
            | "說明"
            | "选项"
            | "選項"
            | "选择"
            | "選擇"
            | "音效"
            | "音乐"
            | "音樂"
            | "天气"
            | "天氣"
            | "正文"
            | "序言"
            | "注"
            | "内容"
            | "內容"
            | "原因"
            | "结果"
            | "結果"
            | "例如"
            | "剧情"
            | "劇情"
            | "任务"
            | "任務"
            | "目标"
            | "目標"
            | "道具"
            | "镜头"
            | "鏡頭"
            | "现在"
            | "現在"
            | "字幕"
            | "出场"
            | "出場"
    )
}

fn known(s: &str, options: &Options) -> bool {
    ACTORS.contains_key(s) || options.roles.contains_key(s)
}

#[derive(Clone, Copy)]
struct Speaker<'a> {
    name: &'a str,
    cue: &'a str,
    uncertain: bool,
}

fn wrapped(s: &str) -> Option<(&str, &str)> {
    for (left, right) in [('【', '】'), ('[', ']'), ('〖', '〗')] {
        if let Some((name, tail)) = s.strip_prefix(left).and_then(|s| s.split_once(right)) {
            return Some((name.trim(), tail.trim_start()));
        }
    }
    None
}

// Parse only the label, never search through the body for a second colon.
fn label<'a>(s: &'a str, options: &Options) -> Option<Speaker<'a>> {
    let s = s.trim().trim_matches('*').trim();
    let (name, cue) = s
        .strip_suffix(['）', ')'])
        .and_then(|t| t.rsplit_once(['（', '(']))
        .map(|(n, c)| (n.trim(), c.trim()))
        .unwrap_or((s, ""));
    let explicit = wrapped(name).filter(|(_, tail)| tail.is_empty());
    let name = explicit.map_or(name, |x| x.0);
    let familiar = known(name, options);
    if name.is_empty()
        || name.chars().count() > 48
        || (metadata(name)
            || matches!(name, "他" | "她" | "它" | "他们" | "她们" | "有人" | "对方"))
            && explicit.is_none()
    {
        return None;
    }
    if !familiar
        && explicit.is_none()
        && (name.chars().count() > 6
            || !name.chars().all(|c| c.is_alphabetic() || c == '·')
            || name.ends_with([
                '说', '說', '道', '问', '問', '想', '写', '寫', '了', '是', '着', '著', '叫', '喊',
                '答',
            ]))
    {
        return None;
    }
    Some(Speaker {
        name,
        cue,
        uncertain: !familiar && explicit.is_none(),
    })
}

fn short_prefix(s: &str) -> &str {
    // Bound lookahead so a long paragraph with many sentence ends stays linear.
    s.char_indices().nth(64).map_or(s, |(i, _)| &s[..i])
}

fn prefix<'a>(s: &'a str, options: &Options) -> Option<(Speaker<'a>, &'a str)> {
    let head = short_prefix(s);
    if let Some((_, tail)) = wrapped(head) {
        let end = head.len() - tail.len();
        let label_end = if tail.starts_with(['（', '(']) {
            end + tail
                .find(['）', ')'])
                .map(|i| i + tail[i..].chars().next().unwrap().len_utf8())?
        } else {
            end
        };
        let who = label(&s[..label_end], options)?;
        let body = s[label_end..]
            .trim_start()
            .trim_start_matches([':', '：'])
            .trim_start();
        return Some((who, body));
    }
    let (pos, sep) = head
        .char_indices()
        .find(|&(_, c)| matches!(c, ':' | '：' | '—') || close(c).is_some())?;
    let head = s[..pos].trim_end();
    let who = if let Some((name, cue)) =
        verb(head).filter(|(name, _)| known(name, options) && !known(head, options))
    {
        Speaker {
            name,
            cue,
            uncertain: false,
        }
    } else {
        label(head, options)?
    };
    let body = match sep {
        ':' | '：' => s[pos + sep.len_utf8()..]
            .trim_start()
            .trim_start_matches("**")
            .trim_start(),
        '—' if !who.uncertain => s[pos..].trim_start_matches('—').trim_start(),
        _ if !who.uncertain => &s[pos..],
        _ => return None,
    };
    (!body.starts_with("//")).then_some((who, body))
}

pub(super) fn has_speaker(s: &str, options: &Options) -> bool {
    prefix(s, options).is_some() || standalone(s, options).is_some()
}

pub(super) fn standalone<'a>(s: &'a str, options: &Options) -> Option<&'a str> {
    let name = s.trim_end_matches([':', '：']).trim_end();
    let speaker = label(name, options)?;
    (!speaker.uncertain || s.ends_with([':', '：'])).then_some(name)
}

fn next_turn(s: &str, options: &Options) -> usize {
    let mut end = None;
    for (i, c) in s.char_indices() {
        if let Some(delimiter) = end {
            if c != delimiter {
                continue;
            }
            end = None;
        } else if let Some(delimiter) = close(c) {
            end = Some(delimiter);
            continue;
        } else if !matches!(
            c,
            '。' | '！' | '？' | '!' | '?' | '…' | '；' | ';' | ' ' | '\t' | '　'
        ) {
            continue;
        }
        let at = i + c.len_utf8();
        let rest = &s[at..];
        if rest.starts_with(char::is_whitespace) {
            continue;
        }
        if prefix(rest, options)
            .is_some_and(|(who, body)| !body.is_empty() && (!who.uncertain || !c.is_whitespace()))
        {
            return at;
        }
    }
    s.len()
}

// A verb binds an adjacent quote. Action text before the verb remains visible.
fn verb(s: &str) -> Option<(&str, &'static str)> {
    for (suffix, cue) in [
        ("笑着说", "笑"),
        ("笑著說", "笑"),
        ("笑道", "笑"),
        ("笑着问", "笑"),
        ("笑問", "笑"),
        ("怒道", "怒"),
        ("怒喝", "怒"),
        ("惊道", "惊"),
        ("驚道", "惊"),
        ("惊呼", "惊"),
        ("低声道", "低声"),
        ("低声说", "低声"),
        ("輕聲道", "轻声"),
        ("轻声道", "轻声"),
        ("喃喃道", "喃喃自语"),
        ("心里想", "心声"),
        ("心中暗道", "心声"),
        ("暗想", "心声"),
        ("心想", "心声"),
        ("说道", ""),
        ("說道", ""),
        ("答道", ""),
        ("问道", ""),
        ("問道", ""),
        ("回道", ""),
        ("回答", ""),
        ("开口道", ""),
        ("開口道", ""),
        ("喊道", ""),
        ("叫道", ""),
        ("说", ""),
        ("說", ""),
        ("问", ""),
        ("問", ""),
        ("道", ""),
        ("答", ""),
        ("喊", ""),
    ] {
        if let Some(stem) = s.strip_suffix(suffix) {
            return Some((stem.trim_end(), cue));
        }
    }
    None
}

fn before_quote<'a>(before: &'a str, options: &Options) -> Option<(&'a str, Speaker<'a>)> {
    let trimmed = before.trim_end().trim_end_matches(['：', ':']).trim_end();
    let start = trimmed
        .rfind(['。', '！', '？', '!', '?', '；', ';'])
        .map_or(0, |i| i + trimmed[i..].chars().next().unwrap().len_utf8());
    let clause = trimmed[start..].trim();
    if clause.is_empty() {
        return None;
    }
    let (stem, cue) = verb(clause).unwrap_or((clause, ""));
    if let Some(mut who) = label(stem, options) {
        if !who.uncertain || stem != clause && stem.chars().count() <= 3 {
            if !cue.is_empty() {
                who.cue = cue
            }
            return Some((&trimmed[..start], who));
        }
    }
    // Only infer a subject from a leading known name, never the last person mentioned.
    if stem == clause && !before.trim_end().ends_with(['：', ':']) {
        return None;
    }
    let name = stem
        .char_indices()
        .skip(1)
        .take(12)
        .map(|(i, _)| &stem[..i])
        .filter(|s| s.chars().count() >= 2 && known(s, options))
        .last()?;
    let action = &stem[name.len()..];
    if action.contains(['对', '對', '向', '问', '問', '说', '說']) && action.contains(['，', ','])
    {
        return None;
    }
    let narration = &trimmed[..trimmed.len() - clause.len() + stem.len()];
    Some((
        narration,
        Speaker {
            name,
            cue,
            uncertain: true,
        },
    ))
}

fn after_quote<'a>(after: &'a str, options: &Options) -> Option<(Speaker<'a>, &'a str, bool)> {
    let s = after.trim_start();
    let head = short_prefix(s);
    let end = head
        .find(['。', '！', '？', '!', '?', '，', ',', '；', ';'])
        .unwrap_or(head.len());
    let (stem, cue) = verb(head[..end].trim())?;
    let mut who = label(stem, options)?;
    if who.uncertain && stem.chars().count() > 3 {
        return None;
    }
    who.cue = cue;
    let tail = &s[end..];
    let continued = tail.starts_with(['，', ',']);
    let tail = tail
        .strip_prefix(['。', '！', '？', '!', '?', '，', ',', '；', ';'])
        .unwrap_or(tail);
    Some((who, tail, continued))
}

pub(super) fn portrait<'a>(actor: &'a Value, cue: &str) -> Option<&'a str> {
    let candidates: &[&str] = match cue {
        "笑" | "微笑" | "开心" | "開心" | "笑着" | "笑著" | "大笑" | "轻笑" | "輕笑" | "笑嘻嘻"
        | "高兴" | "高興" | "哈哈大笑" => &["laugh1", "laugh2", "close_eye_laugh"],
        "怒" | "愤怒" | "憤怒" | "生气" | "生氣" | "怒吼" | "恼怒" | "发火" => {
            &["angry1", "angry2"]
        }
        "惊" | "驚" | "惊讶" | "驚訝" | "震惊" | "吃惊" | "吃驚" | "惊恐" | "大惊" => {
            &["shock"]
        }
        "难过" | "難過" | "伤心" | "傷心" | "哭" | "委屈" | "悲伤" | "流泪" | "沮丧" => {
            &["sad1", "sad2", "gloomy1"]
        }
        "害羞" | "脸红" | "臉紅" | "羞涩" => &["shy"],
        "沉默" | "无语" | "無語" => &["silent"],
        "紧张" | "緊張" | "慌张" | "慌張" | "害怕" => &["nervous1", "nervous2"],
        "疑惑" | "不解" => &["doubt"],
        "严肃" | "嚴肅" | "认真" => &["serious"],
        _ => &[cue],
    };
    let portraits = actor["portraits"].as_array()?;
    candidates
        .iter()
        .find_map(|p| portraits.iter().find(|v| *v == p)?.as_str())
}

struct Writer<'a> {
    chapter: &'a mut Chapter,
    options: &'a Options,
    draft: &'a mut Draft,
    line: usize,
}

impl Writer<'_> {
    fn review(&mut self, reason: impl Into<String>) {
        self.draft
            .review
            .entry(self.line)
            .or_default()
            .insert(reason.into());
    }
    fn push(&mut self, mut node: Value, text: &str) {
        for page in pages(text.trim()) {
            node["text"] = json!(page);
            self.chapter.nodes.push(node.clone());
            self.draft.lines += 1;
        }
    }
    fn narrate(&mut self, text: &str) {
        self.push(json!({"type":"say","mode":"narrative"}), text)
    }
    fn say(&mut self, who: Speaker, body: &str) {
        let name = who.name;
        let assigned = self
            .options
            .roles
            .get(name)
            .map(String::as_str)
            .unwrap_or(name);
        let mut notes = Vec::new();
        let mut node = if let Some(&actor) = ACTORS.get(assigned) {
            let id = actor["id"].as_str().unwrap();
            self.draft.cast.insert(name.into(), id.into());
            if who.uncertain {
                self.review(format!("根据前文判断由「{name}」发言，请核对。"));
            }
            let mut face = actor["default_portrait"].as_str().unwrap();
            let mut mode = "character";
            for token in who
                .cue
                .split(['，', ',', '、', '/', '＋', '+'])
                .map(str::trim)
                .filter(|v| !v.is_empty())
            {
                match token {
                    "心声" | "心聲" | "心想" | "内心" | "內心" | "想" | "think" | "内心独白"
                    | "心里" | "心中" | "暗想" | "OS" | "os" => mode = "think",
                    _ => {
                        if let Some(id) = portrait(actor, token) {
                            face = id;
                        } else {
                            notes.push(token)
                        }
                    }
                }
            }
            json!({"type":"say","mode":mode,"character":id,"portrait":face})
        } else {
            if who.uncertain && !self.options.roles.contains_key(name) {
                self.review(format!(
                    "「{name}」暂按画外音处理，可在「角色与场景」指定人物。"
                ));
            }
            self.draft.offscreen.insert(name.into());
            if !who.cue.is_empty() {
                notes.push(who.cue);
            }
            json!({"type":"say","mode":"offscreen","speaker_name":name})
        };
        if !notes.is_empty() {
            let note = notes.join("，");
            self.review(format!("「{note}」已保存在步骤备注，未自动添加演出。"));
            node["_editor"] = json!({"note":note});
        }
        self.push(node, body);
    }

    fn parse(&mut self, mut s: &str) {
        while !s.is_empty() {
            s = s.trim_start();
            if s.is_empty() {
                break;
            }
            if let Some((who, body)) = prefix(s, self.options).filter(|(_, t)| !t.is_empty()) {
                if let Some((words, tail)) = quoted(body).filter(|(w, _)| !w.trim().is_empty()) {
                    self.say(who, words);
                    s = tail;
                } else {
                    let end = next_turn(body, self.options);
                    self.say(who, &body[..end]);
                    s = &body[end..];
                }
                continue;
            }
            let Some((i, _)) = s.char_indices().find(|(_, c)| close(*c).is_some()) else {
                let end = next_turn(s, self.options);
                self.narrate(&s[..end]);
                s = &s[end..];
                continue;
            };
            let before = &s[..i];
            let Some((words, tail)) = quoted(&s[i..]).filter(|(w, _)| !w.trim().is_empty()) else {
                self.review("引号未配对或内容为空，已保留原文。");
                self.narrate(s);
                break;
            };
            if let Some((narration, who)) = before_quote(before, self.options) {
                self.narrate(narration);
                self.say(who, words);
                s = tail;
            } else if let Some((who, rest, continued)) = after_quote(tail, self.options) {
                self.narrate(before);
                self.say(who, words);
                s = rest;
                if continued {
                    if let Some((part, tail)) =
                        quoted(rest.trim_start()).filter(|(w, _)| !w.trim().is_empty())
                    {
                        self.say(who, part);
                        s = tail;
                    }
                }
            } else {
                self.review("未能确定引号内的发言人，已保留为旁白。");
                self.narrate(&s[..s.len() - tail.len()]);
                s = tail;
            }
        }
    }
}

pub(super) fn write(
    chapter: &mut Chapter,
    line: usize,
    s: &str,
    options: &Options,
    draft: &mut Draft,
) {
    let mut w = Writer {
        chapter,
        line,
        options,
        draft,
    };
    if options.plain {
        w.narrate(s);
        return;
    }
    if let Some(("旁白", body)) = wrapped(s) {
        let text = body.trim_start_matches(['：', ':']).trim();
        if !text.is_empty() {
            w.narrate(text);
            return;
        }
    }
    if let Some((key, body)) = s.split_once(['：', ':']) {
        if key.trim() == "旁白" && !body.trim().is_empty() {
            w.narrate(body);
            return;
        }
        if metadata(key.trim()) {
            w.narrate(s);
            return;
        }
    }
    if s.starts_with('@') {
        w.review("未识别为演出指令，已按原文保留。");
        w.narrate(s);
        return;
    }
    w.parse(s);
}
