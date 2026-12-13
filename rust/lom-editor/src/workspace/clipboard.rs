//! Structured steps travel through the native clipboard, including between processes.
use super::*;

pub(super) const FORMAT: &str = "lom-modkit/steps";

impl App {
    pub(super) fn copy_to_system(&mut self, ctx: &egui::Context) {
        self.copy();
        if self.clipboard.is_empty() {
            return;
        }
        match clipboard_assets::encode(&self.clipboard, &self.project.assets) {
            Ok(text) => {
                ctx.copy_text(text);
                self.status = crate::i18n::message(
                    "workspace.clipboard.copied",
                    &[("count", self.clipboard.len().to_string())],
                );
            }
            Err(error) => self.error = Some(crate::error_ui::capture(error)),
        }
    }

    pub(super) fn request_system_paste(&mut self, ctx: &egui::Context) {
        self.node_paste_requested = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
        ctx.request_repaint();
    }

    pub(super) fn paste_from_system(&mut self, text: &str) {
        self.node_paste_requested = false;
        if let Err(error) = self.receive_steps(text) {
            self.error = Some(crate::error_ui::capture(error));
        }
    }
    fn receive_steps(&mut self, text: &str) -> anyhow::Result<()> {
        self.track();
        let value: Value =
            serde_json::from_str(text).context(crate::i18n::key("workspace.clipboard.invalid"))?;
        let nodes = decode(&value, &self.catalog)?;
        if value["version"] == 1 {
            self.clipboard = nodes;
            self.paste();
            return Ok(());
        }
        let transfer = clipboard_assets::Transfer::new(&value, nodes, self)?;
        if transfer.rename.is_empty() {
            self.commit_transfer(&transfer)?;
        } else {
            self.transfer = Some(transfer);
        }
        Ok(())
    }
    fn commit_transfer(&mut self, transfer: &clipboard_assets::Transfer) -> anyhow::Result<()> {
        let (nodes, assets) = transfer.prepare(self)?;
        self.clipboard = nodes;
        let previous = self.error.take();
        self.paste();
        if self.error.is_none() {
            self.error = previous;
            self.project.assets = assets;
            self.track();
            self.flush();
        }
        Ok(())
    }
    pub(super) fn transfer_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut transfer) = self.transfer.take() else {
            return;
        };
        let mut apply = false;
        let modal = egui::Modal::new(egui::Id::new("paste-conflicts")).show(ctx, |ui| {
            ui.set_width(460.);
            ui.heading(crate::i18n::key("transfer.heading"));
            ui.label(crate::i18n::key("transfer.detail"));
            egui::ScrollArea::vertical()
                .max_height(320.)
                .show(ui, |ui| {
                    for (id, target) in &mut transfer.rename {
                        ui.horizontal(|ui| {
                            ui.label(format!("{id} →"));
                            ui.text_edit_singleline(target);
                        });
                    }
                });
            if let Some(error) = &self.transfer_error {
                crate::error_ui::show(ui, error);
            }
            ui.horizontal(|ui| {
                apply = ui.button(crate::i18n::key("transfer.apply")).clicked();
                if ui.button(tr("取消")).clicked() {
                    ui.close();
                }
            });
        });
        if modal.should_close() {
            self.transfer_error = None;
            return;
        }
        if apply {
            match self.commit_transfer(&transfer) {
                Err(e) => self.transfer_error = Some(crate::error_ui::capture(e)),
                Ok(()) => {
                    self.transfer_error = None;
                    return;
                }
            }
        }
        self.transfer = Some(transfer);
    }
}

fn decode(value: &Value, catalog: &Catalog) -> anyhow::Result<Vec<Value>> {
    anyhow::ensure!(
        value["format"] == FORMAT && matches!(value["version"].as_u64(), Some(1 | 2)),
        "{}",
        crate::i18n::key("workspace.clipboard.invalid")
    );
    let nodes = value["nodes"]
        .as_array()
        .filter(|nodes| !nodes.is_empty())
        .context(crate::i18n::key("workspace.clipboard.invalid"))?;
    let mut ids = BTreeSet::new();
    for node in nodes {
        let id = node["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .context(crate::i18n::key("workspace.clipboard.invalid"))?;
        let kind = node["type"]
            .as_str()
            .context(crate::i18n::key("workspace.clipboard.invalid"))?;
        anyhow::ensure!(
            node.is_object()
                && ids.insert(id)
                && catalog.schema["NODE_SCHEMAS"].get(kind).is_some(),
            "{}",
            crate::i18n::key("workspace.clipboard.invalid")
        );
    }
    Ok(nodes.clone())
}

#[cfg(test)]
#[path = "clipboard_tests.rs"]
mod tests;
