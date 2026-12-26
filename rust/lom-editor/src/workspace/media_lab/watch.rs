//! Opt-in, read-only folder scanning. Only unambiguous source/target pairs
//! are opened. The UI never writes back to a watched path.
use super::*;
use assets::{Index, Media};
use std::fs;

#[derive(PartialEq, Eq, Clone)]
struct Stamp {
    source: PathBuf,
    revision: u64,
    size: u64,
    modified: SystemTime,
    created: Option<SystemTime>,
}
#[derive(Clone)]
struct Seen {
    stamp: Stamp,
    changed: bool,
}
#[derive(Default, Clone)]
struct ResultSet {
    seen: BTreeMap<String, Seen>,
    issues: Vec<String>,
    matched: usize,
    changes: usize,
    catalog: Option<Arc<WatchCatalog>>,
    #[cfg(test)]
    compared: usize,
}
impl ResultSet {
    fn count(&self) -> usize {
        self.changes
    }
    fn added(&self, old: &Self) -> bool {
        self.seen.iter().any(|(k, v)| {
            v.changed
                && old
                    .seen
                    .get(k)
                    .is_none_or(|prev| prev.stamp != v.stamp || !prev.changed)
        })
    }
}

/// Avoid following a folder link or Windows reparse point, including entries
/// replaced between a directory scan and the later read.
pub(super) fn confined(root: &Path, path: &Path) -> Result<()> {
    let real = path.canonicalize()?;
    ensure!(
        real.starts_with(root) && real == path,
        "{} · {}",
        key_ref("media_lab.outside_watch"),
        path.display()
    );
    Ok(())
}

/// Keep one index per asset generation. A common basename (normal.png)
/// used by hundreds of characters should require one owner lookup per row.
struct WatchCatalog {
    index: Index,
    counts: BTreeMap<String, usize>,
    files: BTreeSet<String>,
}
impl WatchCatalog {
    fn build(base: &Assets, flag: &AtomicBool) -> Result<Self> {
        let mut index = Index::default();
        index.sync(base);
        let mut counts = BTreeMap::new();
        let mut seen = BTreeSet::new();
        let mut files = BTreeSet::new();
        for row in &index.files {
            running(flag)?;
            let file = row.file.to_lowercase();
            *counts.entry(format!("file/{file}")).or_default() += 1;
            files.insert(file);
            if seen.insert(&row.key) {
                *counts
                    .entry(format!("id/{}", row.id.to_lowercase()))
                    .or_default() += 1;
                *counts
                    .entry(format!("name/{}", row.name.to_lowercase()))
                    .or_default() += 1;
            }
        }
        Ok(Self {
            index,
            counts,
            files,
        })
    }
}

struct Disk {
    path: PathBuf,
    size: u64,
    modified: SystemTime,
    created: Option<SystemTime>,
}
#[derive(Default)]
struct Named {
    files: Vec<Disk>,
    owners: BTreeMap<String, Option<usize>>,
}
impl Named {
    fn insert(&mut self, path: PathBuf, m: &fs::Metadata) -> Result<()> {
        let owner = path
            .parent()
            .and_then(Path::file_name)
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        self.owners
            .entry(owner)
            .and_modify(|hit| *hit = None)
            .or_insert(Some(self.files.len()));
        self.files.push(Disk {
            path,
            size: m.len(),
            modified: m.modified()?,
            created: m.created().ok(),
        });
        Ok(())
    }
    fn find(&self, media: &Media, counts: &BTreeMap<String, usize>) -> Option<&Disk> {
        for (tag, key) in [(&media.id, "id"), (&media.name, "name")] {
            let lower = tag.to_lowercase();
            if let Some(Some(at)) = self.owners.get(&lower) {
                if counts.get(&format!("{key}/{lower}")) == Some(&1) {
                    return self.files.get(*at);
                }
            }
        }
        (self.files.len() == 1
            && counts.get(&format!("file/{}", media.file.to_lowercase())) == Some(&1))
        .then(|| &self.files[0])
    }
}

fn walk(
    root: &Path,
    folder: &Path,
    depth: u8,
    budget: &mut usize,
    watched: &BTreeSet<String>,
    names: &mut BTreeMap<String, Named>,
    flag: &AtomicBool,
) -> Result<()> {
    running(flag)?;
    ensure!(depth <= 8, "{}", key_ref("media_lab.watch_depth"));
    confined(root, folder)?;
    for entry in fs::read_dir(folder)? {
        running(flag)?;
        *budget = budget
            .checked_sub(1)
            .context(key_ref("media_lab.watch_limit"))?;
        let entry = entry?;
        // DirEntry metadata doesn't follow links. On Windows this reuses the
        // directory listing, avoiding another stat call for every source.
        let m = entry.metadata()?;
        if assets::link(&m) {
            continue;
        }
        if m.is_dir() {
            walk(root, &entry.path(), depth + 1, budget, watched, names, flag)?;
        } else if m.is_file() {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if watched.contains(&name) {
                names.entry(name).or_default().insert(entry.path(), &m)?;
            }
        }
    }
    Ok(())
}

fn scan(root: &Path, base: &Assets, old: &ResultSet, flag: &AtomicBool) -> Result<ResultSet> {
    running(flag)?;
    let catalog = match old.catalog.as_ref().filter(|c| c.index.current(base)) {
        Some(c) => c.clone(),
        None => Arc::new(WatchCatalog::build(base, flag)?),
    };
    let mut result = ResultSet {
        catalog: Some(catalog.clone()),
        ..Default::default()
    };
    if catalog.files.is_empty() {
        return Ok(result);
    }
    let mut by_name = BTreeMap::new();
    walk(
        root,
        root,
        0,
        &mut 20_000,
        &catalog.files,
        &mut by_name,
        flag,
    )?;
    let mut matches = Vec::new();
    let mut claims = BTreeMap::new();
    for row in &catalog.index.files {
        running(flag)?;
        let Some(sources) = by_name.get(&row.file.to_lowercase()) else {
            continue;
        };
        if let Some(disk) = sources.find(row, &catalog.counts) {
            *claims.entry(&disk.path).or_insert(0usize) += 1;
            matches.push((row, disk));
        } else if result.issues.len() < 20_000 {
            result.issues.push(format!(
                "{} · {}",
                key_ref("media_lab.ambiguous_file"),
                row.label()
            ));
        }
    }
    for (row, disk) in matches {
        running(flag)?;
        let path = &disk.path;
        if claims.get(path) != Some(&1) {
            if result.issues.len() < 20_000 {
                result.issues.push(format!(
                    "{} · {}",
                    key_ref("media_lab.multiple_targets"),
                    row.label()
                ));
            }
            continue;
        }
        let found = (|| -> Result<Seen> {
            let current = base
                .get(&row.path)
                .context(key_ref("media_lab.file_missing"))?;
            ensure!(
                (1..=assets::MAX_BYTES).contains(&disk.size),
                "{}",
                key_ref("media_lab.size_limit")
            );
            let stamp = Stamp {
                source: path.to_owned(),
                revision: current.revision(),
                size: disk.size,
                modified: disk.modified,
                created: disk.created,
            };
            if let Some(previous) = old.seen.get(&row.path).filter(|v| v.stamp == stamp) {
                return Ok(previous.clone());
            }
            confined(root, path)?;
            #[cfg(test)]
            {
                result.compared += 1;
            }
            let changed =
                stamp.size != current.len() || !assets::same_external(current, path, flag)?;
            Ok(Seen { stamp, changed })
        })();
        match found {
            Ok(state) => {
                result.matched += 1;
                result.changes += usize::from(state.changed);
                result.seen.insert(row.path.clone(), state);
            }
            Err(e) => result.issues.push(format!("{} · {e}", path.display())),
        }
    }
    Ok(result)
}

#[derive(Default)]
pub(super) struct Watch {
    root: Option<PathBuf>,
    data: Arc<ResultSet>,
    job: Option<Job<(Assets, ResultSet)>>,
    due: Option<Instant>,
    paused: bool,
    filter: bool,
}
impl Watch {
    fn start(&mut self, path: &Path) -> Result<()> {
        let m = fs::symlink_metadata(path)?;
        ensure!(
            m.is_dir() && !assets::link(&m),
            "{}",
            key_ref("media_lab.regular_folder")
        );
        let root = path.canonicalize()?;
        *self = Self {
            root: Some(root),
            ..Default::default()
        };
        Ok(())
    }
    pub fn count(&self) -> usize {
        self.data.count()
    }
    pub fn tick(&mut self, ctx: &egui::Context, base: &Assets) -> Option<Result<usize, String>> {
        let root = self.root.as_ref()?;
        if self.paused {
            return None;
        }
        if self.job.is_some() {
            match Job::poll(&mut self.job) {
                Ok(Some((snapshot, data))) => {
                    if !snapshot.same_index(base) {
                        self.due = None;
                        ctx.request_repaint();
                        return None;
                    }
                    self.due = Some(Instant::now() + Duration::from_secs(3));
                    ctx.request_repaint_after(Duration::from_secs(3));
                    let added = data.added(&self.data);
                    self.data = Arc::new(data);
                    return added.then(|| Ok(self.count()));
                }
                Ok(None) => return None,
                Err(e) => {
                    self.paused = true;
                    return Some(Err(format!("{e:#}")));
                }
            }
        }
        if let Some(delay) = self
            .due
            .and_then(|at| at.checked_duration_since(Instant::now()))
        {
            ctx.request_repaint_after(delay);
            return None;
        }
        let root = root.clone();
        let old = self.data.clone();
        let snapshot = base.clone();
        match Job::spawn(ctx, move |flag| {
            let next = scan(&root, &snapshot, &old, flag)?;
            Ok((snapshot, next))
        }) {
            Ok(job) => {
                self.job = Some(job);
                None
            }
            Err(e) => {
                self.paused = true;
                Some(Err(e.to_string()))
            }
        }
    }

    pub fn applied(&mut self, key: &str) {
        self.job = None;
        let data = Arc::make_mut(&mut self.data);
        if data.seen.remove(key).is_some_and(|v| v.changed) {
            data.changes = data.changes.saturating_sub(1);
        }
        self.due = None;
    }
    pub fn active(&self) -> bool {
        self.root.is_some()
    }
    pub fn choose(&mut self, ui: &mut egui::Ui, app: &App) -> Result<()> {
        let text = if self.active() {
            key_ref("media_lab.change_watch")
        } else {
            key_ref("media_lab.watch")
        };
        if ui
            .button(text)
            .on_hover_text(format!(
                "{}\n{}",
                key_ref("media_lab.watch_help"),
                key_ref("media_lab.match_help")
            ))
            .clicked()
        {
            if let Some(folder) = app.project_dialog().pick_folder() {
                self.start(&folder)?;
                ui.ctx().request_repaint();
            }
        }
        Ok(())
    }
    pub fn ui(
        &mut self,
        app: &App,
        ui: &mut egui::Ui,
        index: &Index,
    ) -> Result<Option<(Media, PathBuf, PathBuf)>> {
        let mut action = None;
        ui.horizontal_wrapped(|ui| -> Result<()> {
            self.choose(ui, app)?;
            if let Some(root) = &self.root {
                ui.weak(short(&root.display().to_string(), 38))
                    .on_hover_text(root.display().to_string());
                if ui.small_button(key_ref("media_lab.rescan")).clicked() {
                    self.job = None;
                    self.due = None;
                    self.paused = false;
                    self.data = Arc::default();
                    ui.ctx().request_repaint();
                }
                if ui.small_button(key_ref("media_lab.stop_watch")).clicked() {
                    *self = Self::default();
                    return Ok(());
                }
                if self.job.is_some() {
                    ui.spinner();
                }
                ui.label(format!(
                    "{} {} · {} {}",
                    self.data.matched,
                    key_ref("media_lab.matched"),
                    self.count(),
                    key_ref("media_lab.changed_count")
                ));
            }
            Ok(())
        })
        .inner?;
        let Some(root) = &self.root else {
            return Ok(None);
        };
        if !self.data.issues.is_empty() {
            ui.collapsing(
                format!(
                    "{} · {}",
                    key_ref("media_lab.unmatched"),
                    self.data.issues.len()
                ),
                |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("watch-issues")
                        .max_height(105.)
                        .show_rows(ui, 24., self.data.issues.len(), |ui, range| {
                            for i in range {
                                ui.add(egui::Label::new(&self.data.issues[i]).truncate())
                                    .on_hover_text(&self.data.issues[i]);
                            }
                        });
                },
            );
        }
        if self.count() > 0 {
            ui.checkbox(&mut self.filter, key_ref("media_lab.expand_changes"));
            let changed = index
                .files
                .iter()
                .filter_map(|m| {
                    self.data
                        .seen
                        .get(&m.path)
                        .filter(|v| v.changed)
                        .map(|v| (m, v.stamp.source.clone()))
                })
                .take(if self.filter { usize::MAX } else { 3 })
                .collect::<Vec<_>>();
            egui::ScrollArea::vertical()
                .id_salt("watch-list")
                .max_height(134.)
                .auto_shrink([false, true])
                .show_rows(ui, 29., changed.len(), |ui, range| {
                    for i in range {
                        let (row, path) = &changed[i];
                        ui.horizontal(|ui| {
                            if ui.button(key_ref("media_lab.check_updates")).clicked() {
                                action = Some(((*row).clone(), path.clone(), root.clone()));
                            }
                            if ui.small_button(key_ref("media_lab.ignore")).clicked() {
                                self.job = None;
                                let data = Arc::make_mut(&mut self.data);
                                if let Some(v) = data.seen.get_mut(&row.path).filter(|v| v.changed)
                                {
                                    v.changed = false;
                                    data.changes = data.changes.saturating_sub(1);
                                }
                            }
                            ui.add(egui::Label::new(row.label()).truncate())
                                .on_hover_text(path.display().to_string());
                        });
                    }
                });
        }
        Ok(action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn content() -> Assets {
        let mut base = Assets::new();
        for id in ["cast.a", "cast.b"] {
            assets::insert(&mut base,json!({"content_schema":1,"type":"image","id":id,"name":id,"files":{"main":"same.png"}}),BTreeMap::from([("same.png".into(),vec![1,2,3].into())])).unwrap();
        }
        base
    }
    #[test]
    fn watcher_never_fans_out_a_collision_and_detects_a_later_source_revision() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let base = content();
        let flag = AtomicBool::new(false);
        fs::write(root.join("same.png"), b"0123").unwrap();
        let a = scan(&root, &base, &ResultSet::default(), &flag).unwrap();
        assert_eq!(a.count(), 0);
        assert_eq!(a.issues.len(), 2);
        fs::create_dir(root.join("cast.b")).unwrap();
        let source = root.join("cast.b").join("same.png");
        fs::write(&source, [1u8, 2, 3]).unwrap();
        let b = scan(&root, &base, &a, &flag).unwrap();
        assert_eq!(b.count(), 0);
        assert_eq!(b.matched, 1);
        fs::write(&source, [1u8, 2, 3, 4]).unwrap();
        let c = scan(&root, &base, &b, &flag).unwrap();
        assert!(c.added(&b));
        assert_eq!(c.count(), 1);
        let mut d = scan(&root, &base, &c, &flag).unwrap();
        assert!(!d.added(&c));
        d.seen.values_mut().for_each(|v| v.changed = false);
        let e = scan(&root, &base, &d, &flag).unwrap();
        assert_eq!(e.count(), 0);
        fs::write(&source, [1u8, 2, 3, 4, 5]).unwrap();
        assert_eq!(scan(&root, &base, &e, &flag).unwrap().count(), 1);
    }
    #[test]
    fn refuses_outside_sources_and_cancellable_scans() {
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        assert!(confined(&root, &other.path().canonicalize().unwrap()).is_err());
        assert!(scan(
            &root,
            &content(),
            &ResultSet::default(),
            &AtomicBool::new(true)
        )
        .is_err());
    }

    #[cfg(any(windows, unix))]
    #[test]
    fn junctions_are_never_followed_even_when_a_matched_folder_is_substituted() {
        let temp = tempfile::tempdir().unwrap();
        let current = temp.path().join("input");
        let previous = current.join("cast.a");
        let external = temp.path().join("outside");
        fs::create_dir_all(&previous).unwrap();
        fs::create_dir(&external).unwrap();
        let original = previous.join("same.png");
        let target = external.join("same.png");
        fs::write(&original, b"abc").unwrap();
        fs::write(&target, b"foreign").unwrap();
        let root = current.canonicalize().unwrap();
        let flag = AtomicBool::new(false);
        let base = content();
        let first = scan(&root, &base, &ResultSet::default(), &flag).unwrap();
        assert_eq!(first.matched, 1);
        let remembered = &first.seen["assets/user/image/cast.a/same.png"].stamp.source;
        fs::rename(&previous, temp.path().join("original")).unwrap();
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // Both the link and its target are new, private test directories.
            // No interpolation of paths into PowerShell source.
            let result=std::process::Command::new("powershell.exe")
                .creation_flags(0x0800_0000)
                .args(["-NoProfile","-NonInteractive","-Command",
                    "New-Item -ItemType Junction -Path $env:LOM_TEST_LINK -Target $env:LOM_TEST_DEST -ErrorAction Stop | Out-Null"])
                .env("LOM_TEST_LINK",&previous).env("LOM_TEST_DEST",&external)
                .output().unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&external, &previous).unwrap();
        assert!(assets::link(&fs::symlink_metadata(&previous).unwrap()));
        assert!(Watch::default().start(&previous).is_err());
        assert!(confined(&root, remembered).is_err());
        let refreshed = scan(&root, &base, &first, &flag).unwrap();
        assert_eq!(refreshed.matched, 0);
        assert_eq!(refreshed.compared, 0);
        assert_eq!(refreshed.count(), 0);
        #[cfg(windows)]
        fs::remove_dir(&previous).unwrap();
        #[cfg(unix)]
        fs::remove_file(&previous).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"foreign");
    }

    // A realistic worst case for name disambiguation: every actor uses
    // normal.png. The comparison uses actual filesystem reads, not mock times.
    #[test]
    fn real_folder_rescan_detects_one_revision_after_an_unchanged_pass() {
        let count = if std::env::var_os("LOM_MEDIA_BENCH").is_some() {
            420
        } else {
            18
        };
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let mut base = Assets::new();
        let mut used = BTreeSet::new();
        let mut cursor = std::io::Cursor::new(Vec::new());
        let mut seed = 37u32;
        let mut pixels = image::RgbaImage::new(120, 150);
        for byte in pixels.as_mut() {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            *byte = (seed >> 24) as u8;
        }
        pixels
            .write_to(&mut cursor, image::ImageFormat::Png)
            .unwrap();
        let bytes = cursor.into_inner();
        let data = Asset::from(bytes.clone());
        for i in 0..count {
            let id = format!("demo.actor{i}");
            let meta =
                json!({"schema":1,"type":"image","id":id,"name":id,"files":{"main":"normal.png"}});
            assets::insert_reserved(
                &mut base,
                meta,
                BTreeMap::from([("normal.png".into(), data.clone())]),
                &mut used,
            )
            .unwrap();
            fs::create_dir(root.join(&id)).unwrap();
            fs::write(root.join(&id).join("normal.png"), &bytes).unwrap();
        }
        let flag = AtomicBool::new(false);
        let sample = |previous: ResultSet| {
            let start = Instant::now();
            let data = scan(&root, &base, &previous, &flag).unwrap();
            let ms = start.elapsed().as_secs_f64() * 1000.;
            assert_eq!(data.matched, count);
            assert!(data.issues.is_empty());
            (data, ms)
        };
        let (mut state, _) = sample(ResultSet::default());
        let mut cold = Vec::new();
        let mut warm = Vec::new();
        for _ in 0..5 {
            let (fresh, ms) = sample(ResultSet::default());
            assert_eq!(fresh.count(), 0);
            assert_eq!(fresh.compared, count);
            cold.push(ms);
            let (next, ms) = sample(state);
            assert_eq!(next.count(), 0);
            assert_eq!(next.compared, 0);
            warm.push(ms);
            state = next;
        }
        let changed = root.join("demo.actor7").join("normal.png");
        let mut replacement = bytes.clone();
        replacement.push(1);
        fs::write(&changed, &replacement).unwrap();
        let (delta, ms) = sample(state);
        assert_eq!(delta.count(), 1);
        assert_eq!(delta.compared, 1);
        assert!(delta.seen["assets/user/image/demo.actor7/normal.png"].changed);
        assert!(
            base["assets/user/image/demo.actor7/normal.png"]
                .read()
                .unwrap()
                .as_ref()
                == bytes
        );
        cold.sort_by(f64::total_cmp);
        warm.sort_by(f64::total_cmp);
        eprintln!("media_watch files={count} bytes={} cold_median_ms={:.3} warm_median_ms={:.3} one_change_ms={:.3}",bytes.len()*count,cold[2],warm[2],ms);
    }
}
