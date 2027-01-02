// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The one thread that owns the painter: a GPU context stays where it was
//! made.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use kernkraft_fs::Progress;
use kernkraft_pdf_engine::WireError;
use kernkraft_scene::{Backend, CpuReason, Layer, Painter, PainterOptions, Pixels, Rect};
use serde_json::{json, Value};

/// How often a waiting request looks whether it was cancelled.
const CANCEL_LOOK: Duration = Duration::from_millis(10);

type Task = Box<dyn FnOnce(&mut Painter) + Send>;

struct Stop(Arc<AtomicBool>);

impl Progress for Stop {
    fn report(&self, _done: u64, _total: u64, _stage: &str) {}

    fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

pub struct PaintThread {
    state_dir: PathBuf,
    cache_bytes: usize,
    tasks: Mutex<Option<Sender<Task>>>,
}

fn stopped() -> WireError {
    WireError::new("Painter", "the painting thread has stopped")
}

impl PaintThread {
    pub fn new(state_dir: PathBuf, cache_bytes: usize) -> PaintThread {
        PaintThread {
            state_dir,
            cache_bytes,
            tasks: Mutex::new(None),
        }
    }

    /// The channel to the thread, which starts with its painter on first use.
    /// A thread that panicked is let go, so the next paint starts another.
    fn lost(&self) -> WireError {
        *self.tasks.lock().unwrap_or_else(PoisonError::into_inner) = None;
        stopped()
    }

    fn sender(&self) -> Result<Sender<Task>, WireError> {
        let mut held = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(sender) = held.as_ref() {
            return Ok(sender.clone());
        }
        let (sender, tasks) = mpsc::channel::<Task>();
        let options = PainterOptions {
            state_dir: self.state_dir.clone(),
            cache_bytes: self.cache_bytes,
            allow_software_gpu: false,
        };
        thread::Builder::new()
            .name("kern-slides-painter".to_owned())
            .spawn(move || {
                let mut painter = Painter::new(options);
                for task in tasks {
                    task(&mut painter);
                }
            })
            .map_err(|e| WireError::new("Painter", e.to_string()))?;
        *held = Some(sender.clone());
        Ok(sender)
    }

    /// Stops the thread, so that the next use makes a painter anew.
    pub fn restart(&mut self, cache_bytes: usize) {
        self.cache_bytes = cache_bytes;
        *self.tasks.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    fn run<R: Send + 'static>(
        &self,
        task: impl FnOnce(&mut Painter) -> R + Send + 'static,
        cancelled: &dyn Progress,
        stop: &AtomicBool,
    ) -> Result<R, WireError> {
        let (answer, waiting) = mpsc::channel();
        self.sender()?
            .send(Box::new(move |painter| {
                // Nobody waits any more only when the request was dropped.
                let _ = answer.send(task(painter));
            }))
            .map_err(|_| self.lost())?;
        loop {
            match waiting.recv_timeout(CANCEL_LOOK) {
                Ok(answer) => return Ok(answer),
                Err(RecvTimeoutError::Timeout) => {
                    if cancelled.is_cancelled() {
                        stop.store(true, Ordering::Relaxed);
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return Err(self.lost()),
            }
        }
    }

    /// The device painting, and why the processor where it is.
    pub fn backend(&self) -> Result<Value, WireError> {
        self.run(
            |painter| backend(painter.backend()),
            &kernkraft_fs::NoProgress,
            &AtomicBool::new(false),
        )
    }

    pub fn try_gpu_again(&self) -> Result<Value, WireError> {
        self.run(
            |painter| backend(painter.try_gpu_again()),
            &kernkraft_fs::NoProgress,
            &AtomicBool::new(false),
        )
    }

    /// Paints one layer, or the part of it in `area`.
    pub fn paint(
        &self,
        layer: Layer,
        scale: f64,
        area: Option<Rect>,
        cancelled: &dyn Progress,
    ) -> Result<(Pixels, Value), WireError> {
        let stop = Arc::new(AtomicBool::new(cancelled.is_cancelled()));
        let flag = Stop(stop.clone());
        self.run(
            move |painter| {
                let mut pixels = Pixels::default();
                painter
                    .paint(&[layer], scale, area, &mut pixels, &flag)
                    .map(|()| (pixels, backend(painter.backend())))
            },
            cancelled,
            &stop,
        )?
        .map_err(|error| {
            let kind = if stop.load(Ordering::Relaxed) {
                "Cancelled"
            } else {
                "Scene"
            };
            WireError::new(kind, error.to_string())
        })
    }
}

fn backend(backend: &Backend) -> Value {
    match backend {
        Backend::Gpu { api, chip } => {
            let api = match api {
                kernkraft_scene::Api::OpenGlEs => "opengl",
                kernkraft_scene::Api::Vulkan { .. } => "vulkan",
            };
            json!({ "gpu": true, "api": api, "chip": chip })
        }
        Backend::Cpu(reason) => {
            let (why, detail) = match reason {
                CpuReason::NoGpu(detail) => ("NoGpu", detail.as_str()),
                CpuReason::SoftwareGpu(detail) => ("SoftwareGpu", detail.as_str()),
                CpuReason::AfterCrash(detail) => ("AfterCrash", detail.as_str()),
                CpuReason::Lost(detail) => ("Lost", detail.as_str()),
            };
            json!({ "gpu": false, "reason": why, "detail": detail })
        }
    }
}
