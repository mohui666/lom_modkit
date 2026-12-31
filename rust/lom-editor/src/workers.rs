//! Bounded process-wide workers shared across tabs. Image decoders have their
//! own capacity so a directory of large pictures cannot starve editor checks.
use eframe::egui;
use std::{
    io,
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc, Arc, Mutex, OnceLock,
    },
    thread,
    time::Duration,
};

type Job = Box<dyn FnOnce() + Send>;
struct Queue {
    tx: mpsc::SyncSender<Job>,
    available: Arc<AtomicUsize>,
}

// Reserve capacity before moving a cache out of the editor. Return it at
// dispatch, so running work does not count against the waiting queue.
struct Permit(Arc<AtomicUsize>);
impl Drop for Permit {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}
impl Queue {
    fn new(capacity: usize) -> (Self, mpsc::Receiver<Job>) {
        let (tx, rx) = mpsc::sync_channel(capacity);
        (
            Self {
                tx,
                available: Arc::new(AtomicUsize::new(capacity)),
            },
            rx,
        )
    }

    fn reserve(&self, ctx: &egui::Context) -> Option<Permit> {
        if self
            .available
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |free| {
                free.checked_sub(1)
            })
            .is_err()
        {
            ctx.request_repaint_after(Duration::from_millis(16));
            return None;
        }
        Some(Permit(Arc::clone(&self.available)))
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Lane {
    Analysis,
    Images,
}

fn start(name: &str, count: usize, capacity: usize) -> io::Result<Queue> {
    let (tx, rx) = Queue::new(capacity);
    let rx = Arc::new(Mutex::new(rx));
    for i in 0..count {
        let rx = Arc::clone(&rx);
        thread::Builder::new()
            .name(format!("lom-{name}-{i}"))
            .spawn(move || loop {
                // Release the receiver lock before starting expensive work.
                let job = rx.lock().unwrap_or_else(|e| e.into_inner()).recv();
                let Ok(job) = job else { break };
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).is_err() {
                    log::error!("editor worker task panicked");
                }
            })?;
    }
    Ok(tx)
}

impl Lane {
    fn queue(self) -> io::Result<&'static Queue> {
        static CPU: OnceLock<io::Result<Queue>> = OnceLock::new();
        static MEDIA: OnceLock<io::Result<Queue>> = OnceLock::new();
        let (cell, name, max) = match self {
            Self::Analysis => (&CPU, "analysis", 2),
            Self::Images => (&MEDIA, "image", 2),
        };
        cell.get_or_init(|| {
            let threads =
                thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, max));
            start(name, threads, 8)
        })
        .as_ref()
        .map_err(|e| io::Error::new(e.kind(), e.to_string()))
    }

    /// None means busy. Never wait on the frame thread, including on retries.
    pub(crate) fn submit<T: Send + 'static>(
        self,
        ctx: &egui::Context,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> io::Result<Option<Task<T>>> {
        self.submit_with(ctx, || work)
    }

    pub(crate) fn submit_with<T: Send + 'static, F: FnOnce() -> T + Send + 'static>(
        self,
        ctx: &egui::Context,
        prepare: impl FnOnce() -> F,
    ) -> io::Result<Option<Task<T>>> {
        submit(self.queue()?, ctx, prepare)
    }
}

pub(crate) struct Task<T> {
    result: mpsc::Receiver<T>,
    _alive: Arc<()>,
}

impl<T> Task<T> {
    pub(crate) fn try_recv(&self) -> Result<T, mpsc::TryRecvError> {
        self.result.try_recv()
    }
}

fn submit<T: Send + 'static, F: FnOnce() -> T + Send + 'static>(
    queue: &Queue,
    ctx: &egui::Context,
    prepare: impl FnOnce() -> F,
) -> io::Result<Option<Task<T>>> {
    let Some(permit) = queue.reserve(ctx) else {
        return Ok(None);
    };
    let work = prepare();
    let (tx, result) = mpsc::channel();
    let alive = Arc::new(());
    let pending = Arc::downgrade(&alive);
    let repaint = ctx.clone();
    let job = Box::new(move || {
        drop(permit);
        if pending.strong_count() == 0 {
            return; // tab closed or superseded before dispatch
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
        match result {
            Ok(value) => {
                if tx.send(value).is_ok() {
                    repaint.request_repaint();
                }
            }
            Err(panic) => {
                drop(tx);
                repaint.request_repaint();
                std::panic::resume_unwind(panic);
            }
        }
    });
    queue
        .tx
        .try_send(job)
        .map_err(|_| io::Error::other("editor workers stopped"))?;
    Ok(Some(Task {
        result,
        _alive: alive,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_queue_never_blocks_and_abandoned_jobs_are_skipped() {
        let ctx = egui::Context::default();
        let (tx, rx) = Queue::new(1);
        let (ran, probe) = mpsc::channel();
        let task = submit(&tx, &ctx, || move || ran.send(())).unwrap().unwrap();
        let mut cache = Some(2);
        assert!(submit(&tx, &ctx, || {
            let input = cache.take();
            move || input
        })
        .unwrap()
        .is_none());
        assert_eq!(cache, Some(2), "busy queues must not consume the input");
        drop(task);
        rx.try_recv().unwrap()();
        assert_eq!(probe.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        let task = submit(&tx, &ctx, || || 42).unwrap().unwrap();
        rx.try_recv().unwrap()();
        assert_eq!(task.try_recv(), Ok(42));
    }

    #[test]
    fn workers_execute_concurrently_and_reuse_threads() {
        let queue = start("test", 2, 4).unwrap();
        let (started, names) = mpsc::channel();
        let limit = Duration::from_secs(5);
        let mut waits = vec![];
        for _ in 0..2 {
            let (release, wait) = mpsc::channel();
            waits.push(release);
            let started = started.clone();
            assert!(queue
                .tx
                .send(Box::new(move || {
                    started.send(thread::current().id()).unwrap();
                    wait.recv_timeout(limit).unwrap();
                }))
                .is_ok());
        }
        let a = names.recv_timeout(limit).unwrap();
        let b = names.recv_timeout(limit).unwrap();
        assert_ne!(a, b);
        for release in waits {
            release.send(()).unwrap();
        }
        let task = submit(&queue, &egui::Context::default(), || {
            || thread::current().id()
        })
        .unwrap()
        .unwrap();
        assert!([a, b].contains(&task.result.recv_timeout(limit).unwrap()));
    }
}
