//! Keep audio on the visual preview clock, including preparation and pause.
use super::*;

impl App {
    pub(super) fn stop_preview(&mut self) {
        self.auto = false;
        self.preview_waiting_branch = false;
        self.preview_elapsed = None;
        self.preview_audio.stop();
        self.preview_buffering = None;
    }

    pub(super) fn tick_preview_audio(&mut self) -> bool {
        if !self.preview_sound
            || !matches!(self.center, Center::Node | Center::Chapter)
            || self.view != View::Stage
            || self.is_vanilla_patch()
        {
            self.preview_audio.stop();
            self.preview_buffering = None;
            return false;
        }
        if self.auto {
            let story = self
                .project
                .stories
                .get(&self.current)
                .unwrap_or(&Value::Null);
            let current = &story["nodes"][self.selected];
            let id = current["id"].as_str().unwrap_or("");
            let line = self.trial_line.as_ref().unwrap_or(current);
            let location = self.preview_audio.location();
            if !location.is_some_and(|(chapter, node)| chapter == &self.current && node == id) {
                let routes = self.preview.sync_routes(story, self.document_revision);
                if location.is_none() {
                    self.audio.stop();
                    self.preview_audio.begin_line(
                        &self.current,
                        story,
                        line,
                        &routes.node_path(id),
                    );
                } else {
                    self.preview_audio.enter(&self.current, line);
                }
                // Prefetch on entry, not on every frame of a long dialogue.
                let successors = lom_core::analysis::successors(story, self.selected);
                if let [next] = &successors[..] {
                    if let Some(i) = routes.node_index(next) {
                        self.preview_audio.prefetch(&story["nodes"][i]);
                    }
                }
            }
        }
        let elapsed = self
            .preview_buffering
            .unwrap_or_else(|| self.last_step.elapsed().as_secs_f64());
        self.preview_audio.update_at(
            &self.project,
            &self.tools_panel.game_directory(),
            self.auto,
            elapsed,
        );
        if self.auto && self.preview_audio.buffering() {
            let elapsed = *self
                .preview_buffering
                .get_or_insert_with(|| self.last_step.elapsed().as_secs_f64());
            self.last_step = Instant::now() - Duration::from_secs_f64(elapsed);
            self.preview_elapsed = Some(elapsed);
            true
        } else {
            if let Some(elapsed) = self.preview_buffering.take() {
                if self.auto {
                    self.last_step = Instant::now() - Duration::from_secs_f64(elapsed);
                }
            }
            false
        }
    }
}
