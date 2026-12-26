//! Number duplicate names before filtering. Keep the list in sync via the same
//! copy-on-write identity used by history, including undo and cross-tab paste.
use super::*;

#[derive(Default)]
pub(crate) struct AssetRows {
    source: lom_core::project::Assets,
    locale: &'static str,
    rows: Vec<Row>,
    query: String,
    visible: Vec<usize>,
}
struct Row {
    key: String,
    name: String,
    icon: &'static str,
    kind: String,
    hint: String,
    search: String,
}
impl AssetRows {
    fn refresh(&mut self, project: &Project, query: &str) {
        let changed =
            !self.source.same_index(&project.assets) || self.locale != crate::i18n::locale();
        if changed {
            self.source = project.assets.clone();
            self.locale = crate::i18n::locale();
            let mut names = Vec::new();
            let mut raw = Vec::new();
            for (path, bytes) in project
                .assets
                .iter()
                .filter(|(k, _)| k.ends_with("/content.json"))
            {
                let Ok(m) = bytes.json() else { continue };
                let id = m["id"].as_str().unwrap_or(path);
                names.push((id.to_owned(), m["name"].as_str().unwrap_or(id).to_owned()));
                raw.push((path.clone(), m["type"].as_str().unwrap_or("").to_owned()));
            }
            crate::forms::number_duplicate_labels(&mut names);
            self.rows = raw
                .into_iter()
                .zip(names)
                .map(|((key, code), (id, name))| {
                    let kind = match code.as_str() {
                        "image" => tr("图片"),
                        "character" => tr("角色"),
                        "audio" => tr("音频"),
                        "item" => tr("物品"),
                        "martial" => tr("功法"),
                        "support" => tr("决斗援助"),
                        "skill" => tr("自创招式"),
                        "talent" => tr("自定义天赋"),
                        _ => code.clone(),
                    };
                    Row {
                        key,
                        icon: match code.as_str() {
                            "audio" => "music",
                            "character" => "character",
                            "item" => "box",
                            "skill" | "martial" => "story",
                            "image" => "image",
                            _ => "grid",
                        },
                        search: format!("{name} {kind} user:{id} {code}").to_lowercase(),
                        hint: format!("{name}\nuser:{id}"),
                        name,
                        kind,
                    }
                })
                .collect();
        }
        if changed || self.query != query {
            self.query = query.into();
            self.visible = (0..self.rows.len())
                .filter(|&i| query.is_empty() || self.rows[i].search.contains(query))
                .collect();
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        project: &Project,
        selection: &mut String,
        tall: bool,
    ) {
        use crate::workspace::developer::chrome;
        let search_id =
            ui.make_persistent_id(("asset-list-filter", project.manifest["id"].as_str()));
        let mut query = ui
            .data(|d| d.get_temp::<String>(search_id))
            .unwrap_or_default();
        self.refresh(project, &query.trim().to_lowercase());
        ui.horizontal(|ui| {
            chrome::title(ui, crate::i18n::key("dev.asset_list"));
            ui.weak(if self.query.is_empty() {
                self.rows.len().to_string()
            } else {
                format!("{} / {}", self.visible.len(), self.rows.len())
            });
        });
        let mut reset = false;
        ui.horizontal(|ui| {
            let width = (ui.available_width().min(500.) - if query.is_empty() { 16. } else { 76. })
                .max(80.);
            reset = ui
                .add(
                    egui::TextEdit::singleline(&mut query)
                        .desired_width(width)
                        .margin(egui::Margin::symmetric(7, 6))
                        .hint_text(tr("搜索素材名称、类型或 ID")),
                )
                .changed();
            if !query.is_empty() && ui.button(tr("清空")).clicked() {
                query.clear();
                reset = true;
            }
        });
        if reset {
            self.refresh(project, &query.trim().to_lowercase());
        }
        ui.data_mut(|d| d.insert_temp(search_id, query));
        if (selection.is_empty() || !project.assets.contains_key(selection))
            && !self.visible.is_empty()
        {
            selection.clone_from(&self.rows[self.visible[0]].key);
        }
        let height = if tall {
            (ui.ctx().content_rect().height() - 356.).clamp(175., 810.)
        } else {
            145.
        };
        let mut area = egui::ScrollArea::vertical()
            .id_salt("project-content-list")
            .max_height(height)
            // Auto-sized columns start with a zero-height content rect.
            // Give the viewport space before shrinking to the actual rows.
            .min_scrolled_height(height)
            .auto_shrink([false, true]);
        if reset {
            area = area.vertical_scroll_offset(0.);
        }
        if self.visible.is_empty() {
            if !self.query.is_empty() {
                ui.weak(tr("无匹配素材，当前编辑内容仍保留。"));
            } else {
                chrome::note(ui, crate::i18n::key("dev.asset_empty"));
            }
            return;
        }
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 4.;
            area.show_rows(ui, 38., self.visible.len(), |ui, range| {
                for &index in &self.visible[range] {
                    let row = &self.rows[index];
                    let selected = *selection == row.key;
                    if chrome::nav_row(ui, &row.name, &row.kind, row.icon, selected, 38.)
                        .on_hover_text(&row.hint)
                        .clicked()
                    {
                        selection.clone_from(&row.key);
                    }
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_count_asset_edits_and_undo_invalidate_filtered_rows() {
        let mut p = Project::new();
        let file = "assets/user/item/key/content.json";
        let mut rows = AssetRows::default();
        p.assets.insert(
            file.into(),
            br#"{"type":"item","id":"key","name":"First"}"#.to_vec(),
        );
        let old = p.assets.clone();
        rows.refresh(&p, "first");
        assert_eq!(rows.visible, [0]);
        p.assets.insert(
            file.into(),
            br#"{"type":"item","id":"key","name":"Second"}"#.to_vec(),
        );
        rows.refresh(&p, "first");
        assert!(rows.visible.is_empty());
        rows.refresh(&p, "second");
        assert_eq!(rows.visible, [0]);
        p.assets = old;
        rows.refresh(&p, "second");
        assert!(rows.visible.is_empty());
    }
}
