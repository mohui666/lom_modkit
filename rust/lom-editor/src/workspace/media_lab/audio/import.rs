//! Stage a voice take using the same media records as the asset editor. File
//! selection never edits the project. Confirming a batch is one history entry.
use super::*;

#[derive(Default)]
pub(super) struct Import {
    actor: String,
    actors: Vec<(String, String)>,
    source: Option<(u64, String)>,
    scan: Option<Job<Batch>>,
    ready: Option<Batch>,
}
struct Batch {
    base: Assets,
    next: Assets,
    actor: String,
    rows: Vec<Take>,
}
struct Take {
    name: String,
    source: PathBuf,
    stamp: Asset,
    key: String,
    seconds: f64,
}

impl Batch {
    fn scan(
        base: Assets,
        inputs: Vec<(PathBuf, String)>,
        actor: String,
        flag: &AtomicBool,
    ) -> Result<Self> {
        ensure!(
            !inputs.is_empty() && !actor.is_empty(),
            "{}",
            key_ref("media_lab.choose_voice_actor")
        );
        let mut next = base.clone();
        let mut rows = Vec::with_capacity(inputs.len());
        let mut taken = assets::identifiers(&base);
        for (source, id) in inputs {
            running(flag)?;
            let take = (|| -> Result<Take> {
                let name = source
                    .file_stem()
                    .and_then(|x| x.to_str())
                    .unwrap_or("")
                    .trim();
                ensure!(
                    !name.is_empty(),
                    "{}",
                    key_ref("media_lab.filename_invalid")
                );
                let filename = source
                    .file_name()
                    .and_then(|x| x.to_str())
                    .context(key_ref("media_lab.filename_invalid"))?;
                let stamp = Asset::from_file(filename, &source)?;
                let data = assets::stage_source(&source, flag)?;
                stamp.validate_source()?;
                check_audio(&data, &source)?;
                let seconds = duration(&data, flag)?;
                let meta = json!({"schema":1,"type":"audio","id":id,"name":name,
                    "audio_kind":"sound","character":actor,"files":{"main":filename}});
                let key = assets::insert_reserved(
                    &mut next,
                    meta,
                    BTreeMap::from([(filename.to_owned(), data)]),
                    &mut taken,
                )?;
                Ok(Take {
                    source: source.clone(),
                    stamp,
                    name: name.to_owned(),
                    key,
                    seconds,
                })
            })()
            .with_context(|| source.display().to_string())?;
            rows.push(take);
        }
        Ok(Self {
            base,
            next,
            actor,
            rows,
        })
    }
    fn commit(&self, app: &mut App) -> Result<()> {
        ensure!(
            app.catalog
                .options("character", &Value::Null, &[], &[])
                .iter()
                .any(|(id, _)| id == &self.actor),
            "{}",
            key_ref("media_lab.choose_voice_actor")
        );
        for take in &self.rows {
            take.stamp
                .validate_source()
                .with_context(|| take.source.display().to_string())?;
        }
        commit_assets(
            app,
            &self.base,
            self.next.clone(),
            self.rows.first().map(|row| row.key.as_str()),
        )
    }
}
impl Import {
    fn select(
        &mut self,
        ui: &mut egui::Ui,
        app: &mut App,
        primary: bool,
        message: &mut String,
    ) -> Result<()> {
        let revision = (app.document_revision, crate::i18n::locale().to_owned());
        if self.source.as_ref() != Some(&revision) {
            self.source = Some(revision);
            self.actors = app.catalog.options("character", &Value::Null, &[], &[]);
            if !self.actors.iter().any(|(id, _)| id == &self.actor) {
                let current = field(&app.story()["nodes"][app.selected], "character");
                self.actor = if self.actors.iter().any(|(id, _)| id == current) {
                    current
                } else {
                    "player"
                }
                .to_owned();
            }
        }
        ui.horizontal_wrapped(|ui| -> Result<()> {
            ui.label(key_ref("media_lab.actor"));
            choose(ui, "voice-speaker", &mut self.actor, &self.actors, 205.);
            let caption = key_ref("media_lab.pick_voices");
            let add = if primary {
                chrome::primary(ui, caption)
            } else {
                egui::Button::new(caption)
            };
            if ui.add_enabled(!self.actor.is_empty(), add).clicked() {
                ensure!(
                    app.apply_pending_drafts(),
                    "{}",
                    key_ref("media_lab.resolve_drafts")
                );
                if let Some(files) = app
                    .project_dialog()
                    .add_filter("WAV / OGG", &["wav", "ogg"])
                    .pick_files()
                {
                    if files.is_empty() {
                        return Ok(());
                    }
                    let mut generate = assets::id_generator(app, "audio");
                    let inputs = files.into_iter().map(|path| (path, generate())).collect();
                    let actor = self.actor.clone();
                    let base = app.project.assets.clone();
                    self.scan = Some(Job::spawn(ui.ctx(), move |flag| {
                        Batch::scan(base, inputs, actor, flag)
                    })?);
                    message.clear();
                }
            }
            Ok(())
        })
        .inner?;
        chrome::note(ui, key_ref("media_lab.voice_import_help"));
        Ok(())
    }

    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        app: &mut App,
        empty: bool,
        message: &mut String,
    ) -> Result<bool> {
        if let Some(batch) = Job::poll(&mut self.scan)? {
            self.ready = Some(batch);
        }
        if Job::busy(&mut self.scan, ui) {
            return Ok(true);
        }
        let Some(batch) = &self.ready else {
            if empty {
                self.select(ui, app, true, message)?;
            } else {
                ui.collapsing(key_ref("media_lab.import_voices"), |ui| {
                    self.select(ui, app, false, message)
                })
                .body_returned
                .transpose()?;
            }
            return Ok(empty || self.scan.is_some());
        };
        if !batch.base.same_index(&app.project.assets) {
            self.ready = None;
            anyhow::bail!("{}", key_ref("media_lab.project_changed"));
        }
        let mut apply = false;
        let mut cancel = false;
        ui.horizontal_wrapped(|ui| {
            apply = ui
                .add(chrome::primary(
                    ui,
                    format!(
                        "{}  ·  {}",
                        key_ref("media_lab.import_voices"),
                        batch.rows.len()
                    ),
                ))
                .clicked();
            cancel = ui.button(key_ref("media_lab.cancel")).clicked();
            chrome::note(ui, &batch.actor);
        });
        egui::ScrollArea::vertical()
            .id_salt("voice-takes")
            .max_height(210.)
            .auto_shrink([false, true])
            .show_rows(ui, 26., batch.rows.len(), |ui, range| {
                for i in range {
                    let row = &batch.rows[i];
                    ui.horizontal(|ui| {
                        ui.monospace(format!("{:.2} s", row.seconds));
                        ui.add(egui::Label::new(&row.name).truncate())
                            .on_hover_text(row.source.display().to_string());
                    });
                }
            });
        if apply {
            batch.commit(app)?;
            *message = format!("{} · {}", key_ref("media_lab.imported"), batch.rows.len());
            self.ready = None;
        } else if cancel {
            self.ready = None;
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selected_wav_files_keep_source_names_reject_stale_inputs_and_commit_once() {
        let mut app = super::super::super::tests::fixture(&egui::Context::default());
        let root = tempfile::tempdir().unwrap();
        let flag = AtomicBool::new(false);
        let original = app.project.clone();
        let clip = root.path().join("line1.wav");
        let extra = root.path().join("line2.wav");
        let paths = vec![
            (clip.clone(), "voice.one".into()),
            (extra.clone(), "voice.two".into()),
        ];
        let prepare = || {
            Batch::scan(
                original.assets.clone(),
                paths.clone(),
                "player".into(),
                &flag,
            )
        };
        std::fs::write(&clip, assets::silence(250).unwrap()).unwrap();
        std::fs::write(&extra, b"truncated").unwrap();
        assert!(prepare().is_err());
        std::fs::write(&extra, assets::silence(350).unwrap()).unwrap();
        let first = prepare().unwrap();
        std::fs::write(&extra, assets::silence(450).unwrap()).unwrap();
        assert!(first.commit(&mut app).is_err());
        assert_eq!(app.project, original);
        let loaded = prepare().unwrap();
        assert_eq!(loaded.rows.len(), 2);
        loaded.commit(&mut app).unwrap();
        assert!(app
            .project
            .assets
            .contains_key("assets/user/audio/voice.one/line1.wav"));
        assert_eq!(
            app.project.assets[&loaded.rows[1].key].json().unwrap()["character"],
            "player"
        );
        app.undo();
        assert_eq!(app.project, original);
        app.redo();
        assert_eq!(
            app.project.assets["assets/user/audio/voice.two/line2.wav"]
                .read()
                .unwrap()
                .as_ref(),
            std::fs::read(&extra).unwrap()
        );
    }
}
