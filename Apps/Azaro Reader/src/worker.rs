//! Renders page bands and thumbnails on a second thread, so scrolling never waits for a page.
//! The thread opens its own copy of a PDF because `Document` is not thread safe (Rc, RefCell).
//! HTML is read only after layout, so both threads share one copy and its memory is paid once.

use crate::annot::Annot;
use crate::document::Document;
use crate::html::HtmlDoc;
use crate::render;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;
use tiny_skia::Pixmap;

pub fn is_html_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".html") || lower.ends_with(".htm")
}

pub struct Job {
    /// the viewer's own copy when the file is HTML, None for a PDF
    pub html: Option<Arc<HtmlDoc>>,
    /// which load of the file this is for; a new number makes the thread reopen it (after a save)
    pub load: u64,
    /// results from an older generation are thrown away (edits, zoom, another file)
    pub generation: u64,
    pub path: String,
    pub page: usize,
    pub scale: f64,
    pub x0: i32,
    pub y0: i32,
    pub w: u32,
    pub h: u32,
    /// unsaved edits on this page; turned into appearances on the thread since those hold Rc
    pub annots: Vec<Annot>,
    pub thumb: bool,
}

/// None means the thread could not draw it, the caller tries on its own copy.
pub type Done = (Job, Option<Pixmap>);

pub struct Worker {
    tx: Sender<Job>,
    rx: Receiver<Done>,
    busy: bool,
}

impl Worker {
    pub fn start(wake: impl Fn() + Send + 'static) -> Worker {
        let (tx, jobs) = channel::<Job>();
        let (done, rx) = channel::<Done>();
        std::thread::spawn(move || {
            let mut doc: Option<(u64, Document)> = None;
            loop {
                let job = match jobs.recv_timeout(Duration::from_secs(5)) {
                    Ok(job) => job,
                    // nothing to draw for a while: give the copy's memory back, reopening is off screen anyway
                    Err(RecvTimeoutError::Timeout) => {
                        doc = None;
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                let pm = if let Some(html) = &job.html {
                    doc = None;
                    html.render_region(job.page, job.scale, job.x0, job.y0, job.w, job.h)
                } else {
                    if doc.as_ref().map(|d| d.0) != Some(job.load) {
                        doc = catch_unwind(|| Document::open(&job.path)).ok().and_then(Result::ok).map(|d| (job.load, d));
                    }
                    doc.as_ref().and_then(|(_, pdf)| {
                        let extra: Vec<_> = job.annots.iter().map(|a| a.appearance()).collect();
                        render_safe(pdf, job.page, job.scale, job.x0, job.y0, job.w, job.h, &extra)
                    })
                };
                if done.send((job, pm)).is_err() {
                    break;
                }
                wake();
            }
        });
        Worker { tx, rx, busy: false }
    }

    /// One job at a time, so a fast scroll never queues up pages that are already gone.
    pub fn idle(&self) -> bool {
        !self.busy
    }

    pub fn send(&mut self, job: Job) {
        self.busy = self.tx.send(job).is_ok();
    }

    pub fn take(&mut self) -> Option<Done> {
        let d = self.rx.try_recv().ok();
        if d.is_some() {
            self.busy = false;
        }
        d
    }
}

pub fn render_safe(d: &Document, page: usize, s: f64, x0: i32, y0: i32, w: u32, h: u32, extra: &[render::Appearance]) -> Option<Pixmap> {
    catch_unwind(AssertUnwindSafe(|| d.page(page).and_then(|p| render::render_region(d, &p, s, x0, y0, w, h, extra)))).ok().flatten()
}
