//! Startup validation is shared by the tabs restored during the first frame.
//! Only the UI polls the receiver. Workers never lock this state or mutate a view.
use super::*;
use crate::workers::{Lane, Task};
use anyhow::{Context, Result};
use std::sync::{mpsc::TryRecvError, Mutex};

type Reply<T> = Result<T, String>;
pub(super) type PictureIndex = (PathBuf, Arc<Value>);

enum State<T> {
    Waiting,
    Reading(Task<Reply<T>>),
    Ready(Reply<T>),
}

#[derive(Clone)]
pub(super) struct Pending<T> {
    path: PathBuf,
    read: fn(&Path) -> Result<T>,
    state: Arc<Mutex<State<T>>>,
}

impl<T: Clone + Send + 'static> Pending<T> {
    fn new(ctx: &egui::Context, path: PathBuf, read: fn(&Path) -> Result<T>) -> Self {
        let pending = Self {
            path,
            read,
            state: Arc::new(Mutex::new(State::Waiting)),
        };
        let _ = pending.poll(ctx);
        pending
    }

    fn poll(&self, ctx: &egui::Context) -> Option<Reply<T>> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match &*state {
            State::Waiting => {
                let path = self.path.clone();
                let read = self.read;
                *state = match Lane::Images
                    .submit(ctx, move || read(&path).map_err(crate::error_ui::capture))
                {
                    Ok(None) => return None, // retry on next repaint
                    Ok(Some(task)) => State::Reading(task),
                    Err(error) => State::Ready(Err(crate::error_ui::capture(error))),
                };
            }
            State::Reading(task) => {
                *state = match task.try_recv() {
                    Err(TryRecvError::Empty) => return None,
                    Err(TryRecvError::Disconnected) => {
                        State::Ready(Err("预览素材库读取中断".into()))
                    }
                    Ok(reply) => State::Ready(reply),
                };
            }
            State::Ready(_) => {}
        }
        match &*state {
            State::Ready(value) => Some(value.clone()),
            _ => None,
        }
    }
}

impl Preview {
    pub(crate) fn interactive(ctx: &egui::Context, path: Option<PathBuf>) -> Self {
        let mut view = Self::with_effect_library(None, None);
        let effects = effects::root();
        if effects.join("current.json").try_exists().unwrap_or(true) {
            view.open_effects = Some(Pending::new(ctx, effects, |root| {
                Ok(effects::Library::current_at(root)?.map(Arc::new))
            }));
        }
        view.open_images = path.map(|path| {
            Pending::new(ctx, path, |path| {
                Self::read_library(path)
                    .with_context(|| format!("无法载入上次选择的预览素材库：{}", path.display()))
            })
        });
        view
    }

    pub(crate) fn poll_libraries(&mut self, ctx: &egui::Context) -> Result<(), String> {
        if let Some(result) = self.open_effects.as_ref().and_then(|job| job.poll(ctx)) {
            self.open_effects = None;
            match result {
                Ok(library) => {
                    self.effect_library = library;
                    self.simulation = None;
                    self.simulation_cache = simulation::Cache::default();
                }
                Err(error) => self.effect_library_error = Some(error),
            }
        }
        if let Some(result) = self.open_images.as_ref().and_then(|job| job.poll(ctx)) {
            self.open_images = None;
            let (root, mapping) = result?;
            self.use_library(root, mapping);
        }
        Ok(())
    }
}
