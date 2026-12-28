//! A request belongs to exactly one tab. Only Host node traces acknowledge entry.
use anyhow::{bail, ensure, Context, Result};
use lom_core::{game_tools, project::Project};
use serde_json::{json, Value};
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};

// Rebind only explicit project setters, never raw or imported script names.
pub(crate) fn preview_chapter_targets(project:&mut Project) {
    let Some(id)=project.manifest["id"].as_str() else{return};
    for story in project.stories.values_mut(){
        for node in story.get_mut("nodes").and_then(Value::as_array_mut).into_iter().flatten(){
            let Some(target)=node["_editor"]["project_set_target"].as_str() else{continue};
            if let Some((script,false))=lom_core::native_instructions::chapter_target(node){
                if script==format!("MOD_{id}_{target}"){
                    node["operations"][0]["expression"]["args"][0]["value"]=Value::String(format!("MOD_{}_{target}",game_tools::PREVIEW_ID));
                }
            }
        }
    }
}

/// Preview campaigns replace the work's identity and triggers, but their
/// story steps still refer to the work's original development definitions.
pub(crate) fn replace_manifest(manifest: &mut Value, mut preview: Value) {
    if let Some(library) = manifest.get_mut("development_library") {
        preview["development_library"] = library.take();
    }
    *manifest = preview;
}

#[derive(Default)]
pub(crate) struct Coverage {
    pub nodes: std::collections::BTreeMap<String, bool>,
    pub edges: std::collections::BTreeMap<(String, String), bool>,
}
#[derive(Default, Debug, Clone)]
pub(crate) enum Mode {
    #[default]
    Normal,
    Win,
    Lose,
    Draw,
    Replay {
        path: Vec<String>,
        prior: Vec<String>,
    },
    Guided(Vec<(String, String, usize)>),
    Event,
    Predecessor,
}
impl Mode {
    pub(crate) fn from_request(value: &Value) -> Result<Self> {
        match value.get("simulate_result") {
            None => Ok(Self::Normal),
            Some(v) if v == "win" => Ok(Self::Win),
            Some(v) if v == "lose" => Ok(Self::Lose),
            Some(v) if v == "draw" => Ok(Self::Draw),
            _ => bail!("simulate_result 仅支持 win、lose 和 draw"),
        }
    }
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Win => "win",
            Self::Lose => "lose",
            Self::Draw => "draw",
            Self::Replay { .. } => "retry",
            Self::Guided(_) => "guided",
            Self::Event => "event",
            Self::Predecessor => "predecessor",
        }
    }
    pub(crate) fn apply(&self, project: &mut Project, script: &str, target: &str) -> Result<()> {
        if matches!(self, Self::Normal) {
            return Ok(());
        }
        ensure!(
            project.manifest["id"] == game_tools::PREVIEW_ID && project.scenario.is_none(),
            "只允许调整隔离的临时试玩包"
        );
        if let Self::Guided(choices) = self {
            for (chapter, id, option) in choices {
                let story = project.stories.get_mut(chapter).context("路线章节已删除")?;
                let node = story["nodes"]
                    .as_array_mut()
                    .and_then(|ns| ns.iter_mut().find(|n| n["id"] == *id))
                    .context("路线选项已删除")?;
                let label = node["options"][*option]["text"]
                    .as_str()
                    .context("找不到选项文字")?;
                node["options"][*option]["text"] = json!(format!("▶ {label}"));
                if let Some(locales) = story
                    .get_mut("localization")
                    .and_then(|loc| loc.get_mut("translations"))
                    .and_then(Value::as_object_mut)
                {
                    for table in locales.values_mut() {
                        if let Some(value) = table.get_mut(format!("{id}.options.{option}.text")) {
                            if let Some(text) = value.as_str() {
                                *value = json!(format!("▶ {text}"));
                            }
                        }
                    }
                }
            }
            return Ok(());
        }
        let story = project.stories.get_mut(script).context("试玩章节已删除")?;
        ensure!(
            story.get("vanilla_patch").is_none(),
            "原版补丁请在实际入口测试"
        );
        if let Self::Replay { path, prior } = self {
            ensure!(
                story.get("vanilla_import").is_none()
                    && path.last().is_some_and(|n| n == target)
                    && path.len() <= 6,
                "无效的重试路径"
            );
            let first = path.first().context("重试路径为空")?;
            let prelude = crate::preview::replay_prelude(story, first, prior)?;
            let ns = story["nodes"].as_array_mut().context("试玩章节缺少步骤")?;
            for (i, id) in path.iter().enumerate() {
                let node = ns
                    .iter_mut()
                    .find(|n| n["id"] == *id)
                    .context("重试路径中的步骤已被删除")?;
                ensure!(replayable(node), "重试不能再次执行数值或逻辑步骤");
                if let Some(next) = path.get(i + 1) {
                    node["goto"] = json!(next);
                }
            }
            let start = prelude
                .first()
                .map(|n| n["id"].clone())
                .unwrap_or_else(|| json!(first));
            ns.extend(prelude);
            story["start"] = start;
            return Ok(());
        }
        let ns = story["nodes"].as_array_mut().context("试玩章节缺少步骤")?;
        let field = self.label();
        let i = ns
            .iter()
            .position(|n| n["id"] == target)
            .context("找不到所选战斗")?;
        ensure!(
            matches!(
                ns[i]["type"].as_str(),
                Some("combat" | "battle" | "battle_result")
            ),
            "请先选中决斗、战役或结果步骤"
        );
        ensure!(
            field != "draw" || (ns[i]["type"] != "battle" && ns[i]["kind"] != "battle"),
            "战役没有僵持结果"
        );
        let mut next = ns[i][field]
            .as_str()
            .context("所选结果没有配置去向")?
            .to_owned();
        if let Some(continuation) = ns
            .iter()
            .find(|n| n["id"] == next && n["type"] == "battle_result")
        {
            next = continuation[field]
                .as_str()
                .context("后续战斗结果没有相应去向")?
                .to_owned();
        }
        ensure!(
            next != target && ns.iter().any(|n| n["id"] == next),
            "战斗结果去向无效"
        );
        ns[i] = json!({"id":target,"type":"wait","seconds":0.01,"goto":next});
        Ok(())
    }
}
pub(crate) fn replayable(n: &Value) -> bool {
    matches!(
        n["type"].as_str(),
        Some(
            "say"
                | "scene"
                | "background"
                | "show"
                | "hide"
                | "move"
                | "portrait"
                | "shake"
                | "cg"
                | "music"
                | "env_sound"
                | "sound"
                | "wait"
                | "transition"
                | "camera"
                | "mood"
                | "mask"
                | "character_title"
        )
    )
}

pub(crate) struct Observer {
    pub(crate) events: mpsc::Receiver<Value>,
    _stop: mpsc::Sender<()>,
}
pub(crate) struct Sender(mpsc::Sender<Value>, mpsc::Receiver<()>);
impl Observer {
    pub(crate) fn new() -> (Self, Sender) {
        let (tx, events) = mpsc::channel();
        let (_stop, rx) = mpsc::channel();
        (Self { events, _stop }, Sender(tx, rx))
    }
}
fn confirmed(status: &Value, script: &str, node: &str) -> bool {
    status["state"] == "node_entered"
        && status["evidence"] == "node_trace"
        && status["current_script"] == script
        && status["current_node"] == node
}
#[derive(Default)]
struct Tail {
    offset: u64,
    seq: u64,
}
impl Tail {
    fn read(&mut self, path: &Path, id: &str) -> Result<Vec<Value>> {
        let meta = fs::symlink_metadata(path)?;
        ensure!(
            meta.is_file() && meta.len() >= self.offset && meta.len() <= 64 * 1024 * 1024,
            "无效的试玩记录"
        );
        if meta.len() == self.offset {
            return Ok(vec![]);
        }
        let mut file = fs::File::open(path)?;
        file.seek(SeekFrom::Start(self.offset))?;
        let mut bytes = Vec::new();
        const READ_LIMIT: usize = 256 * 1024;
        file.take(READ_LIMIT as u64).read_to_end(&mut bytes)?;
        let mut events = Vec::new();
        for line in bytes.split_inclusive(|&c| c == b'\n') {
            if !line.ends_with(b"\n") {
                ensure!(
                    !events.is_empty() || line.len() < READ_LIMIT,
                    "试玩记录单行超过读取上限"
                );
                break;
            }
            // Deliver the complete prefix before diagnosing the failing line.
            // The caller can retry a concurrent write without skipping visits.
            let item: Value = match serde_json::from_slice(line) {
                Ok(item) => item,
                Err(_) if !events.is_empty() => break,
                Err(e) => return Err(e).context("无法读取试玩记录行"),
            };
            if !events.is_empty() && (item["request_id"] != id || item["seq"] != self.seq + 1) {
                break;
            }
            ensure!(
                item["request_id"] == id && item["seq"] == self.seq + 1,
                "试玩记录不连续或请求编号不符"
            );
            self.seq += 1;
            self.offset += line.len() as u64;
            events.push(item);
        }
        Ok(events)
    }
}

pub(crate) fn observe(root: PathBuf, report: &Value, started: Instant, sender: Sender) {
    let Sender(tx, stop) = sender;
    let mut report = report.clone();
    std::thread::spawn(move || {
        let id = report["request_id"].as_str().unwrap_or("").to_owned();
        let script = report["event_context"]["event_script"]
            .as_str()
            .or_else(|| report["script_id"].as_str())
            .unwrap_or("")
            .to_owned();
        let node = report["event_context"]["event_node"]
            .as_str()
            .or_else(|| report["node_id"].as_str())
            .unwrap_or("")
            .to_owned();
        let path = game_tools::plugin_dir(&root)
            .join("playtest-status")
            .join(format!("{id}.route"));
        let mut previous = Value::Null;
        let mut tail = Tail::default();
        let mut reached = false;
        let mut timed_out = false;
        let mut idle = Instant::now();
        let mut read_errors = 0;
        loop {
            if !reached && confirmed(&report, &script, &node) {
                reached = true;
                report["timing"]["enter_ms"] = json!(started.elapsed().as_millis());
            }
            if !reached && started.elapsed() > Duration::from_secs(60) {
                timed_out = true;
            }
            report["timed_out"] = json!(timed_out);
            report["target_confirmed"] = json!(reached);
            if report != previous {
                if tx.send(report.clone()).is_err() {
                    return;
                }
                previous = report.clone();
            }
            if matches!(
                report["state"].as_str(),
                Some("failed" | "event_not_triggered" | "restart_required")
            ) || report["ok"] == false
                || id.is_empty()
            {
                return;
            }
            match tail.read(&path, &id) {
                Ok(events) => {
                    read_errors = 0;
                    for item in events {
                    idle = Instant::now();
                    let terminal = matches!(
                        item["kind"].as_str(),
                        Some("limit" | "replaced" | "exit" | "stopped" | "aborted")
                    );
                    if tx.send(item).is_err() || terminal {
                        return;
                    }
                    }
                }
                Err(e)
                    if tail.offset == 0
                        && e.downcast_ref::<std::io::Error>()
                            .is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound) => {}
                Err(e) => {
                    // A writer may hold a short exclusive lock on Windows.
                    // Bounded retries keep corrupt records from looking live forever.
                    read_errors += 1;
                    if read_errors >= 4 {
                        report["state"] = json!("failed");
                        report["ok"] = json!(false);
                        report["message"] = json!(format!(
                            "试玩记录 {} · 第 {} 条读取失败，检查游戏端日志并重新试玩。{e:#}",
                            path.display(),
                            tail.seq + 1
                        ));
                        let _ = tx.send(report);
                        return;
                    }
                }
            }
            if idle.elapsed() > Duration::from_secs(3600) {
                return;
            }
            let delay = if reached || timed_out { 200 } else { 40 };
            if !matches!(
                stop.recv_timeout(Duration::from_millis(delay)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                return;
            }
            if !reached {
                if let Ok(mut newer) = game_tools::read_preview_status(&root, &id) {
                    for field in ["timing", "event_context", "test_mode"] {
                        newer[field] = report[field].clone();
                    }
                    report = newer;
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_node_for_host_evidence_only() {
        let mut value = json!({"state":"sent","evidence":"editor_request","current_script":"a","current_node":"line2"});
        assert!(!confirmed(&value, "a", "line2"));
        value["state"] = json!("node_entered");
        value["evidence"] = json!("node_trace");
        assert!(!confirmed(&value, "a", "line1"));
        assert!(!confirmed(&value, "b", "line2"));
        assert!(confirmed(&value, "a", "line2"));
    }
    #[test]
    fn simultaneous_reads_never_consume_partial_or_unrelated_markers() {
        let tmp = lom_core::workdir::create().unwrap();
        let p = tmp.path().join("test.route");
        let mut tail = Tail::default();
        fs::write(&p, "{\"request_id\":\"ok\",\"seq\":1}\n{\"seq\":").unwrap();
        assert_eq!(tail.read(&p, "ok").unwrap().len(), 1);
        fs::write(
            &p,
            "{\"request_id\":\"ok\",\"seq\":1}\n{\"seq\":2,\"request_id\":\"other\"}\n",
        )
        .unwrap();
        assert!(tail.read(&p, "ok").is_err());
        fs::write(
            &p,
            "{\"request_id\":\"ok\",\"seq\":1}\n{\"seq\":2,\"request_id\":\"ok\"}\n",
        )
        .unwrap();
        assert_eq!(tail.read(&p, "ok").unwrap().len(), 1);
    }
    #[test]
    fn complete_prefix_is_delivered_before_route_damage_is_reported() {
        let tmp = lom_core::workdir::create().unwrap();
        let file = tmp.path().join("run.route");
        let mut tail = Tail::default();
        let first = "{\"request_id\":\"ok\",\"seq\":1}\n";
        for bad in [
            "broken\n",
            "{\"request_id\":\"other\",\"seq\":2}\n",
            "{\"request_id\":\"ok\",\"seq\":3}\n",
        ] {
            fs::write(&file, format!("{first}{bad}")).unwrap();
            if tail.seq == 0 {
                assert_eq!(tail.read(&file, "ok").unwrap().len(), 1);
            }
            assert!(tail.read(&file, "ok").is_err());
            assert_eq!(tail.offset, first.len() as u64);
        }
        fs::write(&file, format!("{first}{}", "x".repeat(256 * 1024))).unwrap();
        assert!(tail.read(&file, "ok").is_err());
        fs::write(
            &file,
            format!("{first}{{\"request_id\":\"ok\",\"seq\":2}}\n"),
        )
        .unwrap();
        assert_eq!(tail.read(&file, "ok").unwrap()[0]["seq"], 2);
        fs::write(&file, first).unwrap();
        assert!(tail.read(&file, "ok").is_err());
    }
    #[test]
    fn synthetic_outcomes_replace_only_the_isolated_fight() {
        let mut p = Project::new();
        p.stories.get_mut("main").unwrap()["nodes"] = json!([
            {"id":"fight","type":"combat","win":"a","lose":"b","draw":"c","round_limit":10},
            {"id":"a","type":"end"},{"id":"b","type":"end"},{"id":"c","type":"end"}]);
        p.stories.get_mut("main").unwrap()["start"] = json!("fight");
        let original = p.clone();
        for (mode, id) in [(Mode::Win, "a"), (Mode::Lose, "b"), (Mode::Draw, "c")] {
            assert!(mode.apply(&mut p, "main", "fight").is_err());
            let mut preview = crate::tools_panel::prepare_preview(&p, "main", "fight").unwrap();
            mode.apply(&mut preview, "main", "fight").unwrap();
            assert_eq!(preview.stories["main"]["nodes"][0]["goto"], id);
            let temp = lom_core::workdir::create().unwrap();
            preview.export(&temp.path().join("test.lommod")).unwrap();
        }
        assert_eq!(p, original);
    }
}
