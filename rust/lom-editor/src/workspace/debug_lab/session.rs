use super::*;
use model::Source;
use std::{cmp::Reverse, collections::VecDeque, sync::mpsc::TryRecvError};
use transport::{Update, Worker};

pub(super) fn field<'a>(row: &'a Value, key: &str) -> &'a str {
    row[key].as_str().unwrap_or_default()
}
pub(super) fn number(row: &Value, key: &str) -> u64 {
    row[key].as_u64().unwrap_or_default()
}
pub(super) fn source(row: &Value) -> Option<Source> {
    let (s, n) = (field(row, "script"), field(row, "node"));
    (!s.is_empty() && !n.is_empty()).then(|| (s.into(), n.into()))
}

pub(super) fn display(key: &str, value: &str) -> String {
    if key.starts_with("quest:") && matches!(value, "inactive" | "active" | "completed" | "failed")
    {
        return t(value);
    }
    if key == "date:current" {
        let mut parts = value.split('-');
        if let (Some(y), Some(m), Some(stage), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        {
            let name = match stage {
                "1" => "early",
                "2" => "middle",
                "3" => "late",
                _ => return value.to_owned(),
            };
            return format!("{y}{}{m}{}{}", t("year"), t("month"), t(name));
        }
    }
    value.into()
}

pub(super) fn delta(before: &str, after: &str) -> String {
    match (before.parse::<i32>(), after.parse::<i32>()) {
        (Ok(before), Ok(after)) if before != after => {
            format!(" ({:+})", i64::from(after) - i64::from(before))
        }
        _ => String::new(),
    }
}

// The snapshot is the one dispatched to the Host. Matching an actual write
// step to the exact watched key keeps unrelated game changes unassigned.
#[derive(Default)]
pub(super) struct Origins {
    source: BTreeMap<String, std::sync::Arc<history::StorySnapshot>>,
    known: BTreeMap<String, BTreeMap<String, Write>>,
}

enum Write {
    One(String),
    Rewards(Vec<String>),
    Remember(BTreeMap<u64, String>),
}

impl Write {
    fn find(node: &Value) -> Option<Self> {
        match field(node, "type") {
            "custom_flag" | "flag" | "game_flag" | "item" | "use_item" | "affinity" | "talent"
            | "stat" | "stat_set" | "mod_quest" | "persistent_var" | "time" => {
                model::selected_key(node).map(Self::One)
            }
            "reward" | "result_screen" => Some(Self::Rewards(
                node["entries"]
                    .as_array()?
                    .iter()
                    .filter_map(model::reward_key)
                    .collect(),
            )),
            "choice" => {
                let remembered: BTreeMap<_, _> = node["options"]
                    .as_array()?
                    .iter()
                    .enumerate()
                    .filter_map(|(i, o)| {
                        Some((i as u64, format!("persistent:{}", o["remember"].as_str()?)))
                    })
                    .collect();
                (!remembered.is_empty()).then_some(Self::Remember(remembered))
            }
            _ => None,
        }
    }
    fn matches(&self, row: &Value) -> bool {
        let key = field(row, "key");
        match self {
            Self::One(name) => name == key,
            Self::Rewards(entries) => entries.iter().any(|name| name == key),
            Self::Remember(options) => {
                row["option"]
                    .as_u64()
                    .and_then(|index| options.get(&index))
                    .is_some_and(|name| name == key)
                    && row["after"] == "1"
            }
        }
    }
}

impl Origins {
    pub fn capture(&mut self, src: &Snapshot) {
        self.source.clone_from(&src.stories);
    }
    pub fn resolve(&mut self, row: &mut Value) {
        if row["kind"] != "change" || row["origin"] != "observed" {
            return;
        }
        let script = field(row, "script");
        if let Some(story) = self.source.remove(script) {
            let mut chapter = BTreeMap::new();
            for node in story.steps() {
                if let Some(write) = Write::find(node) {
                    chapter.insert(field(node, "id").to_owned(), write);
                }
            }
            self.known.insert(script.to_owned(), chapter);
        }
        let matched = self
            .known
            .get(script)
            .and_then(|rows| rows.get(field(row, "node")))
            .is_some_and(|write| write.matches(row));
        row["origin"] = json!(if matched { "authored" } else { "unassigned" });
    }
}

#[derive(Clone, Default)]
pub(super) struct Timing {
    pub name: String,
    pub at: Option<Source>,
    pub calls: u64,
    pub total: u64,
    pub peak: u64,
    pub paused: u64,
    pub fast: u64,
    pub bytes: u64,
    pub failed: u64,
}

impl Timing {
    fn record(&mut self, row: &Value) {
        let micros = number(row, "us");
        self.calls += 1;
        self.total = self.total.saturating_add(micros);
        self.peak = self.peak.max(micros);
        self.paused = self.paused.saturating_add(number(row, "paused_us"));
        self.fast += u64::from(row["fast"] == true);
        self.failed += u64::from(row["ok"] == false);
        self.bytes = self.bytes.saturating_add(number(row, "bytes"));
    }
}

#[derive(Default)]
pub(super) struct Metrics {
    rows: BTreeMap<(String, String, String), Timing>,
    sorted: Vec<Timing>,
    dirty: bool,
    peak: bool,
    pub limited: bool,
    pub count: u64,
    pub micros: u64,
    pub paused: u64,
}

impl Metrics {
    fn record(&mut self, row: &Value, name: &str) {
        let key = (
            field(row, "script").to_owned(),
            field(row, "node").to_owned(),
            name.to_owned(),
        );
        self.count += 1;
        self.micros = self.micros.saturating_add(number(row, "us"));
        self.paused = self.paused.saturating_add(number(row, "paused_us"));
        if self.rows.len() >= 8_192 && !self.rows.contains_key(&key) {
            self.limited = true;
            return;
        }
        let timing = self.rows.entry(key).or_insert_with(|| Timing {
            name: name.to_owned(),
            at: source(row),
            ..Default::default()
        });
        timing.record(row);
        self.dirty = true;
    }

    pub fn ranked(&mut self, peak: bool) -> &[Timing] {
        if self.dirty || self.peak != peak {
            self.dirty = false;
            self.peak = peak;
            let mut rows: Vec<_> = self.rows.values().collect();
            rows.sort_by_key(|r| Reverse(if peak { r.peak } else { r.total }));
            self.sorted.clear();
            self.sorted.extend(rows.into_iter().take(300).cloned());
        }
        &self.sorted
    }
}

#[derive(Default)]
pub(super) struct Journal {
    pub changes: VecDeque<Value>,
    pub output: VecDeque<Value>,
    pub callbacks: VecDeque<Value>,
    pub picks: VecDeque<Value>,
    pub steps: Metrics,
    pub assets: Metrics,
    pub total_changes: u64,
    pub total_logs: u64,
    pub total_callbacks: u64,
    pub start: u64,
    pub before: BTreeMap<String, String>,
    pub flash: BTreeMap<String, Instant>,
    pub capped: bool,
}

fn push(list: &mut VecDeque<Value>, row: Value, max: usize) {
    if list.len() >= max {
        list.pop_front();
    }
    list.push_back(row);
}

impl Journal {
    pub fn add(&mut self, row: Value) {
        if self.start == 0 {
            self.start = number(&row, "time_ms");
        }
        match field(&row, "kind") {
            "duration" => self.steps.record(&row, field(&row, "type")),
            "asset" => self.assets.record(&row, field(&row, "name")),
            "change" | "edit" => {
                if let Some(before) = row["before"].as_str() {
                    let key = field(&row, "key");
                    if self.before.len() < 32 || self.before.contains_key(key) {
                        self.before.insert(key.into(), before.into());
                        self.flash.insert(key.into(), Instant::now());
                    }
                }
                self.total_changes += 1;
                push(&mut self.changes, row, 2048);
            }
            "extension" => {
                if !field(&row, "message").is_empty() {
                    self.total_logs += 1;
                    push(&mut self.output, row.clone(), 2048);
                }
                self.total_callbacks += 1;
                push(&mut self.callbacks, row, 2048);
            }
            "pick" => push(&mut self.picks, row, 64),
            _ => {
                if row["kind"] == "limit" {
                    self.capped = true;
                }
                self.total_logs += 1;
                push(&mut self.output, row, 2048);
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Client {
    pub request: String,
    pub revision: u64,
    pub game: PathBuf,
    pub status: Value,
    pub journal: Journal,
    pub origins: Origins,
    pub notice: String,
    pub error: String,
    pub connected: bool,
    pub finished: bool,
    pub pending: Option<(String, Instant)>,
    worker: Option<Worker>,
    last_update: Option<Instant>,
    last_pause: u64,
}

#[derive(Default)]
pub(super) struct Follow {
    pub at: Option<Source>,
    pub picked: bool,
}

impl Client {
    pub fn new(request: String, game: PathBuf, revision: u64) -> Self {
        Self {
            request,
            game,
            revision,
            ..Self::default()
        }
    }

    pub fn fresh(&self) -> bool {
        self.connected
            && !self.finished
            && self
                .last_update
                .is_some_and(|t| t.elapsed() < Duration::from_secs(8))
            && SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .is_ok_and(|now| {
                    (now.as_millis() as u64).abs_diff(number(&self.status, "time_ms")) < 8_000
                })
    }

    pub fn ready(&self) -> bool {
        self.fresh() && self.status["state"] == "running" && self.pending.is_none()
    }
    pub fn paused(&self) -> bool {
        self.ready() && self.status["paused"] == true
    }

    pub fn command(&mut self, cmd: &str, key: &str, value: &str) {
        let result = (|| -> anyhow::Result<()> {
            anyhow::ensure!(self.ready(), "{}", t("stale"));
            let msg = transport::message(&self.request, &self.status, cmd, key, value)?;
            let nonce = field(&msg, "nonce").to_owned();
            let w = self.worker.as_ref().with_context(|| t("stale"))?;
            w.outgoing
                .try_send(msg)
                .map_err(|_| anyhow::anyhow!(t("busy")))?;
            self.pending = Some((nonce, Instant::now()));
            Ok(())
        })();
        self.notice = match result {
            Ok(()) => t("sending"),
            Err(e) => e.to_string(),
        };
    }

    pub fn apply(&mut self, update: Update, follow: &mut Follow) {
        if !update.command_error.is_empty() {
            self.notice = update.command_error;
            self.pending = None;
        }
        if !update.error.is_empty() {
            self.error = update.error;
        }
        if let Some(status) = update.status {
            if status["request_id"] != self.request {
                return;
            }
            self.connected = true;
            self.last_update = Some(Instant::now());
            if self
                .pending
                .as_ref()
                .is_some_and(|(id, _)| status["nonce"] == *id)
            {
                self.pending = None;
                self.notice = if status["reply"] == "ok" {
                    t("ack")
                } else {
                    field(&status, "reply").to_owned()
                };
            }
            let visit = number(&status, "visit");
            if self.last_pause != visit && status["paused"] == true {
                self.last_pause = visit;
                follow.at = source(&status);
            }
            self.status = status;
        }
        for mut row in update.rows {
            if row["request_id"] != self.request {
                continue;
            }
            if row["kind"] == "pick" {
                follow.picked = true;
                follow.at = source(&row["hits"][0]);
            }
            self.origins.resolve(&mut row);
            self.journal.add(row);
        }
        if update.finished {
            self.disconnect();
        }
    }

    fn disconnect(&mut self) {
        self.finished = true;
        self.worker = None;
        if self.pending.take().is_some() {
            self.notice = t("no_ack");
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context, observer: Option<&str>) -> Follow {
        let mut follow = Follow::default();
        if self.request.is_empty() || self.finished {
            return follow;
        }
        if observer.is_some_and(|id| id != self.request) {
            self.disconnect();
            self.error = t("stale");
            return follow;
        }
        if self.worker.is_none() {
            match Worker::spawn(self.game.clone(), self.request.clone(), ctx.clone()) {
                Ok(worker) => self.worker = Some(worker),
                Err(error) => {
                    self.error = error.to_string();
                    self.disconnect();
                    return follow;
                }
            }
        }
        for _ in 0..4 {
            let Some(worker) = &self.worker else { break };
            match worker.incoming.try_recv() {
                Ok(update) => self.apply(update, &mut follow),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.disconnect();
                    self.error = t("stale");
                    break;
                }
            }
        }
        if self
            .pending
            .as_ref()
            .is_some_and(|(_, start)| start.elapsed() > Duration::from_secs(8))
        {
            self.pending = None;
            self.notice = t("no_ack");
        }
        if self.connected && !self.finished {
            ctx.request_repaint_after(Duration::from_secs(2));
        }
        follow
    }
}
