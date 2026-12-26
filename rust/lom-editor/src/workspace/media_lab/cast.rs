//! Import a cast sheet as ordinary character records. An outfit folder is a
//! separate selectable appearance; it never overrides an existing identity.
use super::*;
use lom_core::content;

#[derive(Default)]
pub(super) struct Cast {
    job: Option<Job<Sheet>>,
    sheet: Option<Sheet>,
    inspect: usize,
    single: bool,
    aliases: super::aliases::Editor,
}

struct Sheet {
    roles: Vec<Role>,
    issues: Vec<String>,
}
struct Role {
    chosen: bool,
    name: String,
    id: String,
    files: Vec<File>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Face,
    Avatar,
    Social,
    Skip,
}
impl Slot {
    fn label(self) -> &'static str {
        match self {
            Self::Face => key_ref("media_lab.face"),
            Self::Avatar => key_ref("media_lab.avatar"),
            Self::Social => key_ref("media_lab.social"),
            Self::Skip => key_ref("media_lab.skip"),
        }
    }
}
#[derive(Clone)]
struct File {
    path: PathBuf,
    slot: Slot,
    expression: String,
    data: Asset,
    icon: Arc<egui::ColorImage>,
    texture: Option<egui::TextureHandle>,
}
fn slot(stem: &str) -> (Slot, String) {
    let name = stem.trim().to_lowercase();
    let express = match name.as_str() {
        "avatar" | "head" | "icon" | "头像" | "頭像" | "好感头像" | "好感頭像" => {
            return (Slot::Avatar, String::new())
        }
        "social" | "thumbnail" | "social_thumbnail" | "缩略图" | "縮略圖" | "人际" | "人際"
        | "人际缩略图" => return (Slot::Social, String::new()),
        "默认" | "默認" | "正常" | "普通" | "常态" | "常態" | "default" | "normal" | "立绘"
        | "立繪" => "normal",
        "笑" | "开心" | "開心" | "微笑" | "高兴" | "高興" | "喜" => "happy",
        "怒" | "生气" | "生氣" | "愤怒" | "憤怒" => "angry",
        "哀" | "伤心" | "傷心" | "哭" | "难过" | "難過" => "sad",
        "惊讶" | "驚訝" | "驚" | "惊" => "surprise",
        "害羞" | "羞" => "shy",
        "闭眼" | "閉眼" => "closed",
        _ if content::validate_portrait_id(stem).is_ok() => stem,
        _ => "",
    };
    (Slot::Face, express.into())
}

fn identify(files: &mut [File]) {
    let mut reserved: BTreeSet<_> = files.iter().map(|f| f.expression.clone()).collect();
    let mut used = BTreeSet::new();
    let mut serial = 1usize;
    for f in files.iter_mut().filter(|f| f.slot == Slot::Face) {
        if f.expression.is_empty() || !used.insert(f.expression.clone()) {
            loop {
                let id = format!("portrait_{serial}");
                serial += 1;
                if reserved.insert(id.clone()) {
                    f.expression = id;
                    break;
                }
            }
        }
    }
}
#[derive(Default)]
struct Budget {
    entries: usize,
    pictures: usize,
    bytes: u64,
}
impl Budget {
    fn reserve(&mut self, size: u64) -> Result<()> {
        // Bound compressed bytes and decoded 100x100 thumbnails separately.
        // A sheet of tiny solid-color images must not evade the latter cap.
        ensure!(
            self.pictures < 4096,
            "{}",
            key_ref("media_lab.picture_count")
        );
        ensure!(
            size <= 512 * 1024 * 1024 - self.bytes,
            "{}",
            key_ref("media_lab.import_bytes_max")
        );
        self.bytes += size;
        self.pictures += 1;
        Ok(())
    }
}
fn read_folder(
    root: &Path,
    folder: &Path,
    flag: &AtomicBool,
    taken: &mut Budget,
    issues: &mut Vec<String>,
) -> Result<(Vec<File>, Vec<PathBuf>)> {
    watch::confined(root, folder)?;
    let mut paths = Vec::new();
    let mut dirs = Vec::new();
    for (i, entry) in std::fs::read_dir(folder)?.enumerate() {
        running(flag)?;
        taken.entries += 1;
        ensure!(
            i < 4096 && taken.entries <= 20_000,
            "{}",
            key_ref("media_lab.import_tree_limit")
        );
        let entry = entry?;
        let path = entry.path();
        let m = entry.metadata()?;
        if assets::link(&m) {
            continue;
        }
        if m.is_dir() {
            dirs.push(path);
        } else if m.is_file()
            && content::IMAGE_EXTENSIONS.contains(&assets::extension(&path).as_str())
        {
            taken
                .reserve(m.len())
                .with_context(|| path.display().to_string())?;
            paths.push((path, m.len()));
        }
    }
    dirs.sort();
    paths.sort();
    let mut files = Vec::new();
    for (path, len) in paths {
        running(flag)?;
        ensure!(
            files.len() < 256,
            "{} · {}",
            key_ref("media_lab.import_group_max"),
            folder.display()
        );
        let decoded = (|| -> Result<File> {
            watch::confined(root, &path)?;
            let bytes = assets::bytes(&path)?;
            ensure!(
                bytes.len() as u64 == len,
                "{}",
                key_ref("media_lab.being_written")
            );
            let image = assets::image(&bytes, &assets::extension(&path))?
                .thumbnail(100, 100)
                .into_rgba8();
            let icon = Arc::new(egui::ColorImage::from_rgba_unmultiplied(
                [image.width() as usize, image.height() as usize],
                &image,
            ));
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .context(key_ref("media_lab.filename_invalid"))?;
            let (slot, expression) = slot(stem);
            let data = Asset::stage(&path.display().to_string(), bytes)?;
            Ok(File {
                path: path.clone(),
                slot,
                expression,
                data,
                icon,
                texture: None,
            })
        })();
        match decoded {
            Ok(file) => files.push(file),
            Err(e) => issues.push(format!("{} · {e}", path.display())),
        }
    }
    identify(&mut files);
    Ok((files, dirs))
}
fn role_title(folder: &Path) -> String {
    folder
        .file_name()
        .and_then(|v| v.to_str())
        .unwrap_or("Cast")
        .to_string()
}

/// A double underscore separates the optional flat-file fields. Leave
/// single underscores alone: they are legal in expression IDs.
fn flat_files(files: &[File], sheet: &mut Sheet) {
    let mut groups = BTreeMap::<&str, BTreeMap<&str, Vec<File>>>::new();
    let mut skipped = false;
    for file in files {
        let stem = file
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let fields: Vec<_> = stem.split("__").map(str::trim).collect();
        let (actor, outfit, role) = match fields.as_slice() {
            [actor, role] if !actor.is_empty() && !role.is_empty() => (*actor, "", *role),
            [actor, outfit, role] if fields.iter().all(|s| !s.is_empty()) => {
                (*actor, *outfit, *role)
            }
            _ => {
                skipped = true;
                continue;
            }
        };
        let mut image = file.clone();
        (image.slot, image.expression) = slot(role);
        groups
            .entry(actor)
            .or_default()
            .entry(outfit)
            .or_default()
            .push(image);
    }
    if skipped {
        sheet.issues.push(key_ref("media_lab.root_skipped").into());
    }
    for (actor, outfits) in groups {
        let common = outfits.get("").cloned().unwrap_or_default();
        let has_outfits = outfits.keys().any(|s| !s.is_empty());
        for (outfit, mut files) in outfits {
            let name = if outfit.is_empty() {
                actor.into()
            } else {
                format!("{actor} · {outfit}")
            };
            if !files.iter().any(|f| f.slot == Slot::Face) {
                if !has_outfits || !outfit.is_empty() {
                    sheet
                        .issues
                        .push(format!("{name} · {}", key_ref("media_lab.no_portrait")));
                }
                continue;
            }
            for slot in [Slot::Avatar, Slot::Social] {
                if !files.iter().any(|f| f.slot == slot) {
                    files.extend(common.iter().filter(|f| f.slot == slot).cloned());
                }
            }
            identify(&mut files);
            sheet.roles.push(Role {
                chosen: true,
                name,
                id: String::new(),
                files,
            });
        }
    }
}

fn scan(folder: &Path, single: bool, flag: &AtomicBool) -> Result<Sheet> {
    let meta = std::fs::symlink_metadata(folder)?;
    ensure!(
        meta.is_dir() && !assets::link(&meta),
        "{}",
        key_ref("media_lab.regular_folder")
    );
    let root = folder.canonicalize()?;
    let mut sheet = Sheet {
        roles: Vec::new(),
        issues: Vec::new(),
    };
    let mut taken = Budget::default();
    let (direct, subdirs) = read_folder(&root, &root, flag, &mut taken, &mut sheet.issues)?;
    let groups = if single {
        vec![root.clone()]
    } else {
        flat_files(&direct, &mut sheet);
        subdirs.clone()
    };
    ensure!(
        groups.len() <= 256,
        "{}",
        key_ref("media_lab.import_people_max")
    );
    for group in groups {
        running(flag)?;
        let (base, outfits) = if group == root {
            (direct.clone(), subdirs.clone())
        } else {
            read_folder(&root, &group, flag, &mut taken, &mut sheet.issues)?
        };
        let base_name = role_title(&group);
        let has_body = |list: &[File]| list.iter().any(|f| f.slot == Slot::Face);
        if has_body(&base) {
            sheet.roles.push(Role {
                chosen: true,
                name: base_name.clone(),
                id: String::new(),
                files: base.clone(),
            });
        } else if outfits.is_empty() {
            sheet.issues.push(format!(
                "{} · {}",
                base_name,
                key_ref("media_lab.no_portrait")
            ));
        }
        ensure!(
            outfits.len() <= 128,
            "{} · {}",
            base_name,
            key_ref("media_lab.import_outfits_max")
        );
        for outfit in outfits {
            running(flag)?;
            let (mut files, nested) =
                read_folder(&root, &outfit, flag, &mut taken, &mut sheet.issues)?;
            if !nested.is_empty() {
                sheet.issues.push(format!(
                    "{} · {}",
                    outfit.display(),
                    key_ref("media_lab.nested_skipped")
                ));
            }
            if !has_body(&files) {
                sheet.issues.push(format!(
                    "{} · {}",
                    outfit.display(),
                    key_ref("media_lab.no_portrait")
                ));
                continue;
            }
            for slot in [Slot::Avatar, Slot::Social] {
                if !files.iter().any(|f| f.slot == slot) {
                    files.extend(base.iter().filter(|f| f.slot == slot).cloned());
                }
            }
            let name = format!("{} · {}", base_name, role_title(&outfit));
            sheet.roles.push(Role {
                chosen: true,
                name,
                id: String::new(),
                files,
            });
        }
        ensure!(
            sheet.roles.len() <= 512,
            "{}",
            key_ref("media_lab.import_limit")
        );
    }
    ensure!(
        !sheet.roles.is_empty() || !sheet.issues.is_empty(),
        "{}",
        key_ref("media_lab.no_people")
    );
    Ok(sheet)
}

fn add_role(target: &mut Assets, role: &Role, taken: &mut BTreeSet<String>) -> Result<String> {
    validate_name(&role.name)?;
    content::validate_content_id(&role.id)?;
    let mut metadata =
        json!({"schema":1,"id":role.id,"type":"character","name":role.name,"portraits":{}});
    let mut files = BTreeMap::new();
    let mut main = None;
    for f in role.files.iter().filter(|f| f.slot != Slot::Skip) {
        let filename = f
            .path
            .file_name()
            .and_then(|s| s.to_str())
            .context(key_ref("media_lab.filename_invalid"))?;
        ensure!(
            files.insert(filename.into(), f.data.clone()).is_none(),
            "{} · {filename}",
            key_ref("media_lab.same_file")
        );
        match f.slot {
            Slot::Avatar | Slot::Social => {
                let key = if f.slot == Slot::Avatar {
                    "avatar"
                } else {
                    "social_thumbnail"
                };
                ensure!(
                    metadata.get(key).is_none(),
                    "{} · {}",
                    key_ref("media_lab.same_role"),
                    f.slot.label()
                );
                metadata[key] = json!(filename);
            }
            Slot::Face => {
                let key = f.expression.trim();
                content::validate_portrait_id(key)?;
                ensure!(
                    metadata["portraits"].get(key).is_none(),
                    "{} · {key}",
                    key_ref("media_lab.duplicate_face")
                );
                metadata["portraits"][key] = json!(filename);
                if main.is_none() || key == "normal" {
                    main = Some(filename);
                }
            }
            Slot::Skip => {}
        }
    }
    metadata["files"]["main"] = json!(main.context(key_ref("media_lab.no_portrait"))?);
    assets::insert_reserved(target, metadata, files, taken)
}
fn commit(app: &mut App, sheet: &Sheet) -> Result<usize> {
    let base = app.project.assets.clone();
    let mut target = base.clone();
    let mut taken = assets::identifiers(&base);
    let mut first = None;
    let mut count = 0;
    for role in sheet.roles.iter().filter(|r| r.chosen) {
        let key = add_role(&mut target, role, &mut taken).with_context(|| role.name.clone())?;
        first.get_or_insert(key);
        count += 1;
    }
    ensure!(count > 0, "{}", key_ref("media_lab.check_person"));
    commit_assets(app, &base, target, first.as_deref())?;
    Ok(count)
}

impl Cast {
    fn source_picker(
        &mut self,
        ui: &mut egui::Ui,
        app: &App,
        message: &mut String,
        choosing: bool,
    ) -> Result<()> {
        ui.horizontal_wrapped(|ui| -> Result<()> {
            ui.selectable_value(&mut self.single, false, key_ref("media_lab.multi_person"));
            ui.selectable_value(&mut self.single, true, key_ref("media_lab.single_person"));
            let label = key_ref("media_lab.folder_picker");
            if ui
                .add(if choosing {
                    chrome::primary(ui, label)
                } else {
                    egui::Button::new(label)
                })
                .clicked()
            {
                if let Some(root) = app.project_dialog().pick_folder() {
                    let single = self.single;
                    self.sheet = None;
                    message.clear();
                    self.job = Some(Job::spawn(ui.ctx(), move |flag| scan(&root, single, flag))?);
                }
            }
            Ok(())
        })
        .inner?;

        Ok(())
    }
    pub(super) fn folder_ui(
        &mut self,
        ui: &mut egui::Ui,
        app: &mut App,
        message: &mut String,
    ) -> Result<()> {
        if let Some(mut sheet) = Job::poll(&mut self.job)? {
            let mut generate = assets::id_generator(app, "character");
            for role in &mut sheet.roles {
                role.id = generate();
            }
            self.sheet = Some(sheet);
            self.inspect = 0;
        }
        if Job::busy(&mut self.job, ui) {
            return Ok(());
        }
        if self.sheet.is_none() {
            return split(ui, 0.53, |ui, example| {
                if example {
                    chrome::title(ui, key_ref("media_lab.cast_example"));
                    let character = key_ref("media_lab.actor");
                    let prefix = if self.single {
                        String::new()
                    } else {
                        format!("{character}/")
                    };
                    egui::Grid::new("portrait-names")
                        .num_columns(2)
                        .spacing(egui::vec2(20., 6.))
                        .show(ui, |ui| {
                            for (filename, name) in [
                                ("normal.png", "media_lab.portrait"),
                                ("avatar.png", "media_lab.avatar"),
                                ("thumbnail.png", "media_lab.social"),
                            ] {
                                ui.monospace(format!("{prefix}{filename}"));
                                chrome::note(ui, key_ref(name));
                                ui.end_row();
                            }
                        });
                } else {
                    chrome::title(ui, key_ref("media_lab.cast_source"));
                    self.source_picker(ui, app, message, true)?;
                    chrome::note(
                        ui,
                        if self.single {
                            key_ref("media_lab.single_help")
                        } else {
                            key_ref("media_lab.multi_help")
                        },
                    );
                    chrome::note(ui, key_ref("media_lab.cast_help"));
                }
                Ok(())
            });
        }
        self.source_picker(ui, app, message, false)?;
        let Some(sheet) = &mut self.sheet else {
            return Ok(());
        };
        if !sheet.issues.is_empty() {
            ui.collapsing(
                format!("{} · {}", key_ref("media_lab.skipped"), sheet.issues.len()),
                |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("scan-errors")
                        .max_height(128.)
                        .show_rows(ui, 24., sheet.issues.len(), |ui, range| {
                            for i in range {
                                ui.add(egui::Label::new(&sheet.issues[i]).truncate())
                                    .on_hover_text(&sheet.issues[i]);
                            }
                        });
                },
            );
        }
        let mut apply = false;
        let mut cancel = false;
        ui.horizontal_wrapped(|ui| {
            let n = sheet.roles.iter().filter(|role| role.chosen).count();
            ui.label(format!(
                "{} {}/{}",
                key_ref("media_lab.checked"),
                n,
                sheet.roles.len()
            ));
            for (name, choice) in [
                ("media_lab.select_all", true),
                ("media_lab.deselect_all", false),
            ] {
                if ui.small_button(key_ref(name)).clicked() {
                    for role in &mut sheet.roles {
                        role.chosen = choice;
                    }
                }
            }
            apply = ui
                .add_enabled(
                    n > 0,
                    chrome::primary(ui, key_ref("media_lab.import_people")),
                )
                .clicked();
            cancel = ui.button(key_ref("media_lab.close_list")).clicked();
        });
        if cancel {
            self.sheet = None;
            return Ok(());
        }
        if apply {
            let n = commit(app, sheet)?;
            self.sheet = None;
            *message = format!("{} · {n}", key_ref("media_lab.imported"));
            return Ok(());
        }
        if sheet.roles.is_empty() {
            return Ok(());
        }
        egui::ScrollArea::vertical()
            .id_salt("cast")
            .max_height(154.)
            .auto_shrink([false, true])
            .show_rows(ui, 33., sheet.roles.len(), |ui, range| {
                for i in range {
                    let role = &mut sheet.roles[i];
                    ui.push_id(i, |ui| {
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut role.chosen, (i + 1).to_string());
                            let width = ((ui.available_width() - 132.) / 2.).clamp(93., 310.);
                            ui.add(
                                egui::TextEdit::singleline(&mut role.name)
                                    .desired_width(width)
                                    .hint_text(key_ref("media_lab.name")),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut role.id)
                                    .desired_width(width)
                                    .hint_text(key_ref("media_lab.asset_id")),
                            );
                            ui.selectable_value(
                                &mut self.inspect,
                                i,
                                format!("{} · {}", key_ref("media_lab.review"), role.files.len()),
                            );
                        });
                    });
                }
            });
        let role = &mut sheet.roles[self.inspect];
        ui.strong(format!(
            "{} · {}",
            role.name,
            key_ref("media_lab.portraits_avatars")
        ));
        egui::ScrollArea::vertical()
            .id_salt(("portraits", self.inspect))
            .max_height(285.)
            .auto_shrink([false, true])
            .show_rows(ui, 63., role.files.len(), |ui, range| {
                for i in range {
                    let picture = &mut role.files[i];
                    let name = picture
                        .path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy();
                    ui.push_id(i, |ui| {
                        ui.horizontal(|ui| {
                            let tex = picture.texture.get_or_insert_with(|| {
                                ui.ctx().load_texture(
                                    name.to_string(),
                                    (*picture.icon).clone(),
                                    egui::TextureOptions::LINEAR,
                                )
                            });
                            let size = tex.size_vec2();
                            ui.image((tex.id(), size * (55. / size.max_elem())));
                            let width = (ui.available_width() - 295.).clamp(58., 340.);
                            ui.add_sized([width, 32.], egui::Label::new(name).truncate())
                                .on_hover_text(picture.path.display().to_string());
                            egui::ComboBox::from_id_salt("slot")
                                .selected_text(picture.slot.label())
                                .width(96.)
                                .show_ui(ui, |ui| {
                                    for slot in [Slot::Face, Slot::Avatar, Slot::Social, Slot::Skip]
                                    {
                                        ui.selectable_value(&mut picture.slot, slot, slot.label());
                                    }
                                });
                            if picture.slot == Slot::Face {
                                ui.add(
                                    egui::TextEdit::singleline(&mut picture.expression)
                                        .desired_width(154.)
                                        .hint_text(key_ref("media_lab.face_id")),
                                );
                            }
                        });
                    });
                }
            });
        Ok(())
    }
    pub(super) fn alias_ui(
        &mut self,
        ui: &mut egui::Ui,
        app: &mut App,
        message: &mut String,
    ) -> Result<()> {
        self.aliases.ui(ui, app, message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folder_budget_bounds_aggregate_bytes_and_decoded_thumbnails_separately() {
        let mut budget = Budget::default();
        budget.reserve(assets::MAX_BYTES).unwrap();
        budget.reserve(assets::MAX_BYTES).unwrap();
        assert!(budget.reserve(1).is_err());
        let mut dense = Budget::default();
        for _ in 0..4096 {
            dense.reserve(77).unwrap();
        }
        assert!(dense.reserve(77).is_err());
        assert_eq!(dense.bytes, 4096 * 77);
    }
    #[test]
    fn flat_file_labels_support_costumes_shared_heads_and_underscores_in_face_ids() {
        let temp = tempfile::tempdir().unwrap();
        let mut output = Cursor::new(Vec::new());
        image::RgbaImage::new(3, 4)
            .write_to(&mut output, image::ImageFormat::Png)
            .unwrap();
        for item in [
            "宁__春服__笑.png",
            "宁__冬装__smile_2.png",
            "宁__头像.png",
            "杨__normal.png",
            "杨__social_thumbnail.png",
        ] {
            std::fs::write(temp.path().join(item), output.get_ref()).unwrap();
        }
        let sheet = scan(temp.path(), false, &AtomicBool::new(false)).unwrap();
        assert!(sheet.issues.is_empty());
        assert_eq!(sheet.roles.len(), 3);
        for role in &sheet.roles {
            assert_eq!(role.files.len(), 2);
            if role.name.starts_with('宁') {
                assert!(role.files.iter().any(|f| f.slot == Slot::Avatar));
                assert!(role.files.iter().any(|f| f.expression
                    == if role.name.ends_with("春服") {
                        "happy"
                    } else {
                        "smile_2"
                    }));
            } else {
                assert!(role.files.iter().any(|f| f.slot == Slot::Social));
            }
        }
    }

    #[test]
    fn import_named_people_with_costumes_and_inherited_avatars_does_not_write_the_source() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let mut output = Cursor::new(Vec::new());
        image::RgbaImage::new(3, 4)
            .write_to(&mut output, image::ImageFormat::Png)
            .unwrap();
        for item in [
            "林/常服/默认.png",
            "林/常服/笑.png",
            "林/常服/123.png",
            "林/头像.png",
            "林/冬装/normal.png",
            "李/happy.png",
            "李/thumbnail.png",
        ] {
            let path = root.join(item);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, output.get_ref()).unwrap();
        }
        let mut sheet = scan(root, false, &AtomicBool::new(false)).unwrap();
        assert_eq!(sheet.roles.len(), 3);
        assert!(sheet.issues.is_empty());
        for (i, role) in sheet.roles.iter_mut().enumerate() {
            role.id = format!("test.char{i}");
        }
        let mut app = super::super::tests::fixture(&egui::Context::default());
        let old = app.project.assets.clone();
        sheet.roles[2].id = sheet.roles[0].id.clone();
        assert!(commit(&mut app, &sheet).is_err());
        assert!(app.project.assets.same_index(&old));
        sheet.roles[2].id = "test.char2".into();
        assert_eq!(commit(&mut app, &sheet).unwrap(), 3);
        for (i, role) in sheet.roles.iter().enumerate() {
            let key = format!("assets/user/character/test.char{i}/content.json");
            let doc = app.project.assets[&key].json().unwrap();
            if role.name.starts_with('林') {
                assert_eq!(doc["avatar"], "头像.png");
            } else {
                assert_eq!(doc["social_thumbnail"], "thumbnail.png");
            }
            if role.name.ends_with("常服") {
                assert_eq!(doc["portraits"]["normal"], "默认.png");
                assert_eq!(doc["portraits"]["happy"], "笑.png");
                assert_eq!(doc["portraits"]["portrait_1"], "123.png");
            }
        }
        app.undo();
        assert_eq!(app.project.assets, old);
        assert!(root.join("林/常服/默认.png").is_file());
    }
    use std::io::Cursor;
}
