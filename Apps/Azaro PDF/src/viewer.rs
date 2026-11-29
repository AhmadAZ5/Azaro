//! The reader window: tab bar, toolbar, thumbnail sidebar, page view, status bar.
//! Only the active tab's document is loaded; other tabs keep path, zoom and position.
//! Only the part of each visible page near the screen is rendered and kept.

use crate::annot::{Annot, Kind};
use crate::document::Document;
use crate::platform;
use crate::render;
use crate::session::{self, Tab, Zoom};
use crate::text::{self, Glyph};
use crate::ui::{self, Rect, Ui};
use crate::writer;
use std::collections::HashMap;
use std::num::NonZeroU32;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

const GAP: f64 = 12.0;
const LINE: f64 = 60.0;
const IDLE: Duration = Duration::from_secs(10);

/// A rendered window of one page, in page pixels at `scale`.
struct Band {
    page: usize,
    scale: f64,
    x0: i32,
    y0: i32,
    pm: Pixmap,
}

struct Doc {
    doc: Document,
    /// page sizes in points after rotation
    sizes: Vec<(f64, f64)>,
    /// tops[i] = sum of heights before page i, in points
    tops: Vec<f64>,
    max_w: f64,
    max_h: f64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Field {
    Page,
    Zoom,
    Search,
    /// text of the sticky note just placed, typed in the status bar
    Note,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tool {
    Select,
    Mark(Kind),
    Ink,
    Shape(Kind),
    Note,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Tab(usize),
    CloseTab(usize),
    Open,
    Pane,
    ZoomOut,
    ZoomIn,
    FitWidth,
    FitPage,
    Field(Field),
    Tool(Tool),
    Undo,
    Redo,
    Save,
    SearchPrev,
    SearchNext,
}

const TOOLS: [(Tool, ui::Icon); 8] = [
    (Tool::Select, ui::I_SELECT),
    (Tool::Mark(Kind::Highlight), ui::I_HIGHLIGHT),
    (Tool::Mark(Kind::Underline), ui::I_UNDERLINE),
    (Tool::Mark(Kind::StrikeOut), ui::I_STRIKE),
    (Tool::Ink, ui::I_INK),
    (Tool::Shape(Kind::Square), ui::I_RECT),
    (Tool::Shape(Kind::Circle), ui::I_ELLIPSE),
    (Tool::Note, ui::I_NOTE),
];

/// Search runs a few pages per frame from the current page onwards, wrapping round.
struct Search {
    query: String,
    next: usize,
    scanned: usize,
    hits: Vec<(usize, Vec<[f32; 4]>)>,
    cur: Option<usize>,
}

/// A tool drag on one page, points in page points (top left origin).
struct ToolDrag {
    page: usize,
    start: (f32, f32),
    cur: (f32, f32),
    points: Vec<(f32, f32)>,
}

/// Unsaved edits of one document with their undo and redo snapshots.
#[derive(Default)]
struct Edits {
    annots: Vec<Annot>,
    undo: Vec<Vec<Annot>>,
    redo: Vec<Vec<Annot>>,
}

struct App {
    window: Option<Rc<Window>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    ui: Ui,
    tabs: Vec<Tab>,
    active: usize,
    doc: Option<Doc>,
    error: Option<String>,
    /// position to scroll to once the window size is known (page index plus fraction)
    pending_pos: Option<f64>,
    zoom: Zoom,
    scroll_x: f64,
    scroll_y: f64,
    mods: ModifiersState,
    cursor: PhysicalPosition<f64>,
    drag: Option<PhysicalPosition<f64>>,
    hover: Option<Act>,
    bands: Vec<Band>,
    sidebar: bool,
    side_scroll: f64,
    thumbs: Vec<(usize, Pixmap)>,
    shown_page: usize,
    focus: Option<Field>,
    field: String,
    status: String,
    ram: String,
    last_input: Instant,
    idle_done: bool,
    tool: Tool,
    edits: Edits,
    /// edits of the tabs that are not active, by path
    stash: HashMap<String, Edits>,
    search: Option<Search>,
    glyphs: Option<(usize, Vec<Glyph>)>,
    tdrag: Option<ToolDrag>,
}

pub fn run(path: Option<String>) {
    let (tabs, active) = session::load();
    let mut app = App {
        window: None,
        surface: None,
        ui: Ui::load(),
        tabs,
        active,
        doc: None,
        error: None,
        pending_pos: None,
        zoom: Zoom::FitWidth,
        scroll_x: 0.0,
        scroll_y: 0.0,
        mods: ModifiersState::empty(),
        cursor: PhysicalPosition::new(0.0, 0.0),
        drag: None,
        hover: None,
        bands: Vec::new(),
        sidebar: false,
        side_scroll: 0.0,
        thumbs: Vec::new(),
        shown_page: usize::MAX,
        focus: None,
        field: String::new(),
        status: String::new(),
        ram: String::new(),
        last_input: Instant::now(),
        idle_done: false,
        tool: Tool::Select,
        edits: Edits::default(),
        stash: HashMap::new(),
        search: None,
        glyphs: None,
        tdrag: None,
    };
    match path {
        Some(p) => app.open(&p),
        None if !app.tabs.is_empty() => app.load_active(),
        None => {}
    }
    match EventLoop::new() {
        Ok(el) => {
            let _ = el.run_app(&mut app);
        }
        Err(e) => eprintln!("cannot start the window: {e}"),
    }
}

fn open_doc(path: &str) -> Result<Doc, String> {
    if !std::path::Path::new(path).exists() {
        return Err("file not found, it may have been moved or deleted".into());
    }
    // the engine is young: a panic on a strange file must not close the reader
    let doc = catch_unwind(|| Document::open(path)).map_err(|_| "the file could not be read".to_string())??;
    let n = doc.page_count();
    if n == 0 {
        return Err("no pages found".into());
    }
    let mut sizes = Vec::with_capacity(n);
    for i in 0..n {
        sizes.push(match catch_unwind(AssertUnwindSafe(|| doc.page(i))).ok().flatten() {
            Some(p) => {
                let [x0, y0, x1, y1] = p.media_box;
                let (w, h) = ((x1 - x0).abs().max(1.0), (y1 - y0).abs().max(1.0));
                if p.rotate == 90 || p.rotate == 270 { (h, w) } else { (w, h) }
            }
            None => (612.0, 792.0),
        });
    }
    let mut tops = Vec::with_capacity(n + 1);
    let mut acc = 0.0;
    for s in &sizes {
        tops.push(acc);
        acc += s.1;
    }
    tops.push(acc);
    let max_w = sizes.iter().map(|s| s.0).fold(1.0, f64::max);
    let max_h = sizes.iter().map(|s| s.1).fold(1.0, f64::max);
    Ok(Doc { doc, sizes, tops, max_w, max_h })
}

fn save_edits(src: &str, dst: &str, annots: &[Annot]) -> Result<(), String> {
    catch_unwind(|| {
        let d = Document::open(src)?;
        writer::save(&d, src, dst, annots)
    })
    .map_err(|_| "unexpected error while saving".to_string())?
}

fn render_safe(d: &Document, page: usize, s: f64, x0: i32, y0: i32, w: u32, h: u32, extra: &[render::Appearance]) -> Option<Pixmap> {
    catch_unwind(AssertUnwindSafe(|| d.page(page).and_then(|p| render::render_region(d, &p, s, x0, y0, w, h, extra)))).ok().flatten()
}

impl App {
    fn k(&self) -> f64 {
        self.window.as_ref().map(|w| w.scale_factor()).unwrap_or(1.0)
    }
    fn tab_h(&self) -> f64 { 34.0 * self.k() }
    fn tool_h(&self) -> f64 { 42.0 * self.k() }
    fn top_h(&self) -> f64 { self.tab_h() + self.tool_h() }
    fn status_h(&self) -> f64 { 24.0 * self.k() }
    fn side_w(&self) -> f64 { if self.sidebar { 180.0 * self.k() } else { 0.0 } }

    fn win_size(&self) -> (f64, f64) {
        self.window.as_ref().map(|w| {
            let s = w.inner_size();
            (s.width as f64, s.height as f64)
        }).unwrap_or((1.0, 1.0))
    }

    /// Top left corner of the page view in window pixels.
    fn view_origin(&self) -> (f64, f64) {
        (self.side_w(), self.top_h())
    }

    fn view_size(&self) -> (f64, f64) {
        let (w, h) = self.win_size();
        ((w - self.side_w()).max(1.0), (h - self.top_h() - self.status_h()).max(1.0))
    }

    // ---------- tabs ----------

    fn open(&mut self, path: &str) {
        self.remember_position();
        self.stash_edits();
        match self.tabs.iter().position(|t| t.path == path) {
            Some(i) => self.active = i,
            None => {
                self.tabs.push(Tab::new(path));
                self.active = self.tabs.len() - 1;
            }
        }
        self.load_active();
    }

    /// Frees the old document fully, then loads the active tab's file.
    fn load_active(&mut self) {
        self.doc = None;
        self.bands.clear();
        self.thumbs.clear();
        self.scroll_x = 0.0;
        self.scroll_y = 0.0;
        self.side_scroll = 0.0;
        self.error = None;
        self.status.clear();
        self.search = None;
        self.glyphs = None;
        self.tdrag = None;
        self.edits = Edits::default();
        if let Some(t) = self.tabs.get(self.active).cloned() {
            self.edits = self.stash.remove(&t.path).unwrap_or_default();
            self.zoom = t.zoom;
            match open_doc(&t.path) {
                Ok(d) => {
                    self.doc = Some(d);
                    self.pending_pos = Some(t.pos);
                }
                Err(e) => self.error = Some(e),
            }
        }
        session::save(&self.tabs, self.active);
        self.redraw();
    }

    fn remember_position(&mut self) {
        let pos = self.position();
        let zoom = self.zoom;
        if let (Some(t), Some(pos)) = (self.tabs.get_mut(self.active), pos) {
            t.pos = pos;
            t.zoom = zoom;
        }
    }

    fn switch(&mut self, i: usize) {
        if i < self.tabs.len() && i != self.active {
            self.remember_position();
            self.stash_edits();
            self.active = i;
            self.load_active();
        }
    }

    /// Parks the active tab's unsaved edits, so switching tabs never loses them.
    fn stash_edits(&mut self) {
        let e = std::mem::take(&mut self.edits);
        if let Some(t) = self.tabs.get(self.active) {
            if !e.annots.is_empty() || !e.undo.is_empty() {
                self.stash.insert(t.path.clone(), e);
            }
        }
    }

    /// Asks about unsaved edits of `path` and saves them if wanted; false means cancel.
    fn settle_edits(&mut self, path: &str) -> bool {
        let Some(annots) = self.stash.get(path).map(|e| e.annots.clone()).filter(|a| !a.is_empty()) else { return true };
        let name = Tab::new(path).name();
        match platform::ask_save(self.hwnd(), &name) {
            None => false,
            Some(false) => true,
            Some(true) => match save_edits(path, path, &annots) {
                Ok(()) => true,
                Err(e) => {
                    self.status = format!("Could not save {name}: {e}");
                    false
                }
            },
        }
    }

    fn close_tab(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        self.remember_position();
        self.stash_edits();
        let path = self.tabs[i].path.clone();
        if !self.settle_edits(&path) {
            self.edits = self.stash.remove(&self.tabs[self.active].path).unwrap_or_default();
            self.redraw();
            return;
        }
        self.stash.remove(&path);
        self.tabs.remove(i);
        if self.active > i || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        self.load_active();
    }

    fn open_dialog(&mut self) {
        let owner = self.hwnd();
        if let Some(p) = platform::file_dialog(owner, false, "") {
            self.open(&p);
        }
    }

    // ---------- edits ----------

    fn invalidate(&mut self, page: Option<usize>) {
        match page {
            Some(p) => {
                self.bands.retain(|b| b.page != p);
                self.thumbs.retain(|t| t.0 != p);
            }
            None => {
                self.bands.clear();
                self.thumbs.clear();
            }
        }
        self.redraw();
    }

    fn push_edit(&mut self, a: Annot) {
        self.edits.undo.push(self.edits.annots.clone());
        self.edits.redo.clear();
        let p = a.page;
        self.edits.annots.push(a);
        self.invalidate(Some(p));
    }

    fn undo(&mut self) {
        if let Some(prev) = self.edits.undo.pop() {
            let now = std::mem::replace(&mut self.edits.annots, prev);
            self.edits.redo.push(now);
            self.invalidate(None);
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.edits.redo.pop() {
            let now = std::mem::replace(&mut self.edits.annots, next);
            self.edits.undo.push(now);
            self.invalidate(None);
        }
    }

    fn extras(&self, page: usize) -> Vec<render::Appearance> {
        self.edits.annots.iter().filter(|a| a.page == page).map(|a| a.appearance()).collect()
    }

    /// Ctrl+S appends the edits to the file; `copy` asks for a new file instead.
    fn save(&mut self, copy: bool) {
        let Some(t) = self.tabs.get(self.active).cloned() else { return };
        if self.edits.annots.is_empty() && !copy {
            self.status = "No edits to save".into();
            return self.redraw();
        }
        let dst = if copy {
            let stem = t.name().trim_end_matches(".pdf").to_string();
            match platform::file_dialog(self.hwnd(), true, &format!("{stem} edited.pdf")) {
                Some(p) => p,
                None => return,
            }
        } else {
            t.path.clone()
        };
        match save_edits(&t.path, &dst, &self.edits.annots) {
            Ok(()) if copy => self.status = format!("Saved a copy to {dst}"),
            Ok(()) => {
                self.remember_position();
                self.edits = Edits::default();
                self.load_active();
                self.status = "Saved".into();
            }
            Err(e) => self.status = format!("Could not save: {e}"),
        }
        self.redraw();
    }

    /// Where page `i` sits in view pixels: (left, top).
    fn page_origin(&self, d: &Doc, i: usize, s: f64) -> (f64, f64) {
        let (vw, _) = self.view_size();
        let (cw, _) = self.content_size(s);
        (((cw.max(vw) - d.sizes[i].0 * s) / 2.0).floor() - self.scroll_x, Self::page_top(d, i, s) - self.scroll_y)
    }

    /// Window pixel to (page, point on that page) for the page under the cursor.
    fn page_point(&self, x: f64, y: f64) -> Option<(usize, (f32, f32))> {
        let d = self.doc.as_ref()?;
        let (ox, oy) = self.view_origin();
        let (vw, vh) = self.view_size();
        let (vx, vy) = (x - ox, y - oy);
        if vx < 0.0 || vy < 0.0 || vx > vw || vy > vh {
            return None;
        }
        let s = self.scale();
        let i = Self::page_at(d, vy + self.scroll_y, s);
        Some((i, self.point_on(i, x, y)))
    }

    /// Window pixel in the points of page `i`, clamped to the page.
    fn point_on(&self, i: usize, x: f64, y: f64) -> (f32, f32) {
        let Some(d) = self.doc.as_ref() else { return (0.0, 0.0) };
        let s = self.scale();
        let (ox, oy) = self.view_origin();
        let (left, top) = self.page_origin(d, i, s);
        let (w, h) = d.sizes[i];
        (((x - ox - left) / s).clamp(0.0, w) as f32, ((y - oy - top) / s).clamp(0.0, h) as f32)
    }

    fn page_glyphs(&mut self, p: usize) {
        if self.glyphs.as_ref().map(|g| g.0) == Some(p) {
            return;
        }
        let g = self.doc.as_ref().and_then(|d| catch_unwind(AssertUnwindSafe(|| d.doc.page(p).map(|pg| render::extract_text(&d.doc, &pg)))).ok().flatten());
        self.glyphs = Some((p, g.unwrap_or_default()));
    }

    fn selection(&self, td: &ToolDrag) -> Vec<[f32; 4]> {
        let moved = (td.cur.0 - td.start.0).abs() + (td.cur.1 - td.start.1).abs() > 2.0;
        match &self.glyphs {
            Some((p, g)) if *p == td.page && moved => text::line_rects(g, text::select(g, td.start, td.cur)),
            _ => vec![],
        }
    }

    fn tool_down(&mut self, x: f64, y: f64) {
        let Some((page, pt)) = self.page_point(x, y) else { return };
        match self.tool {
            Tool::Select => self.drag = Some(self.cursor),
            Tool::Note => {
                if let Some(pg) = self.doc.as_ref().and_then(|d| d.doc.page(page)) {
                    self.push_edit(Annot::note(&pg, pt));
                    self.focus = Some(Field::Note);
                    self.field.clear();
                }
            }
            t => {
                if matches!(t, Tool::Mark(_)) {
                    self.page_glyphs(page);
                }
                self.tdrag = Some(ToolDrag { page, start: pt, cur: pt, points: vec![pt] });
            }
        }
    }

    fn tool_up(&mut self) {
        let Some(td) = self.tdrag.take() else { return };
        let Some(pg) = self.doc.as_ref().and_then(|d| d.doc.page(td.page)) else { return };
        let a = match self.tool {
            Tool::Mark(k) => {
                let r = self.selection(&td);
                (!r.is_empty()).then(|| Annot::markup(&pg, k, &r))
            }
            Tool::Ink if td.points.len() >= 2 => Some(Annot::ink(&pg, &[td.points])),
            Tool::Shape(k) if (td.cur.0 - td.start.0).abs() > 3.0 && (td.cur.1 - td.start.1).abs() > 3.0 => Some(Annot::shape(&pg, k, td.start, td.cur)),
            _ => None,
        };
        match a {
            Some(a) => self.push_edit(a),
            None => self.redraw(),
        }
    }

    // ---------- search ----------

    fn start_search(&mut self, q: &str) {
        if q.trim().is_empty() {
            self.search = None;
            return;
        }
        if let Some(s) = &self.search {
            if s.query == q && !s.hits.is_empty() {
                return self.search_step(1);
            }
        }
        self.search = Some(Search { query: q.to_string(), next: self.current_page(), scanned: 0, hits: vec![], cur: None });
        self.redraw();
    }

    /// Scans pages for about 30 ms; returns true while there is more to scan.
    fn scan(&mut self) -> bool {
        let (Some(d), Some(s)) = (self.doc.as_ref(), self.search.as_mut()) else { return false };
        let n = d.sizes.len();
        if s.scanned >= n {
            return false;
        }
        let t0 = Instant::now();
        while s.scanned < n && t0.elapsed() < Duration::from_millis(30) {
            let p = s.next;
            let g = catch_unwind(AssertUnwindSafe(|| d.doc.page(p).map(|pg| render::extract_text(&d.doc, &pg)))).ok().flatten().unwrap_or_default();
            for h in text::find(&g, &s.query) {
                s.hits.push((p, h));
            }
            s.next = (p + 1) % n;
            s.scanned += 1;
        }
        let first = s.cur.is_none() && !s.hits.is_empty();
        if first {
            s.cur = Some(0);
            self.show_hit();
        }
        self.redraw();
        true
    }

    fn search_step(&mut self, dir: isize) {
        let Some(s) = self.search.as_mut() else { return };
        if s.hits.is_empty() {
            return;
        }
        let n = s.hits.len() as isize;
        s.cur = Some(((s.cur.unwrap_or(0) as isize + dir).rem_euclid(n)) as usize);
        self.show_hit();
    }

    fn show_hit(&mut self) {
        let Some((p, r)) = self.search.as_ref().and_then(|s| s.cur.and_then(|c| s.hits.get(c))).map(|(p, r)| (*p, r[0])) else { return };
        let Some(d) = &self.doc else { return };
        let s = self.scale();
        let (_, top) = self.page_origin(d, p, s);
        let (_, vh) = self.view_size();
        let y = top + r[1] as f64 * s;
        // only scroll when the match is off screen
        if y < 0.0 || y + (r[3] - r[1]) as f64 * s > vh {
            let ph = d.sizes[p].1;
            self.go_to_position(p as f64 + ((r[1] as f64 - 0.25 * vh / s) / ph).clamp(0.0, 0.999));
        }
        self.redraw();
    }

    fn search_status(&self) -> Option<String> {
        let s = self.search.as_ref()?;
        let n = self.doc.as_ref()?.sizes.len();
        Some(if s.scanned < n {
            format!("Searching {} of {n} pages, {} found", s.scanned, s.hits.len())
        } else if s.hits.is_empty() {
            format!("No matches for \"{}\"", s.query)
        } else {
            format!("Match {} of {}", s.cur.map(|c| c + 1).unwrap_or(0), s.hits.len())
        })
    }

    fn hwnd(&self) -> isize {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match self.window.as_ref().and_then(|w| w.window_handle().ok()).map(|h| h.as_raw()) {
            Some(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => 0,
        }
    }

    fn redraw(&self) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    // ---------- page geometry ----------

    /// Device pixels per point.
    fn scale(&self) -> f64 {
        let Some(d) = &self.doc else { return 1.0 };
        let (vw, vh) = self.view_size();
        let s = match self.zoom {
            Zoom::FitWidth => (vw - 2.0 * GAP) / d.max_w,
            Zoom::FitPage => ((vw - 2.0 * GAP) / d.max_w).min((vh - 2.0 * GAP) / d.max_h),
            Zoom::Fixed(z) => z * 96.0 / 72.0 * self.k(),
        };
        s.clamp(0.05, 40.0)
    }

    fn zoom_percent(&self) -> f64 {
        (self.scale() / (96.0 / 72.0 * self.k()) * 100.0).round()
    }

    fn page_top(d: &Doc, i: usize, s: f64) -> f64 {
        GAP * (i as f64 + 1.0) + d.tops[i] * s
    }

    fn content_size(&self, s: f64) -> (f64, f64) {
        let Some(d) = &self.doc else { return (0.0, 0.0) };
        (d.max_w * s + 2.0 * GAP, Self::page_top(d, d.sizes.len(), s))
    }

    /// The page at content height `y`.
    fn page_at(d: &Doc, y: f64, s: f64) -> usize {
        let n = d.sizes.len();
        // tops ignore the gaps, so this lands on or after the right page; step back from there
        let mut i = d.tops.partition_point(|&t| t * s <= y).saturating_sub(1).min(n.saturating_sub(1));
        while i > 0 && Self::page_top(d, i, s) > y {
            i -= 1;
        }
        i
    }

    fn current_page(&self) -> usize {
        let Some(d) = &self.doc else { return 0 };
        Self::page_at(d, self.scroll_y + self.view_size().1 / 2.0, self.scale())
    }

    /// Page index plus how far into that page the top of the view is.
    fn position(&self) -> Option<f64> {
        let d = self.doc.as_ref()?;
        if let Some(p) = self.pending_pos {
            return Some(p);
        }
        let s = self.scale();
        let y = self.scroll_y + GAP;
        let p = Self::page_at(d, y, s);
        let frac = ((y - Self::page_top(d, p, s)) / (d.sizes[p].1 * s)).clamp(0.0, 0.999);
        Some(p as f64 + frac)
    }

    fn go_to_position(&mut self, pos: f64) {
        let Some(d) = &self.doc else { return };
        let s = self.scale();
        let p = (pos.max(0.0) as usize).min(d.sizes.len() - 1);
        self.scroll_y = Self::page_top(d, p, s) + pos.fract() * d.sizes[p].1 * s - GAP;
        self.clamp_scroll();
        self.redraw();
    }

    fn clamp_scroll(&mut self) {
        let s = self.scale();
        let (vw, vh) = self.view_size();
        let (cw, ch) = self.content_size(s);
        self.scroll_y = self.scroll_y.clamp(0.0, (ch - vh).max(0.0));
        self.scroll_x = self.scroll_x.clamp(0.0, (cw - vw).max(0.0));
    }

    fn set_zoom(&mut self, z: Zoom) {
        let (_, vh) = self.view_size();
        let anchor = (self.cursor.y - self.view_origin().1).clamp(0.0, vh);
        let (_, old_h) = self.content_size(self.scale());
        let frac = (self.scroll_y + anchor) / old_h.max(1.0);
        self.zoom = z;
        let (_, new_h) = self.content_size(self.scale());
        self.scroll_y = frac * new_h - anchor;
        self.clamp_scroll();
        self.redraw();
    }

    fn zoom_step(&mut self, f: f64) {
        let z = (self.zoom_percent() / 100.0 * f).clamp(0.1, 16.0);
        self.set_zoom(Zoom::Fixed(z));
    }

    fn scroll_by(&mut self, dx: f64, dy: f64) {
        self.scroll_x += dx;
        self.scroll_y += dy;
        self.clamp_scroll();
        self.redraw();
    }

    // ---------- layout and input ----------

    /// Every clickable thing in the tab bar and toolbar, in window pixels.
    fn layout(&self) -> Vec<(Rect, Act)> {
        let k = self.k() as f32;
        let (w, _) = self.win_size();
        let w = w as f32;
        let th = self.tab_h() as f32;
        let mut out = Vec::new();
        // tabs
        let n = self.tabs.len().max(1) as f32;
        let tab_w = (220.0 * k).min((w - 16.0 * k) / n);
        for i in 0..self.tabs.len() {
            let r = Rect::new(8.0 * k + i as f32 * tab_w, 4.0 * k, tab_w - 2.0 * k, th - 4.0 * k);
            out.push((Rect::new(r.x + r.w - 26.0 * k, r.y + 4.0 * k, 22.0 * k, r.h - 8.0 * k), Act::CloseTab(i)));
            out.push((r, Act::Tab(i)));
        }
        // toolbar
        let b = 32.0 * k;
        let y = th + (self.tool_h() as f32 - b) / 2.0;
        let mut x = 8.0 * k;
        let push = |out: &mut Vec<(Rect, Act)>, x: &mut f32, w: f32, a: Act, gap: f32| {
            out.push((Rect::new(*x, y, w, b), a));
            *x += w + gap;
        };
        push(&mut out, &mut x, b, Act::Open, 4.0 * k);
        push(&mut out, &mut x, b, Act::Pane, 16.0 * k);
        push(&mut out, &mut x, 48.0 * k, Act::Field(Field::Page), 70.0 * k);
        push(&mut out, &mut x, b, Act::ZoomOut, 4.0 * k);
        push(&mut out, &mut x, 60.0 * k, Act::Field(Field::Zoom), 4.0 * k);
        push(&mut out, &mut x, b, Act::ZoomIn, 8.0 * k);
        push(&mut out, &mut x, 74.0 * k, Act::FitWidth, 4.0 * k);
        push(&mut out, &mut x, 66.0 * k, Act::FitPage, 18.0 * k);
        for (t, _) in TOOLS {
            push(&mut out, &mut x, b, Act::Tool(t), 2.0 * k);
        }
        x += 14.0 * k;
        push(&mut out, &mut x, b, Act::Undo, 2.0 * k);
        push(&mut out, &mut x, b, Act::Redo, 2.0 * k);
        push(&mut out, &mut x, b, Act::Save, 14.0 * k);
        // search sits at the right edge when there is room, else right after the tools
        let sw = (190.0 * k).min(w - x - 2.0 * b - 16.0 * k).max(110.0 * k);
        x = x.max(w - sw - 2.0 * b - 16.0 * k);
        push(&mut out, &mut x, sw, Act::Field(Field::Search), 4.0 * k);
        push(&mut out, &mut x, b, Act::SearchPrev, 2.0 * k);
        push(&mut out, &mut x, b, Act::SearchNext, 0.0);
        out
    }

    fn hit(&self) -> Option<Act> {
        let (x, y) = (self.cursor.x as f32, self.cursor.y as f32);
        self.layout().into_iter().find(|(r, _)| r.contains(x, y)).map(|(_, a)| a)
    }

    fn act(&mut self, a: Act) {
        // a click elsewhere keeps the note text typed so far
        if self.focus == Some(Field::Note) {
            self.commit_field();
        }
        if !matches!(a, Act::Field(_)) {
            self.focus = None;
        }
        match a {
            Act::Tab(i) => self.switch(i),
            Act::CloseTab(i) => self.close_tab(i),
            Act::Open => self.open_dialog(),
            Act::Pane => {
                self.sidebar = !self.sidebar;
                self.thumbs.clear();
                self.clamp_scroll();
            }
            Act::ZoomOut => self.zoom_step(0.8),
            Act::ZoomIn => self.zoom_step(1.25),
            Act::FitWidth => self.set_zoom(Zoom::FitWidth),
            Act::FitPage => self.set_zoom(Zoom::FitPage),
            Act::Field(f) => {
                self.focus = Some(f);
                self.field = match (f, &self.search) {
                    (Field::Search, Some(s)) => s.query.clone(),
                    _ => String::new(),
                };
            }
            Act::Tool(t) => {
                self.tool = t;
                self.tdrag = None;
            }
            Act::Undo => self.undo(),
            Act::Redo => self.redo(),
            Act::Save => self.save(self.mods.shift_key()),
            Act::SearchPrev => self.search_step(-1),
            Act::SearchNext => self.search_step(1),
        }
        self.redraw();
    }

    fn commit_field(&mut self) {
        let t = self.field.trim().trim_end_matches('%').to_string();
        match self.focus.take() {
            Some(Field::Page) => {
                if let Ok(n) = t.parse::<usize>() {
                    self.go_to_position(n.saturating_sub(1) as f64);
                }
            }
            Some(Field::Zoom) => {
                if let Ok(z) = t.parse::<f64>() {
                    self.set_zoom(Zoom::Fixed((z / 100.0).clamp(0.1, 16.0)));
                }
            }
            Some(Field::Search) => {
                let q = self.field.clone();
                // keep typing focus so Enter again jumps to the next match
                self.focus = Some(Field::Search);
                self.start_search(&q);
            }
            Some(Field::Note) => {
                if let Some(a) = self.edits.annots.last_mut().filter(|a| a.kind == Kind::Note) {
                    a.contents = self.field.clone();
                    self.status = "Note added".into();
                }
            }
            None => {}
        }
        self.redraw();
    }

    fn key(&mut self, key: &Key, text: Option<&str>) {
        let ctrl = self.mods.control_key();
        let shift = self.mods.shift_key();
        if self.focus.is_some() && !ctrl {
            match key {
                Key::Named(NamedKey::Enter) if self.focus == Some(Field::Search) && shift => self.search_step(-1),
                Key::Named(NamedKey::Enter) => self.commit_field(),
                Key::Named(NamedKey::Escape) => {
                    if self.focus == Some(Field::Search) {
                        self.search = None;
                    }
                    self.focus = None;
                }
                Key::Named(NamedKey::Backspace) => {
                    self.field.pop();
                }
                _ => {
                    let max = if matches!(self.focus, Some(Field::Search | Field::Note)) { 200 } else { 12 };
                    if let Some(t) = text.filter(|t| t.chars().all(|c| !c.is_control())) {
                        if self.field.chars().count() < max {
                            self.field.push_str(t);
                        }
                    }
                }
            }
            self.redraw();
            return;
        }
        match key {
            Key::Named(NamedKey::F3) => return self.search_step(if shift { -1 } else { 1 }),
            Key::Named(NamedKey::Escape) => {
                self.tool = Tool::Select;
                self.tdrag = None;
                self.search = None;
                return self.redraw();
            }
            Key::Character(c) if ctrl => match c.to_lowercase().as_str() {
                "f" => return self.act(Act::Field(Field::Search)),
                "z" if shift => return self.redo(),
                "z" => return self.undo(),
                "y" => return self.redo(),
                "s" => return self.save(shift),
                _ => {}
            },
            _ => {}
        }
        let (_, vh) = self.view_size();
        match key {
            Key::Named(NamedKey::ArrowDown) => self.scroll_by(0.0, LINE),
            Key::Named(NamedKey::ArrowUp) => self.scroll_by(0.0, -LINE),
            Key::Named(NamedKey::ArrowRight) => self.scroll_by(LINE, 0.0),
            Key::Named(NamedKey::ArrowLeft) => self.scroll_by(-LINE, 0.0),
            Key::Named(NamedKey::PageDown) | Key::Named(NamedKey::Space) => self.scroll_by(0.0, vh * 0.9),
            Key::Named(NamedKey::PageUp) => self.scroll_by(0.0, -vh * 0.9),
            Key::Named(NamedKey::Home) => self.scroll_by(0.0, -f64::MAX / 4.0),
            Key::Named(NamedKey::End) => self.scroll_by(0.0, f64::MAX / 4.0),
            Key::Named(NamedKey::Tab) if ctrl && !self.tabs.is_empty() => {
                let n = self.tabs.len();
                let i = if self.mods.shift_key() { (self.active + n - 1) % n } else { (self.active + 1) % n };
                self.switch(i);
            }
            Key::Character(c) if ctrl => match c.to_lowercase().as_str() {
                "0" => self.set_zoom(Zoom::FitPage),
                "1" => self.set_zoom(Zoom::Fixed(1.0)),
                "2" => self.set_zoom(Zoom::FitWidth),
                "=" | "+" => self.zoom_step(1.25),
                "-" => self.zoom_step(0.8),
                "o" => self.open_dialog(),
                "w" => self.close_tab(self.active),
                "g" => self.act(Act::Field(Field::Page)),
                _ => {}
            },
            _ => {}
        }
    }

    // ---------- sidebar ----------

    fn thumb_geometry(&self) -> (f64, f64, f64) {
        let k = self.k();
        let d = self.doc.as_ref();
        let tw = self.side_w() - 40.0 * k;
        let ts = d.map(|d| tw / d.max_w).unwrap_or(1.0);
        let label = 22.0 * k;
        (tw, ts, label)
    }

    fn thumb_top(&self, d: &Doc, i: usize) -> f64 {
        let (_, ts, label) = self.thumb_geometry();
        12.0 * self.k() + d.tops[i] * ts + i as f64 * (label + 10.0 * self.k())
    }

    // ---------- drawing ----------

    fn draw(&mut self) {
        if let Some(p) = self.pending_pos.take() {
            self.go_to_position(p);
        }
        self.clamp_scroll();
        let (ww, wh) = self.win_size();
        let (Some(win_w), Some(win_h)) = (NonZeroU32::new(ww as u32), NonZeroU32::new(wh as u32)) else { return };
        let title = match self.tabs.get(self.active) {
            Some(t) => format!("{} - Azaro Reader", t.name()),
            None => "Azaro Reader".to_string(),
        };
        if let Some(w) = &self.window {
            if w.title() != title {
                w.set_title(&title);
            }
        }
        let page_now = self.current_page();
        if self.sidebar && page_now != self.shown_page {
            self.keep_thumb_visible(page_now);
        }
        self.shown_page = page_now;
        let visible = self.render_bands();
        let side = if self.sidebar { self.draw_sidebar() } else { None };
        let top = self.draw_top();
        let status = self.draw_status();

        let (ox, oy) = self.view_origin();
        let (vw, vh) = self.view_size();
        let k = self.k() as f32;
        let status_y = (wh - self.status_h()) as i32;
        let message = match (&self.error, self.tabs.is_empty()) {
            (Some(e), _) => Some((format!("Could not open this file: {e}"), ui::RED)),
            (None, true) => Some(("Open a PDF with Ctrl+O, or drop one here".to_string(), ui::MUTED)),
            _ => None,
        };
        let message = message.map(|(msg, c)| {
            let mut pm = Pixmap::new(vw as u32, (40.0 * k) as u32).unwrap();
            pm.fill(tiny_skia::Color::BLACK);
            let tw = self.ui.width(&msg, 15.0 * k);
            self.ui.text(&mut pm, &msg, (vw as f32 - tw) / 2.0, 20.0 * k, 15.0 * k, c);
            pm
        });
        // overlays in window pixels: tinted boxes (multiplied, so text stays readable) and the live pen
        let s = self.scale();
        let mut tints: Vec<([f64; 4], u32)> = Vec::new();
        let mut pen: Option<Pixmap> = None;
        if let Some(d) = &self.doc {
            let to_win = |p: usize, r: &[f32; 4]| {
                let (left, top) = self.page_origin(d, p, s);
                [ox + left + r[0] as f64 * s, oy + top + r[1] as f64 * s, ox + left + r[2] as f64 * s, oy + top + r[3] as f64 * s]
            };
            if let Some(sr) = &self.search {
                for (hi, (p, rects)) in sr.hits.iter().enumerate() {
                    if visible.iter().any(|v| v.0 == *p) {
                        let c = if Some(hi) == sr.cur { 0xFF9A3C } else { ui::YELLOW };
                        tints.extend(rects.iter().map(|r| (to_win(*p, r), c)));
                    }
                }
            }
            if let Some(td) = &self.tdrag {
                match self.tool {
                    Tool::Mark(_) => tints.extend(self.selection(td).iter().map(|r| (to_win(td.page, r), 0x9FD0FF))),
                    Tool::Ink | Tool::Shape(_) => {
                        let (left, top) = self.page_origin(d, td.page, s);
                        let pt = |p: (f32, f32)| ((left + p.0 as f64 * s) as f32, (top + p.1 as f64 * s) as f32);
                        let mut pb = tiny_skia::PathBuilder::new();
                        match self.tool {
                            Tool::Ink => {
                                for (i, p) in td.points.iter().enumerate() {
                                    let (x, y) = pt(*p);
                                    if i == 0 { pb.move_to(x, y) } else { pb.line_to(x, y) }
                                }
                            }
                            Tool::Shape(kind) => {
                                let ((x0, y0), (x1, y1)) = (pt(td.start), pt(td.cur));
                                if let Some(r) = tiny_skia::Rect::from_ltrb(x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)) {
                                    if kind == Kind::Circle { pb.push_oval(r) } else { pb.push_rect(r) }
                                }
                            }
                            _ => {}
                        }
                        if let (Some(path), Some(mut pm)) = (pb.finish(), Pixmap::new(vw as u32, vh as u32)) {
                            let st = tiny_skia::Stroke { width: (2.0 * s) as f32, line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
                            pm.stroke_path(&path, &ui::paint(0xE61F33), &st, tiny_skia::Transform::identity(), None);
                            pen = Some(pm);
                        }
                    }
                    _ => {}
                }
            }
        }
        let Some(surface) = self.surface.as_mut() else { return };
        if surface.resize(win_w, win_h).is_err() {
            return;
        }
        let Ok(mut buf) = surface.buffer_mut() else { return };
        buf.fill(ui::BG);
        let (bw, bh) = (win_w.get() as usize, win_h.get() as usize);
        // pages, clipped to the page view
        let (cx0, cy0, cx1, cy1) = (ox as i32, oy as i32, (ox + vw) as i32, (oy + vh) as i32);
        for &(i, left, top, pw, ph) in &visible {
            let band = self.bands.iter().find(|b| b.page == i);
            for y in (top + cy0).max(cy0)..(top + cy0 + ph).min(cy1) {
                let py = y - cy0 - top;
                let row = &mut buf[y as usize * bw..(y as usize + 1) * bw];
                for x in (left + cx0).max(cx0)..(left + cx0 + pw).min(cx1) {
                    let px = x - cx0 - left;
                    // white where the band is missing (page failed to render) so the page still shows
                    row[x as usize] = band
                        .filter(|b| px >= b.x0 && py >= b.y0)
                        .and_then(|b| b.pm.pixel((px - b.x0) as u32, (py - b.y0) as u32))
                        .map(|c| (c.red() as u32) << 16 | (c.green() as u32) << 8 | c.blue() as u32)
                        .unwrap_or(0xffffff);
                }
            }
        }
        for (r, c) in &tints {
            ui::tint(&mut buf, bw, [r[0].max(ox), r[1].max(oy), r[2].min(ox + vw), r[3].min(oy + vh)], *c);
        }
        if let Some(pm) = &pen {
            ui::blend(&mut buf, bw, bh, pm, ox as i32, oy as i32);
        }
        if let Some(pm) = &message {
            ui::blit(&mut buf, bw, bh, pm, ox as i32, (oy + vh / 2.0) as i32 - pm.height() as i32);
        }
        if let Some(pm) = &side {
            ui::blit(&mut buf, bw, bh, pm, 0, oy as i32);
        }
        ui::blit(&mut buf, bw, bh, &top, 0, 0);
        ui::blit(&mut buf, bw, bh, &status, 0, status_y);
        let _ = buf.present();
    }

    /// Renders what is missing on screen; returns (page, left, top, width, height) in view pixels.
    fn render_bands(&mut self) -> Vec<(usize, i32, i32, i32, i32)> {
        let s = self.scale();
        let (vw, vh) = self.view_size();
        let (cw, _) = self.content_size(s);
        let mut visible = Vec::new();
        if let Some(d) = self.doc.as_ref() {
            for i in Self::page_at(d, self.scroll_y, s)..d.sizes.len() {
                let top = Self::page_top(d, i, s) - self.scroll_y;
                if top >= vh {
                    break;
                }
                let (pw, ph) = (d.sizes[i].0 * s, d.sizes[i].1 * s);
                if top + ph <= 0.0 {
                    continue;
                }
                let left = ((cw.max(vw) - pw) / 2.0).floor() - self.scroll_x;
                visible.push((i, left.round() as i32, top.round() as i32, pw.ceil() as i32, ph.ceil() as i32));
            }
        }
        self.bands.retain(|b| b.scale == s && visible.iter().any(|v| v.0 == b.page));
        for &(i, left, top, pw, ph) in &visible {
            // the part of the page on screen, in page pixels
            let (vx0, vy0) = ((-left).max(0), (-top).max(0));
            let (vx1, vy1) = ((vw as i32 - left).min(pw), (vh as i32 - top).min(ph));
            let covered = self.bands.iter().any(|b| b.page == i && b.x0 <= vx0 && b.y0 <= vy0 && b.x0 + b.pm.width() as i32 >= vx1 && b.y0 + b.pm.height() as i32 >= vy1);
            if covered {
                continue;
            }
            // half a screen extra on each side, so normal scrolling reuses the band
            let (mx, my) = (vw as i32 / 2, vh as i32 / 2);
            let (x0, y0) = ((vx0 - mx).max(0), (vy0 - my).max(0));
            let (x1, y1) = ((vx1 + mx).min(pw), (vy1 + my).min(ph));
            let extra = self.extras(i);
            let d = self.doc.as_ref().unwrap();
            self.bands.retain(|b| b.page != i);
            match render_safe(&d.doc, i, s, x0, y0, (x1 - x0).max(1) as u32, (y1 - y0).max(1) as u32, &extra) {
                Some(pm) => self.bands.push(Band { page: i, scale: s, x0, y0, pm }),
                None => self.status = format!("Page {} could not be drawn", i + 1),
            }
        }
        visible
    }

    fn draw_top(&self) -> Pixmap {
        let k = self.k() as f32;
        let (w, _) = self.win_size();
        let th = self.tab_h() as f32;
        let mut pm = Pixmap::new(w as u32, self.top_h() as u32).unwrap();
        ui::fill(&mut pm, Rect::new(0.0, 0.0, w as f32, th), ui::BG);
        ui::fill(&mut pm, Rect::new(0.0, th, w as f32, self.tool_h() as f32), ui::CHROME);
        let ph = pm.height() as f32;
        ui::fill(&mut pm, Rect::new(0.0, ph - k, w as f32, k), ui::BORDER);
        let fs = 13.0 * k;
        let n_pages = self.doc.as_ref().map(|d| d.sizes.len()).unwrap_or(0);
        for (r, a) in self.layout() {
            let hover = self.hover == Some(a);
            match a {
                Act::Tab(i) => {
                    let active = i == self.active;
                    ui::round_rect(&mut pm, Rect::new(r.x, r.y, r.w, r.h + 6.0 * k), 6.0 * k, if active { ui::CHROME } else if hover { ui::SURFACE } else { ui::BG });
                    if active {
                        ui::fill(&mut pm, Rect::new(r.x + 8.0 * k, r.y, r.w - 16.0 * k, 2.0 * k), ui::YELLOW);
                    }
                    let name = self.ui.fit(&self.tabs[i].name(), fs, r.w - 44.0 * k);
                    self.ui.text(&mut pm, &name, r.x + 12.0 * k, r.y + r.h / 2.0, fs, if active { ui::TEXT } else { ui::MUTED });
                }
                Act::CloseTab(_) => {}
                Act::Field(f) => {
                    let focused = self.focus == Some(f);
                    ui::round_rect(&mut pm, r, 4.0 * k, if focused { ui::YELLOW } else { ui::BORDER });
                    ui::round_rect(&mut pm, Rect::new(r.x + k, r.y + k, r.w - 2.0 * k, r.h - 2.0 * k), 3.0 * k, ui::SURFACE);
                    let t = if focused {
                        format!("{}|", self.field)
                    } else {
                        match f {
                            Field::Page if n_pages > 0 => format!("{}", self.current_page() + 1),
                            Field::Zoom if self.doc.is_some() => format!("{}%", self.zoom_percent()),
                            Field::Search => self.search.as_ref().map(|s| s.query.clone()).unwrap_or_default(),
                            _ => String::new(),
                        }
                    };
                    if f == Field::Search {
                        // search: icon, then the query left aligned (or a muted placeholder)
                        self.ui.icon(&mut pm, ui::I_SEARCH, Rect::new(r.x, r.y, 30.0 * k, r.h), 13.0 * k, ui::MUTED);
                        let (t, c) = if t.is_empty() { ("Search (Ctrl+F)".to_string(), ui::MUTED) } else { (self.ui.fit(&t, fs, r.w - 40.0 * k), ui::TEXT) };
                        self.ui.text(&mut pm, &t, r.x + 30.0 * k, r.y + r.h / 2.0, fs, c);
                        continue;
                    }
                    let tw = self.ui.width(&t, fs);
                    self.ui.text(&mut pm, &t, r.x + (r.w - tw) / 2.0, r.y + r.h / 2.0, fs, ui::TEXT);
                    if f == Field::Page {
                        self.ui.text(&mut pm, &format!("/ {n_pages}"), r.x + r.w + 8.0 * k, r.y + r.h / 2.0, fs, ui::MUTED);
                    }
                }
                _ => {
                    let on = (a == Act::Pane && self.sidebar)
                        || (a == Act::FitWidth && self.zoom == Zoom::FitWidth)
                        || (a == Act::FitPage && self.zoom == Zoom::FitPage)
                        || a == Act::Tool(self.tool);
                    let dim = match a {
                        Act::Undo => self.edits.undo.is_empty(),
                        Act::Redo => self.edits.redo.is_empty(),
                        Act::Save => self.edits.annots.is_empty(),
                        Act::SearchPrev | Act::SearchNext => self.search.as_ref().is_none_or(|s| s.hits.is_empty()),
                        _ => false,
                    };
                    if (hover && !dim) || on {
                        ui::round_rect(&mut pm, r, 4.0 * k, if on { ui::SELECTION } else { ui::SURFACE });
                    }
                    let c = if on { ui::YELLOW } else if dim { ui::DIM } else { ui::TEXT };
                    if let Act::Tool(t) = a {
                        if let Some((_, ic)) = TOOLS.iter().find(|x| x.0 == t) {
                            self.ui.icon(&mut pm, *ic, r, 16.0 * k, c);
                        }
                        continue;
                    }
                    match a {
                        Act::Undo => self.ui.icon(&mut pm, ui::I_UNDO, r, 16.0 * k, c),
                        Act::Redo => self.ui.icon(&mut pm, ui::I_REDO, r, 16.0 * k, c),
                        Act::Save => {
                            self.ui.icon(&mut pm, ui::I_SAVE, r, 16.0 * k, c);
                            if !dim {
                                // unsaved edits: small yellow dot on the save button
                                ui::round_rect(&mut pm, Rect::new(r.x + r.w - 9.0 * k, r.y + 5.0 * k, 5.0 * k, 5.0 * k), 2.5 * k, ui::YELLOW);
                            }
                        }
                        Act::SearchPrev => self.ui.icon(&mut pm, ui::I_UP, r, 13.0 * k, c),
                        Act::SearchNext => self.ui.icon(&mut pm, ui::I_DOWN, r, 13.0 * k, c),
                        Act::Open => self.ui.icon(&mut pm, ui::I_OPEN, r, 16.0 * k, c),
                        Act::Pane => self.ui.icon(&mut pm, ui::I_PANE, r, 16.0 * k, c),
                        Act::ZoomOut => self.ui.icon(&mut pm, ui::I_ZOOM_OUT, r, 16.0 * k, c),
                        Act::ZoomIn => self.ui.icon(&mut pm, ui::I_ZOOM_IN, r, 16.0 * k, c),
                        Act::FitWidth | Act::FitPage => {
                            let t = if a == Act::FitWidth { "Fit width" } else { "Fit page" };
                            let tw = self.ui.width(t, fs);
                            self.ui.text(&mut pm, t, r.x + (r.w - tw) / 2.0, r.y + r.h / 2.0, fs, c);
                        }
                        _ => {}
                    }
                }
            }
        }
        // close buttons drawn last so they sit on top of their tab
        for (r, a) in self.layout() {
            if let Act::CloseTab(_) = a {
                if self.hover == Some(a) {
                    ui::round_rect(&mut pm, r, 4.0 * k, ui::SELECTION);
                }
                self.ui.icon(&mut pm, ui::I_CLOSE, r, 10.0 * k, ui::MUTED);
            }
        }
        pm
    }

    fn draw_status(&self) -> Pixmap {
        let k = self.k() as f32;
        let (w, _) = self.win_size();
        let h = self.status_h() as f32;
        let mut pm = Pixmap::new(w as u32, h as u32).unwrap();
        ui::fill(&mut pm, Rect::new(0.0, 0.0, w as f32, h), ui::CHROME);
        ui::fill(&mut pm, Rect::new(0.0, 0.0, w as f32, k), ui::BORDER);
        let fs = 12.0 * k;
        let mut left = String::new();
        if let Some(d) = &self.doc {
            left = format!("Page {} of {}    {}%", self.current_page() + 1, d.sizes.len(), self.zoom_percent());
        }
        self.ui.text(&mut pm, &left, 12.0 * k, h / 2.0, fs, ui::MUTED);
        let lw = self.ui.width(&left, fs);
        let x = 36.0 * k + lw;
        if self.focus == Some(Field::Note) {
            let t = format!("Note text, Enter to keep: {}|", self.field);
            self.ui.text(&mut pm, &t, x, h / 2.0, fs, ui::YELLOW);
        } else {
            let msg = self.search_status().unwrap_or_else(|| self.status.clone());
            self.ui.text(&mut pm, &msg, x, h / 2.0, fs, ui::AQUA);
        }
        let rw = self.ui.width(&self.ram, fs);
        self.ui.text(&mut pm, &self.ram, w as f32 - rw - 12.0 * k, h / 2.0, fs, ui::MUTED);
        pm
    }

    fn keep_thumb_visible(&mut self, page: usize) {
        let Some(d) = &self.doc else { return };
        let (_, ts, label) = self.thumb_geometry();
        let top = self.thumb_top(d, page);
        let bottom = top + d.sizes[page].1 * ts + label;
        let (_, vh) = self.view_size();
        if top < self.side_scroll {
            self.side_scroll = top - 12.0 * self.k();
        } else if bottom > self.side_scroll + vh {
            self.side_scroll = bottom - vh + 12.0 * self.k();
        }
        self.side_scroll = self.side_scroll.max(0.0);
    }

    /// Thumbnails on screen only; at most two new ones per frame so scrolling stays smooth.
    fn draw_sidebar(&mut self) -> Option<Pixmap> {
        let k = self.k();
        let (_, vh) = self.view_size();
        let sw = self.side_w();
        let mut pm = Pixmap::new(sw as u32, vh as u32)?;
        ui::fill(&mut pm, Rect::new(0.0, 0.0, sw as f32, vh as f32), ui::CHROME);
        ui::fill(&mut pm, Rect::new(sw as f32 - k as f32, 0.0, k as f32, vh as f32), ui::BORDER);
        let Some(d) = &self.doc else { return Some(pm) };
        let (tw, ts, label) = self.thumb_geometry();
        let cur = self.current_page();
        let mut shown = Vec::new();
        for i in 0..d.sizes.len() {
            let top = self.thumb_top(d, i) - self.side_scroll;
            let th = d.sizes[i].1 * ts;
            if top > vh {
                break;
            }
            if top + th + label < 0.0 {
                continue;
            }
            shown.push((i, top, th));
        }
        self.thumbs.retain(|t| shown.iter().any(|s| s.0 == t.0));
        let mut budget = 2;
        let mut missing = false;
        for &(i, _, th) in &shown {
            if self.thumbs.iter().any(|t| t.0 == i) {
                continue;
            }
            if budget == 0 {
                missing = true;
                continue;
            }
            budget -= 1;
            let extra = self.extras(i);
            let d = self.doc.as_ref().unwrap();
            if let Some(p) = render_safe(&d.doc, i, ts, 0, 0, tw.ceil() as u32, th.ceil().max(1.0) as u32, &extra) {
                self.thumbs.push((i, p));
            }
        }
        let x = ((sw - tw) / 2.0) as f32;
        let fs = 11.0 * k as f32;
        for &(i, top, th) in &shown {
            let r = Rect::new(x, top as f32, tw as f32, th as f32);
            if i == cur {
                ui::round_rect(&mut pm, Rect::new(r.x - 3.0 * k as f32, r.y - 3.0 * k as f32, r.w + 6.0 * k as f32, r.h + 6.0 * k as f32), 3.0 * k as f32, ui::YELLOW);
            }
            match self.thumbs.iter().find(|t| t.0 == i) {
                Some((_, t)) => pm.draw_pixmap(r.x as i32, r.y as i32, t.as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::identity(), None),
                None => ui::fill(&mut pm, r, 0xffffff),
            }
            let n = format!("{}", i + 1);
            let nw = self.ui.width(&n, fs);
            self.ui.text(&mut pm, &n, r.x + (r.w - nw) / 2.0, r.y + r.h + label as f32 / 2.0, fs, if i == cur { ui::YELLOW } else { ui::MUTED });
        }
        if missing {
            self.redraw();
        }
        Some(pm)
    }

    fn sidebar_click(&mut self, y: f64) {
        let Some(d) = &self.doc else { return };
        let (_, ts, label) = self.thumb_geometry();
        let y = y - self.view_origin().1 + self.side_scroll;
        for i in 0..d.sizes.len() {
            let top = self.thumb_top(d, i);
            if y >= top && y < top + d.sizes[i].1 * ts + label {
                self.go_to_position(i as f64);
                return;
            }
        }
    }

    /// Ten seconds without input: crop bands to the screen, drop thumbnails, give memory back.
    fn idle(&mut self) {
        let (vw, vh) = self.view_size();
        let s = self.scale();
        if let Some(d) = &self.doc {
            let (cw, _) = self.content_size(s);
            for b in &mut self.bands {
                let top = Self::page_top(d, b.page, s) - self.scroll_y;
                let left = ((cw.max(vw) - d.sizes[b.page].0 * s) / 2.0).floor() - self.scroll_x;
                let (x0, y0) = ((-left).max(0.0) as i32, (-top).max(0.0) as i32);
                let (x1, y1) = ((vw - left) as i32, (vh - top) as i32);
                let (cx0, cy0) = (x0.max(b.x0), y0.max(b.y0));
                let (cx1, cy1) = (x1.min(b.x0 + b.pm.width() as i32), y1.min(b.y0 + b.pm.height() as i32));
                let (cw, ch) = ((cx1 - cx0).max(0) as u32, (cy1 - cy0).max(0) as u32);
                if cw > 0 && ch > 0 && cw * ch < b.pm.width() * b.pm.height() {
                    if let Some(c) = tiny_skia::IntRect::from_xywh(cx0 - b.x0, cy0 - b.y0, cw, ch).and_then(|r| b.pm.clone_rect(r)) {
                        b.pm = c;
                        b.x0 = cx0;
                        b.y0 = cy0;
                    }
                }
            }
        }
        self.thumbs.clear();
        self.thumbs.shrink_to_fit();
        self.bands.shrink_to_fit();
        self.remember_position();
        session::save(&self.tabs, self.active);
        platform::trim_memory();
    }

    fn tick(&mut self) {
        let ram = platform::private_bytes().map(|b| format!("RAM {:.1} MB", b as f64 / 1048576.0)).unwrap_or_default();
        if ram != self.ram {
            self.ram = ram;
            self.redraw();
        }
        if !self.idle_done && self.last_input.elapsed() >= IDLE {
            self.idle_done = true;
            self.idle();
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        // 1100 x 850, shrunk to fit smaller or high DPI screens
        let (mw, mh) = el.primary_monitor().map(|m| {
            let s = m.size().to_logical::<f64>(m.scale_factor());
            (s.width, s.height)
        }).unwrap_or((1920.0, 1080.0));
        let size = LogicalSize::new(1100.0f64.min(mw * 0.9), 850.0f64.min(mh * 0.85));
        let attrs = Window::default_attributes().with_title("Azaro Reader").with_inner_size(size);
        #[cfg(windows)]
        let attrs = {
            use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
            use winit::window::Icon;
            // Icon 1 is brand/logo/apps/pdf/azaro-pdf.ico, put into the exe by build.rs
            attrs.with_window_icon(Icon::from_resource(1, None).ok()).with_taskbar_icon(Icon::from_resource(1, None).ok())
        };
        let Ok(w) = el.create_window(attrs) else {
            el.exit();
            return;
        };
        let w = Rc::new(w);
        let surface = softbuffer::Context::new(w.clone()).and_then(|c| softbuffer::Surface::new(&c, w.clone()));
        match surface {
            Ok(s) => self.surface = Some(s),
            Err(e) => {
                eprintln!("cannot draw to the window: {e}");
                el.exit();
            }
        }
        self.window = Some(w);
        self.redraw();
    }

    fn new_events(&mut self, _el: &ActiveEventLoop, cause: StartCause) {
        if let StartCause::ResumeTimeReached { .. } = cause {
            self.tick();
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if self.scan() {
            // keep scanning between frames until every page is searched
            el.set_control_flow(ControlFlow::Poll);
            return;
        }
        // one wake up a second for the RAM reading and the idle check
        el.set_control_flow(ControlFlow::WaitUntil(Instant::now() + Duration::from_secs(1)));
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if !matches!(event, WindowEvent::RedrawRequested) {
            self.last_input = Instant::now();
            self.idle_done = false;
        }
        match event {
            WindowEvent::CloseRequested => {
                self.remember_position();
                self.stash_edits();
                let dirty: Vec<String> = self.stash.iter().filter(|(_, e)| !e.annots.is_empty()).map(|(p, _)| p.clone()).collect();
                for p in dirty {
                    if !self.settle_edits(&p) {
                        // cancelled: stay open with the edits still there
                        if let Some(t) = self.tabs.get(self.active) {
                            self.edits = self.stash.remove(&t.path).unwrap_or_default();
                        }
                        return self.redraw();
                    }
                    self.stash.remove(&p);
                }
                session::save(&self.tabs, self.active);
                el.exit();
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.clamp_scroll();
                self.redraw();
            }
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(d) = self.drag {
                    self.scroll_by(d.x - position.x, d.y - position.y);
                    self.drag = Some(position);
                }
                if let Some(page) = self.tdrag.as_ref().map(|t| t.page) {
                    let p = self.point_on(page, position.x, position.y);
                    if let Some(td) = self.tdrag.as_mut() {
                        td.cur = p;
                        td.points.push(p);
                    }
                    self.redraw();
                }
                self.cursor = position;
                let h = self.hit();
                if h != self.hover {
                    self.hover = h;
                    self.redraw();
                }
            }
            WindowEvent::CursorLeft { .. } => {
                self.hover = None;
                self.redraw();
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                if state == ElementState::Released {
                    self.drag = None;
                    return self.tool_up();
                }
                if let Some(a) = self.hit() {
                    return self.act(a);
                }
                let (ox, oy) = self.view_origin();
                let (x, y) = (self.cursor.x, self.cursor.y);
                if self.focus == Some(Field::Note) {
                    self.commit_field();
                }
                self.focus = None;
                if y > oy && x < ox {
                    self.sidebar_click(y);
                } else if y > oy && x >= ox {
                    // the select tool drags the page like a hand, the others edit
                    self.tool_down(x, y);
                }
                self.redraw();
            }
            WindowEvent::DroppedFile(p) => self.open(&p.to_string_lossy()),
            WindowEvent::MouseWheel { delta, .. } => {
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x as f64 * LINE, y as f64 * LINE),
                    MouseScrollDelta::PixelDelta(p) => (p.x, p.y),
                };
                if self.sidebar && self.cursor.x < self.side_w() {
                    self.side_scroll = (self.side_scroll - dy).max(0.0);
                    self.redraw();
                } else if self.mods.control_key() {
                    self.zoom_step(if dy > 0.0 { 1.1 } else { 1.0 / 1.1 });
                } else if self.mods.shift_key() {
                    self.scroll_by(-dy, 0.0);
                } else {
                    self.scroll_by(-dx, -dy);
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                self.key(&event.logical_key, event.text.as_deref());
            }
            _ => {}
        }
    }
}
