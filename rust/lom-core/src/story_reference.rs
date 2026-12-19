//! Read-only, transient index of original dialogue and nearby presentation calls.
//! A lexical match is a lead for the author, never a reachability assertion.
use crate::vanilla_patch::{say_literal, tokenize, Token};
use std::borrow::Cow;
type Lexeme<'a> = Token<Cow<'a, str>>;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default)]
pub struct Excerpt {
    pub key: String,
    pub text: String,
    pub speaker: String,
    pub actors: Vec<String>,
    pub view: String,
    pub actions: Vec<String>,
    pub line: usize,
    pub opposed: bool,
    pub branch: usize,
}

fn atom<'a>(t: &'a [Lexeme<'_>], i: usize) -> &'a str {
    t.get(i).filter(|v| !v.string).map_or("", |v| &v.value)
}
fn lit<'a>(t: &'a [Lexeme<'_>], i: usize) -> &'a str {
    t.get(i).filter(|v| v.string).map_or("", |v| &v.value)
}
fn arg<'a>(t: &'a [Lexeme<'_>], key: &str) -> &'a str {
    t.windows(3)
        .find(|p| atom(p, 0) == key && atom(p, 1) == "=")
        .map_or("", |p| lit(p, 2))
}
fn actor<'a>(t: &'a [Lexeme<'_>]) -> &'a str {
    t.windows(5)
        .find(|w| {
            atom(w, 0) == "characters"
                && atom(w, 1) == "."
                && atom(w, 2) == "Get"
                && atom(w, 3) == "("
        })
        .map_or("", |w| lit(w, 4))
}
#[derive(Clone, Default)]
struct Context {
    speaker: String,
    view: String,
    stage: BTreeMap<String, (String, String)>,
}
impl Context {
    fn opposed(&self) -> bool {
        self.stage
            .values()
            .any(|(pos, face)| pos.starts_with('L') && face == "right")
            && self
                .stage
                .values()
                .any(|(pos, face)| pos.starts_with('R') && face == "left")
    }
}

/// Single pass after lexing. Only collect literal arguments, never evaluate Lua.
/// Discard branch-local state on a sibling arm or merge instead of treating it
/// as shared by the next scene.
pub fn scan(source: &str, translations: &BTreeMap<String, String>) -> Vec<Excerpt> {
    let all: Vec<Lexeme> = tokenize(source);
    let mut rows = vec![];
    let mut state = Context::default();
    let mut stack = Vec::new();
    let mut cut = 0;
    let mut actions = vec![];
    let mut participants = BTreeSet::new();
    let mut line = 1;
    let mut cursor = 0;
    for (i, v) in all.iter().enumerate() {
        if v.string {
            continue;
        }
        let t = &all[i..all.len().min(i + 96)];
        let value = v.value.as_ref();
        match value {
            "function" | "then" | "do" | "repeat" | "else" | "elseif" | "end" | "until" => {
                if matches!(value, "else" | "elseif" | "end" | "until") {
                    if let Some(saved) = stack.pop() {
                        state = saved;
                    }
                }
                if matches!(value, "function" | "then" | "do" | "repeat" | "else")
                    && stack.len() < 256
                {
                    stack.push(state.clone());
                }
                actions.clear();
                participants.clear();
                cut += 1;
            }
            "setcharacter" if atom(t, 1) == "(" => {
                let end = (2..t.len()).find(|&k| atom(t, k) == ")").unwrap_or(t.len());
                state.speaker = actor(&t[..end]).into();
            }
            "getvar" if lit(t, 6) == "ViewName" && atom(t, 10) == "=" && !lit(t, 11).is_empty() => {
                state.view = lit(t, 11).into();
            }
            "stage"
                if atom(t, 1) == "." && matches!(atom(t, 2), "show" | "hide" | "showPortrait") =>
            {
                let op = atom(t, 2);
                let end = (3..t.len())
                    .find(|&k| {
                        atom(t, k) == "}" || op == "showPortrait" && k > 4 && atom(t, k) == ")"
                    })
                    .unwrap_or(t.len());
                let args = &t[..end];
                let id = actor(args);
                if !id.is_empty() {
                    participants.insert(id.to_owned());
                    if op == "hide" {
                        state.stage.remove(id);
                    }
                    if op == "show" {
                        let pos = arg(args, "toPosition");
                        let face = arg(args, "facing");
                        state.stage.insert(id.to_owned(), (pos.into(), face.into()));
                        actions.push(format!("show {id} {pos} {face}"));
                    } else {
                        actions.push(format!("{op} {id}"));
                    }
                }
            }
            "characters"
                if atom(t, 1) == "."
                    && matches!(
                        atom(t, 2),
                        "MoveOffset"
                            | "MoveOffsetCoroutine"
                            | "Rotate"
                            | "Shake"
                            | "Focus"
                            | "ResetRotation"
                            | "RestoreRotation"
                            | "GetPortrait"
                    ) =>
            {
                let id = lit(t, 4);
                if !id.is_empty() {
                    let op = atom(t, 2);
                    let args = t
                        .iter()
                        .skip(5)
                        .take_while(|x| x.string || x.value != ")")
                        .skip(1) // comma after the character ID, if present
                        .take(10)
                        .map(|v| v.value.as_ref())
                        .collect::<String>();
                    actions.push(if args.is_empty() {
                        format!("{op} {id}")
                    } else {
                        format!("{op} {id} {args}")
                    });
                    participants.insert(id.to_owned());
                }
            }
            "luamanager"
                if atom(t, 1) == "."
                    && matches!(atom(t, 2), "PlaySound" | "PlayEnvSound" | "PlayMusic")
                    && !lit(t, 4).is_empty() =>
            {
                actions.push(format!("{} {}", atom(t, 2), lit(t, 4)));
            }
            "runblock" if atom(t, 1) == "(" && !lit(t, 6).is_empty() => {
                actions.push(format!("runblock {}", lit(t, 6)))
            }
            "say" => {
                let Some((literal, _, is_key)) = say_literal(&all, i) else {
                    continue;
                };
                let raw = all[literal].value.as_ref();
                line += source.as_bytes()[cursor..v.start]
                    .iter()
                    .filter(|b| **b == b'\n')
                    .count();
                cursor = v.start;
                participants.extend(state.stage.keys().cloned());
                if !state.speaker.is_empty() {
                    participants.insert(state.speaker.clone());
                }
                let text = if is_key {
                    translations.get(raw).map_or(raw, String::as_str)
                } else {
                    raw
                };
                rows.push(Excerpt {
                    key: if is_key {
                        raw.to_owned()
                    } else {
                        String::new()
                    },
                    text: text.to_owned(),
                    speaker: state.speaker.clone(),
                    view: state.view.clone(),
                    actors: std::mem::take(&mut participants).into_iter().collect(),
                    actions: std::mem::take(&mut actions),
                    line,
                    opposed: state.opposed(),
                    branch: cut,
                });
            }
            _ => {}
        }
    }
    rows
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_argument_actions_end_before_the_next_call() {
        let rows = scan(
            r#"characters.RestoreRotation("a")
               characters.Focus("a")
               characters.GetPortrait("b", "normal")
               say("line")"#,
            &BTreeMap::new(),
        );
        assert_eq!(
            rows[0].actions,
            ["RestoreRotation a", "Focus a", "GetPortrait b normal"]
        );
    }

    #[test]
    fn literal_calls_and_branches_do_not_leak_stage_or_speaker() {
        let source = r#"
        -- say("wrong")
        local sample='say("also wrong")'
        getvar(flowcharts.common, "ViewName").value="hall_night"
        stage.show{character=characters.Get("a"), toPosition="L1", facing="right"}
        if flag then
        stage.show{character=characters.Get("b"), toPosition="R1", facing="left"}
        setcharacter(characters.Get("b"),characters.GetPortrait("b","normal"))
        luamanager.PlaySound("砍人_001")
        say(luamanager.GetStoryText("T_x"))
        else
        setcharacter(narrative)
        say("other")
        end
        say("ok")"#;
        let rows = scan(source, &BTreeMap::from([("T_x".into(), "line".into())]));
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].text, "line");
        assert_eq!(rows[0].speaker, "b");
        assert!(rows[0].opposed);
        assert_eq!(rows[0].view, "hall_night");
        assert!(rows[0].actions.iter().any(|v| v == "PlaySound 砍人_001"));
        assert_eq!(rows[1].actors, vec!["a"]);
        assert!(!rows[1].opposed);
        assert_eq!(rows[2].speaker, "");
        assert!(rows[2].actions.is_empty());
    }
}

/// Load one installation. Do not persist game source or translated dialogue.
pub fn installed(root: &std::path::Path) -> anyhow::Result<BTreeMap<String, Vec<Excerpt>>> {
    let sources = crate::game_story::chapter_sources(root)?;
    // Every script is scanned here. Reading the entire Story/ table avoids
    // concatenating all Lua sources and searching the same text three more times.
    let translations = crate::game_story::read_translations(root, |_| true)?;
    let sources: Vec<_> = sources.into_iter().collect();
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
    Ok(std::thread::scope(|scope| {
        let load = |part: &[(String, String)]| {
            part.iter()
                .filter_map(|(script, source)| {
                    let rows = scan(source, &translations);
                    (!rows.is_empty()).then(|| (script.clone(), rows))
                })
                .collect::<Vec<_>>()
        };
        let mut parts = sources.chunks(sources.len().div_ceil(workers).max(1));
        let first = parts.next().unwrap_or_default();
        let jobs: Vec<_> = parts.map(|part| scope.spawn(move || load(part))).collect();
        load(first)
            .into_iter()
            .chain(jobs.into_iter().flat_map(|j| j.join().unwrap()))
            .collect()
    }))
}
#[cfg(test)]
#[test]
#[ignore = "set LOM_GAME_DIR to a local installation"]
fn installed_dialogue_signals() {
    let root = std::env::var_os("LOM_GAME_DIR").expect("LOM_GAME_DIR");
    let scenes = installed(std::path::Path::new(&root)).unwrap();
    let rows = scenes.values().flatten().collect::<Vec<_>>();
    let count = |pred: fn(&Excerpt) -> bool| rows.iter().filter(|r| pred(r)).count();
    let actors = count(|r| r.speaker == "player");
    let places = count(|r| !r.view.is_empty());
    let opposed = count(|r| r.opposed);
    let translated = count(|r| !r.key.is_empty() && r.key != r.text);
    // Current game scripts use localized clip keys. Check actual sound
    // commands, independently of the words in a character's dialogue.
    let sounds = count(|r| {
        r.actions.iter().any(|s| {
            s.strip_prefix("PlaySound ")
                .is_some_and(|clip| !clip.trim().is_empty())
        })
    });
    let falls = count(|r| {
        r.actions
            .iter()
            .any(|s| s.contains("Rotate ") || s.contains("MoveOffset"))
    });
    eprintln!("chapters={} lines={} localized={translated} player={actors} view={places} opposed={opposed} play_sound={sounds} motion={falls}",scenes.len(),rows.len());
    assert!(actors > 0 && places > 0 && sounds > 0 && translated > 0 && opposed > 0 && falls > 0);
}
