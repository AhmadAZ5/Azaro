//! A page with scripts on a thread of its own: it takes clicks and keys, runs the scripts, lays
//! the page out again and leaves the result for the window to pick up. The window never waits.

use super::dom::{DOC, Dom, Id, WINDOW, snap};
use super::interp::{Ab, Interp, Limits, R};
use super::web::{STORAGE_MAX, Scroll, Web};
use super::{STACK, num_str};
use crate::html::live::{View, layout};
use crate::html::{Fonts, HtmlDoc, load_fonts};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Bigger files are shown without their scripts.
pub const SRC_MAX: usize = 2 << 20;
/// Typing writes storage on every key; the file is written once it has been quiet this long.
const SAVE_AFTER: Duration = Duration::from_millis(400);

/// Called when there is news, so that the window wakes up.
pub type Wake = Arc<Mutex<Option<Box<dyn Fn() + Send>>>>;

pub enum Input {
    Click(Id),
    /// how far along its track a slider was dragged, and whether the button was let go
    Slide(Id, f32, bool),
    /// a key by its JavaScript name; `true` with Ctrl
    Key(String, bool),
    /// pasted text
    Text(String),
    Blur,
    /// go to a place in the page, as Back or a link from outside does
    Hash(String),
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Focus {
    #[default]
    None,
    /// a button or the like: Enter and Space belong to it
    Control,
    /// a slider or list: the arrow keys as well
    Arrows,
    /// a text field: every key
    Text,
}

/// What changed since the window last looked.
#[derive(Default)]
pub struct News {
    pub doc: Option<Arc<HtmlDoc>>,
    /// page and place on it to show
    pub scroll: Option<(usize, f64)>,
    pub notice: Option<String>,
    /// a link to somewhere else that was clicked
    pub link: Option<String>,
    /// the scripts did not start, show the file without them
    pub failed: bool,
    pub hash: String,
    pub focus: Focus,
}

struct Shared {
    news: Mutex<News>,
    ready: Condvar,
    wake: Wake,
}

impl Shared {
    fn tell(&self, f: impl FnOnce(&mut News)) {
        if let Ok(mut n) = self.news.lock() {
            f(&mut n);
        }
        self.ready.notify_all();
        if let Some(w) = self.wake.lock().ok().as_ref().and_then(|w| w.as_ref()) {
            w();
        }
    }
}

pub struct Live {
    tx: Option<Sender<Input>>,
    shared: Arc<Shared>,
    cancel: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Live {
    fn drop(&mut self) {
        // a script in the middle of something stops at its next check
        self.cancel.store(true, Ordering::Relaxed);
        self.tx = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// True for a file whose own scripts can run here.
pub fn has_script(src: &str) -> bool {
    src.len() <= SRC_MAX
        && crate::html::find_ci(src, "<script").is_some()
        // the Zwake metrics page has its own drawing and needs no scripts
        && !src.contains("<title>Zwake metrics</title>")
        && !scripts(&Dom::from_html(src)).is_empty()
}

/// Sources of the scripts written in the page, in order. Scripts in other files are not loaded.
fn scripts(dom: &Dom) -> Vec<String> {
    dom.all(DOC)
        .into_iter()
        .filter(|&n| {
            let n = dom.n(n);
            let kind = n.attr("type").unwrap_or("").trim().to_ascii_lowercase();
            &*n.tag == "script" && n.attr("src").is_none() && matches!(&*kind, "" | "text/javascript" | "application/javascript")
        })
        .map(|n| dom.text_content(n))
        .filter(|s| !s.trim().is_empty())
        .collect()
}

/// Where the page at `path` keeps its localStorage.
pub fn store_path(path: &str) -> Option<PathBuf> {
    let key = path.to_lowercase().replace('/', "\\").bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    let dir = crate::platform::config_dir()?.join("pages");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join(format!("{key:016x}.txt")))
}

/// Pairs of texts, each after its length in bytes: `3:key5:value`.
fn read_store(b: &str) -> Vec<(String, String)> {
    let mut rest = b;
    let mut one = || {
        let (n, r) = rest.split_once(':')?;
        let n = n.parse::<usize>().ok()?;
        let s = r.get(..n)?.to_string();
        rest = &r[n..];
        Some(s)
    };
    std::iter::from_fn(|| Some((one()?, one()?))).collect()
}

fn write_store(path: &PathBuf, list: &[(String, String)]) -> std::io::Result<()> {
    let s: String = list.iter().map(|(k, v)| format!("{}:{k}{}:{v}", k.len(), v.len())).collect();
    // written next to it first, so a crash never leaves half a file
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, s)?;
    std::fs::rename(&tmp, path)
}

/// Starts the page. `store` is the file its localStorage lives in.
pub fn start(src: String, hash: String, store: Option<PathBuf>, wake: Wake) -> std::io::Result<Live> {
    let (tx, rx) = channel();
    let shared = Arc::new(Shared { news: Mutex::default(), ready: Condvar::new(), wake });
    let cancel = Arc::new(AtomicBool::new(false));
    let (s, c) = (shared.clone(), cancel.clone());
    let thread = std::thread::Builder::new().name("page".into()).stack_size(STACK).spawn(move || {
        let news = s.clone();
        // a fault in here must not take the reader down
        let run = std::panic::AssertUnwindSafe(move || run(src, hash, store, rx, s, c));
        if std::panic::catch_unwind(run).is_err() {
            news.tell(|n| {
                n.notice = Some("the page's script stopped: internal error".into());
                n.failed = n.doc.is_none();
                n.focus = Focus::None;
            });
        }
    })?;
    Ok(Live { tx: Some(tx), shared, cancel, thread: Some(thread) })
}

impl Live {
    pub fn send(&self, i: Input) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(i);
        }
    }

    pub fn take(&self) -> News {
        // the place and the focus stay known after the rest was taken
        self.shared.news.lock().map(|mut n| { let left = News { hash: n.hash.clone(), focus: n.focus, ..Default::default() }; std::mem::replace(&mut *n, left) }).unwrap_or_default()
    }

    pub fn put_back(&self, news: News) {
        self.shared.tell(|n| *n = news);
    }

    /// Waits for the first picture or the first failure, but not longer than `t`.
    pub fn wait(&self, t: Duration) {
        if let Ok(n) = self.shared.news.lock() {
            let _ = self.shared.ready.wait_timeout_while(n, t, |n| n.doc.is_none() && !n.failed);
        }
    }
}

struct Page {
    it: Interp,
    src: String,
    view: View,
    /// value of the field when it got the focus, to know whether it changed
    before: String,
    link: Option<String>,
}

fn run(src: String, hash: String, store: Option<PathBuf>, rx: Receiver<Input>, shared: Arc<Shared>, cancel: Arc<AtomicBool>) {
    let storage = store.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).filter(|s| s.len() <= STORAGE_MAX * 2).map(|s| read_store(&s)).unwrap_or_default();
    let mut fonts = load_fonts();
    let web = Web { storage, hash, ..Default::default() };
    let mut p = Page { it: Interp::new(&src, web, Limits::default(), cancel.clone()), src, view: View::default(), before: String::new(), link: None };
    if let Err(e) = p.load() {
        if !cancel.load(Ordering::Relaxed) {
            shared.tell(|n| {
                n.notice = Some(format!("shown without its scripts: {e}"));
                n.failed = true;
            });
        }
        return;
    }
    let mut shown = u64::MAX;
    let mut save_at: Option<Instant> = None;
    loop {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        p.publish(&mut fonts, &mut shown, &shared);
        if std::mem::take(&mut p.it.web.storage_changed) {
            save_at = Some(Instant::now() + SAVE_AFTER);
        }
        if save_at.is_some_and(|t| t <= Instant::now()) {
            p.save(&store, &shared);
            save_at = None;
        }
        let timer = p.it.web.timers.iter().map(|t| t.due).min();
        let due = [timer, save_at].into_iter().flatten().min();
        let first = match due {
            Some(t) => rx.recv_timeout(t.saturating_duration_since(Instant::now())),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let mut batch: Vec<Input> = match first {
            Ok(i) => vec![i],
            Err(RecvTimeoutError::Timeout) => vec![],
            Err(RecvTimeoutError::Disconnected) => break,
        };
        batch.extend(rx.try_iter());
        for i in 0..batch.len() {
            // of a quick drag only the newest place matters
            if let (Input::Slide(a, _, false), Some(Input::Slide(b, ..))) = (&batch[i], batch.get(i + 1)) {
                if a == b {
                    continue;
                }
            }
            p.input(&batch[i]);
        }
        p.timers();
    }
    if save_at.is_some() || p.it.web.storage_changed {
        p.save(&store, &shared);
    }
}

impl Page {
    fn load(&mut self) -> Result<(), String> {
        let list = scripts(&self.it.dom);
        for n in self.it.dom.all(DOC) {
            if &*self.it.dom.n(n).tag == "title" {
                self.it.web.title = self.it.dom.text_content(n).trim().to_string();
                break;
            }
        }
        for s in list {
            self.it.run(&s)?;
            self.it.dom.refresh_css();
        }
        let r = self.it.enter(|it| {
            it.fire_named(DOC, "DOMContentLoaded", true)?;
            it.fire_named(WINDOW, "load", false)
        });
        r.map(drop).map_err(|e| self.it.describe(e))?;
        self.it.web.scroll = self.it.dom.by_id(self.it.web.hash.trim_start_matches('#')).map(Scroll::To);
        Ok(())
    }

    /// Runs what one input sets off. A script that passes a limit stops, the page stays.
    fn act(&mut self, f: impl FnOnce(&mut Interp) -> R<()>) {
        let r = self.it.enter(|it| {
            f(it)?;
            // a script may keep changing the place, so this ends after a few rounds
            for _ in 0..10 {
                if !std::mem::take(&mut it.web.hash_changed) {
                    break;
                }
                it.fire_named(WINDOW, "hashchange", false)?;
            }
            Ok(())
        });
        if let Err(e) = r {
            let stop = matches!(e, Ab::Stop(_));
            let s = self.it.describe(e);
            self.it.web.notices.push(if stop { format!("script stopped: {s}") } else { format!("script error: {s}") });
        }
        self.it.dom.refresh_css();
    }

    fn timers(&mut self) {
        if self.it.web.timers.iter().any(|t| t.due <= Instant::now()) {
            let n = self.it.web.notices.len();
            self.act(Interp::run_timers);
            if self.it.web.notices[n..].iter().any(|s| s.starts_with("script stopped")) {
                // it would hang again at every beat
                self.it.web.timers.clear();
            }
        }
    }

    fn save(&mut self, store: &Option<PathBuf>, shared: &Shared) {
        if let Some(p) = store {
            if let Err(e) = write_store(p, &self.it.web.storage) {
                shared.tell(|n| n.notice = Some(format!("the page's answers could not be saved: {e}")));
            }
        }
        self.it.web.storage_changed = false;
    }

    fn publish(&mut self, fonts: &mut Fonts, shown: &mut u64, shared: &Shared) {
        let web = &mut self.it.web;
        let notice = web.notices.drain(..).next_back();
        let link = self.link.take();
        self.view.focus = web.focus.filter(|&f| self.it.dom.contains(DOC, f));
        let scroll = web.scroll.take();
        let mut place = None;
        let mut doc = None;
        if self.it.dom.version != *shown || scroll.is_some() {
            *shown = self.it.dom.version;
            let s = layout(&self.it.dom, self.view, fonts);
            place = scroll.and_then(|s2| match s2 {
                Scroll::To(n) => s.rects.get(&n).map(|r| s.place(r[1])),
                Scroll::Top(y) => Some(s.place(y.max(0.0))),
            });
            let mut d = s.doc;
            d.title = self.it.web.title.clone();
            self.it.web.rects = s.rects;
            doc = Some(Arc::new(d));
        }
        let focus = self.view.focus.map_or(Focus::None, |n| self.focus_kind(n));
        let hash = self.it.web.hash.clone();
        shared.tell(|n| {
            n.doc = doc.or(n.doc.take());
            n.scroll = place.or(n.scroll.take());
            n.notice = notice.or(n.notice.take());
            n.link = link.or(n.link.take());
            n.hash = hash;
            n.focus = focus;
        });
    }

    fn focus_kind(&self, n: Id) -> Focus {
        let e = self.it.dom.n(n);
        match &*e.tag {
            "textarea" => Focus::Text,
            "select" => Focus::Arrows,
            "input" => match e.attr("type").unwrap_or("text") {
                "range" => Focus::Arrows,
                "checkbox" | "radio" | "button" | "submit" | "reset" | "color" | "file" => Focus::Control,
                _ => Focus::Text,
            },
            _ => Focus::Control,
        }
    }

    fn usable(&self, n: Id) -> bool {
        (n as usize) < self.it.dom.nodes.len() && self.it.dom.contains(DOC, n) && self.it.dom.n(n).attr("disabled").is_none()
    }

    /// Changes what is drawn although the tree stayed the same.
    fn touch(&mut self) {
        self.it.dom.version += 1;
    }

    fn input(&mut self, i: &Input) {
        match i {
            Input::Click(n) if self.usable(*n) => self.click(*n),
            Input::Slide(n, at, done) if self.usable(*n) => {
                let (n, at, done) = (*n, *at as f64, *done);
                let (lo, hi, step) = self.it.dom.range(n);
                self.focus(Some(n));
                self.set_value(n, &num_str(snap(lo + (hi - lo) * at.clamp(0.0, 1.0), lo, hi, step)), done);
            }
            Input::Key(k, ctrl) => self.key(k, *ctrl),
            Input::Text(s) => {
                let s: String = s.replace("\r\n", "\n").chars().take(100_000).collect();
                self.insert(&s);
            }
            Input::Blur => self.focus(None),
            Input::Hash(h) => {
                let h = h.clone();
                self.act(|it| {
                    it.go(&h);
                    if it.web.scroll.is_none() {
                        it.web.scroll = it.dom.by_id(h.trim_start_matches('#')).map(Scroll::To);
                    }
                    Ok(())
                });
            }
            _ => {}
        }
    }

    /// Sets a control as a person would: `input` now, `change` when they are done.
    fn set_value(&mut self, n: Id, v: &str, done: bool) {
        let old = self.it.dom.value(n);
        if old != v {
            self.it.dom.m(n).value = Some(v.to_string());
            self.act(|it| it.fire_named(n, "input", true).map(drop));
        }
        if done && self.before != v {
            self.before = v.to_string();
            self.act(|it| it.fire_named(n, "change", true).map(drop));
        }
    }

    fn focus(&mut self, to: Option<Id>) {
        let old = self.it.web.focus;
        if old == to {
            return;
        }
        if let Some(o) = old.filter(|&o| self.usable(o) && self.focus_kind(o) == Focus::Text) {
            let v = self.it.dom.value(o);
            self.set_value(o, &v, true);
        }
        self.act(|it| it.set_focus(to));
        self.view.open = None;
        let now = self.it.web.focus;
        self.before = now.map(|n| self.it.dom.value(n)).unwrap_or_default();
        self.view.caret = self.before.chars().count();
        self.touch();
    }

    fn click(&mut self, n: Id) {
        let tag = self.it.dom.n(n).tag.clone();
        // a row of an open list
        if &*tag == "option" {
            let Some(s) = self.view.open.take() else { return };
            let at = self.it.dom.options(s).iter().position(|&o| o == n);
            self.choose(s, at);
            return;
        }
        let was_open = self.view.open.take();
        if was_open.is_some() {
            self.touch();
        }
        // the focus goes to the nearest thing that can take it
        let mut at = Some(n);
        while let Some(k) = at {
            let e = self.it.dom.n(k);
            if matches!(&*e.tag, "input" | "textarea" | "select" | "button") || e.attr("tabindex").is_some() {
                break;
            }
            at = e.parent;
        }
        self.focus(at);
        let was = self.it.web.focus;
        let mut link = None;
        self.act(|it| {
            link = it.click(n)?;
            Ok(())
        });
        if let Some(h) = link {
            // an address put together by a script could carry the answers away in it
            let known = self.src.contains(&h) || self.src.contains(&h.replace('&', "&amp;"));
            if known {
                self.link = Some(h);
            } else {
                self.it.web.notices.push("that link is made by a script, so it was not opened".into());
            }
        }
        // a click on a label moves the focus after the fact
        if self.it.web.focus != was {
            self.before = self.it.web.focus.map(|n| self.it.dom.value(n)).unwrap_or_default();
            self.view.caret = self.before.chars().count();
        }
        let list = self.it.web.focus.filter(|&f| &*self.it.dom.n(f).tag == "select" && was_open != Some(f));
        if let Some(f) = list.filter(|&f| f == n || self.it.web.focus != was) {
            self.view.open = Some(f);
            self.touch();
        }
    }

    fn choose(&mut self, s: Id, at: Option<usize>) {
        let changed = self.it.dom.selected(s) != at;
        self.it.dom.select(s, at);
        self.touch();
        if changed {
            self.act(|it| {
                it.fire_named(s, "input", true)?;
                it.fire_named(s, "change", true).map(drop)
            });
        }
    }

    /// Puts text at the caret of the field in focus.
    fn insert(&mut self, s: &str) {
        let Some(n) = self.it.web.focus.filter(|&n| self.usable(n) && self.focus_kind(n) == Focus::Text) else { return };
        let e = self.it.dom.n(n);
        if e.attr("readonly").is_some() {
            return;
        }
        let kind = e.attr("type").unwrap_or("text").to_string();
        let max = e.attr("maxlength").and_then(|m| m.parse::<usize>().ok()).unwrap_or(200_000);
        let one_line = &*e.tag != "textarea";
        let mut v: Vec<char> = self.it.dom.value(n).chars().collect();
        let room = max.saturating_sub(v.len());
        let s: Vec<char> = s
            .chars()
            .filter(|c| !(one_line && *c == '\n') && (!c.is_control() || *c == '\n' || *c == '\t'))
            .filter(|c| kind != "number" || c.is_ascii_digit() || "+-.eE".contains(*c))
            .take(room)
            .collect();
        let at = self.view.caret.min(v.len());
        self.view.caret = at + s.len();
        v.splice(at..at, s);
        self.set_value(n, &v.into_iter().collect::<String>(), false);
        self.touch();
    }

    fn key(&mut self, k: &str, ctrl: bool) {
        let Some(n) = self.it.web.focus.filter(|&n| self.usable(n)) else { return };
        let mut go = true;
        let name = k.to_string();
        self.act(|it| {
            go = it.fire_key(n, "keydown", &name, ctrl)?;
            Ok(())
        });
        if go && self.it.web.focus == Some(n) && self.usable(n) {
            self.key_default(n, k, ctrl);
        }
        if self.usable(n) {
            self.act(|it| it.fire_key(n, "keyup", &name, ctrl).map(drop));
        }
    }

    fn key_default(&mut self, n: Id, k: &str, ctrl: bool) {
        let kind = self.focus_kind(n);
        let tag = self.it.dom.n(n).tag.clone();
        match (kind, k) {
            (_, "Tab") => {
                let all: Vec<Id> = self.it.dom.all(DOC).into_iter().filter(|&e| {
                    let t = self.it.dom.n(e);
                    // only what is on the page can take the focus
                    self.it.web.rects.contains_key(&e) && t.attr("disabled").is_none() && (matches!(&*t.tag, "input" | "textarea" | "select" | "button") || t.attr("tabindex").is_some_and(|v| v != "-1"))
                }).collect();
                let i = all.iter().position(|&e| e == n).map_or(0, |i| (i + 1) % all.len());
                let to = all.get(i).copied();
                self.focus(to);
                if let Some(r) = to.and_then(|t| self.it.web.rects.get(&t)) {
                    // only follow it when it is somewhere else
                    if self.it.web.rects.get(&n).is_some_and(|o| (o[1] - r[1]).abs() > 500.0) {
                        self.it.web.scroll = to.map(Scroll::To);
                    }
                }
            }
            (Focus::Text, _) => {
                let v: Vec<char> = self.it.dom.value(n).chars().collect();
                let at = self.view.caret.min(v.len());
                let line = v[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                let word = |mut i: usize, back: bool| {
                    // to the next start or end of a word
                    let get = |i: usize| if back { i.checked_sub(1).and_then(|i| v.get(i)) } else { v.get(i) };
                    for space in [true, false] {
                        while get(i).is_some_and(|c| c.is_whitespace() == space) {
                            i = if back { i - 1 } else { i + 1 };
                        }
                    }
                    i
                };
                let cut = |a: usize, b: usize| v[..a].iter().chain(&v[b..]).collect::<String>();
                let mut to = at;
                let mut new = None;
                match k {
                    "ArrowLeft" if ctrl => to = word(at, true),
                    "ArrowRight" if ctrl => to = word(at, false),
                    "ArrowLeft" => to = at.saturating_sub(1),
                    "ArrowRight" => to = (at + 1).min(v.len()),
                    "Home" => to = if ctrl { 0 } else { line },
                    "End" => to = if ctrl { v.len() } else { v[at..].iter().position(|&c| c == '\n').map_or(v.len(), |p| at + p) },
                    "ArrowUp" => {
                        let up = v[..line.saturating_sub(1)].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                        to = if line == 0 { 0 } else { (up + at - line).min(line - 1) };
                    }
                    "ArrowDown" => {
                        let down = v[at..].iter().position(|&c| c == '\n').map(|p| at + p + 1);
                        to = down.map_or(v.len(), |d| (d + at - line).min(v[d..].iter().position(|&c| c == '\n').map_or(v.len(), |p| d + p)));
                    }
                    "Backspace" if at > 0 => {
                        to = if ctrl { word(at, true) } else { at - 1 };
                        new = Some(cut(to, at));
                    }
                    "Delete" if at < v.len() => new = Some(cut(at, if ctrl { word(at, false) } else { at + 1 })),
                    "Enter" if &*tag == "textarea" => return self.insert("\n"),
                    "Enter" => {
                        let val: String = v.iter().collect();
                        self.set_value(n, &val, true);
                        // Enter in a form presses its button
                        let mut f = self.it.dom.n(n).parent;
                        while let Some(q) = f.filter(|&q| &*self.it.dom.n(q).tag != "form") {
                            f = self.it.dom.n(q).parent;
                        }
                        let button = f.and_then(|f| self.it.dom.all(f).into_iter().find(|&b| {
                            let e = self.it.dom.n(b);
                            (&*e.tag == "button" && matches!(e.attr("type"), None | Some("submit"))) || (&*e.tag == "input" && e.attr("type") == Some("submit"))
                        }));
                        if let Some(b) = button.or(f) {
                            self.act(|it| if button.is_some() { it.click(b).map(drop) } else { it.fire_named(b, "submit", true).map(drop) });
                        }
                        return;
                    }
                    "Escape" => return self.focus(None),
                    k if !ctrl && k.chars().count() == 1 => return self.insert(k),
                    _ => return,
                }
                if let Some(s) = new.filter(|_| self.it.dom.n(n).attr("readonly").is_none()) {
                    self.view.caret = to;
                    self.set_value(n, &s, false);
                }
                self.view.caret = to;
                self.touch();
            }
            (_, "Escape") => self.focus(None),
            (Focus::Arrows, "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown" | "Home" | "End") => {
                if &*tag == "select" {
                    let last = self.it.dom.options(n).len().saturating_sub(1);
                    let i = self.it.dom.selected(n).unwrap_or(0);
                    let i = match k {
                        "Home" => 0,
                        "End" => last,
                        "ArrowLeft" | "ArrowUp" => i.saturating_sub(1),
                        _ => (i + 1).min(last),
                    };
                    self.choose(n, Some(i));
                    return;
                }
                let (lo, hi, step) = self.it.dom.range(n);
                let v: f64 = self.it.dom.value(n).parse().unwrap_or(lo);
                let step_by = if step > 0.0 { step } else { (hi - lo) / 100.0 };
                let v = match k {
                    "Home" => lo,
                    "End" => hi,
                    "ArrowLeft" | "ArrowDown" => v - step_by,
                    _ => v + step_by,
                };
                self.set_value(n, &num_str(snap(v, lo, hi, step)), true);
            }
            (Focus::Arrows, "Enter" | " ") if &*tag == "select" => {
                self.view.open = if self.view.open.is_some() { None } else { Some(n) };
                self.touch();
            }
            (Focus::Control, "Enter" | " ") if matches!(&*tag, "button" | "input") => self.act(|it| it.click(n).map(drop)),
            _ => {}
        }
    }
}

/// Runs a page to its first picture and gives it: the `--png` mode and the tests use this.
pub fn first_picture(src: String, hash: &str) -> Result<Arc<HtmlDoc>, String> {
    let live = start(src, hash.to_string(), None, Wake::default()).map_err(|e| e.to_string())?;
    live.wait(Duration::from_secs(20));
    let n = live.take();
    n.doc.ok_or(n.notice.unwrap_or_else(|| "the page's script did not finish".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html::live::Hit;

    pub fn open(body: &str, script: &str) -> (Live, Arc<HtmlDoc>) {
        open_at(format!("<!doctype html><body>{body}<script>{script}</script></body>"), None)
    }

    fn open_at(src: String, store: Option<PathBuf>) -> (Live, Arc<HtmlDoc>) {
        let live = start(src, String::new(), store, Wake::default()).unwrap();
        live.wait(Duration::from_secs(20));
        let n = live.take();
        let doc = n.doc.unwrap_or_else(|| panic!("no picture: {:?}", n.notice));
        (live, doc)
    }

    pub fn text(d: &HtmlDoc) -> String {
        (0..d.page_count()).flat_map(|p| d.extract_text(p)).map(|g| g.ch).collect()
    }

    /// Waits until the page shows `want`.
    fn shows(live: &Live, want: &str) -> Arc<HtmlDoc> {
        let end = Instant::now() + Duration::from_secs(20);
        let mut last = String::new();
        while Instant::now() < end {
            if let Some(d) = live.take().doc {
                last = text(&d);
                if last.contains(want) {
                    return d;
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("wanted {want:?}, the page shows {last:?}");
    }

    fn notice(live: &Live) -> String {
        let end = Instant::now() + Duration::from_secs(20);
        while Instant::now() < end {
            if let Some(n) = live.take().notice {
                return n;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("no notice came");
    }

    /// The hit whose middle shows `label`.
    fn find(d: &HtmlDoc, label: &str) -> Hit {
        let g = d.extract_text(0);
        let all: String = g.iter().map(|g| g.ch).collect();
        let at = all[..all.find(label).unwrap_or_else(|| panic!("{label:?} is not in {all:?}"))].chars().count();
        let r = g[at].r;
        d.hit(0, (r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0).expect("nothing to click there").clone()
    }

    fn type_in(live: &Live, s: &str) {
        s.chars().for_each(|c| live.send(Input::Key(c.to_string(), false)));
    }

    #[test]
    fn a_click_runs_the_listener_and_changes_the_page() {
        let (live, d) = open("<button id=b>Press</button><p id=o>zero</p>", "let n = 0; b.onclick = () => o.textContent = 'count ' + ++n");
        let h = find(&d, "Press");
        assert!(h.active);
        live.send(Input::Click(h.node));
        live.send(Input::Click(h.node));
        shows(&live, "count 2");
    }

    #[test]
    fn a_slider_reports_every_stop_and_the_end() {
        let (live, d) = open("<input type=range id=r min=0 max=10 step=1 value=3><p id=o>start</p>", "r.oninput = () => o.textContent = 'at ' + r.value; r.onchange = () => o.append(' done')");
        let h = (0..600).step_by(3).find_map(|x| d.hit(0, x as f32, 35.0).filter(|h| h.track.is_some())).expect("no slider").clone();
        live.send(Input::Slide(h.node, 0.72, false));
        shows(&live, "at 7");
        live.send(Input::Slide(h.node, 1.5, true));
        shows(&live, "at 10 done");
        live.send(Input::Key("ArrowLeft".into(), false));
        shows(&live, "at 9 done");
    }

    #[test]
    fn typing_editing_and_pasting_in_fields() {
        let (live, d) = open("<label>Name <input id=i maxlength=8></label><textarea id=t rows=3></textarea><p id=o>-</p>", "i.oninput = () => o.textContent = '[' + i.value + ']'; i.onchange = () => o.append('!'); t.oninput = () => o.textContent = JSON.stringify(t.value)");
        live.send(Input::Click(find(&d, "Name").node));
        type_in(&live, "abd");
        live.send(Input::Key("ArrowLeft".into(), false));
        type_in(&live, "c");
        shows(&live, "[abcd]");
        assert_eq!(live.take().focus, Focus::Text);
        live.send(Input::Key("Backspace".into(), false));
        live.send(Input::Key("Delete".into(), false));
        live.send(Input::Text("123456789\n".into()));
        shows(&live, "[ab123456]");
        live.send(Input::Key("Tab".into(), false));
        shows(&live, "[ab123456]!");
        type_in(&live, "x y");
        live.send(Input::Key("Enter".into(), false));
        type_in(&live, "z");
        live.send(Input::Key("ArrowUp".into(), false));
        live.send(Input::Key("Home".into(), false));
        type_in(&live, "A");
        shows(&live, r#""Ax y\nz""#);
        live.send(Input::Key("Escape".into(), false));
        let end = Instant::now() + Duration::from_secs(10);
        while live.take().focus != Focus::None {
            assert!(Instant::now() < end, "Escape did not leave the field");
        }
    }

    #[test]
    fn a_list_opens_and_takes_a_choice() {
        let (live, d) = open("<select id=s><option value=1>first</option><option value=2>second</option></select><p id=o>-</p>", "s.onchange = () => o.textContent = 'chose ' + s.value");
        live.send(Input::Click(find(&d, "first").node));
        let d = shows(&live, "second");
        live.send(Input::Click(find(&d, "second").node));
        shows(&live, "chose 2");
        live.send(Input::Key("ArrowUp".into(), false));
        shows(&live, "chose 1");
    }

    #[test]
    fn timers_draw_by_themselves() {
        let (live, _) = open("<p id=o>-</p>", "let n = 0; const t = setInterval(() => { o.textContent = 'tick ' + ++n; if (n == 3) clearInterval(t) }, 10)");
        shows(&live, "tick 3");
    }

    #[test]
    fn links_inside_the_page_move_and_outside_ones_are_handed_over() {
        let gap = "<p>filler</p>".repeat(80);
        let src = format!("<a href='#end'>jump</a> <a href='https://example.com/a?b=1&amp;c=2'>out</a> <a id=m href='#'>made</a>{gap}<h2 id=end>The end</h2>");
        let (live, d) = open(&src, "m.href = 'https://example.com/?' + 'secret'; let n = 0; addEventListener('hashchange', () => document.querySelector('#end').textContent = 'came by ' + location.hash)");
        live.send(Input::Click(find(&d, "out").node));
        live.send(Input::Click(find(&d, "jump").node));
        let end = Instant::now() + Duration::from_secs(20);
        let (mut link, mut scroll, mut shown) = (None, None, String::new());
        while (link.is_none() || scroll.is_none() || !shown.contains("came by #end")) && Instant::now() < end {
            let n = live.take();
            link = n.link.or(link);
            scroll = n.scroll.or(scroll);
            shown = n.doc.map(|d| text(&d)).unwrap_or(shown);
        }
        assert_eq!(link.as_deref(), Some("https://example.com/a?b=1&c=2"));
        assert!(scroll.is_some_and(|s| s.0 > 0), "{scroll:?}");
        assert!(shown.contains("came by #end"));
        assert_eq!(live.take().hash, "#end");
        live.send(Input::Click(find(&d, "made").node));
        assert!(notice(&live).contains("not opened"));
    }

    #[test]
    fn a_page_that_cannot_run_falls_back_with_the_reason() {
        for (script, why) in [("while (true) {}", "ran for too long"), ("class A {}", "line 1"), ("nope()", "nope is not defined"), ("(function f() { f() })()", "too many times"), ("const a = []; for (;;) a.push('x'.repeat(1e5) + a.length)", "too much memory")] {
            let live = start(format!("<p>text</p><script>{script}</script>"), String::new(), None, Wake::default()).unwrap();
            live.wait(Duration::from_secs(20));
            let n = live.take();
            assert!(n.failed && n.doc.is_none(), "{script}");
            assert!(n.notice.as_ref().is_some_and(|m| m.contains(why) && m.starts_with("shown without its scripts")), "{script}: {:?}", n.notice);
        }
    }

    #[test]
    fn a_handler_that_hangs_is_stopped_and_the_page_lives_on() {
        let (live, d) = open("<button id=b>hang</button><button id=c>fine</button><button id=e>err</button><p id=o>-</p>", "b.onclick = () => { for (;;); }; c.onclick = () => o.textContent = 'still works'; e.onclick = () => nope(); setInterval(() => 1, 50)");
        live.send(Input::Click(find(&d, "hang").node));
        assert!(notice(&live).contains("script stopped: it ran for too long"));
        live.send(Input::Click(find(&d, "err").node));
        assert!(notice(&live).contains("script error: ReferenceError"));
        live.send(Input::Click(find(&d, "fine").node));
        shows(&live, "still works");
    }

    #[test]
    fn a_hanging_timer_runs_only_once() {
        let (live, _) = open("<p id=o>-</p>", "setInterval(() => { for (;;); }, 10)");
        assert!(notice(&live).contains("script stopped"));
        std::thread::sleep(Duration::from_millis(300));
        assert!(live.take().notice.is_none());
    }

    #[test]
    fn closing_does_not_wait_for_a_busy_script() {
        let (live, d) = open("<button id=b>hang</button>", "b.onclick = () => { for (;;); }");
        live.send(Input::Click(find(&d, "hang").node));
        std::thread::sleep(Duration::from_millis(100));
        let start = Instant::now();
        drop(live);
        assert!(start.elapsed() < Duration::from_millis(700), "took {:?}", start.elapsed());
    }

    #[test]
    fn storage_comes_back_after_closing() {
        let file = std::env::temp_dir().join(format!("azaro-reader-store-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let src = "<p id=o></p><script>const n = +(localStorage.n || 0) + 1; localStorage.n = n; localStorage.setItem('odd: \u{e9}\\n', 'a:b'); o.textContent = 'visit ' + n + localStorage['odd: \u{e9}\\n']</script>";
        for n in 1..=3 {
            let (live, d) = open_at(src.into(), Some(file.clone()));
            assert!(text(&d).contains(&format!("visit {n}a:b")), "{}", text(&d));
            drop(live);
        }
        std::fs::write(&file, "9:damaged").unwrap();
        let (_live, d) = open_at(src.into(), Some(file.clone()));
        assert!(text(&d).contains("visit 1"));
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn only_pages_with_their_own_scripts_run() {
        assert!(has_script("<p>a<script>1</script>"));
        for s in ["<p>a", "<script src=x.js></script>", "<script type='application/json'>{}</script>", "<script type=module>1</script>", "<script> </script>", "<title>Zwake metrics</title><script>1</script>"] {
            assert!(!has_script(s), "{s}");
        }
        assert!(!has_script(&format!("<script>1</script>{}", " ".repeat(SRC_MAX))));
    }
}
