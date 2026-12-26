//! Fixed, ordered editor actions. Recipes contain only flags, and directories
//! are chosen at run time. A task file can never invoke a shell command.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipe {
    check: bool,
    tests: bool,
    export: bool,
    play: bool,
}
impl Default for Recipe {
    fn default() -> Self {
        Self {
            check: true,
            tests: false,
            export: false,
            play: false,
        }
    }
}
type List = BTreeMap<String, Recipe>;
#[derive(Default)]
pub(super) struct Tasks {
    recipe: Recipe,
    saved: List,
    loaded: bool,
    name: String,
    storage_error: String,
    consent: Option<u64>,
    warnings: Option<(u64, Vec<String>)>,
    job: Job<Vec<String>>,
    last: Vec<String>,
    error: String,
    play_after: Option<(String, String)>,
}

fn read(path: &Path) -> Result<List> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(List::new()),
        Err(e) => Err(e.into()),
    }
}
fn save(path: &Path, previous: &List, updated: &List) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    ensure!(&read(path)? == previous, "其他窗口已更改任务，请先重新载入");
    lom_core::project::atomic_write(path, &serde_json::to_vec_pretty(updated)?)
}

fn run(p: &Project, recipe: &Recipe, path: Option<&Path>) -> Result<Vec<String>> {
    let mut log = Vec::new();
    ensure!(
        recipe.check || recipe.tests || recipe.export || recipe.play,
        "请至少选择一项操作"
    );
    if recipe.check || recipe.export {
        let issues = lom_core::release::run_preflight(
            p,
            lom_core::release::Profile::Editing,
            env!("CARGO_PKG_VERSION"),
        );
        for x in &issues {
            let message = format!("{} / {} · {}", x.story_id, x.node_id, x.message);
            ensure!(x.severity != "error", "{message}");
            log.push(message);
        }
        log.push(format!("✓ {}   ·   {}", key("dev.preflight"), issues.len()));
    }
    if recipe.tests {
        let mut all = Vec::new();
        for (name, s) in &p.stories {
            if let Some(cases) = s["_editor"].get("tests") {
                let cases = cases
                    .as_array()
                    .with_context(|| format!("{name} 的测试需要使用数组"))?;
                all.extend(cases.iter().cloned());
            }
        }
        ensure!(
            !all.is_empty(),
            "工程还没有离线测试，请先在「试玩与覆盖率」中保存测试"
        );
        let results = lom_core::analysis::run_story_tests(&p.stories, &Value::Array(all))?;
        for r in results.as_array().context("测试输出格式不正确")? {
            let message = format!("{} · {} · {}", r["name"], r["status"], r["message"]);
            ensure!(r["status"] == "pass", "{message}");
            log.push(format!("✓ {message}"));
        }
    }
    if recipe.export {
        let path = path.context("请选择导出路径")?;
        ensure!(
            path.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("lommod")),
            "目标文件需以 .lommod 结尾"
        );
        ensure!(!path.try_exists()?, "任务导出需要新的文件名");
        let folder = path.parent().context("无法确定导出目录")?;
        let dir = tempfile::tempdir_in(folder)?;
        let tmp = dir.path().join(path.file_name().context("导出文件名无效")?);
        p.export(&tmp)?;
        let checked = Project::open(&tmp)?;
        ensure!(
            checked.manifest["id"] == p.manifest["id"],
            "导出后作品编号不一致"
        );
        // Publish only a reopened, checked package without overwriting any
        // file that another editor might have created while we were working.
        std::fs::hard_link(&tmp, path).or_else(|_| -> std::io::Result<()> {
            let mut output = tempfile::NamedTempFile::new_in(folder)?;
            std::io::copy(&mut std::fs::File::open(&tmp)?, output.as_file_mut())?;
            output.as_file().sync_all()?;
            output.persist_noclobber(path).map_err(|e| e.error)?;
            Ok(())
        })?;
        log.push(format!("✓ {} · {}", key("dev.task_export"), path.display()));
    }
    Ok(log)
}

impl Tasks {
    pub fn busy(&self) -> bool {
        self.job.busy()
    }
    pub fn frame(&mut self, app: &mut App) {
        if !self.job.busy() {
            return;
        }
        if let Err(e) = self.job.try_finish() {
            self.play_after = None;
            self.error = format!("{e:#}");
            app.status = self.error.clone();
            return;
        }
        if let Some(log) = self.job.value.take() {
            self.last = log;
            if let Some((sid, node)) = self.play_after.take() {
                app.track();
                if self.job.revision == app.document_revision
                    && sid == app.current
                    && node == app.playtest_node(false)
                    && !app.content_panel.has_pending()
                    && !app.advanced.has_pending()
                {
                    self.last.push(key("dev.task_request"));
                    app.play_current();
                } else {
                    self.error = key("dev.task_changed");
                }
            } else if let Some(done) = self.last.last() {
                app.status = done.clone();
            }
        }
    }
    pub fn cancel_play(&mut self) {
        if self.play_after.take().is_some() {
            self.error = key("dev.task_changed");
        }
    }
    pub fn show(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<()> {
        let path = user_root().join("rust/dev-tasks.json");
        if !self.loaded {
            match read(&path) {
                Ok(rows) => {
                    self.saved = rows;
                    self.storage_error.clear();
                }
                Err(e) => self.storage_error = format!("{e:#}"),
            }
            self.loaded = true;
        }
        if !self.storage_error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.storage_error);
        }
        ui.weak(key("dev.task_note"));
        if self.job.busy() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(key("dev.running"));
            });
            return Ok(());
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(key("dev.saved_tasks"));
            for (name, v) in &self.saved {
                if ui.selectable_label(*name == self.name, name).clicked() {
                    self.name = name.clone();
                    self.recipe = v.clone();
                    self.consent = None;
                }
            }
        });
        for (i, (value, label)) in [
            (&mut self.recipe.check, "dev.preflight"),
            (&mut self.recipe.tests, "dev.run_cases"),
            (&mut self.recipe.export, "dev.task_export"),
            (&mut self.recipe.play, "dev.task_play"),
        ]
        .into_iter()
        .enumerate()
        {
            if ui
                .checkbox(value, format!("{}   {}", i + 1, key(label)))
                .changed()
            {
                self.consent = None;
            }
        }
        let (save_task, remove_task) = ui
            .horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.name)
                        .hint_text(key("dev.recipe"))
                        .char_limit(90)
                        .desired_width(202.),
                );
                let exists = self.saved.contains_key(self.name.trim());
                let can_write = self.storage_error.is_empty();
                let store = ui
                    .add_enabled(
                        can_write && !self.name.trim().is_empty(),
                        egui::Button::new(key(if exists {
                            "dev.update_task"
                        } else {
                            "dev.add_task"
                        })),
                    )
                    .clicked();
                let remove = ui
                    .add_enabled(
                        can_write && exists,
                        egui::Button::new(key("dev.remove_task")),
                    )
                    .clicked();
                if ui.button(key("dev.refresh_tasks")).clicked() {
                    self.loaded = false;
                }
                (store, remove)
            })
            .inner;
        if save_task || remove_task {
            let mut list = self.saved.clone();
            if remove_task {
                list.remove(self.name.trim());
            } else {
                self.name = self.name.trim().into();
                list.insert(self.name.clone(), self.recipe.clone());
            }
            save(&path, &self.saved, &list)?;
            self.saved = list;
        }
        let rev = app.document_revision;
        let mut allow = true;
        if self.recipe.export {
            if self.warnings.as_ref().is_none_or(|(v, _)| *v != rev) {
                self.warnings = Some((rev, export_warnings(&app.project)));
            }
            if let Some((_, items)) = &self.warnings {
                if !items.is_empty() {
                    for msg in items {
                        ui.colored_label(ui.visuals().warn_fg_color, msg);
                    }
                    allow = self.consent == Some(rev);
                    if ui.checkbox(&mut allow, key("dev.accept_warning")).changed() {
                        self.consent = allow.then_some(rev);
                    }
                }
            }
        }
        let label = if self.recipe.play {
            "dev.run_f5"
        } else {
            "dev.run_task"
        };
        if ui
            .add_enabled(allow, chrome::primary(ui, key(label)))
            .clicked()
            && app.prepare_dev_snapshot()
        {
            let snap = app.project_snapshot();
            if self.recipe.export {
                ensure!(rev == app.document_revision, "内容已修改，请复核后运行");
            }
            let path = if self.recipe.export {
                let Some(p) = rfd::FileDialog::new()
                    .add_filter("LoM", &["lommod"])
                    .set_file_name(format!(
                        "{}-test.lommod",
                        app.project.manifest["id"].as_str().unwrap_or("mod")
                    ))
                    .save_file()
                else {
                    return Ok(());
                };
                Some(p)
            } else {
                None
            };
            self.error.clear();
            self.last.clear();
            self.consent = None;
            let recipe = self.recipe.clone();
            self.job.start(ui.ctx(), app.document_revision, move || {
                run(&snap(), &recipe, path.as_deref())
            })?;
            self.play_after = self
                .recipe
                .play
                .then(|| (app.current.clone(), app.playtest_node(false)));
        }
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.error);
        }
        if !self.last.is_empty() {
            ui.strong(key("dev.task_report"));
            for line in &self.last {
                ui.label(line);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recipe_stops_before_export_on_failure_and_writes_only_new_packages() {
        let p = Project::open(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/custom-flags"),
        )
        .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("test.lommod");
        let recipe = Recipe {
            check: true,
            tests: true,
            export: true,
            play: false,
        };
        let mut bad = p.clone();
        bad.stories.get_mut("main").unwrap()["_editor"]["tests"][0]["assert"]["reaches_node"] =
            json!("unknown");
        assert!(run(&bad, &recipe, Some(&dest)).is_err());
        assert!(!dest.exists());
        run(&p, &recipe, Some(&dest)).unwrap();
        Project::open(&dest).unwrap();
        assert!(run(&p, &recipe, Some(&dest)).is_err());
    }
    #[test]
    fn task_file_has_no_shell_steps_and_lost_updates_are_rejected() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("tasks.json");
        let next = List::from([("检查".into(), Recipe::default())]);
        save(&path, &List::new(), &next).unwrap();
        assert_eq!(read(&path).unwrap(), next);
        assert!(save(&path, &List::new(), &List::new()).is_err());
        std::fs::write(&path,r#"{"x":{"check":false,"tests":true,"export":false,"play":false,"command":"anything"}}"#).unwrap();
        assert!(read(&path).is_err());
    }
}
