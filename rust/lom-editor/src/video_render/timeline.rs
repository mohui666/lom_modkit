//! Frame-indexed observations from the game. The sidecar contains hashes,
//! local notes and execution IDs only. An index never supplies an executable,
//! arbitrary source path or encoder arguments.
use super::*;
use sha2::{Digest, Sha256};
#[cfg(test)]
pub(crate) mod tests;

const MAX_BYTES: u64 = 96 * 1024 * 1024;
const MAX_VISITS: usize = 200_000;

pub(crate) fn sidecar(path: &Path) -> PathBuf {
    path.with_extension("lomvideo.json")
}
fn digest(input: &impl Serialize) -> Result<String> {
    let mut hash = Sha256::new();
    serde_json::to_writer(&mut hash, input)?;
    Ok(format!("{:x}", hash.finalize()))
}
fn file_hash(path: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    std::io::copy(&mut files::open(path)?, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}
fn read_limited(path: &Path) -> Result<Vec<u8>> {
    let info = path.symlink_metadata()?;
    ensure!(
        info.is_file() && info.len() <= MAX_BYTES,
        "索引文件过大或类型无效"
    );
    use std::io::Read;
    let mut bytes = Vec::with_capacity(info.len() as usize);
    files::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MAX_BYTES, "索引文件过大");
    Ok(bytes)
}
fn clean(value: &Value) -> Value {
    let mut copy = value.clone();
    if let Some(obj) = copy.as_object_mut() {
        obj.remove("_editor");
    }
    copy
}
fn identity(project: &Project) -> Result<String> {
    digest(&(&project.manifest["id"], &project.manifest["campaign_id"]))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Stamp {
    hash: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    plain: Option<String>,
}
impl Stamp {
    fn of(node: &Value) -> Result<Self> {
        let mut node = clean(node);
        let hash = digest(&node)?;
        let plain = if node["type"] == "say"
            && node["voice"].as_str().is_none_or(str::is_empty)
            && node["cues"].as_array().is_none_or(Vec::is_empty)
            && node["address"].is_null()
            && node["address_group"].is_null()
            && node["text"].as_str().is_some_and(|text| {
                !text.contains(['{', '}', '<', '>', '【', '】', '[', ']', '\\'])
            }) {
            node["text"] = Value::Null;
            Some(digest(&node)?)
        } else {
            None
        };
        Ok(Self { hash, plain })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Snapshot {
    identity: String,
    context: String,
    nodes: BTreeMap<String, Stamp>,
    revision: String,
    version: String,
}
impl Snapshot {
    fn of(job: &Prepared, game: &Path) -> Result<Self> {
        let project = &job.original;
        let mut assets = BTreeMap::new();
        for (id, asset) in project.assets.iter() {
            let mut hash = Sha256::new();
            asset.copy_to(&mut hash)?;
            assets.insert(id, format!("{:x}", hash.finalize()));
        }
        let mut headers = BTreeMap::new();
        let mut nodes = BTreeMap::new();
        for (id, story) in &project.stories {
            let mut header = clean(story);
            let mut order = Vec::new();
            for node in story["nodes"].as_array().into_iter().flatten() {
                let step = node["id"].as_str().context("视频索引需要步骤 ID")?;
                order.push(step);
                ensure!(
                    nodes
                        .insert(format!("{id}/{step}"), Stamp::of(node)?)
                        .is_none(),
                    "视频索引出现重复步骤 {id}/{step}"
                );
            }
            header["nodes"] = json!(order);
            headers.insert(id, header);
        }
        let config = game.join("BepInEx/config/com.mohui666.mortalmodhost.cfg");
        let speed = if job.settings.auto_speed == "game" && config.is_file() {
            Some(file_hash(&config)?)
        } else {
            None
        };
        let context = digest(&(
            env!("CARGO_PKG_VERSION"),
            lom_core::release::detect_game_version(Some(game)),
            speed,
            clean(&project.manifest),
            &project.scenario,
            headers,
            assets,
        ))?;
        let revision = digest(&(&context, &nodes))?;
        Ok(Self {
            identity: identity(project)?,
            version: project.manifest["version"].as_str().unwrap_or("").into(),
            context,
            nodes,
            revision,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Visit {
    pub story: String,
    pub node: String,
    pub kind: String,
    pub frame: u32,
    #[serde(default)]
    pub occurrence: u32,
    /// Actual zero-based menu slot. Absent in older recordings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_option: Option<u16>,
}
impl Visit {
    pub fn location(&self) -> String {
        format!("{}/{}", self.story, self.node)
    }
    fn same_step(&self, other: &Visit) -> bool {
        self.story == other.story
            && self.node == other.node
            && self.kind == other.kind
            && self.occurrence == other.occurrence
            && self.selected_option == other.selected_option
    }
}
fn number(visits: &mut [Visit], verify: bool) -> Result<()> {
    ensure!(
        !visits.is_empty() && visits.len() <= MAX_VISITS && visits[0].frame == 0,
        "游戏没有返回有效的起点"
    );
    let mut count = BTreeMap::new();
    let mut last = 0;
    for v in visits {
        ensure!(
            v.frame >= last && !v.story.is_empty() && !v.node.is_empty(),
            "视频索引位置无效"
        );
        ensure!(
            v.selected_option
                .is_none_or(|i| v.kind == "choice" && i <= 1000),
            "视频索引选项无效"
        );
        last = v.frame;
        let n = count.entry((&v.story, &v.node)).or_insert(0);
        *n += 1;
        ensure!(!verify || v.occurrence == *n, "步骤执行次数不连续");
        v.occurrence = *n;
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Note {
    pub story: String,
    pub node: String,
    pub occurrence: u32,
    pub offset: u32,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Index {
    format: u32,
    snapshot: Snapshot,
    pub media_sha256: String,
    pub script: String,
    pub node: String,
    pub settings: Settings,
    pub frames: u32,
    pub visits: Vec<Visit>,
    pub notes: Vec<Note>,
    pub previous: Option<String>,
    pub reused_prefix: u32,
    pub reused_suffix: u32,
    pub reason: String,
}
impl Index {
    pub fn version(&self) -> &str {
        &self.snapshot.version
    }
    pub fn revision(&self) -> &str {
        &self.snapshot.revision
    }
    pub fn belongs_to(&self, p: &Project) -> bool {
        identity(p).is_ok_and(|s| s == self.snapshot.identity)
    }
    fn completion_message(&self) -> String {
        let mut message = crate::i18n::key("video.progress.complete");
        if self.settings.choices.is_empty() {
            return message;
        }
        let mut changes = 0usize;
        for step in &self.visits {
            let Some(actual) = step.selected_option else {
                continue;
            };
            let location = step.location();
            let Some(&preset) = self.settings.choices.get(&location) else {
                continue;
            };
            if usize::from(actual) == preset {
                continue;
            }
            changes += 1;
            if changes <= 4 {
                message.push('\n');
                message.push_str(&crate::i18n::message(
                    "video.choice.fallback",
                    &[
                        ("location", location),
                        ("occurrence", step.occurrence.to_string()),
                        ("preset", preset.saturating_add(1).to_string()),
                        ("actual", (u32::from(actual) + 1).to_string()),
                    ],
                ));
            }
        }
        if changes > 4 {
            message.push('\n');
            message.push_str(&crate::i18n::message(
                "video.choice.extra",
                &[("count", (changes - 4).to_string())],
            ));
        }
        message
    }

    fn validate(&mut self) -> Result<()> {
        ensure!(
            self.format == 1
                && matches!(self.settings.fps, 30 | 60)
                && matches!(
                    (self.settings.width, self.settings.height),
                    (1280, 720) | (1920, 1080)
                )
                && (1..=self.settings.fps * 3600).contains(&self.frames)
                && self.reused_prefix <= self.frames
                && self.reused_suffix <= self.frames - self.reused_prefix,
            "视频帧率、时长或索引版本不受支持"
        );
        ensure!(
            self.snapshot.revision == digest(&(&self.snapshot.context, &self.snapshot.nodes))?,
            "工程索引摘要不匹配"
        );
        number(&mut self.visits, true)?;
        ensure!(
            self.visits[0].story == self.script
                && self.visits[0].node == self.node
                && self
                    .visits
                    .iter()
                    .all(|v| v.frame < self.frames
                        && self.snapshot.nodes.contains_key(&v.location())),
            "时间索引与章节不匹配"
        );
        ensure!(
            self.notes.len() <= 10000
                && self
                    .notes
                    .iter()
                    .all(|n| n.text.len() <= 8192 && n.occurrence > 0 && n.offset <= 216000),
            "视频备注无效"
        );
        if let Some(name) = &self.previous {
            ensure!(
                !name.contains(['/', '\\', ':', '\0'])
                    && Path::new(name)
                        .file_name()
                        .is_some_and(|n| n == name.as_str())
                    && Path::new(name)
                        .extension()
                        .is_some_and(|s| s.eq_ignore_ascii_case("mp4")),
                "旧片文件名无效"
            );
        }
        Ok(())
    }
    pub fn index_at(&self, frame: u32) -> usize {
        self.visits
            .partition_point(|v| v.frame <= frame)
            .saturating_sub(1)
    }
    pub fn visit_index(&self, story: &str, node: &str, occurrence: u32) -> Option<usize> {
        self.visits
            .iter()
            .position(|v| v.story == story && v.node == node && v.occurrence == occurrence)
    }
    fn clamp_offset(&self, i: usize, offset: u32) -> u32 {
        let from = self.visits[i].frame;
        let until = self.visits.get(i + 1).map_or(self.frames, |v| v.frame);
        from.saturating_add(offset)
            .min(until.saturating_sub(1).max(from))
    }
    pub fn note_frame(&self, n: &Note) -> Option<u32> {
        self.visit_index(&n.story, &n.node, n.occurrence)
            .map(|i| self.clamp_offset(i, n.offset))
    }
    pub fn matching_frame(&self, other: &Self, frame: u32, selected: Option<usize>) -> Option<u32> {
        let v = self
            .visits
            .get(selected.unwrap_or_else(|| self.index_at(frame)))?;
        let i = other.visit_index(&v.story, &v.node, v.occurrence)?;
        let offset = frame.saturating_sub(v.frame) as u64 * other.settings.fps as u64
            / self.settings.fps.max(1) as u64;
        Some(other.clamp_offset(i, offset.min(u32::MAX as u64) as u32))
    }
    pub fn note(&self, frame: u32, text: &str) -> Result<Note> {
        ensure!(
            frame < self.frames && !text.trim().is_empty() && text.len() <= 8192,
            "备注不能为空、过长或超出视频范围"
        );
        let v = &self.visits[self.index_at(frame)];
        Ok(Note {
            story: v.story.clone(),
            node: v.node.clone(),
            occurrence: v.occurrence,
            offset: frame - v.frame,
            text: text.trim().to_owned(),
        })
    }
}

#[derive(Clone)]
pub(crate) struct Document {
    pub path: PathBuf,
    pub index: Index,
    disk_hash: String,
}
impl Document {
    pub fn open(path: &Path) -> Result<Self> {
        ensure!(
            path.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("mp4"))
                && path.symlink_metadata()?.is_file(),
            "请选择本机导出的 MP4 文件"
        );
        let bytes = read_limited(&sidecar(path))
            .context("找不到匹配的 .lomvideo.json 索引，请保留它和原视频")?;
        let mut index: Index = serde_json::from_slice(&bytes)?;
        index.validate()?;
        ensure!(
            index.media_sha256 == file_hash(path)?,
            "视频已被替换或剪辑，索引不匹配，请打开原片"
        );
        Ok(Self {
            path: path.to_owned(),
            index,
            disk_hash: format!("{:x}", Sha256::digest(&bytes)),
        })
    }
    pub fn change_note(&mut self, selected: Option<usize>, note: Option<Note>) -> Result<()> {
        let path = sidecar(&self.path);
        ensure!(
            file_hash(&path)? == self.disk_hash,
            "索引已被其他窗口更改，请重新打开后再保存"
        );
        let mut notes = self.index.notes.clone();
        if let Some(i) = selected {
            ensure!(i < notes.len(), "备注已改变");
            notes.remove(i);
        }
        if let Some(n) = note {
            ensure!(
                !n.text.trim().is_empty() && n.text.len() <= 8192 && notes.len() < 10000,
                "备注为空或已超过长度限制"
            );
            notes.insert(selected.unwrap_or(notes.len()), n);
        }
        let old = std::mem::replace(&mut self.index.notes, notes);
        let saved = (|| -> Result<String> {
            let bytes = serde_json::to_vec(&self.index)?;
            ensure!(bytes.len() as u64 <= MAX_BYTES, "索引文件过大");
            lom_core::project::atomic_write(&path, &bytes)?;
            Ok(format!("{:x}", Sha256::digest(&bytes)))
        })();
        match saved {
            Ok(hash) => {
                self.disk_hash = hash;
                Ok(())
            }
            Err(e) => {
                self.index.notes = old;
                Err(e)
            }
        }
    }
}

#[derive(Deserialize)]
struct Observed {
    visits: Vec<Visit>,
    prefix: u32,
    frames: u32,
    cut: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Full(&'static str),
    Copy,
    Retake { start: usize, until: Option<usize> },
}

fn decide(job: &Prepared, new: &Snapshot, old: &Index) -> Mode {
    if job.script != old.script
        || job.node != old.node
        || job.settings != old.settings
        || new.context != old.snapshot.context
        || !job.settings.background
    {
        return Mode::Full("context");
    }
    if new.revision == old.snapshot.revision {
        return Mode::Copy;
    }
    let mut start = None;
    let mut last = 0;
    let mut text_only = true;
    let mut dynamic = false;
    for (i, v) in old.visits.iter().enumerate() {
        let key = v.location();
        let (Some(a), Some(b)) = (old.snapshot.nodes.get(&key), new.nodes.get(&key)) else {
            return Mode::Full("structure");
        };
        if !matches!(
            v.kind.as_str(),
            "say"
                | "wait"
                | "end"
                | "view"
                | "scene"
                | "face"
                | "transition"
                | "mask"
                | "background"
                | "offset"
                | "dim"
                | "set_view"
                | "show"
                | "hide"
                | "move"
                | "turn"
                | "portrait"
                | "focus"
                | "music"
                | "sound"
                | "fade"
                | "parallel"
                | "shock"
                | "black"
                | "camera"
                | "shake"
                | "tint"
                | "expression"
                | "bg"
                | "hide_all"
        ) {
            dynamic = true;
        }
        if a.hash != b.hash {
            start.get_or_insert(i);
            last = i;
            text_only &= a.plain.is_some() && a.plain == b.plain;
        }
    }
    let Some(start) = start else {
        return Mode::Full("structure");
    };
    if dynamic {
        return Mode::Full("route");
    }
    // Continue through any waits that still display the previous line.
    // Only rejoin at an independent dialogue if its actual entry time matches.
    let until = if text_only {
        old.visits
            .iter()
            .enumerate()
            .skip(last + 1)
            .find(|(_, v)| v.kind == "say" && v.frame > old.visits[start].frame)
            .filter(|(i, v)| {
                old.visits.get(i + 1).map_or(old.frames, |v| v.frame)
                    > v.frame + old.settings.fps / 5
            })
            .map(|(i, _)| i)
    } else {
        None
    };
    if start == 0 && until.is_none() {
        Mode::Full("stage")
    } else {
        Mode::Retake { start, until }
    }
}

pub(super) struct Plan {
    snapshot: Snapshot,
    pub previous: Option<Document>,
    mode: Mode,
}
impl Plan {
    pub fn new(job: &Prepared, game: &Path, output: &Path) -> Result<Self> {
        let snapshot = Snapshot::of(job, game)?;
        let previous = job.reuse_from.as_deref().map(Document::open).transpose()?;
        let mode = if let Some(old) = &previous {
            ensure!(
                old.index.snapshot.identity == snapshot.identity,
                "旧片属于其他作品，无法复用"
            );
            ensure!(
                old.path
                    .parent()
                    .context("找不到旧片目录")?
                    .canonicalize()?
                    == output.parent().context("找不到输出目录")?.canonicalize()?,
                "为保留对比，请把新片另存到旧片所在的目录"
            );
            ensure!(
                !output.exists() && !sidecar(output).exists(),
                "为保留旧片，重录必须另存为新文件"
            );
            decide(job, &snapshot, &old.index)
        } else {
            Mode::Full("first")
        };
        Ok(Self {
            snapshot,
            previous,
            mode,
        })
    }
    pub fn request(&self) -> Option<Value> {
        let Mode::Retake { start, until } = self.mode else {
            return None;
        };
        let mut cut = json!({"start":start});
        if let Some(i) = until {
            let visits = &self.previous.as_ref()?.index.visits;
            let v = &visits[i];
            cut["return_visit"] = json!(i);
            cut["return_frames"] = json!(v.frame - visits[start].frame);
            cut["return_location"] = json!(v.location());
        }
        Some(cut)
    }
    pub fn expand(&mut self) {
        self.mode = Mode::Full("replay")
    }
    pub fn copy(&self) -> Option<&Document> {
        if self.mode == Mode::Copy {
            self.previous.as_ref()
        } else {
            None
        }
    }
    pub fn complete(&self, job: &Prepared, path: &Path, frames: u32) -> Result<Index> {
        let mut seen: Observed = serde_json::from_slice(
            &read_limited(path).context("未收到执行帧索引，请确认游戏已加载配套 Host")?,
        )?;
        ensure!(
            seen.frames == frames && frames > 0,
            "视频时长与执行索引不一致"
        );
        number(&mut seen.visits, false)?;
        let mut end = seen.prefix.checked_add(frames).context("视频帧数错误")?;
        ensure!(
            seen.visits.last().is_some_and(|v| v.frame < end),
            "步骤超出录制范围"
        );
        let mut suffix = 0;
        let reason = match self.mode {
            Mode::Retake { start, until } => {
                let old = &self.previous.as_ref().context("找不到旧片")?.index;
                // Unity rounds waits to the next frame. The same static lead-in
                // can vary by one tick at different process start times. Its
                // retained pictures own the old timestamps, while the new
                // pictures start at zero on the worker's local capture clock.
                let prefix = old.visits[start].frame;
                let tolerance = (job.settings.fps / 30) * 2;
                ensure!(
                    seen.visits
                        .get(start)
                        .is_some_and(|v| v.frame == seen.prefix)
                        && seen
                            .visits
                            .iter()
                            .zip(&old.visits)
                            .take(start + 1)
                            .all(|(v, was)| v.same_step(was)
                                && v.frame.abs_diff(was.frame) <= tolerance),
                    "进入重录点前的路线或时长已变"
                );
                seen.visits[..start].clone_from_slice(&old.visits[..start]);
                for v in &mut seen.visits[start..] {
                    v.frame = prefix
                        .checked_add(v.frame - seen.prefix)
                        .context("步骤超出时长范围")?;
                }
                seen.prefix = prefix;
                end = prefix.checked_add(frames).context("视频帧数错误")?;
                if seen.cut {
                    let i = until.context("未指定接回点")?;
                    ensure!(
                        i + 1 == seen.visits.len()
                            && old.visits[i].frame == seen.visits[i].frame
                            && end > old.visits[i].frame
                            && end < old.visits.get(i + 1).map_or(old.frames, |v| v.frame)
                            && seen
                                .visits
                                .iter()
                                .zip(&old.visits)
                                .all(|(a, b)| a.same_step(b)),
                        "不能沿用原来的后续步骤"
                    );
                    suffix = old.frames - end;
                    seen.visits.extend_from_slice(&old.visits[i + 1..]);
                    "lines"
                } else if until.is_some() {
                    "duration"
                } else {
                    "stage"
                }
            }
            Mode::Full(reason) => {
                ensure!(seen.prefix == 0 && !seen.cut, "录制范围不完整");
                reason
            }
            Mode::Copy => anyhow::bail!("复用视频不应启动录制"),
        };
        let mut index = Index {
            format: 1,
            snapshot: self.snapshot.clone(),
            media_sha256: String::new(),
            script: job.script.clone(),
            node: job.node.clone(),
            settings: job.settings.clone(),
            frames: end.checked_add(suffix).context("视频帧数错误")?,
            visits: seen.visits,
            notes: self
                .previous
                .as_ref()
                .map(|old| old.index.notes.clone())
                .unwrap_or_default(),
            previous: None,
            reused_prefix: seen.prefix,
            reused_suffix: suffix,
            reason: reason.into(),
        };
        index.validate()?;
        Ok(index)
    }
    pub fn publish(
        &self,
        mut index: Index,
        source: &Path,
        output: &Path,
        overwrite: bool,
    ) -> Result<Value> {
        if let Some(old) = &self.previous {
            ensure!(
                file_hash(&old.path)? == old.index.media_sha256
                    && file_hash(&sidecar(&old.path))? == old.disk_hash,
                "录制期间旧片或备注已更改，请重新打开"
            );
            index.previous = Some(
                old.path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .context("旧片文件名无效")?
                    .into(),
            );
            if self.mode == Mode::Copy {
                index.reused_prefix = index.frames;
                index.reused_suffix = 0;
                index.reason = "unchanged".into();
            }
        }
        index.media_sha256 = file_hash(source)?;
        index.validate()?;
        let json = serde_json::to_vec(&index)?;
        ensure!(
            json.len() as u64 <= MAX_BYTES,
            "视频索引超出大小限制，请分段录制"
        );
        let side = sidecar(output);
        ensure!(
            !side.try_exists()? || overwrite && side.symlink_metadata()?.is_file(),
            "索引已存在，请另选输出路径"
        );
        let mut tmp = tempfile::NamedTempFile::new_in(output.parent().context("找不到输出目录")?)?;
        std::io::Write::write_all(&mut tmp, &json)?;
        tmp.as_file_mut().sync_all()?;
        #[cfg(windows)]
        if overwrite {
            files::check_replacement(output)?;
        }
        publish(source, output, overwrite)?;
        files::persist(tmp, &side, overwrite)
            .with_context(|| format!("视频已写出，但无法保存索引：{}", side.display()))?;
        Ok(json!({"ok":true,"output":output,"timeline":side,
            "previous":index.previous,"frames":index.frames,"seconds":index.frames as f64/index.settings.fps as f64,
            "visits":index.visits.len(),"recorded_frames":index.frames-index.reused_prefix-index.reused_suffix,
            "reused_prefix_frames":index.reused_prefix,"reused_suffix_frames":index.reused_suffix,
            "reason":index.reason,"revision":index.snapshot.revision,"script":index.script,"node":index.node,
            "renderer":"native-game","fps":index.settings.fps,"width":index.settings.width,"height":index.settings.height,
            "background":index.settings.background,"visual_review_performed":false,
            "message":index.completion_message()}))
    }
}

#[cfg(windows)]
fn local_timestamp() -> String {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(time: *mut [u16; 8]);
    }
    let mut parts = [0u16; 8];
    // SYSTEMTIME consists of eight consecutive WORDs. GetLocalTime writes
    // the complete array synchronously, without retaining the pointer.
    unsafe {
        GetLocalTime(&mut parts);
    }
    let [year, month, _, day, hour, minute, second, _] = parts;
    format!("{year:04}-{month:02}-{day:02}_{hour:02}-{minute:02}-{second:02}")
}
#[cfg(not(windows))]
fn local_timestamp() -> String {
    String::new()
}

pub(crate) fn next_output(original: &Path) -> Result<PathBuf> {
    let date = local_timestamp();
    ensure!(!date.is_empty(), "视频录制需要 Windows");
    let stem = original
        .file_stem()
        .and_then(|s| s.to_str())
        .context("视频文件名无效")?;
    let suffix = regex::Regex::new(r"_\d{4}-\d{2}-\d{2}_\d{2}-\d{2}-\d{2}$")?;
    let output = original.with_file_name(format!("{}_{date}.mp4", suffix.replace(stem, "")));
    ensure!(
        !output.exists() && !sidecar(&output).exists(),
        "同秒已有同名视频，请稍后重试"
    );
    Ok(output)
}

pub(crate) fn locate(video: &Path, req: &Value, add: bool) -> Result<Value> {
    let mut doc = Document::open(video)?;
    let index = &doc.index;
    ensure!(
        ["node", "frame", "seconds"]
            .iter()
            .filter(|k| req.get(**k).is_some())
            .count()
            == 1,
        "请选择步骤、帧号或秒数之一"
    );
    let (i, frame) = if let Some(node) = req.get("node") {
        let occurrence = req
            .get("occurrence")
            .map(|v| {
                v.as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .context("执行次数须为正整数")
            })
            .transpose()?
            .unwrap_or(1);
        let i = index
            .visit_index(
                req["script"].as_str().context("需要章节 ID")?,
                node.as_str().context("需要步骤 ID")?,
                occurrence,
            )
            .context("本次视频中没有执行这一步")?;
        (i, index.visits[i].frame)
    } else {
        let frame = if let Some(t) = req.get("seconds") {
            (t.as_f64()
                .filter(|v| *v >= 0. && *v < 3600.)
                .context("视频时间无效")?
                * index.settings.fps as f64)
                .floor() as u32
        } else {
            req["frame"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .context("需要帧号")?
        };
        ensure!(frame < index.frames, "超出视频时长");
        (index.index_at(frame), frame)
    };
    let v = &index.visits[i];
    let mut out = json!({"ok":true,"visit":v,"frame":frame,"seconds":frame as f64/index.settings.fps as f64,"revision":index.revision(),"version":index.version()});
    if add {
        let mut note = index.note(frame, req["text"].as_str().context("需要备注")?)?;
        note.story.clone_from(&v.story);
        note.node.clone_from(&v.node);
        note.occurrence = v.occurrence;
        doc.change_note(None, Some(note))?;
    }
    out["notes"] = json!(doc
        .index
        .notes
        .iter()
        .filter(|n| doc.index.note_frame(n) == Some(frame))
        .collect::<Vec<_>>());
    Ok(out)
}
