//! Explicit local actions for trusted C# development extensions. Nothing in a
//! story, package or profile can supply an MSBuild path or schedule a build.
use super::*;
use anyhow::{ensure, Result};
use lom_core::{development::extension_id, development_tools, game_tools};
use sha2::{Digest, Sha256};
use std::sync::mpsc::{self, Receiver, TryRecvError};

fn references(project: &Project) -> BTreeSet<String> {
    let library = &project.manifest["development_library"];
    let ids = library.as_object().into_iter().flat_map(|map| map.values());
    let nodes = project
        .stories
        .values()
        .flat_map(|story| story["nodes"].as_array().into_iter().flatten())
        .filter(|n| n["type"] == "develop" && n["library"] != true);
    ids.chain(nodes)
        .filter_map(|row| row["extension"].as_str())
        .filter(|id| extension_id(id))
        .map(str::to_owned)
        .collect()
}

#[derive(Default)]
struct Dll {
    version: String,
    hash: String,
}

impl Dll {
    fn inspect(path: &Path) -> Result<Self> {
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        let bytes = transport::bounded_read(path, 64 * 1024 * 1024)?;
        let version = game_tools::host_file_version(path).unwrap_or_else(|_| "?".into());
        Ok(Self {
            version,
            hash: format!("{:x}", Sha256::digest(bytes)),
        })
    }
    fn ui(&self, ui: &mut egui::Ui, label: &str) {
        if self.hash.is_empty() {
            ui.weak(format!("{} · {}", t(label), t("missing")));
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("{} · v{}", t(label), self.version));
                ui.monospace(short(&self.hash, 14))
                    .on_hover_text(&self.hash);
                if ui.small_button(t("hash")).clicked() {
                    ui.ctx().copy_text(self.hash.clone());
                }
            });
        }
    }
}

#[derive(Default)]
struct Report {
    project: PathBuf,
    game: PathBuf,
    id: String,
    built: Dll,
    installed: Dll,
    running: bool,
    legacy_pin: bool,
    message: String,
}

const HOST_RANGE: &str = r#"[BepInDependency("com.mohui666.mortalmodhost", ">=1.8.9")]"#;

fn legacy_pin(project: &Path) -> bool {
    if project.as_os_str().is_empty() {
        return false;
    }
    let Ok(data) = transport::bounded_read(&project.join("Project.cs"), 512 * 1024) else {
        return false;
    };
    std::str::from_utf8(&data).is_ok_and(|s| {
        s.trim_start_matches('\u{feff}').lines().any(|line| {
            line.trim() == r#"[BepInDependency("com.mohui666.mortalmodhost", "1.8.9")]"#
        })
    })
}

enum Task {
    Inspect,
    Create(PathBuf),
    Build,
    Install(String, bool),
}

fn run(task: Task, id: String, game: PathBuf, mut project: PathBuf) -> Result<Report> {
    ensure!(extension_id(&id), "{}", t("bad_ext"));
    let base = std::env::current_dir()?;
    let command = |name: &str, args: Value| development_tools::execute(name, &args, &base);
    let message = match task {
        Task::Inspect => t("refreshed"),
        Task::Create(parent) => {
            let value = command("csharp-export", json!({"extension":id,"output":parent}))?;
            project = PathBuf::from(value["project"].as_str().with_context(|| t("missing"))?);
            t("created")
        }
        Task::Build => {
            command(
                "csharp-build",
                json!({"extension":id,"project":project,"game":game}),
            )?;
            t("built")
        }
        Task::Install(hash, replace) => {
            ensure!(!hash.is_empty(), "{}", t("missing"));
            let result = command(
                "csharp-install",
                json!({"extension":id,"project":project,"game":game,
                "sha256":hash,"replace":replace}),
            )?;
            if result["changed"] == true {
                t("installed")
            } else {
                t("same")
            }
        }
    };
    let file = format!("LoM.Development.{id}.dll");
    let built = if project.as_os_str().is_empty() {
        Dll::default()
    } else {
        Dll::inspect(&project.join("bin/Release/net48").join(&file))?
    };
    let installed = if game.as_os_str().is_empty() {
        Dll::default()
    } else {
        Dll::inspect(&game.join("BepInEx/plugins").join(&file))?
    };
    let running = cfg!(windows) && !game.as_os_str().is_empty() && game_tools::is_game_running()?;
    Ok(Report {
        legacy_pin: legacy_pin(&project),
        project,
        game,
        id,
        built,
        installed,
        running,
        message,
    })
}

#[derive(Default)]
pub(super) struct Extensions {
    source: PathBuf,
    id: String,
    found: BTreeSet<String>,
    revision: Option<u64>,
    replace: bool,
    report: Option<Report>,
    worker: Option<Receiver<Result<Report>>>,
    error: String,
}

impl Extensions {
    fn dispatch(&mut self, task: Task, game: &Path, ctx: &egui::Context) {
        if self.worker.is_some() {
            return;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let (id, source, game, ctx) = (
            self.id.clone(),
            self.source.clone(),
            game.to_path_buf(),
            ctx.clone(),
        );
        self.error.clear();
        self.replace = false;
        self.report = None;
        match std::thread::Builder::new()
            .name("lom-extension".into())
            .spawn(move || {
                if tx.send(run(task, id, game, source)).is_ok() {
                    ctx.request_repaint();
                }
            }) {
            Ok(_) => self.worker = Some(rx),
            Err(e) => self.error = e.to_string(),
        }
    }

    fn poll(&mut self) {
        let Some(rx) = &self.worker else { return };
        match rx.try_recv() {
            Ok(Ok(report)) => {
                self.source = report.project.clone();
                self.report = Some(report);
            }
            Ok(Err(error)) => self.error = format!("{error:#}"),
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => self.error = t("stale"),
        }
        self.worker = None;
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        project: &Project,
        revision: u64,
        game: &Path,
        client: &Client,
    ) {
        self.poll();
        if self.revision != Some(revision) {
            self.found = references(project);
            self.revision = Some(revision);
            if self.id.is_empty() {
                self.id = self.found.first().cloned().unwrap_or_default();
            }
        }
        let mut task = None;
        ui.add_enabled_ui(self.worker.is_none(), |ui| {
            chrome::title(ui, t("ext_source"));
            ui.horizontal_wrapped(|ui| {
                ui.label(t("extension"));
                let mut changed = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.id)
                            .desired_width(180.)
                            .hint_text("example.rain"),
                    )
                    .changed();
                if !self.found.is_empty() {
                    egui::ComboBox::from_id_salt("extensions")
                        .selected_text(t("referenced"))
                        .show_ui(ui, |ui| {
                            for id in &self.found {
                                changed |=
                                    ui.selectable_value(&mut self.id, id.clone(), id).changed();
                            }
                        });
                }
                if changed {
                    if self
                        .source
                        .file_name()
                        .and_then(|p| p.to_str())
                        .is_some_and(|name| name.starts_with("LoM.Development."))
                    {
                        self.source.clear();
                    }
                    self.error.clear();
                    self.replace = false;
                    self.report = None;
                }
                if ui
                    .add_enabled(extension_id(&self.id), egui::Button::new(t("create")))
                    .clicked()
                {
                    if let Some(parent) =
                        crate::file_dialog::at(crate::file_dialog::project_directory(project))
                            .pick_folder()
                    {
                        task = Some(Task::Create(parent));
                    }
                }
                if ui.button(t("choose_ext")).clicked() {
                    if let Some(file) = crate::file_dialog::at(self.source.parent())
                        .add_filter("Development.csproj", &["csproj"])
                        .pick_file()
                    {
                        if file.file_name().is_some_and(|n| n == "Development.csproj") {
                            self.source = file.parent().unwrap_or(Path::new("")).to_path_buf();
                            self.replace = false;
                            self.report = None;
                            if let Some(id) = self
                                .source
                                .file_name()
                                .and_then(|p| p.to_str())
                                .and_then(|s| s.strip_prefix("LoM.Development."))
                                .filter(|s| extension_id(s))
                            {
                                self.id = id.to_owned();
                            }
                            if extension_id(&self.id) {
                                task = Some(Task::Inspect);
                            }
                        } else {
                            self.error = t("select_file");
                        }
                    }
                }
                if extension_id(&self.id)
                    && (!self.source.as_os_str().is_empty() || !game.as_os_str().is_empty())
                    && ui.button(t("refresh")).clicked()
                {
                    task = Some(Task::Inspect);
                }
            });
            if self.source.as_os_str().is_empty() {
                chrome::note(ui, t("ext_intro"));
            } else {
                let path = self.source.display().to_string();
                ui.add(egui::Label::new(RichText::new(&path).monospace()).truncate())
                    .on_hover_text(path);
                chrome::note(ui, t("trusted"));
            }
            let report = self
                .report
                .as_ref()
                .filter(|r| r.id == self.id && r.game == game && r.project == self.source);
            if report.is_some_and(|r| r.legacy_pin) {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(ui.visuals().warn_fg_color, t("old_host_pin"));
                    if ui
                        .button(t("copy_range"))
                        .on_hover_text(HOST_RANGE)
                        .clicked()
                    {
                        ui.ctx().copy_text(HOST_RANGE.to_owned());
                    }
                });
            }
            if !self.source.as_os_str().is_empty() {
                ui.horizontal_wrapped(|ui| {
                    let ready = extension_id(&self.id);
                    let configured = ready
                        && !self.source.as_os_str().is_empty()
                        && !game.as_os_str().is_empty();
                    if ui
                        .add_enabled(configured, egui::Button::new(t("build")))
                        .clicked()
                    {
                        task = Some(Task::Build);
                    }
                    let hash = report.map(|r| r.built.hash.as_str()).unwrap_or_default();
                    if hash.is_empty() || report.is_some_and(|r| r.installed.hash == hash) {
                        return;
                    }
                    let changed = report.is_some_and(|r| {
                        !r.installed.hash.is_empty() && r.installed.hash != r.built.hash
                    });
                    if changed {
                        ui.checkbox(&mut self.replace, t("replace"));
                    }
                    if ui
                        .add_enabled(
                            configured
                                && (!changed || self.replace)
                                && report.is_some_and(|r| !r.running),
                            egui::Button::new(t("install")),
                        )
                        .clicked()
                    {
                        task = Some(Task::Install(hash.to_owned(), self.replace));
                    }
                });
            }
            if let Some(report) = report {
                chrome::note(ui, &report.message);
                ui.horizontal_wrapped(|ui| {
                    ui.push_id("build", |ui| report.built.ui(ui, "local"));
                    ui.separator();
                    ui.push_id("install", |ui| report.installed.ui(ui, "disk"));
                });
                if !report.built.hash.is_empty() && !report.installed.hash.is_empty() {
                    ui.strong(t(if report.built.hash == report.installed.hash {
                        "same"
                    } else {
                        "diff"
                    }));
                }
                if report.running
                    && !report.built.hash.is_empty()
                    && report.built.hash != report.installed.hash
                {
                    ui.colored_label(ui.visuals().warn_fg_color, t("restart_install"));
                }
            }
        });
        if let Some(task) = task {
            self.dispatch(task, game, ui.ctx());
        }
        if self.worker.is_some() {
            ui.spinner();
        }
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.error);
        }
        ui.separator();
        chrome::title(ui, t("ext_registration"));
        if client.fresh() && client.game == game {
            let list = client.status["extensions"].as_array();
            let selected = list.and_then(|rows| rows.iter().find(|r| r["id"] == self.id));
            if let Some(row) = selected {
                ui.strong(format!(
                    "{} · {} · v{}",
                    t("registered"),
                    field(row, "name"),
                    field(row, "version")
                ));
                if let Some(report) = self.report.as_ref().filter(|r| {
                    r.game == game
                        && r.id == self.id
                        && !r.installed.version.is_empty()
                        && r.installed.version != "?"
                }) {
                    if field(row, "version").split('.').take(3).ne(report
                        .installed
                        .version
                        .split('.')
                        .take(3))
                    {
                        ui.colored_label(ui.visuals().warn_fg_color, t("restart"));
                    }
                }
            } else {
                ui.weak(t("unregistered"));
                if self.report.as_ref().is_some_and(|r| {
                    r.game == game && r.id == self.id && !r.installed.hash.is_empty()
                }) {
                    ui.weak(t("restart_id"));
                }
            }
            ui.collapsing(t("all_ext"), |ui| {
                for row in list.into_iter().flatten() {
                    ui.monospace(format!(
                        "{}  ·  {}  ·  v{}",
                        field(row, "id"),
                        field(row, "name"),
                        field(row, "version")
                    ));
                }
            });
        } else {
            chrome::note(ui, t("no_ext"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extension_sources_are_explicit_and_scoped() {
        let dir = tempfile::tempdir().unwrap();
        let report = run(
            Task::Create(dir.path().to_path_buf()),
            "test.story".into(),
            PathBuf::new(),
            PathBuf::new(),
        )
        .unwrap();
        assert!(report.project.join("Development.csproj").is_file());
        assert!(!report.legacy_pin);
        let source = std::fs::read_to_string(report.project.join("Project.cs")).unwrap();
        assert!(source.contains(r#"BepInDependency("com.mohui666.mortalmodhost", ">=1.8.9")"#));
        assert!(source.contains(r#"ExtensionId = "test.story""#));
        assert!(report.built.hash.is_empty() && report.installed.hash.is_empty());
        let old = source.replace(HOST_RANGE, &HOST_RANGE.replace(">=1.8.9", "1.8.9"));
        let file = report.project.join("Project.cs");
        std::fs::write(&file, &old).unwrap();
        assert!(legacy_pin(&report.project));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), old);
        assert!(run(
            Task::Create(dir.path().to_path_buf()),
            "test.story".into(),
            PathBuf::new(),
            PathBuf::new()
        )
        .is_err());
        assert!(run(
            Task::Inspect,
            "../bad".into(),
            PathBuf::new(),
            PathBuf::new()
        )
        .is_err());
        let mut p = Project::new();
        p.manifest["development_library"] =
            json!({"f":{"extension":"test.story"},"other":{"extension":"../unsafe"}});
        p.stories.insert(
            "branch".into(),
            json!({"nodes":[{"type":"develop","extension":"test.moon"}]}),
        );
        assert_eq!(
            references(&p),
            BTreeSet::from(["test.story".into(), "test.moon".into()])
        );
    }
}
