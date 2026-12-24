//! The reader window: tab bar, toolbar, thumbnail sidebar, page view, status bar.
//! Only the active tab's document is loaded; other tabs keep path, zoom and position.
//! Only the part of each visible page near the screen is rendered and kept.

#[path = "viewer/scripted.rs"]
mod scripted;

use crate::annot::{self, Annot, Kind};
use scripted::Scripted;
use crate::document::Document;
use crate::html::{self, HtmlDoc};
use crate::note::Paper;
use crate::notepane::NotePane;
use crate::platform;
use crate::render;
use crate::session::{self, Tab, Zoom};
use crate::text::{self, Glyph, LinkTarget, PageLink};
use crate::ui::{self, Rect, Ui};
use crate::worker::{Job, Worker, is_html_path, render_safe};
use crate::writer;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::num::NonZeroU32;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, Window, WindowId};

const GAP: f64 = 12.0;
const LINE: f64 = 60.0;
const IDLE: Duration = Duration::from_secs(10);
const TEXT_SIZES: [f32; 6] = [10.0, 12.0, 14.0, 18.0, 24.0, 36.0];

/// A rendered window of one page, in page pixels at `scale`.
struct Band {
    page: usize,
    scale: f64,
    x0: i32,
    y0: i32,
    pm: Pixmap,
}

enum DocData {
    Pdf(Document),
    Html(Arc<HtmlDoc>),
}

struct Doc {
    data: DocData,
    /// page sizes in points after rotation
    sizes: Vec<(f64, f64)>,
    /// tops[i] = sum of heights before page i, in points
    tops: Vec<f64>,
    max_w: f64,
    max_h: f64,
    mem_bytes: u64,
    scripted: Option<Scripted>,
}

fn page_metrics(sizes: &[(f64, f64)]) -> (Vec<f64>, f64, f64) {
    let mut tops = Vec::with_capacity(sizes.len() + 1);
    let mut acc = 0.0;
    for s in sizes {
        tops.push(acc);
        acc += s.1;
    }
    tops.push(acc);
    let max_w = sizes.iter().map(|s| s.0).fold(1.0, f64::max);
    let max_h = sizes.iter().map(|s| s.1).fold(1.0, f64::max);
    (tops, max_w, max_h)
}

impl Doc {
    fn new(data: DocData, sizes: Vec<(f64, f64)>, scripted: Option<Scripted>, mem_bytes: u64) -> Self {
        let (tops, max_w, max_h) = page_metrics(&sizes);
        Self { data, sizes, tops, max_w, max_h, mem_bytes, scripted }
    }
    fn set_html(&mut self, h: Arc<HtmlDoc>) {
        let sizes = vec![(h.width, html::PAGE_H); h.page_count()];
        let (tops, max_w, max_h) = page_metrics(&sizes);
        self.data = DocData::Html(h);
        self.sizes = sizes;
        self.tops = tops;
        self.max_w = max_w;
        self.max_h = max_h;
        self.mem_bytes = self.mem_bytes.max((self.sizes.len() as u64).saturating_mul(16 * 1024));
    }
    fn is_pdf(&self) -> bool {
        matches!(self.data, DocData::Pdf(_))
    }
    fn pdf(&self) -> Option<&Document> {
        match &self.data {
            DocData::Pdf(d) => Some(d),
            DocData::Html(_) => None,
        }
    }
    fn pdf_page(&self, p: usize) -> Option<crate::document::Page> {
        self.pdf()?.page(p)
    }
    fn extract_text(&self, p: usize) -> Vec<Glyph> {
        match &self.data {
            DocData::Pdf(d) => catch_unwind(AssertUnwindSafe(|| d.page(p).map(|pg| render::extract_text(d, &pg)))).ok().flatten().unwrap_or_default(),
            DocData::Html(h) => h.extract_text(p),
        }
    }
    fn page_links(&self, p: usize) -> Vec<PageLink> {
        match &self.data {
            DocData::Pdf(d) => catch_unwind(AssertUnwindSafe(|| d.page(p).map(|pg| render::page_links(d, &pg)))).ok().flatten().unwrap_or_default(),
            DocData::Html(h) => h.page_links(p),
        }
    }
    fn render_region(&self, page: usize, s: f64, x0: i32, y0: i32, w: u32, h: u32, extra: &[render::Appearance]) -> Option<Pixmap> {
        match &self.data {
            DocData::Pdf(d) => render_safe(d, page, s, x0, y0, w, h, extra),
            DocData::Html(html) => html.render_region(page, s, x0, y0, w, h),
        }
    }
    fn title(&self) -> Option<&str> {
        match &self.data {
            DocData::Html(h) if !h.title.is_empty() => Some(&h.title),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Field {
    Page,
    Zoom,
    Search,
    /// text of the sticky note just placed, typed in the status bar
    Note,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Tool {
    Select,
    Pan,
    Mark(Kind),
    Ink,
    Shape(Kind),
    Note,
    Text,
}

#[derive(Debug)]
enum AppEvent {
    Wake,
    Open(String),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum CtxAct {
    OpenLink,
    CopyLink,
    Copy,
    Mark(Kind),
    EditNote,
    DeleteNote,
    FitWidth,
    FitPage,
    OpenBrowser,
}

struct CtxMenu {
    x: f32,
    y: f32,
    link: Option<LinkTarget>,
    note: Option<OpenNote>,
    items: Vec<(&'static str, CtxAct)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Act {
    Tab(usize),
    CloseTab(usize),
    CompactRibbon,
    Open,
    Pane,
    ZoomOut,
    ZoomIn,
    FitWidth,
    FitPage,
    Field(Field),
    Tool(Tool),
    ColorMenu,
    Color(usize),
    TextSize,
    Notebook,
    Overflow,
    Undo,
    Redo,
    Save,
    OpenBrowser,
    SearchPrev,
    SearchNext,
    NoteCard,
    CloseNote,
    DeleteNote,
    Ctx(usize),
    PrevPage,
    NextPage,
    NavMore,
    GoTop,
    GoBottom,
}

fn is_nav_act(a: Option<Act>) -> bool {
    matches!(a, Some(Act::PrevPage | Act::NextPage | Act::NavMore | Act::GoTop | Act::GoBottom))
}

const TOOLS: [(Tool, ui::Icon); 10] = [
    (Tool::Select, ui::I_SELECT),
    (Tool::Pan, ui::I_PAN),
    (Tool::Mark(Kind::Highlight), ui::I_HIGHLIGHT),
    (Tool::Mark(Kind::Underline), ui::I_UNDERLINE),
    (Tool::Mark(Kind::StrikeOut), ui::I_STRIKE),
    (Tool::Ink, ui::I_INK),
    (Tool::Shape(Kind::Square), ui::I_RECT),
    (Tool::Shape(Kind::Circle), ui::I_ELLIPSE),
    (Tool::Note, ui::I_NOTE),
    (Tool::Text, ui::I_TEXT),
];

/// A text box being typed on a page, not yet one of the edits.
struct Typing {
    page: usize,
    /// top left corner in page points
    at: (f32, f32),
    text: String,
    /// the unsaved box this replaces
    replaces: Option<usize>,
}

/// A press on an unsaved text box: a drag moves it, a click opens it.
struct TextMove {
    index: usize,
    from: PhysicalPosition<f64>,
}

/// Search runs a few pages per frame from the current page onwards, wrapping round.
struct Search {
    query: String,
    next: usize,
    scanned: usize,
    hits: Vec<(usize, Vec<[f32; 4]>)>,
    cur: Option<usize>,
}

/// Active word/line text selection across one or more pages (page points, top left origin).
struct TextSel {
    start: (usize, (f32, f32)),
    end: (usize, (f32, f32)),
    origin_px: (f64, f64),
    moved: bool,
    dragging: bool,
    rects: Vec<(usize, Vec<[f32; 4]>)>,
}

/// A tool drag over pages, points in page points (top left origin).
struct ToolDrag {
    start_page: usize,
    end_page: usize,
    start: (f32, f32),
    cur: (f32, f32),
    moved: bool,
    points: Vec<(f32, f32)>,
    rects: Vec<(usize, Vec<[f32; 4]>)>,
}

/// Sticky note currently opened in the floating Note Card.
#[derive(Clone)]
enum OpenNote {
    Edit(usize),
    Saved(usize, [f32; 4], u32, String),
}

/// Unsaved edits of one document with their undo and redo snapshots.
#[derive(Default)]
struct Edits {
    annots: Vec<Annot>,
    undo: Vec<Vec<Annot>>,
    redo: Vec<Vec<Annot>>,
}

struct ReaderWin {
    window: Option<Rc<Window>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    ui: Rc<Ui>,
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
    nav_until: Option<Instant>,
    nav_more: bool,
    tool: Tool,
    color: u32,
    color_menu: bool,
    overflow_menu: bool,
    ribbon_scale: f64,
    ribbon_resize: Option<(f64, f64)>,
    compact: bool,
    divider_hover: bool,
    divider_click: Option<Instant>,
    ctx_menu: Option<CtxMenu>,
    edits: Edits,
    /// edits of the tabs that are not active, by path
    stash: HashMap<String, Edits>,
    search: Option<Search>,
    glyphs: Vec<(usize, Vec<Glyph>)>,
    links: Vec<(usize, Vec<PageLink>)>,
    hover_link: Option<String>,
    back_stack: Vec<f64>,
    pan_origin: Option<PhysicalPosition<f64>>,
    sel: Option<TextSel>,
    tdrag: Option<ToolDrag>,
    open_note: Option<OpenNote>,
    typing: Option<Typing>,
    text_move: Option<TextMove>,
    /// text has its own colour, so typing in black does not turn the highlighter black
    text_color: u32,
    text_size: f32,
    pane: NotePane,
    /// closing again after a note failed to save quits anyway
    close_warned: bool,
    last_click: Option<(Instant, PhysicalPosition<f64>)>,
    top_cache: Option<(u64, Pixmap)>,
    status_cache: Option<(u64, Pixmap)>,
    hi_timer: bool,
    worker: Option<Rc<RefCell<Worker>>>,
    next_load: Rc<Cell<u64>>,
    /// bumped on every file load (the worker reopens) and every edit (old results dropped)
    load: u64,
    generation: u64,
    /// distance a wheel notch or key still has to glide, eased in by draw()
    glide: f64,
    /// last vertical scroll direction, so pages are drawn ahead on the side being scrolled to
    down: bool,
    last_y: f64,
    last_frame: Instant,
    frame_time: Duration,
    wake: Arc<std::sync::Mutex<Option<Box<dyn Fn() + Send>>>>,
}

#[derive(Clone, Copy)]
struct TabDrag {
    src_win: WindowId,
    tab_index: usize,
    start: PhysicalPosition<f64>,
    moved: bool,
}

struct MovedTab {
    tab: Tab,
    edits: Edits,
    doc: Option<Doc>,
    error: Option<String>,
    pending_pos: Option<f64>,
    zoom: Zoom,
    scroll_x: f64,
    scroll_y: f64,
    side_scroll: f64,
    bands: Vec<Band>,
    thumbs: Vec<(usize, Pixmap)>,
    glyphs: Vec<(usize, Vec<Glyph>)>,
    links: Vec<(usize, Vec<PageLink>)>,
    search: Option<Search>,
    load: u64,
    generation: u64,
}

struct MultiApp {
    wins: Vec<ReaderWin>,
    ui: Rc<Ui>,
    worker: Option<Rc<RefCell<Worker>>>,
    next_load: Rc<Cell<u64>>,
    wake: Arc<std::sync::Mutex<Option<Box<dyn Fn() + Send>>>>,
    tab_drag: Option<TabDrag>,
}

impl ReaderWin {
    fn new(
        ui: Rc<Ui>,
        worker: Option<Rc<RefCell<Worker>>>,
        next_load: Rc<Cell<u64>>,
        wake: Arc<std::sync::Mutex<Option<Box<dyn Fn() + Send>>>>,
        tabs: Vec<Tab>,
        active: usize,
    ) -> Self {
        Self {
            window: None,
            surface: None,
            ui,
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
            nav_until: None,
            nav_more: false,
            tool: Tool::Select,
            color: crate::annot::PALETTE[0],
            color_menu: false,
            overflow_menu: false,
            ribbon_scale: 1.0,
            ribbon_resize: None,
            compact: false,
            divider_hover: false,
            divider_click: None,
            ctx_menu: None,
            edits: Edits::default(),
            stash: HashMap::new(),
            search: None,
            glyphs: Vec::new(),
            links: Vec::new(),
            hover_link: None,
            back_stack: Vec::new(),
            pan_origin: None,
            sel: None,
            tdrag: None,
            open_note: None,
            typing: None,
            text_move: None,
            text_color: annot::BLACK,
            text_size: 14.0,
            pane: NotePane::default(),
            close_warned: false,
            last_click: None,
            top_cache: None,
            status_cache: None,
            hi_timer: false,
            worker,
            next_load,
            load: 0,
            generation: 0,
            glide: 0.0,
            down: true,
            last_y: 0.0,
            last_frame: Instant::now(),
            frame_time: Duration::from_millis(16),
            wake,
        }
    }
}

pub fn run(path: Option<String>) {
    let (tabs, active) = session::load();
    let ui = Rc::new(Ui::load());
    let next_load = Rc::new(Cell::new(0));
    let wake: Arc<std::sync::Mutex<Option<Box<dyn Fn() + Send>>>> = Arc::new(std::sync::Mutex::new(None));
    let mut win = ReaderWin::new(ui.clone(), None, next_load.clone(), wake.clone(), tabs, active);
    match path {
        Some(p) => win.open(&p),
        None if !win.tabs.is_empty() => win.load_active(),
        None => {}
    }
    let mut app = MultiApp {
        wins: vec![win],
        ui,
        worker: None,
        next_load,
        wake,
        tab_drag: None,
    };
    match EventLoop::<AppEvent>::with_user_event().build() {
        Ok(el) => {
            let p1 = el.create_proxy();
            let wk = Rc::new(RefCell::new(Worker::start(move || {
                let _ = p1.send_event(AppEvent::Wake);
            })));
            app.worker = Some(wk.clone());
            app.wins[0].worker = Some(wk);
            let p2 = el.create_proxy();
            platform::start_instance_listener(move |msg| {
                let _ = p2.send_event(AppEvent::Open(msg));
            });
            let p3 = el.create_proxy();
            if let Ok(mut w) = app.wake.lock() {
                *w = Some(Box::new(move || {
                    let _ = p3.send_event(AppEvent::Wake);
                }));
            }
            if app.wins[0].doc.as_ref().is_some_and(|d| d.scripted.is_some()) {
                let _ = el.create_proxy().send_event(AppEvent::Wake);
            }
            let _ = el.run_app(&mut app);
        }
        Err(e) => eprintln!("cannot start the window: {e}"),
    }
}

fn open_doc(path: &str) -> Result<Doc, String> {
    open_doc_within(path, platform::MEM_LIMIT)
}

/// `limit` is only lowered by tests, to check refusal without building a huge file.
fn open_doc_within(path: &str, limit: u64) -> Result<Doc, String> {
    if !std::path::Path::new(path).exists() {
        return Err("file not found, it may have been moved or deleted".into());
    }
    let before = platform::private_bytes().unwrap_or(0);
    let (data, sizes) = if is_html_path(path) {
        let h = catch_unwind(|| HtmlDoc::open(path, limit)).map_err(|_| "the HTML file could not be read".to_string())??;
        let n = h.page_count();
        let w = h.width;
        (DocData::Html(Arc::new(h)), vec![(w, html::PAGE_H); n])
    } else {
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
        (DocData::Pdf(doc), sizes)
    };
    // measured after parsing, the biggest step of opening; drop the file and give memory back
    // rather than let one document push the reader past the limit
    if let Err(e) = platform::check_memory(platform::private_bytes(), limit) {
        drop(data);
        platform::trim_memory();
        return Err(e);
    }
    let after = platform::private_bytes().unwrap_or(before);
    let est = (sizes.len() as u64).saturating_mul(8 * 1024);
    Ok(Doc::new(data, sizes, None, after.saturating_sub(before).max(est)))
}

fn save_edits(src: &str, dst: &str, annots: &[Annot]) -> Result<(), String> {
    catch_unwind(|| {
        let d = Document::open(src)?;
        writer::save(&d, src, dst, annots)
    })
    .map_err(|_| "unexpected error while saving".to_string())?
}

impl ReaderWin {
    fn k(&self) -> f64 {
        self.window.as_ref().map(|w| w.scale_factor()).unwrap_or(1.0)
    }
    fn tab_h(&self) -> f64 { 34.0 * self.k() }
    fn ribbon_unit(&self) -> f32 { (self.k() * self.ribbon_scale) as f32 }
    fn tool_h(&self) -> f64 {
        if self.compact {
            return 0.0;
        }
        let h = self.toolbar_layout().1 as f64;
        let avail = self.win_size().1 - self.tab_h() - self.status_h();
        // Auto-hide toolbar height when the window gets too short so the reading area is never eaten.
        if avail < h + 72.0 * self.k() { 0.0 } else { h }
    }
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
        ((w - self.side_w() - self.note_w()).max(1.0), (h - self.top_h() - self.status_h()).max(1.0))
    }

    fn note_w(&self) -> f64 {
        self.pane.width(self.win_size().0, self.k())
    }

    /// The note pane as (left, top, width, height) in window pixels.
    fn pane_rect(&self) -> (f32, f32, f32, f32) {
        let (w, h) = self.win_size();
        let nw = self.note_w();
        ((w - nw) as f32, self.top_h() as f32, nw as f32, (h - self.top_h() - self.status_h()).max(1.0) as f32)
    }

    fn in_pane(&self) -> bool {
        let (x, y, w, h) = self.pane_rect();
        w > 0.0 && Rect::new(x, y, w, h).contains(self.cursor.x as f32, self.cursor.y as f32)
    }

    fn report(&mut self, r: Result<(), String>) {
        if let Err(e) = r {
            self.status = e;
        }
    }

    fn toggle_note(&mut self, paper: Paper) {
        self.commit_text();
        let Some(path) = self.tabs.get(self.active).map(|t| t.path.clone()) else {
            self.status = "Open a file first, the note belongs to it".into();
            return self.redraw();
        };
        // the page view changes width, so keep the place being read
        let pos = self.position();
        self.focus = None;
        let r = self.pane.toggle(paper, &path);
        self.report(r);
        if let Some(pos) = pos {
            self.go_to_position(pos);
        }
        self.clamp_scroll();
        self.redraw();
    }

    // ---------- text boxes ----------

    fn hit_text(&self, page: usize, pt: (f32, f32)) -> Option<usize> {
        let pg = self.doc.as_ref()?.pdf_page(page)?;
        self.edits.annots.iter().rposition(|a| {
            let r = render::user_to_view_rect(&pg, a.rect);
            a.page == page && a.kind == Kind::FreeText && pt.0 >= r[0] && pt.0 <= r[2] && pt.1 >= r[1] && pt.1 <= r[3]
        })
    }

    fn edit_text(&mut self, index: usize) {
        let Some(a) = self.edits.annots.get(index) else { return };
        let Some(t) = a.text else { return };
        self.text_color = annot::rgb_u32(a.color);
        self.text_size = t.size;
        let page = a.page;
        self.typing = Some(Typing { page, at: t.at, text: a.contents.clone(), replaces: Some(index) });
        // redraw the page without the box, the typing overlay stands in for it
        self.invalidate(Some(page));
    }

    fn commit_text(&mut self) {
        let Some(t) = self.typing.take() else { return };
        let Some(pg) = self.doc.as_ref().and_then(|d| d.pdf_page(t.page)) else { return };
        let text = t.text.trim_end();
        let made = (!text.is_empty()).then(|| Annot::free_text(&pg, t.at, self.text_size, text).with_color(self.text_color));
        match t.replaces {
            None => {
                if let Some(a) = made {
                    self.push_edit(a);
                }
            }
            Some(i) if i < self.edits.annots.len() => {
                if made.as_ref() != Some(&self.edits.annots[i]) {
                    self.edits.undo.push(self.edits.annots.clone());
                    self.edits.redo.clear();
                    match made {
                        Some(a) => self.edits.annots[i] = a,
                        None => {
                            self.edits.annots.remove(i);
                        }
                    }
                }
                self.invalidate(Some(t.page));
            }
            Some(_) => {}
        }
        self.redraw();
    }

    fn cancel_text(&mut self) {
        if let Some(t) = self.typing.take() {
            self.invalidate(Some(t.page));
        }
    }

    fn move_text(&mut self, index: usize, dx: f64, dy: f64) {
        let s = self.scale();
        let Some(a) = self.edits.annots.get(index) else { return };
        let (Some(t), Some(d)) = (a.text, self.doc.as_ref()) else { return };
        let Some(pg) = d.pdf_page(a.page) else { return };
        let (w, h) = d.sizes[a.page];
        let at = ((t.at.0 + (dx / s) as f32).clamp(0.0, (w as f32 - 8.0).max(0.0)), (t.at.1 + (dy / s) as f32).clamp(0.0, (h as f32 - 8.0).max(0.0)));
        let moved = Annot::free_text(&pg, at, t.size, &a.contents).with_color(annot::rgb_u32(a.color));
        let page = a.page;
        self.edits.undo.push(self.edits.annots.clone());
        self.edits.redo.clear();
        self.edits.annots[index] = moved;
        self.invalidate(Some(page));
    }

    fn type_text(&mut self, s: &str) {
        let Some(t) = self.typing.as_mut() else { return };
        let room = 2000usize.saturating_sub(t.text.chars().count());
        let s = s.replace('\r', "");
        if !s.chars().all(annot::printable) {
            self.status = "Text boxes take Latin letters only for now".into();
        }
        t.text.extend(s.chars().filter(|&c| annot::printable(c)).take(room));
    }

    fn typing_key(&mut self, key: &Key, text: Option<&str>) -> bool {
        if self.typing.is_none() {
            return false;
        }
        if self.mods.control_key() {
            let Key::Character(c) = key else { return false };
            match c.as_str() {
                "v" | "V" => {
                    if let Some(p) = platform::paste_text() {
                        self.type_text(&p);
                    }
                }
                "]" | "[" => {
                    let i = TEXT_SIZES.iter().position(|&s| s >= self.text_size).unwrap_or(0);
                    let i = if c.as_str() == "]" { (i + 1).min(TEXT_SIZES.len() - 1) } else { i.saturating_sub(1) };
                    self.text_size = TEXT_SIZES[i];
                }
                // any other shortcut keeps what was typed and then does its own job
                _ => {
                    self.commit_text();
                    return false;
                }
            }
        } else {
            match key {
                Key::Named(NamedKey::Enter) if self.mods.shift_key() => self.type_text("\n"),
                Key::Named(NamedKey::Enter) => self.commit_text(),
                Key::Named(NamedKey::Escape) => self.cancel_text(),
                Key::Named(NamedKey::Backspace) => {
                    if let Some(t) = self.typing.as_mut() {
                        t.text.pop();
                    }
                }
                _ => {
                    if let Some(t) = text.filter(|t| t.chars().all(|c| !c.is_control())) {
                        self.type_text(t);
                    }
                }
            }
        }
        self.redraw();
        true
    }

    // ---------- tabs ----------

    fn open(&mut self, path: &str) {
        self.remember_position();
        self.stash_edits();
        let existing = self.tabs.iter().position(|t| {
            #[cfg(windows)]
            {
                t.path.eq_ignore_ascii_case(path)
            }
            #[cfg(not(windows))]
            {
                t.path == path
            }
        });
        match existing {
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
        self.load_active_with(open_doc);
    }

    fn load_active_with(&mut self, mut opener: impl FnMut(&str) -> Result<Doc, String>) {
        self.doc = None;
        self.bands.clear();
        self.thumbs.clear();
        let next = self.next_load.get().wrapping_add(1).max(1);
        self.next_load.set(next);
        self.load = next;
        self.generation += 1;
        self.glide = 0.0;
        self.scroll_x = 0.0;
        self.scroll_y = 0.0;
        self.side_scroll = 0.0;
        self.error = None;
        self.status.clear();
        self.search = None;
        self.glyphs.clear();
        self.links.clear();
        self.hover_link = None;
        self.back_stack.clear();
        self.pan_origin = None;
        self.sel = None;
        self.tdrag = None;
        self.open_note = None;
        self.typing = None;
        self.text_move = None;
        self.color_menu = false;
        self.overflow_menu = false;
        self.ctx_menu = None;
        self.nav_until = None;
        self.nav_more = false;
        self.edits = Edits::default();
        if let Some(t) = self.tabs.get(self.active).cloned() {
            self.edits = self.stash.remove(&t.path).unwrap_or_default();
            self.zoom = t.zoom;
            let opened = if let Some((sc, html_opt, notice)) = scripted::open(&t.path, &t, self.wake.clone()) {
                if let Some(m) = notice {
                    self.status = m;
                }
                if let Some(h) = html_opt {
                    let n = h.page_count();
                    let w = h.width;
                    let data = DocData::Html(h);
                    if let Err(e) = platform::check_memory(platform::private_bytes(), platform::MEM_LIMIT) {
                        drop(data);
                        drop(sc);
                        platform::trim_memory();
                        Err(e)
                    } else {
                        Ok(Doc::new(data, vec![(w, html::PAGE_H); n], Some(sc), (n as u64).saturating_mul(16 * 1024)))
                    }
                } else {
                    opener(&t.path).map(|mut d| {
                        d.scripted = Some(sc);
                        d
                    })
                }
            } else {
                opener(&t.path)
            };
            match opened {
                Ok(d) => {
                    if !d.is_pdf() && !matches!(self.tool, Tool::Select | Tool::Pan) {
                        self.tool = Tool::Select;
                    }
                    self.doc = Some(d);
                    self.pending_pos = Some(t.pos);
                }
                Err(e) => self.error = Some(e),
            }
            if self.pane.paper.is_some() {
                let r = self.pane.load(&t.path);
                self.report(r);
            }
        } else {
            self.pane.finish();
            let r = self.pane.flush();
            self.report(r);
            self.pane.paper = None;
        }
        session::save(&self.tabs, self.active);
        self.redraw();
    }

    fn accounted_bytes(&self) -> u64 {
        let doc = self.doc.as_ref().map_or(0, |d| d.mem_bytes);
        let bands: u64 = self.bands.iter().map(|b| b.pm.data().len() as u64).sum();
        let thumbs: u64 = self.thumbs.iter().map(|(_, p)| p.data().len() as u64).sum();
        doc.saturating_add(bands).saturating_add(thumbs)
    }

    fn tab_bar_metrics(&self) -> (f64, f64) {
        let k = self.k();
        let (w, _) = self.win_size();
        let n = self.tabs.len().max(1) as f64;
        let cmp_w = 26.0 * k;
        let avail_tab_w = (w - cmp_w - 22.0 * k).max(16.0 * k);
        let tab_w = (220.0 * k).min(avail_tab_w / n);
        (8.0 * k, tab_w.max(1.0))
    }

    fn tab_slot_at(&self, x: f64) -> usize {
        if self.tabs.is_empty() {
            return 0;
        }
        let (left, tab_w) = self.tab_bar_metrics();
        (((x - left) / tab_w).floor() as isize).clamp(0, self.tabs.len() as isize - 1) as usize
    }

    fn tab_drop_slot(&self, x: f64) -> usize {
        let (left, tab_w) = self.tab_bar_metrics();
        (((x - left) / tab_w + 0.5).floor() as isize).clamp(0, self.tabs.len() as isize) as usize
    }

    /// Reorders tabs inside this window without closing or reloading the active document.
    fn reorder_tab(&mut self, from: usize, to: usize) -> bool {
        if from == to || from >= self.tabs.len() || to >= self.tabs.len() {
            return false;
        }
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        if self.active == from {
            self.active = to;
        } else if from < self.active && self.active <= to {
            self.active -= 1;
        } else if to <= self.active && self.active < from {
            self.active += 1;
        }
        self.top_cache = None;
        session::save(&self.tabs, self.active);
        self.redraw();
        true
    }

    /// Removes tab `i`, transferring its live loaded state by ownership when active so it is never loaded twice.
    fn detach_tab_with(&mut self, i: usize, opener: impl FnMut(&str) -> Result<Doc, String>) -> Option<MovedTab> {
        if i >= self.tabs.len() {
            return None;
        }
        if i == self.active {
            self.remember_position();
            self.commit_text();
            self.pane.finish();
            let doc = self.doc.take();
            let edits = std::mem::take(&mut self.edits);
            let error = self.error.take();
            let bands = std::mem::take(&mut self.bands);
            let thumbs = std::mem::take(&mut self.thumbs);
            let glyphs = std::mem::take(&mut self.glyphs);
            let links = std::mem::take(&mut self.links);
            let search = self.search.take();
            let pending_pos = self.pending_pos.take().or_else(|| self.tabs.get(i).map(|t| t.pos));
            let tab = self.tabs.remove(i);
            let moved = MovedTab {
                tab,
                edits,
                doc,
                error,
                pending_pos,
                zoom: self.zoom,
                scroll_x: self.scroll_x,
                scroll_y: self.scroll_y,
                side_scroll: self.side_scroll,
                bands,
                thumbs,
                glyphs,
                links,
                search,
                load: self.load,
                generation: self.generation,
            };
            if self.active >= self.tabs.len() {
                self.active = self.tabs.len().saturating_sub(1);
            }
            if !self.tabs.is_empty() {
                self.load_active_with(opener);
            } else {
                session::save(&self.tabs, self.active);
                self.redraw();
            }
            Some(moved)
        } else {
            let tab = self.tabs.remove(i);
            let edits = self.stash.remove(&tab.path).unwrap_or_default();
            if self.active > i {
                self.active -= 1;
            }
            session::save(&self.tabs, self.active);
            self.redraw();
            let pos = tab.pos;
            let zoom = tab.zoom;
            Some(MovedTab {
                tab,
                edits,
                doc: None,
                error: None,
                pending_pos: Some(pos),
                zoom,
                scroll_x: 0.0,
                scroll_y: 0.0,
                side_scroll: 0.0,
                bands: Vec::new(),
                thumbs: Vec::new(),
                glyphs: Vec::new(),
                links: Vec::new(),
                search: None,
                load: 0,
                generation: 0,
            })
        }
    }

    /// Inserts a moved tab at `insert_at`, taking ownership of its loaded document without reopening it.
    fn attach_moved_tab_within(&mut self, moved: MovedTab, insert_at: usize, mem_limit: u64, opener: impl FnMut(&str) -> Result<Doc, String>) {
        self.remember_position();
        self.stash_edits();
        // Free this window's prior active doc before receiving ownership so memory stays within the cap.
        self.doc = None;
        self.bands.clear();
        self.thumbs.clear();
        let idx = insert_at.min(self.tabs.len());
        self.tabs.insert(idx, moved.tab);
        self.active = idx;
        if let Some(doc) = moved.doc {
            self.doc = Some(doc);
            self.edits = moved.edits;
            self.error = moved.error;
            self.pending_pos = moved.pending_pos;
            self.zoom = moved.zoom;
            self.scroll_x = moved.scroll_x;
            self.scroll_y = moved.scroll_y;
            self.side_scroll = moved.side_scroll;
            self.bands = moved.bands;
            self.thumbs = moved.thumbs;
            self.glyphs = moved.glyphs;
            self.links = moved.links;
            self.search = moved.search;
            self.load = if moved.load == 0 {
                let next = self.next_load.get().wrapping_add(1).max(1);
                self.next_load.set(next);
                next
            } else {
                moved.load
            };
            self.generation = moved.generation.max(1);
            if let Err(e) = platform::check_memory(Some(self.accounted_bytes()), mem_limit) {
                self.bands.clear();
                self.thumbs.clear();
                if platform::check_memory(Some(self.accounted_bytes()), mem_limit).is_err() {
                    self.doc = None;
                    platform::trim_memory();
                    self.error = Some(e);
                }
            }
            if let Some(d) = &self.doc {
                if !d.is_pdf() && !matches!(self.tool, Tool::Select | Tool::Pan) {
                    self.tool = Tool::Select;
                }
            }
            session::save(&self.tabs, self.active);
            self.redraw();
        } else {
            if !moved.edits.annots.is_empty() || !moved.edits.undo.is_empty() {
                self.stash.insert(self.tabs[idx].path.clone(), moved.edits);
            }
            self.load_active_with(opener);
        }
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
        // every way of leaving a document comes through here
        self.commit_text();
        self.pane.finish();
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
        self.generation += 1;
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

    fn push_edits(&mut self, items: Vec<Annot>) {
        if items.is_empty() {
            return;
        }
        self.edits.undo.push(self.edits.annots.clone());
        self.edits.redo.clear();
        let mut pages: Vec<usize> = items.iter().map(|a| a.page).collect();
        pages.sort_unstable();
        pages.dedup();
        self.edits.annots.extend(items);
        if pages.len() == 1 {
            self.invalidate(Some(pages[0]));
        } else {
            self.invalidate(None);
        }
    }

    fn push_edit(&mut self, a: Annot) {
        self.push_edits(vec![a]);
    }

    fn undo(&mut self) {
        self.commit_text();
        if let Some(prev) = self.edits.undo.pop() {
            let now = std::mem::replace(&mut self.edits.annots, prev);
            self.edits.redo.push(now);
            self.open_note = None;
            if self.focus == Some(Field::Note) {
                self.focus = None;
            }
            self.invalidate(None);
        }
    }

    fn redo(&mut self) {
        self.commit_text();
        if let Some(next) = self.edits.redo.pop() {
            let now = std::mem::replace(&mut self.edits.annots, next);
            self.edits.undo.push(now);
            self.open_note = None;
            if self.focus == Some(Field::Note) {
                self.focus = None;
            }
            self.invalidate(None);
        }
    }

    fn extras(&self, page: usize) -> Vec<render::Appearance> {
        let hidden = self.typing.as_ref().and_then(|t| t.replaces);
        self.edits.annots.iter().enumerate().filter(|(i, a)| a.page == page && Some(*i) != hidden).map(|(_, a)| a.appearance()).collect()
    }

    /// Ctrl+S appends the edits to the file; `copy` asks for a new file instead.
    fn save(&mut self, copy: bool) {
        self.commit_text();
        if self.doc.as_ref().is_some_and(|d| !d.is_pdf()) {
            self.status = "Saving edits is only available for PDFs".into();
            return self.redraw();
        }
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

    /// Like `page_point`, but clamps Y to the page view edges (used when auto-scrolling a drag).
    fn page_point_clamped(&self, x: f64, y: f64) -> Option<(usize, (f32, f32))> {
        let d = self.doc.as_ref()?;
        let (ox, oy) = self.view_origin();
        let (_, vh) = self.view_size();
        let vy = (y - oy).clamp(0.0, vh);
        let s = self.scale();
        let i = Self::page_at(d, vy + self.scroll_y, s);
        let cx = x.clamp(ox, ox + self.view_size().0);
        Some((i, self.point_on(i, cx, oy + vy)))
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

    fn ensure_glyphs(&mut self, p: usize) {
        if self.glyphs.iter().any(|g| g.0 == p) {
            return;
        }
        let g = self.doc.as_ref().map(|d| d.extract_text(p)).unwrap_or_default();
        if self.glyphs.len() >= 10 {
            self.glyphs.remove(0);
        }
        self.glyphs.push((p, g));
    }

    fn ensure_links(&mut self, p: usize) {
        if self.links.iter().any(|l| l.0 == p) {
            return;
        }
        let l = self.doc.as_ref().map(|d| d.page_links(p)).unwrap_or_default();
        if self.links.len() >= 10 {
            self.links.remove(0);
        }
        self.links.push((p, l));
    }

    fn link_at(&mut self, page: usize, pt: (f32, f32)) -> Option<LinkTarget> {
        self.ensure_links(page);
        let list = self.links.iter().find(|l| l.0 == page).map(|l| l.1.as_slice())?;
        list.iter()
            .find(|l| pt.0 >= l.rect[0] - 1.0 && pt.0 <= l.rect[2] + 1.0 && pt.1 >= l.rect[1] - 1.0 && pt.1 <= l.rect[3] + 1.0)
            .map(|l| l.target.clone())
    }

    fn link_label(t: &LinkTarget) -> String {
        match t {
            LinkTarget::Uri(u) => u.clone(),
            LinkTarget::Page(p, _) => format!("Go to page {}", p + 1),
            LinkTarget::Anchor(a) => format!("#{a}"),
            LinkTarget::File(f, p) => match p {
                Some(n) => format!("Open {f} (page {})", n + 1),
                None => format!("Open {f}"),
            },
        }
    }

    fn link_copy_text(t: &LinkTarget) -> String {
        match t {
            LinkTarget::Uri(u) => u.clone(),
            LinkTarget::Page(p, _) => format!("page={}", p + 1),
            LinkTarget::Anchor(a) => format!("#{a}"),
            LinkTarget::File(f, Some(n)) => format!("{f}#page={}", n + 1),
            LinkTarget::File(f, None) => f.clone(),
        }
    }

    fn open_link_target(&mut self, target: LinkTarget) {
        match target {
            LinkTarget::Page(p, y_frac) => {
                if let Some(cur) = self.position() {
                    self.back_stack.push(cur);
                }
                self.go_to_position(p as f64 + y_frac.unwrap_or(0.0));
                self.status = format!("Jumped to page {}", p + 1);
            }
            LinkTarget::Anchor(id) => {
                if self.page_goto(&id) {
                    return self.redraw();
                }
                let dest = self.doc.as_ref().and_then(|d| match &d.data {
                    DocData::Html(h) => h.anchor(&id),
                    DocData::Pdf(_) => None,
                });
                if let Some((p, frac)) = dest {
                    if let Some(cur) = self.position() {
                        self.back_stack.push(cur);
                    }
                    self.go_to_position(p as f64 + frac);
                    self.status = format!("Jumped to #{id}");
                } else {
                    self.status = format!("Anchor #{id} not found");
                }
            }
            LinkTarget::Uri(url) => {
                if platform::open_external(&url) {
                    self.status = format!("Opened {url}");
                } else {
                    self.status = "Could not open link".into();
                }
            }
            LinkTarget::File(raw, opt_page) => {
                let (rel, frag) = match raw.split_once('#') {
                    Some((a, b)) => (a, Some(b)),
                    None => (raw.as_str(), None),
                };
                let base_dir = self.tabs.get(self.active).and_then(|t| std::path::Path::new(&t.path).parent());
                let resolved = if rel.is_empty() {
                    self.tabs.get(self.active).map(|t| std::path::PathBuf::from(&t.path))
                } else {
                    let p = std::path::Path::new(rel);
                    Some(if p.is_absolute() {
                        p.to_path_buf()
                    } else if let Some(dir) = base_dir {
                        dir.join(p)
                    } else {
                        p.to_path_buf()
                    })
                };
                if let Some(path) = resolved {
                    let s = path.to_string_lossy().into_owned();
                    let lower = s.to_ascii_lowercase();
                    if path.exists() && (lower.ends_with(".pdf") || lower.ends_with(".html") || lower.ends_with(".htm")) {
                        self.open(&s);
                        if let Some(p) = opt_page {
                            self.pending_pos = Some(p as f64);
                        } else if let Some(f) = frag {
                            if let Some(n) = f.strip_prefix("page=").and_then(|v| v.parse::<usize>().ok()) {
                                self.pending_pos = Some(n.saturating_sub(1) as f64);
                            } else if let Some(DocData::Html(h)) = self.doc.as_ref().map(|d| &d.data) {
                                if let Some((p, frac)) = h.anchor(f) {
                                    self.pending_pos = Some(p as f64 + frac);
                                }
                            }
                        }
                    } else if !platform::open_external(&s) {
                        self.status = format!("File not found: {raw}");
                    }
                }
            }
        }
        self.redraw();
    }

    fn cached_glyphs(&self, p: usize) -> Option<&[Glyph]> {
        self.glyphs.iter().find(|g| g.0 == p).map(|g| g.1.as_slice())
    }

    fn span_glyphs(&mut self, a: (usize, (f32, f32)), b: (usize, (f32, f32))) -> Vec<(usize, Vec<usize>)> {
        let ((p0, pt0), (p1, pt1)) = if a.0 <= b.0 { (a, b) } else { (b, a) };
        let mut out = Vec::new();
        for p in p0..=p1 {
            self.ensure_glyphs(p);
            let Some(g) = self.cached_glyphs(p) else { continue };
            let idx = if p0 == p1 {
                text::select(g, pt0, pt1)
            } else if p == p0 {
                text::select_from(g, pt0)
            } else if p == p1 {
                text::select_to(g, pt1)
            } else {
                text::visual_order(g)
            };
            if !idx.is_empty() {
                out.push((p, idx));
            }
        }
        out
    }

    fn selection_rects(&mut self, a: (usize, (f32, f32)), b: (usize, (f32, f32))) -> Vec<(usize, Vec<[f32; 4]>)> {
        let moved = a.0 != b.0 || (b.1.0 - a.1.0).abs() + (b.1.1 - a.1.1).abs() > 2.0;
        if !moved {
            return vec![];
        }
        let span = self.span_glyphs(a, b);
        span.into_iter()
            .filter_map(|(p, idx)| {
                let g = self.cached_glyphs(p)?;
                let rects = text::line_rects(g, idx);
                (!rects.is_empty()).then_some((p, rects))
            })
            .collect()
    }

    fn copy_selection(&mut self) {
        let Some((start, end)) = self.sel.as_ref().map(|s| (s.start, s.end)) else { return };
        let span = self.span_glyphs(start, end);
        let parts: Vec<String> = span
            .iter()
            .filter_map(|(p, idx)| self.cached_glyphs(*p).map(|g| text::selected_text(g, idx)))
            .filter(|s| !s.is_empty())
            .collect();
        if parts.is_empty() {
            return;
        }
        let txt = parts.join("\n\n");
        if platform::copy_text(&txt) {
            self.status = format!("Copied {} chars", txt.chars().count());
        } else {
            self.status = "Could not copy to clipboard".into();
        }
        self.redraw();
    }

    fn mark_selection(&mut self, kind: Kind) {
        let Some((start, end)) = self.sel.take().map(|s| (s.start, s.end)) else { return };
        let color = self.color;
        let rects = self.selection_rects(start, end);
        let items: Vec<Annot> = rects
            .into_iter()
            .filter_map(|(p, r)| {
                let pg = self.doc.as_ref()?.pdf_page(p)?;
                Some(Annot::markup(&pg, kind, &r).with_color(color))
            })
            .collect();
        if !items.is_empty() {
            self.push_edits(items);
        } else {
            self.redraw();
        }
    }

    fn delete_edit_note(&mut self, idx: usize) {
        if idx < self.edits.annots.len() {
            self.edits.undo.push(self.edits.annots.clone());
            self.edits.redo.clear();
            let p = self.edits.annots.remove(idx).page;
            self.focus = None;
            self.status = "Note deleted".into();
            self.invalidate(Some(p));
        }
    }

    fn open_in_browser(&mut self) {
        if let Some(t) = self.tabs.get(self.active) {
            if platform::open_external(&t.path) {
                self.status = "Opened in browser".into();
            } else {
                self.status = "Could not open in browser".into();
            }
        }
    }

    /// Vertical auto-scroll speed (device px per ~16 ms frame) when dragging selection near view edges.
    fn auto_scroll_dy(&self) -> f64 {
        let dragging = self.sel.as_ref().is_some_and(|s| s.dragging && s.moved)
            || (matches!(self.tool, Tool::Mark(_)) && self.tdrag.as_ref().is_some_and(|t| t.moved));
        if !dragging {
            return 0.0;
        }
        let (_, oy) = self.view_origin();
        let (_, vh) = self.view_size();
        let k = self.k();
        let edge = 36.0 * k;
        let speed = |over: f64| ((over / edge) * 14.0 * k).clamp(3.0 * k, 36.0 * k);
        if self.cursor.y < oy + edge {
            -speed((oy + edge - self.cursor.y).max(0.0))
        } else if self.cursor.y > oy + vh - edge {
            speed((self.cursor.y - (oy + vh - edge)).max(0.0))
        } else {
            0.0
        }
    }

    fn update_drag_selection(&mut self, x: f64, y: f64) {
        let Some((page, pt)) = self.page_point_clamped(x, y) else { return };
        let sel_span = if let Some(sel) = self.sel.as_mut().filter(|s| s.dragging) {
            if (x - sel.origin_px.0).hypot(y - sel.origin_px.1) > 4.0 {
                sel.moved = true;
            }
            if sel.moved && sel.end != (page, pt) {
                sel.end = (page, pt);
                Some((sel.start, sel.end))
            } else {
                None
            }
        } else {
            None
        };
        if let Some((start, end)) = sel_span {
            let rects = self.selection_rects(start, end);
            if let Some(sel) = self.sel.as_mut() {
                sel.rects = rects;
            }
        }
        let ink_pt = self.tdrag.as_ref().map(|td| self.point_on(td.start_page, x, y));
        let mark_span = if let Some(td) = self.tdrag.as_mut() {
            td.end_page = page;
            if matches!(self.tool, Tool::Mark(_)) {
                if (page != td.start_page || (pt.0 - td.start.0).abs() + (pt.1 - td.start.1).abs() > 2.0) && (td.end_page != page || td.cur != pt || !td.moved) {
                    td.moved = true;
                    td.cur = pt;
                    Some(((td.start_page, td.start), (td.end_page, td.cur)))
                } else {
                    td.cur = pt;
                    None
                }
            } else if let Some(p) = ink_pt {
                td.moved = true;
                td.cur = p;
                td.points.push(p);
                None
            } else {
                None
            }
        } else {
            None
        };
        if let Some((start, end)) = mark_span {
            let rects = self.selection_rects(start, end);
            if let Some(td) = self.tdrag.as_mut() {
                td.rects = rects;
            }
        }
    }

    fn hit_note(&self, page: usize, pt: (f32, f32)) -> Option<OpenNote> {
        let d = self.doc.as_ref()?;
        let pdf = d.pdf()?;
        let pg = pdf.page(page)?;
        let pad = 4.0f32;
        let contains = |r: [f32; 4]| pt.0 >= r[0] - pad && pt.0 <= r[2] + pad && pt.1 >= r[1] - pad && pt.1 <= r[3] + pad;
        for (i, a) in self.edits.annots.iter().enumerate().rev() {
            if a.page == page && a.kind == Kind::Note && contains(render::user_to_view_rect(&pg, a.rect)) {
                return Some(OpenNote::Edit(i));
            }
        }
        for n in render::page_notes(pdf, &pg).into_iter().rev() {
            if contains(n.rect) {
                return Some(OpenNote::Saved(page, n.rect, n.color, n.text));
            }
        }
        None
    }

    fn open_sticky_note(&mut self, note: OpenNote) {
        match &note {
            OpenNote::Edit(idx) => {
                if let Some(a) = self.edits.annots.get(*idx) {
                    self.field = a.contents.clone();
                    self.focus = Some(Field::Note);
                }
            }
            OpenNote::Saved(_, _, _, _) => {
                self.focus = None;
            }
        }
        self.open_note = Some(note);
        self.redraw();
    }

    fn tool_down(&mut self, x: f64, y: f64) {
        let Some((page, pt)) = self.page_point(x, y) else { return };
        if matches!(self.tool, Tool::Select | Tool::Note) {
            if let Some(note) = self.hit_note(page, pt) {
                self.sel = None;
                self.open_sticky_note(note);
                return;
            }
        }
        self.open_note = None;
        if matches!(self.tool, Tool::Select | Tool::Pan) && self.page_press(page, pt) {
            self.sel = None;
            return;
        }
        match self.tool {
            Tool::Text => {
                if self.doc.as_ref().is_some_and(|d| !d.is_pdf()) {
                    return;
                }
                self.sel = None;
                match self.hit_text(page, pt) {
                    Some(index) => self.text_move = Some(TextMove { index, from: self.cursor }),
                    // the click lands in the middle of the first line
                    None => self.typing = Some(Typing { page, at: (pt.0, (pt.1 - self.text_size * 0.6).max(0.0)), text: String::new(), replaces: None }),
                }
            }
            Tool::Select => {
                self.ensure_glyphs(page);
                let now = Instant::now();
                let dbl = self.last_click.is_some_and(|(t, pos)| {
                    now.duration_since(t) < Duration::from_millis(400)
                        && (pos.x - x).abs() < 5.0
                        && (pos.y - y).abs() < 5.0
                });
                self.last_click = Some((now, PhysicalPosition::new(x, y)));
                let word_span = if dbl {
                    self.cached_glyphs(page).and_then(|g| {
                        let w = text::word_at(g, pt);
                        let (&first, &last) = (w.first()?, w.last()?);
                        let (r0, r1) = (g[first].r, g[last].r);
                        let rects = text::line_rects(g, w);
                        Some(((r0[0] + 0.5, (r0[1] + r0[3]) * 0.5), ((r1[2] - 0.5).max(r0[0] + 1.5), (r1[1] + r1[3]) * 0.5), rects))
                    })
                } else {
                    None
                };
                if let Some((start_pt, end_pt, rects)) = word_span {
                    self.sel = Some(TextSel {
                        start: (page, start_pt),
                        end: (page, end_pt),
                        origin_px: (x, y),
                        moved: true,
                        dragging: false,
                        rects: vec![(page, rects)],
                    });
                    return;
                }
                self.sel = Some(TextSel {
                    start: (page, pt),
                    end: (page, pt),
                    origin_px: (x, y),
                    moved: false,
                    dragging: true,
                    rects: Vec::new(),
                });
            }
            Tool::Pan => {
                self.sel = None;
                self.drag = Some(self.cursor);
                self.pan_origin = Some(self.cursor);
            }
            Tool::Note => {
                if let Some(pg) = self.doc.as_ref().and_then(|d| d.pdf_page(page)) {
                    self.push_edit(Annot::note(&pg, pt).with_color(self.color));
                    let idx = self.edits.annots.len() - 1;
                    self.open_note = Some(OpenNote::Edit(idx));
                    self.focus = Some(Field::Note);
                    self.field.clear();
                }
            }
            t => {
                if self.doc.as_ref().is_some_and(|d| !d.is_pdf()) {
                    return;
                }
                self.sel = None;
                if matches!(t, Tool::Mark(_)) {
                    self.ensure_glyphs(page);
                }
                self.tdrag = Some(ToolDrag { start_page: page, end_page: page, start: pt, cur: pt, moved: false, points: vec![pt], rects: Vec::new() });
            }
        }
    }

    fn tool_up(&mut self) {
        if let Some(m) = self.text_move.take() {
            let (dx, dy) = (self.cursor.x - m.from.x, self.cursor.y - m.from.y);
            if dx.hypot(dy) > 4.0 {
                self.move_text(m.index, dx, dy);
            } else {
                self.edit_text(m.index);
            }
            return self.redraw();
        }
        let pan_click = self.pan_origin.take().is_some_and(|o| (self.cursor.x - o.x).hypot(self.cursor.y - o.y) <= 4.0);
        let mut sel_click = false;
        if let Some(sel) = self.sel.as_mut() {
            let clear = sel.dragging && !sel.moved;
            sel.dragging = false;
            if clear {
                self.sel = None;
                sel_click = true;
            }
        }
        if self.page_release(sel_click || pan_click) {
            return self.redraw();
        }
        if (sel_click || pan_click) && self.tdrag.is_none() && self.doc.as_ref().is_none_or(|d| d.scripted.is_none()) {
            if let Some((page, pt)) = self.page_point(self.cursor.x, self.cursor.y) {
                if let Some(target) = self.link_at(page, pt) {
                    return self.open_link_target(target);
                }
            }
        }
        let Some(td) = self.tdrag.take() else {
            return self.redraw();
        };
        let color = self.color;
        match self.tool {
            Tool::Mark(k) => {
                let rects = if td.rects.is_empty() {
                    self.selection_rects((td.start_page, td.start), (td.end_page, td.cur))
                } else {
                    td.rects
                };
                let items: Vec<Annot> = rects
                    .into_iter()
                    .filter_map(|(p, r)| {
                        let pg = self.doc.as_ref()?.pdf_page(p)?;
                        Some(Annot::markup(&pg, k, &r).with_color(color))
                    })
                    .collect();
                if items.is_empty() {
                    self.redraw();
                } else {
                    self.push_edits(items);
                }
            }
            Tool::Ink if td.points.len() >= 2 => {
                if let Some(pg) = self.doc.as_ref().and_then(|d| d.pdf_page(td.start_page)) {
                    self.push_edit(Annot::ink(&pg, &[td.points]).with_color(color));
                }
            }
            Tool::Shape(k) if (td.cur.0 - td.start.0).abs() > 3.0 && (td.cur.1 - td.start.1).abs() > 3.0 => {
                if let Some(pg) = self.doc.as_ref().and_then(|d| d.pdf_page(td.start_page)) {
                    self.push_edit(Annot::shape(&pg, k, td.start, td.cur).with_color(color));
                }
            }
            _ => self.redraw(),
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
            let g = d.extract_text(p);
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
        self.glide = 0.0;
        self.clamp_scroll();
        self.redraw();
    }

    fn scroll_max_y(&self) -> f64 {
        if self.doc.is_none() {
            return 0.0;
        }
        let (_, vh) = self.view_size();
        let (_, ch) = self.content_size(self.scale());
        (ch - vh).max(0.0)
    }

    fn show_nav(&mut self) {
        let multi = self.doc.as_ref().is_some_and(|d| d.sizes.len() > 1);
        if multi || self.scroll_max_y() > 20.0 * self.k() {
            self.nav_until = Some(Instant::now() + Duration::from_millis(2000));
        } else {
            self.nav_until = None;
            self.nav_more = false;
        }
    }

    fn clamp_scroll(&mut self) {
        let s = self.scale();
        let (vw, vh) = self.view_size();
        let (cw, ch) = self.content_size(s);
        self.scroll_y = self.scroll_y.clamp(0.0, (ch - vh).max(0.0));
        self.scroll_x = self.scroll_x.clamp(0.0, (cw - vw).max(0.0));
    }

    fn set_zoom(&mut self, z: Zoom) {
        let (ox, oy) = self.view_origin();
        let (vw, vh) = self.view_size();
        let (vx, vy) = (self.cursor.x - ox, self.cursor.y - oy);
        let (ax, ay) = if vx >= 0.0 && vx <= vw && vy >= 0.0 && vy <= vh {
            (vx, vy)
        } else {
            (vw / 2.0, vh / 2.0)
        };
        let old_s = self.scale();
        let anchor = self.doc.as_ref().map(|d| {
            let p = Self::page_at(d, self.scroll_y + ay, old_s);
            let old_cw = self.content_size(old_s).0;
            let old_left = ((old_cw.max(vw) - d.sizes[p].0 * old_s) / 2.0).floor() - self.scroll_x;
            let old_top = Self::page_top(d, p, old_s) - self.scroll_y;
            (p, (ax - old_left) / old_s, (ay - old_top) / old_s)
        });
        self.zoom = z;
        self.glide = 0.0;
        self.set_hi_timer(false);
        let new_s = self.scale();
        if let (Some(d), Some((p, px, py))) = (self.doc.as_ref(), anchor) {
            let new_cw = self.content_size(new_s).0;
            let base_left = ((new_cw.max(vw) - d.sizes[p].0 * new_s) / 2.0).floor();
            let base_top = Self::page_top(d, p, new_s);
            self.scroll_x = base_left + px * new_s - ax;
            self.scroll_y = base_top + py * new_s - ay;
        }
        self.clamp_scroll();
        self.redraw();
    }

    fn zoom_step(&mut self, f: f64) {
        let cur = self.scale() / (96.0 / 72.0 * self.k());
        self.set_zoom(Zoom::Fixed((cur * f).clamp(0.1, 16.0)));
    }

    fn scroll_by(&mut self, dx: f64, dy: f64) {
        self.scroll_x += dx;
        self.scroll_y += dy;
        self.clamp_scroll();
        if dy.abs() > 0.0 {
            self.show_nav();
        }
        self.redraw();
    }

    fn set_hi_timer(&mut self, on: bool) {
        if self.hi_timer != on {
            self.hi_timer = on;
            platform::high_res_timer(on);
        }
    }

    /// Wheel notches and keys glide instead of jumping; draw() eases the distance in.
    fn glide_by(&mut self, dy: f64) {
        if self.glide == 0.0 {
            self.last_frame = Instant::now() - self.frame_time;
        }
        self.glide += dy;
        if dy.abs() > 0.0 {
            self.show_nav();
        }
        self.set_hi_timer(true);
        self.redraw();
    }

    fn step_glide(&mut self) {
        if self.glide == 0.0 {
            return;
        }
        let dt = self.last_frame.elapsed().as_secs_f64().min(0.05);
        self.last_frame = Instant::now();
        // exponential ease out, 90% of the way in about 120 ms whatever the frame rate
        let step = if self.glide.abs() < 0.5 { self.glide } else { self.glide * (1.0 - (-dt / 0.05).exp()) };
        let before = self.scroll_y;
        self.scroll_y += step;
        self.glide -= step;
        self.clamp_scroll();
        if (self.scroll_y - before).abs() > 0.0 {
            self.show_nav();
        }
        if self.scroll_y == before && step != 0.0 {
            // hit the top or the bottom
            self.glide = 0.0;
        }
        if self.glide == 0.0 && self.auto_scroll_dy() == 0.0 {
            self.set_hi_timer(false);
        }
    }

    // ---------- layout and input ----------

    /// Single-row toolbar layout: returns inline controls, row height, and any items pushed to overflow.
    fn toolbar_layout_full(&self) -> (Vec<(Rect, Act)>, f32, Vec<(f32, Act, f32)>) {
        let rk = self.ribbon_unit();
        let (w, _) = self.win_size();
        let w = w as f32;
        let th = self.tab_h() as f32;
        let b = 30.0 * rk;
        let total_h = b + 12.0 * rk;
        let y = th + 5.0 * rk;
        let margin = 8.0 * rk;
        let max_x = (w - margin).max(margin);

        let mut specs: Vec<(f32, Act, f32)> = vec![
            (b, Act::Open, 3.0 * rk),
            (b, Act::Pane, 8.0 * rk),
            (42.0 * rk, Act::Field(Field::Page), 48.0 * rk),
            (b, Act::ZoomOut, 2.0 * rk),
            (50.0 * rk, Act::Field(Field::Zoom), 2.0 * rk),
            (b, Act::ZoomIn, 4.0 * rk),
            (58.0 * rk, Act::FitWidth, 3.0 * rk),
            (54.0 * rk, Act::FitPage, 8.0 * rk),
        ];
        specs.extend(TOOLS.iter().map(|(t, _)| (b, Act::Tool(*t), 2.0 * rk)));
        specs.push((36.0 * rk, Act::ColorMenu, 2.0 * rk));
        specs.push((40.0 * rk, Act::TextSize, 2.0 * rk));
        specs.push((b, Act::Notebook, 8.0 * rk));
        specs.extend([
            (b, Act::Undo, 2.0 * rk),
            (b, Act::Redo, 2.0 * rk),
            (b, Act::Save, 3.0 * rk),
            (b, Act::OpenBrowser, 8.0 * rk),
        ]);
        let prefix_w: f32 = specs.iter().map(|(iw, _, gap)| *iw + *gap).sum();
        let search_extras = 2.0 * b + 6.0 * rk;
        let avail_search = (max_x - margin) - prefix_w - search_extras;
        if avail_search >= 90.0 * rk {
            let sw = avail_search.min(180.0 * rk);
            let mut out = Vec::new();
            let mut x = margin;
            for (iw, a, gap) in &specs {
                out.push((Rect::new(x, y, *iw, b), *a));
                x += *iw + *gap;
            }
            let sx = (max_x - sw - search_extras).max(x);
            out.push((Rect::new(sx, y, sw, b), Act::Field(Field::Search)));
            out.push((Rect::new(sx + sw + 4.0 * rk, y, b, b), Act::SearchPrev));
            out.push((Rect::new(sx + sw + 4.0 * rk + b + 2.0 * rk, y, b, b), Act::SearchNext));
            return (out, total_h, Vec::new());
        }

        specs.push((120.0 * rk, Act::Field(Field::Search), 4.0 * rk));
        specs.push((b, Act::SearchPrev, 2.0 * rk));
        specs.push((b, Act::SearchNext, 0.0));

        let mut out = Vec::new();
        let mut overflow = Vec::new();
        let more_w = b;
        let limit = (max_x - more_w - 6.0 * rk).max(margin);
        let mut x = margin;
        for (idx, (iw, a, gap)) in specs.iter().enumerate() {
            // Reserve room for `/ n_pages` label next to Page field so it doesn't collide with Overflow.
            let extra = if *a == Act::Field(Field::Page) { 40.0 * rk } else { 0.0 };
            if x + *iw + extra <= limit && overflow.is_empty() {
                out.push((Rect::new(x, y, *iw, b), *a));
                x += *iw + *gap;
            } else {
                overflow.extend_from_slice(&specs[idx..]);
                break;
            }
        }
        if !overflow.is_empty() && max_x - margin >= more_w {
            out.push((Rect::new((max_x - more_w).max(margin), y, more_w, b), Act::Overflow));
        }
        (out, total_h, overflow)
    }

    fn toolbar_layout(&self) -> (Vec<(Rect, Act)>, f32) {
        let (out, h, _) = self.toolbar_layout_full();
        (out, h)
    }

    /// Floating panel holding toolbar controls that did not fit on the single ribbon row.
    fn overflow_menu_layout(&self) -> Option<(Rect, Vec<(Rect, Act)>)> {
        if !self.overflow_menu || self.compact {
            return None;
        }
        let (inline, _, specs) = self.toolbar_layout_full();
        if specs.is_empty() {
            return None;
        }
        let btn = inline.iter().find(|(_, a)| *a == Act::Overflow)?.0;
        let k = self.k() as f32;
        let rk = self.ribbon_unit();
        let (w, h) = self.win_size();
        let b = 30.0 * rk;
        let pad = 8.0 * rk;
        let row_h = b + 6.0 * rk;
        let max_inner = ((w as f32 - 28.0 * k).min(340.0 * rk)).max(150.0 * rk);
        let mut items = Vec::new();
        let mut rx = 0.0f32;
        let mut row = 0usize;
        let mut max_rx = 0.0f32;
        for (iw, a, gap) in specs {
            let gap = gap.min(8.0 * rk);
            let item_w = if a == Act::Field(Field::Search) {
                (max_inner - 2.0 * b - 8.0 * rk).max(90.0 * rk)
            } else {
                iw
            };
            let need = item_w + if a == Act::Field(Field::Page) { 40.0 * rk } else { 0.0 };
            if rx > 0.0 && rx + need > max_inner {
                row += 1;
                rx = 0.0;
            }
            items.push((Rect::new(rx, row as f32 * row_h, item_w, b), a));
            max_rx = max_rx.max(rx + need);
            rx += need + gap;
        }
        let pw = (max_rx + pad * 2.0).min(w as f32 - 8.0 * k).max(80.0 * k);
        let ph = ((row as f32 + 1.0) * row_h - 6.0 * rk + pad * 2.0).min((h as f32 - self.top_h() as f32 - 12.0 * k).max(b + pad * 2.0));
        let px = (btn.x + btn.w - pw).clamp(4.0 * k, (w as f32 - pw - 4.0 * k).max(4.0 * k));
        let py = (self.top_h() as f32 + 4.0 * k).min((h as f32 - ph - 4.0 * k).max(4.0 * k));
        for (r, _) in &mut items {
            r.x += px + pad;
            r.y += py + pad;
        }
        Some((Rect::new(px, py, pw, ph), items))
    }

    /// Every clickable thing in the tab bar and toolbar, in window pixels.
    fn layout(&self) -> Vec<(Rect, Act)> {
        let k = self.k() as f32;
        let (w, _) = self.win_size();
        let w = w as f32;
        let th = self.tab_h() as f32;
        let mut out = Vec::new();
        let cmp_w = 26.0 * k;
        out.push((Rect::new((w - cmp_w - 6.0 * k).max(2.0 * k), 4.0 * k, cmp_w, th - 8.0 * k), Act::CompactRibbon));
        // tabs
        let n = self.tabs.len().max(1) as f32;
        let avail_tab_w = (w - cmp_w - 22.0 * k).max(16.0 * k);
        let tab_w = (220.0 * k).min(avail_tab_w / n);
        for i in 0..self.tabs.len() {
            let r = Rect::new(8.0 * k + i as f32 * tab_w, 4.0 * k, (tab_w - 2.0 * k).max(12.0 * k), th - 4.0 * k);
            if tab_w >= 54.0 * k {
                out.push((Rect::new(r.x + r.w - 26.0 * k, r.y + 4.0 * k, 22.0 * k, r.h - 8.0 * k), Act::CloseTab(i)));
            }
            out.push((r, Act::Tab(i)));
        }
        if self.tool_h() > 0.0 {
            out.extend(self.toolbar_layout().0);
        }
        out
    }

    fn open_ctx_menu(&mut self, x: f64, y: f64) {
        self.color_menu = false;
        self.drag = None;
        if self.doc.is_none() {
            self.ctx_menu = None;
            return;
        }
        let is_pdf = self.doc.as_ref().is_some_and(|d| d.is_pdf());
        let page_pt = self.page_point(x, y);
        let link = page_pt.and_then(|(p, pt)| self.link_at(p, pt));
        let note = page_pt.and_then(|(p, pt)| self.hit_note(p, pt));
        let mut items = Vec::new();
        if link.is_some() {
            items.push(("Open link", CtxAct::OpenLink));
            items.push(("Copy link", CtxAct::CopyLink));
        }
        if self.sel.is_some() {
            items.push(("Copy", CtxAct::Copy));
            if is_pdf {
                items.push(("Highlight", CtxAct::Mark(Kind::Highlight)));
                items.push(("Underline", CtxAct::Mark(Kind::Underline)));
                items.push(("Strike out", CtxAct::Mark(Kind::StrikeOut)));
            }
        }
        if let Some(n) = &note {
            match n {
                OpenNote::Edit(_) => {
                    items.push(("Edit note", CtxAct::EditNote));
                    items.push(("Delete note", CtxAct::DeleteNote));
                }
                OpenNote::Saved(..) => items.push(("Open note", CtxAct::EditNote)),
            }
        }
        items.push(("Fit width", CtxAct::FitWidth));
        items.push(("Fit page", CtxAct::FitPage));
        if !self.tabs.is_empty() {
            items.push(("Open in browser", CtxAct::OpenBrowser));
        }
        self.ctx_menu = Some(CtxMenu { x: x as f32, y: y as f32, link, note, items });
    }

    /// Floating context menu geometry in window pixels.
    fn ctx_menu_layout(&self) -> Option<(Rect, Vec<(Rect, usize, &'static str)>)> {
        let menu = self.ctx_menu.as_ref()?;
        if menu.items.is_empty() {
            return None;
        }
        let k = self.k() as f32;
        let (w, h) = self.win_size();
        let mw = 156.0 * k;
        let rh = 26.0 * k;
        let pad = 4.0 * k;
        let mh = menu.items.len() as f32 * rh + pad * 2.0;
        let mx = menu.x.clamp(4.0 * k, (w as f32 - mw - 4.0 * k).max(4.0 * k));
        let my = menu.y.clamp(4.0 * k, (h as f32 - mh - 4.0 * k).max(4.0 * k));
        let rows = menu
            .items
            .iter()
            .enumerate()
            .map(|(i, (label, _))| (Rect::new(mx + pad, my + pad + i as f32 * rh, mw - pad * 2.0, rh), i, *label))
            .collect();
        Some((Rect::new(mx, my, mw, mh), rows))
    }

    fn run_ctx_act(&mut self, i: usize) {
        let Some(ctx) = self.ctx_menu.take() else { return };
        let Some((_, action)) = ctx.items.get(i).copied() else { return };
        match action {
            CtxAct::OpenLink => {
                if let Some(t) = ctx.link {
                    self.open_link_target(t);
                }
            }
            CtxAct::CopyLink => {
                if let Some(t) = ctx.link {
                    let s = Self::link_copy_text(&t);
                    if platform::copy_text(&s) {
                        self.status = format!("Copied {s}");
                    } else {
                        self.status = "Could not copy link".into();
                    }
                }
            }
            CtxAct::Copy => self.copy_selection(),
            CtxAct::Mark(k) => self.mark_selection(k),
            CtxAct::EditNote => {
                if let Some(n) = ctx.note {
                    self.open_sticky_note(n);
                }
            }
            CtxAct::DeleteNote => {
                if let Some(OpenNote::Edit(idx)) = ctx.note {
                    self.delete_edit_note(idx);
                }
            }
            CtxAct::FitWidth => self.set_zoom(Zoom::FitWidth),
            CtxAct::FitPage => self.set_zoom(Zoom::FitPage),
            CtxAct::OpenBrowser => self.open_in_browser(),
        }
    }

    /// Floating dropdown menu for choosing the annotation color.
    fn color_menu_layout(&self) -> Option<(Rect, Vec<(Rect, usize)>)> {
        if !self.color_menu {
            return None;
        }
        let btn = self
            .toolbar_layout()
            .0
            .into_iter()
            .find(|(_, a)| *a == Act::ColorMenu)
            .or_else(|| self.overflow_menu_layout()?.1.into_iter().find(|(_, a)| *a == Act::ColorMenu))?
            .0;
        let k = self.k() as f32;
        let (w, h) = self.win_size();
        let mw = 114.0 * k;
        let rh = 26.0 * k;
        let pad = 4.0 * k;
        let mh = crate::annot::PALETTE.len() as f32 * rh + pad * 2.0;
        let mx = btn.x.clamp(4.0 * k, (w as f32 - mw - 4.0 * k).max(4.0 * k));
        let my = (btn.y + btn.h + 4.0 * k)
            .max(self.top_h() as f32 + 2.0 * k)
            .min((h as f32 - mh - 4.0 * k).max(4.0 * k));
        let menu = Rect::new(mx, my, mw, mh);
        let rows = (0..crate::annot::PALETTE.len())
            .map(|i| (Rect::new(mx + pad, my + pad + i as f32 * rh, mw - pad * 2.0, rh), i))
            .collect();
        Some((menu, rows))
    }

    fn wrap_lines(&self, text: &str, fs: f32, max_w: f32) -> Vec<String> {
        let mut lines = Vec::new();
        for para in text.split('\n') {
            let mut cur = String::new();
            for word in para.split_inclusive(' ') {
                if !cur.is_empty() && self.ui.width(&(cur.clone() + word), fs) > max_w {
                    lines.push(cur.trim_end().to_string());
                    cur.clear();
                }
                if self.ui.width(word, fs) > max_w {
                    for ch in word.chars() {
                        let mut next = cur.clone();
                        next.push(ch);
                        if !cur.is_empty() && self.ui.width(&next, fs) > max_w {
                            lines.push(cur);
                            cur = ch.to_string();
                        } else {
                            cur = next;
                        }
                    }
                } else {
                    cur.push_str(word);
                }
            }
            lines.push(cur.trim_end().to_string());
        }
        if lines.is_empty() {
            lines.push(String::new());
        }
        lines
    }

    /// Computes geometry and wrapped text for the currently open sticky note card.
    fn note_card_layout(&self) -> Option<(Rect, Rect, Option<Rect>, bool, u32, Vec<String>)> {
        let d = self.doc.as_ref()?;
        let (page, vrect, color, raw, editable) = match self.open_note.as_ref()? {
            OpenNote::Edit(idx) => {
                let a = self.edits.annots.get(*idx)?;
                let pg = d.pdf_page(a.page)?;
                let raw = if self.focus == Some(Field::Note) {
                    format!("{}|", self.field)
                } else {
                    a.contents.clone()
                };
                (a.page, render::user_to_view_rect(&pg, a.rect), crate::annot::rgb_u32(a.color), raw, true)
            }
            OpenNote::Saved(page, vrect, color, text) => (*page, *vrect, *color, text.clone(), false),
        };
        let k = self.k() as f32;
        let s = self.scale();
        let (ox, oy) = self.view_origin();
        let (vw, vh) = self.view_size();
        let (ox, oy, vw, vh) = (ox as f32, oy as f32, vw as f32, vh as f32);
        let (left, top) = self.page_origin(d, page, s);
        let nx = ox + left as f32 + vrect[2] * s as f32;
        let ny = oy + top as f32 + vrect[1] * s as f32;
        if ny + 40.0 * k < oy || ny - 40.0 * k > oy + vh {
            return None;
        }
        let card_w = (250.0 * k).min((vw - 24.0 * k).max(160.0 * k));
        let pad = 10.0 * k;
        let fs = 13.0 * k;
        let line_h = 18.0 * k;
        let header_h = 28.0 * k;
        let footer_h = if editable { 24.0 * k } else { 0.0 };
        let display = if raw.is_empty() && !editable { "(Empty note)".to_string() } else { raw };
        let lines = self.wrap_lines(&display, fs, card_w - pad * 2.0);
        let card_h = (header_h + lines.len() as f32 * line_h + pad * 1.5 + footer_h).min((vh - 20.0 * k).max(100.0 * k));
        let mut cx = nx + 8.0 * k;
        if cx + card_w > ox + vw - 8.0 * k {
            cx = (ox + left as f32 + vrect[0] * s as f32 - card_w - 8.0 * k).max(ox + 8.0 * k);
        }
        let cy = ny.clamp(oy + 8.0 * k, (oy + vh - card_h - 8.0 * k).max(oy + 8.0 * k));
        let card = Rect::new(cx, cy, card_w, card_h);
        let close_r = Rect::new(cx + card_w - 24.0 * k, cy + 4.0 * k, 20.0 * k, 20.0 * k);
        let del_r = editable.then(|| Rect::new(cx + card_w - 58.0 * k, cy + card_h - 22.0 * k, 50.0 * k, 18.0 * k));
        Some((card, close_r, del_r, editable, color, lines))
    }

    /// Brief floating Page-Up / Page-Down pill, with an extra-step Top / Bottom card when expanded.
    fn nav_pill_layout(&self) -> Option<(Rect, Rect, Rect, Rect, Option<(Rect, Rect, Rect)>)> {
        let until = self.nav_until?;
        let multi = self.doc.as_ref().is_some_and(|d| d.sizes.len() > 1);
        if self.ctx_menu.is_some() || (!multi && self.scroll_max_y() <= 20.0 * self.k()) {
            return None;
        }
        if Instant::now() >= until && !is_nav_act(self.hover) {
            return None;
        }
        let k = self.k() as f32;
        let (ox, oy) = self.view_origin();
        let (vw, vh) = self.view_size();
        let (ox, oy, vw, vh) = (ox as f32, oy as f32, vw as f32, vh as f32);
        let bw = 32.0 * k;
        let prev_h = 28.0 * k;
        let more_h = 22.0 * k;
        let pad = 4.0 * k;
        let gap = 2.0 * k;
        let pw = bw + pad * 2.0;
        let ph = prev_h * 2.0 + more_h + gap * 2.0 + pad * 2.0;
        if vw <= pw + 24.0 * k || vh <= ph + 24.0 * k {
            return None;
        }
        let px = ox + vw - pw - 14.0 * k;
        let py = oy + vh - ph - 14.0 * k;
        let prev_r = Rect::new(px + pad, py + pad, bw, prev_h);
        let next_r = Rect::new(px + pad, py + pad + prev_h + gap, bw, prev_h);
        let more_r = Rect::new(px + pad, py + pad + (prev_h + gap) * 2.0, bw, more_h);
        let extra = self.nav_more.then(|| {
            let mw = 74.0 * k;
            let rh = 26.0 * k;
            let mh = rh * 2.0 + gap + pad * 2.0;
            let mx = (px - mw - 6.0 * k).max(ox + 4.0 * k);
            let my = (py + ph - mh).max(oy + 4.0 * k);
            let top_r = Rect::new(mx + pad, my + pad, mw - pad * 2.0, rh);
            let bot_r = Rect::new(mx + pad, my + pad + rh + gap, mw - pad * 2.0, rh);
            (Rect::new(mx, my, mw, mh), top_r, bot_r)
        });
        Some((Rect::new(px, py, pw, ph), prev_r, next_r, more_r, extra))
    }

    fn hit(&self) -> Option<Act> {
        let (x, y) = (self.cursor.x as f32, self.cursor.y as f32);
        if let Some((menu, rows)) = self.ctx_menu_layout() {
            if let Some((_, i, _)) = rows.iter().find(|(r, _, _)| r.contains(x, y)) {
                return Some(Act::Ctx(*i));
            }
            if menu.contains(x, y) {
                return Some(Act::Ctx(usize::MAX));
            }
        }
        if let Some((menu, rows)) = self.color_menu_layout() {
            if let Some((_, i)) = rows.iter().find(|(r, _)| r.contains(x, y)) {
                return Some(Act::Color(*i));
            }
            if menu.contains(x, y) {
                return Some(Act::ColorMenu);
            }
        }
        if let Some((_, items)) = self.overflow_menu_layout() {
            if let Some((_, a)) = items.iter().find(|(r, _)| r.contains(x, y)) {
                return Some(*a);
            }
        }
        if let Some((card, close_r, del_r, ..)) = self.note_card_layout() {
            if close_r.contains(x, y) {
                return Some(Act::CloseNote);
            }
            if del_r.is_some_and(|r| r.contains(x, y)) {
                return Some(Act::DeleteNote);
            }
            if card.contains(x, y) {
                return Some(Act::NoteCard);
            }
        }
        if let Some((_, prev_r, next_r, more_r, extra)) = self.nav_pill_layout() {
            if let Some((_, top_r, bot_r)) = extra {
                if top_r.contains(x, y) {
                    return Some(Act::GoTop);
                }
                if bot_r.contains(x, y) {
                    return Some(Act::GoBottom);
                }
            }
            if prev_r.contains(x, y) {
                return Some(Act::PrevPage);
            }
            if next_r.contains(x, y) {
                return Some(Act::NextPage);
            }
            if more_r.contains(x, y) {
                return Some(Act::NavMore);
            }
        }
        self.layout().into_iter().find(|(r, _)| r.contains(x, y)).map(|(_, a)| a)
    }

    fn act(&mut self, a: Act) {
        if !matches!(a, Act::Ctx(_)) {
            self.ctx_menu = None;
        }
        if !matches!(a, Act::NavMore) {
            self.nav_more = false;
        }
        if !matches!(a, Act::ColorMenu | Act::Color(_)) {
            self.color_menu = false;
        }
        if !matches!(a, Act::ColorMenu | Act::Color(_) | Act::TextSize | Act::Overflow) {
            self.commit_text();
        }
        self.pane.finish();
        self.pane.focused = false;
        if matches!(
            a,
            Act::Tab(_)
                | Act::CloseTab(_)
                | Act::CompactRibbon
                | Act::Open
                | Act::OpenBrowser
                | Act::Save
                | Act::FitWidth
                | Act::FitPage
                | Act::Tool(_)
                | Act::Color(_)
                | Act::Notebook
                | Act::GoTop
                | Act::GoBottom
                | Act::Ctx(_)
        ) {
            self.overflow_menu = false;
        }
        // a click elsewhere keeps the note text typed so far
        if self.focus == Some(Field::Note) && !matches!(a, Act::NoteCard | Act::DeleteNote | Act::ColorMenu | Act::Color(_)) {
            self.commit_field();
        }
        if !matches!(a, Act::Field(_) | Act::NoteCard | Act::ColorMenu | Act::Color(_) | Act::Overflow | Act::SearchPrev | Act::SearchNext) {
            self.focus = None;
        }
        match a {
            Act::Tab(i) => self.switch(i),
            Act::CloseTab(i) => self.close_tab(i),
            Act::CompactRibbon => {
                self.compact = !self.compact;
                self.overflow_menu = false;
                self.ribbon_resize = None;
                self.clamp_scroll();
            }
            Act::Overflow => {
                self.overflow_menu = !self.overflow_menu;
                self.color_menu = false;
            }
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
                self.open_note = None;
                self.focus = Some(f);
                self.field = match (f, &self.search) {
                    (Field::Search, Some(s)) => s.query.clone(),
                    _ => String::new(),
                };
            }
            Act::Tool(t) => {
                self.tool = t;
                self.tdrag = None;
                if t != Tool::Select {
                    self.sel = None;
                }
            }
            Act::ColorMenu => {
                self.color_menu = !self.color_menu;
            }
            Act::TextSize => {
                let next = TEXT_SIZES.iter().position(|&s| s > self.text_size).unwrap_or(0);
                self.text_size = TEXT_SIZES[next];
            }
            Act::Notebook => self.toggle_note(self.pane.paper.unwrap_or(Paper::Lined)),
            Act::Color(i) => {
                if let Some(&c) = crate::annot::PALETTE.get(i) {
                    if self.tool == Tool::Text {
                        self.text_color = c;
                        self.color_menu = false;
                        return self.redraw();
                    }
                    self.color = c;
                    if let Some(OpenNote::Edit(idx)) = self.open_note {
                        if let Some(a) = self.edits.annots.get_mut(idx) {
                            a.color = crate::annot::rgb_f64(c);
                            let p = a.page;
                            self.invalidate(Some(p));
                        }
                    }
                }
                self.color_menu = false;
            }
            Act::Undo => self.undo(),
            Act::Redo => self.redo(),
            Act::Save => self.save(self.mods.shift_key()),
            Act::OpenBrowser => self.open_in_browser(),
            Act::SearchPrev => self.search_step(-1),
            Act::SearchNext => self.search_step(1),
            Act::NoteCard => {
                if let Some(OpenNote::Edit(idx)) = self.open_note {
                    if self.focus != Some(Field::Note) {
                        if let Some(a) = self.edits.annots.get(idx) {
                            self.field = a.contents.clone();
                            self.focus = Some(Field::Note);
                        }
                    }
                }
            }
            Act::CloseNote => {
                if self.focus == Some(Field::Note) {
                    self.commit_field();
                }
                self.open_note = None;
            }
            Act::DeleteNote => {
                if let Some(OpenNote::Edit(idx)) = self.open_note.take() {
                    self.delete_edit_note(idx);
                }
            }
            Act::Ctx(i) => self.run_ctx_act(i),
            Act::PrevPage => {
                let cur = self.current_page();
                if cur > 0 {
                    self.go_to_position((cur - 1) as f64);
                    self.show_nav();
                }
            }
            Act::NextPage => {
                let cur = self.current_page();
                if self.doc.as_ref().is_some_and(|d| cur + 1 < d.sizes.len()) {
                    self.go_to_position((cur + 1) as f64);
                    self.show_nav();
                }
            }
            Act::NavMore => {
                self.nav_more = !self.nav_more;
                self.show_nav();
            }
            Act::GoTop => {
                if self.scroll_y > 0.5 {
                    if let Some(pos) = self.position() {
                        self.back_stack.push(pos);
                    }
                    self.glide = 0.0;
                    self.scroll_by(0.0, -f64::MAX / 4.0);
                }
            }
            Act::GoBottom => {
                let max_y = self.scroll_max_y();
                if self.scroll_y + 0.5 < max_y {
                    if let Some(pos) = self.position() {
                        self.back_stack.push(pos);
                    }
                    self.glide = 0.0;
                    self.scroll_by(0.0, f64::MAX / 4.0);
                }
            }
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
                let idx = match self.open_note {
                    Some(OpenNote::Edit(i)) => Some(i),
                    _ => self.edits.annots.iter().rposition(|a| a.kind == Kind::Note),
                };
                if let Some(a) = idx.and_then(|i| self.edits.annots.get_mut(i)).filter(|a| a.kind == Kind::Note) {
                    a.contents = self.field.clone();
                    self.status = "Note kept".into();
                }
                self.open_note = None;
            }
            None => {}
        }
        self.redraw();
    }

    fn key(&mut self, key: &Key, text: Option<&str>) {
        let ctrl = self.mods.control_key();
        let shift = self.mods.shift_key();
        if let Key::Character(c) = key {
            if ctrl && shift && c.eq_ignore_ascii_case("n") {
                return self.toggle_note(Paper::Lined);
            }
            if ctrl && shift && c.eq_ignore_ascii_case("b") {
                return self.toggle_note(Paper::Blank);
            }
        }
        if self.typing_key(key, text) {
            return;
        }
        if self.focus.is_none() && self.pane.key(key, text, ctrl, shift, platform::paste_text) {
            return self.redraw();
        }
        if self.focus.is_some() {
            if ctrl {
                if let Key::Character(c) = key {
                    if c.eq_ignore_ascii_case("v") {
                        if let Some(pasted) = platform::paste_text() {
                            let max: usize = if matches!(self.focus, Some(Field::Search | Field::Note)) { 400 } else { 12 };
                            let clean: String = if self.focus == Some(Field::Note) {
                                pasted
                            } else {
                                pasted.replace('\n', " ")
                            };
                            let room = max.saturating_sub(self.field.chars().count());
                            self.field.extend(clean.chars().take(room));
                            self.redraw();
                        }
                        return;
                    }
                }
            } else {
                match key {
                    Key::Named(NamedKey::Enter) if self.focus == Some(Field::Search) && shift => self.search_step(-1),
                    Key::Named(NamedKey::Enter) => self.commit_field(),
                    Key::Named(NamedKey::Escape) => {
                        if self.focus == Some(Field::Search) {
                            self.search = None;
                        }
                        if self.focus == Some(Field::Note) {
                            self.open_note = None;
                        }
                        self.focus = None;
                    }
                    Key::Named(NamedKey::Backspace) => {
                        self.field.pop();
                    }
                    _ => {
                        let max = if matches!(self.focus, Some(Field::Search | Field::Note)) { 400 } else { 12 };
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
        }
        if self.page_key(key, text) {
            return self.redraw();
        }
        match key {
            Key::Named(NamedKey::F3) => return self.search_step(if shift { -1 } else { 1 }),
            Key::Named(NamedKey::Escape) => {
                self.tool = Tool::Select;
                self.tdrag = None;
                self.sel = None;
                self.open_note = None;
                self.text_move = None;
                self.color_menu = false;
                self.overflow_menu = false;
                self.nav_more = false;
                self.ctx_menu = None;
                self.search = None;
                return self.redraw();
            }
            Key::Character(c) if ctrl => match c.to_lowercase().as_str() {
                "c" if self.sel.is_some() => return self.copy_selection(),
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
            Key::Named(NamedKey::ArrowDown) => self.glide_by(LINE),
            Key::Named(NamedKey::ArrowUp) => self.glide_by(-LINE),
            Key::Named(NamedKey::ArrowRight) => self.scroll_by(LINE, 0.0),
            Key::Named(NamedKey::ArrowLeft) if self.mods.alt_key() => {
                if !self.page_back() {
                    if let Some(pos) = self.back_stack.pop() {
                        self.go_to_position(pos);
                    }
                }
            }
            Key::Named(NamedKey::ArrowLeft) => self.scroll_by(-LINE, 0.0),
            Key::Named(NamedKey::PageDown) | Key::Named(NamedKey::Space) => self.glide_by(vh * 0.9),
            Key::Named(NamedKey::PageUp) => self.glide_by(-vh * 0.9),
            Key::Named(NamedKey::Home) => {
                self.glide = 0.0;
                self.scroll_by(0.0, -f64::MAX / 4.0)
            }
            Key::Named(NamedKey::End) => {
                self.glide = 0.0;
                self.scroll_by(0.0, f64::MAX / 4.0)
            }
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

    fn top_key(&self) -> u64 {
        let mut h = DefaultHasher::new();
        let (ww, wh) = self.win_size();
        (ww as u32, wh as u32, self.k().to_bits(), self.active, self.tabs.len()).hash(&mut h);
        for t in &self.tabs {
            t.path.hash(&mut h);
        }
        (
            self.hover,
            self.focus,
            &self.field,
            self.tool,
            self.color,
            self.color_menu,
            self.overflow_menu,
            self.compact,
            self.tool_h() > 0.0,
            self.ribbon_scale.to_bits(),
            self.divider_hover || self.ribbon_resize.is_some(),
        )
            .hash(&mut h);
        (self.text_color, self.text_size.to_bits(), self.pane.paper.is_some()).hash(&mut h);
        (
            self.sidebar,
            self.shown_page,
            self.doc.as_ref().map(|d| (d.sizes.len(), d.is_pdf())),
            self.zoom_percent() as i64,
            matches!(self.zoom, Zoom::FitWidth),
            matches!(self.zoom, Zoom::FitPage),
            self.edits.undo.is_empty(),
            self.edits.redo.is_empty(),
            self.edits.annots.is_empty(),
            self.search.as_ref().map(|s| (&s.query, s.hits.len(), s.cur)),
        )
            .hash(&mut h);
        h.finish()
    }

    fn status_key(&self) -> u64 {
        let mut h = DefaultHasher::new();
        let (ww, _) = self.win_size();
        (
            ww as u32,
            self.k().to_bits(),
            self.doc.as_ref().map(|d| d.sizes.len()),
            self.shown_page,
            self.zoom_percent() as i64,
            self.focus == Some(Field::Note),
            self.typing.is_some(),
            self.text_size.to_bits(),
            &self.hover_link,
            &self.status,
            &self.ram,
            self.search.as_ref().map(|s| (s.scanned, s.hits.len(), s.cur, &s.query)),
        )
            .hash(&mut h);
        h.finish()
    }

    fn draw(&mut self) {
        if let Some(p) = self.pending_pos.take() {
            self.go_to_position(p);
        }
        self.step_glide();
        self.clamp_scroll();
        let (ww, wh) = self.win_size();
        let (Some(win_w), Some(win_h)) = (NonZeroU32::new(ww as u32), NonZeroU32::new(wh as u32)) else { return };
        let title = match (self.doc.as_ref().and_then(|d| d.title()), self.tabs.get(self.active)) {
            (Some(ht), _) => format!("{ht} - Azaro Reader"),
            (None, Some(t)) => format!("{} - Azaro Reader", t.name()),
            (None, None) => "Azaro Reader".to_string(),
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
        if self.doc.as_ref().is_some_and(|d| d.is_pdf()) {
            for &(p, ..) in &visible {
                self.ensure_links(p);
            }
        }
        let side = if self.sidebar { self.draw_sidebar() } else { None };
        let tk = self.top_key();
        if self.top_cache.as_ref().is_none_or(|(k, _)| *k != tk) {
            self.top_cache = Some((tk, self.draw_top()));
        }
        let sk = self.status_key();
        if self.status_cache.as_ref().is_none_or(|(k, _)| *k != sk) {
            self.status_cache = Some((sk, self.draw_status()));
        }

        let (ox, oy) = self.view_origin();
        let (vw, vh) = self.view_size();
        let k = self.k() as f32;
        let status_y = (wh - self.status_h()) as i32;
        let message = match (&self.error, self.tabs.is_empty()) {
            (Some(e), _) => Some((format!("Could not open this file: {e}"), ui::RED)),
            (None, true) => Some(("Open a PDF or HTML file with Ctrl+O, or drop one here".to_string(), ui::MUTED)),
            _ => None,
        };
        let message = message.map(|(msg, c)| {
            let mut pm = Pixmap::new(vw as u32, (40.0 * k) as u32).unwrap();
            pm.fill(tiny_skia::Color::BLACK);
            let tw = self.ui.width(&msg, 15.0 * k);
            self.ui.text(&mut pm, &msg, (vw as f32 - tw) / 2.0, 20.0 * k, 15.0 * k, c);
            pm
        });
        let note_card = self.note_card_layout().and_then(|(card, close_r, del_r, editable, color, lines)| {
            let mut pm = Pixmap::new(card.w.ceil().max(1.0) as u32, card.h.ceil().max(1.0) as u32)?;
            let local = Rect::new(0.0, 0.0, card.w, card.h);
            ui::round_rect(&mut pm, local, 6.0 * k, ui::BORDER);
            ui::round_rect(&mut pm, Rect::new(k, k, card.w - 2.0 * k, card.h - 2.0 * k), 5.0 * k, ui::SURFACE);
            ui::fill(&mut pm, Rect::new(k, k, card.w - 2.0 * k, 3.0 * k), color);
            let title = if editable { "Sticky Note" } else { "Saved Note" };
            self.ui.text(&mut pm, title, 10.0 * k, 15.0 * k, 11.5 * k, ui::MUTED);
            let lc = Rect::new(close_r.x - card.x, close_r.y - card.y, close_r.w, close_r.h);
            if self.hover == Some(Act::CloseNote) {
                ui::round_rect(&mut pm, lc, 3.0 * k, ui::SELECTION);
            }
            self.ui.icon(&mut pm, ui::I_CLOSE, lc, 10.0 * k, ui::MUTED);
            let mut ty = 34.0 * k;
            let line_h = 18.0 * k;
            for line in &lines {
                if ty + line_h * 0.5 > card.h - if editable { 24.0 * k } else { 6.0 * k } {
                    break;
                }
                self.ui.text(&mut pm, line, 10.0 * k, ty, 13.0 * k, ui::TEXT);
                ty += line_h;
            }
            if let Some(dr) = del_r {
                let ld = Rect::new(dr.x - card.x, dr.y - card.y, dr.w, dr.h);
                if self.hover == Some(Act::DeleteNote) {
                    ui::round_rect(&mut pm, ld, 3.0 * k, ui::SELECTION);
                }
                let dw = self.ui.width("Delete", 11.5 * k);
                self.ui.text(&mut pm, "Delete", ld.x + (ld.w - dw) / 2.0, ld.y + ld.h / 2.0, 11.5 * k, ui::RED);
            }
            Some((card.x.round() as i32, card.y.round() as i32, pm))
        });
        let n_pages = self.doc.as_ref().map(|d| d.sizes.len()).unwrap_or(0);
        let overflow_panel = self.overflow_menu_layout().and_then(|(panel, items)| {
            let mut pm = Pixmap::new(panel.w.ceil().max(1.0) as u32, panel.h.ceil().max(1.0) as u32)?;
            ui::round_rect(&mut pm, Rect::new(0.0, 0.0, panel.w, panel.h), 6.0 * k, ui::BORDER);
            ui::round_rect(&mut pm, Rect::new(k, k, panel.w - 2.0 * k, panel.h - 2.0 * k), 5.0 * k, ui::CHROME);
            for (r, a) in items {
                self.draw_toolbar_item(&mut pm, Rect::new(r.x - panel.x, r.y - panel.y, r.w, r.h), a, n_pages);
            }
            Some((panel.x.round() as i32, panel.y.round() as i32, pm))
        });
        let color_menu = self.color_menu_layout().and_then(|(menu, rows)| {
            let mut pm = Pixmap::new(menu.w.ceil().max(1.0) as u32, menu.h.ceil().max(1.0) as u32)?;
            ui::round_rect(&mut pm, Rect::new(0.0, 0.0, menu.w, menu.h), 6.0 * k, ui::BORDER);
            ui::round_rect(&mut pm, Rect::new(k, k, menu.w - 2.0 * k, menu.h - 2.0 * k), 5.0 * k, ui::SURFACE);
            for (r, i) in rows {
                let lr = Rect::new(r.x - menu.x, r.y - menu.y, r.w, r.h);
                let sw = crate::annot::PALETTE[i];
                let selected = if self.tool == Tool::Text { self.text_color } else { self.color } == sw;
                let hover = self.hover == Some(Act::Color(i));
                if hover || selected {
                    ui::round_rect(&mut pm, lr, 4.0 * k, if selected { ui::SELECTION } else { ui::CHROME });
                }
                let (cx, cy) = (lr.x + 14.0 * k, lr.y + lr.h / 2.0);
                if selected {
                    ui::circle(&mut pm, cx, cy, 7.5 * k, ui::TEXT);
                    ui::circle(&mut pm, cx, cy, 6.0 * k, ui::SURFACE);
                }
                ui::circle(&mut pm, cx, cy, 5.0 * k, sw);
                self.ui.text(&mut pm, crate::annot::PALETTE_NAMES[i], lr.x + 28.0 * k, cy, 12.5 * k, if selected { ui::YELLOW } else { ui::TEXT });
            }
            Some((menu.x.round() as i32, menu.y.round() as i32, pm))
        });
        let nav_pill = self.nav_pill_layout().map(|(pill, prev_r, next_r, more_r, extra)| {
            let main_pm = Pixmap::new(pill.w.ceil().max(1.0) as u32, pill.h.ceil().max(1.0) as u32).map(|mut pm| {
                ui::round_rect(&mut pm, Rect::new(0.0, 0.0, pill.w, pill.h), 7.0 * k, ui::BORDER);
                ui::round_rect(&mut pm, Rect::new(k, k, pill.w - 2.0 * k, pill.h - 2.0 * k), 6.0 * k, ui::SURFACE);
                let cur = self.current_page();
                let at_first = cur == 0;
                let at_last = n_pages == 0 || cur + 1 >= n_pages;
                let lp = Rect::new(prev_r.x - pill.x, prev_r.y - pill.y, prev_r.w, prev_r.h);
                let ln = Rect::new(next_r.x - pill.x, next_r.y - pill.y, next_r.w, next_r.h);
                let lm = Rect::new(more_r.x - pill.x, more_r.y - pill.y, more_r.w, more_r.h);
                if self.hover == Some(Act::PrevPage) && !at_first {
                    ui::round_rect(&mut pm, lp, 4.0 * k, ui::SELECTION);
                }
                if self.hover == Some(Act::NextPage) && !at_last {
                    ui::round_rect(&mut pm, ln, 4.0 * k, ui::SELECTION);
                }
                if self.hover == Some(Act::NavMore) || self.nav_more {
                    ui::round_rect(&mut pm, lm, 4.0 * k, if self.nav_more { ui::SELECTION } else { ui::CHROME });
                }
                let pc = if at_first { ui::DIM } else if self.hover == Some(Act::PrevPage) { ui::YELLOW } else { ui::TEXT };
                let nc = if at_last { ui::DIM } else if self.hover == Some(Act::NextPage) { ui::YELLOW } else { ui::TEXT };
                let mc = if self.nav_more { ui::YELLOW } else if self.hover == Some(Act::NavMore) { ui::TEXT } else { ui::MUTED };
                self.ui.icon(&mut pm, ui::I_UP, lp, 13.0 * k, pc);
                ui::fill(&mut pm, Rect::new(6.0 * k, lp.y + lp.h + k, pill.w - 12.0 * k, k), ui::BORDER);
                self.ui.icon(&mut pm, ui::I_DOWN, ln, 13.0 * k, nc);
                ui::fill(&mut pm, Rect::new(6.0 * k, ln.y + ln.h + k, pill.w - 12.0 * k, k), ui::BORDER);
                self.ui.icon(&mut pm, ui::I_MORE, lm, 12.0 * k, mc);
                (pill.x.round() as i32, pill.y.round() as i32, pm)
            });
            let extra_pm = extra.and_then(|(card, top_r, bot_r)| {
                let mut pm = Pixmap::new(card.w.ceil().max(1.0) as u32, card.h.ceil().max(1.0) as u32)?;
                ui::round_rect(&mut pm, Rect::new(0.0, 0.0, card.w, card.h), 6.0 * k, ui::BORDER);
                ui::round_rect(&mut pm, Rect::new(k, k, card.w - 2.0 * k, card.h - 2.0 * k), 5.0 * k, ui::SURFACE);
                let at_top = self.scroll_y <= 0.5;
                let at_bot = self.scroll_y + 0.5 >= self.scroll_max_y();
                let lt = Rect::new(top_r.x - card.x, top_r.y - card.y, top_r.w, top_r.h);
                let lb = Rect::new(bot_r.x - card.x, bot_r.y - card.y, bot_r.w, bot_r.h);
                if self.hover == Some(Act::GoTop) && !at_top {
                    ui::round_rect(&mut pm, lt, 4.0 * k, ui::SELECTION);
                }
                if self.hover == Some(Act::GoBottom) && !at_bot {
                    ui::round_rect(&mut pm, lb, 4.0 * k, ui::SELECTION);
                }
                let tc = if at_top { ui::DIM } else if self.hover == Some(Act::GoTop) { ui::YELLOW } else { ui::TEXT };
                let bc = if at_bot { ui::DIM } else if self.hover == Some(Act::GoBottom) { ui::YELLOW } else { ui::TEXT };
                let tw = self.ui.width("Top", 12.0 * k);
                self.ui.text(&mut pm, "Top", lt.x + (lt.w - tw) / 2.0, lt.y + lt.h / 2.0, 12.0 * k, tc);
                let bw2 = self.ui.width("Bottom", 12.0 * k);
                self.ui.text(&mut pm, "Bottom", lb.x + (lb.w - bw2) / 2.0, lb.y + lb.h / 2.0, 12.0 * k, bc);
                Some((card.x.round() as i32, card.y.round() as i32, pm))
            });
            (main_pm, extra_pm)
        });
        let ctx_menu = self.ctx_menu_layout().and_then(|(menu, rows)| {
            let mut pm = Pixmap::new(menu.w.ceil().max(1.0) as u32, menu.h.ceil().max(1.0) as u32)?;
            ui::round_rect(&mut pm, Rect::new(0.0, 0.0, menu.w, menu.h), 6.0 * k, ui::BORDER);
            ui::round_rect(&mut pm, Rect::new(k, k, menu.w - 2.0 * k, menu.h - 2.0 * k), 5.0 * k, ui::SURFACE);
            for (r, i, label) in rows {
                let lr = Rect::new(r.x - menu.x, r.y - menu.y, r.w, r.h);
                let hover = self.hover == Some(Act::Ctx(i));
                if hover {
                    ui::round_rect(&mut pm, lr, 4.0 * k, ui::SELECTION);
                }
                self.ui.text(&mut pm, label, lr.x + 10.0 * k, lr.y + lr.h / 2.0, 12.5 * k, if hover { ui::YELLOW } else { ui::TEXT });
            }
            Some((menu.x.round() as i32, menu.y.round() as i32, pm))
        });
        // overlays in window pixels: tinted boxes (multiplied, so text stays readable) and the live pen
        let s = self.scale();
        let mut tints: Vec<([f64; 4], u32)> = Vec::new();
        let mut link_texts: Vec<[f64; 4]> = Vec::new();
        let mut pen: Option<Pixmap> = None;
        if let Some(d) = &self.doc {
            let to_win = |p: usize, r: &[f32; 4]| {
                let (left, top) = self.page_origin(d, p, s);
                [ox + left + r[0] as f64 * s, oy + top + r[1] as f64 * s, ox + left + r[2] as f64 * s, oy + top + r[3] as f64 * s]
            };
            if d.is_pdf() {
                let hover_pt = if self.hover_link.is_some() && self.hit().is_none() {
                    self.page_point(self.cursor.x, self.cursor.y)
                } else {
                    None
                };
                for &(p, ..) in &visible {
                    if let Some((_, list)) = self.links.iter().find(|l| l.0 == p) {
                        for link in list {
                            let r = link.rect;
                            let is_hover = hover_pt.is_some_and(|(hp, pt)| {
                                hp == p && pt.0 >= r[0] - 1.0 && pt.0 <= r[2] + 1.0 && pt.1 >= r[1] - 1.0 && pt.1 <= r[3] + 1.0
                            });
                            if is_hover {
                                tints.push((to_win(p, &r), 0xDBEAFE));
                            }
                            link_texts.push(to_win(p, &r));
                        }
                    }
                }
            }
            if let Some(sr) = &self.search {
                for (hi, (p, rects)) in sr.hits.iter().enumerate() {
                    if visible.iter().any(|v| v.0 == *p) {
                        let c = if Some(hi) == sr.cur { 0xFF9A3C } else { ui::YELLOW };
                        tints.extend(rects.iter().map(|r| (to_win(*p, r), c)));
                    }
                }
            }
            if let Some(sel) = &self.sel {
                for (p, rects) in &sel.rects {
                    if visible.iter().any(|v| v.0 == *p) {
                        tints.extend(rects.iter().map(|r| (to_win(*p, r), 0x9FD0FF)));
                    }
                }
            }
            if let Some(td) = &self.tdrag {
                if matches!(self.tool, Tool::Mark(_)) {
                    let c = if self.tool == Tool::Mark(Kind::Highlight) { self.color } else { 0x9FD0FF };
                    for (p, rects) in &td.rects {
                        if visible.iter().any(|v| v.0 == *p) {
                            tints.extend(rects.iter().map(|r| (to_win(*p, r), c)));
                        }
                    }
                }
                if matches!(self.tool, Tool::Ink | Tool::Shape(_)) {
                    let (left, top) = self.page_origin(d, td.start_page, s);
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
                        pm.stroke_path(&path, &ui::paint(self.color), &st, tiny_skia::Transform::identity(), None);
                        pen = Some(pm);
                    }
                }
            }
        }
        // the box being typed or dragged
        let mut text_layer: Option<Pixmap> = None;
        if let Some(d) = &self.doc {
            let outline = |pm: &mut Pixmap, r: Rect| {
                let w = k.max(1.0);
                for side in [Rect::new(r.x, r.y, r.w, w), Rect::new(r.x, r.y + r.h - w, r.w, w), Rect::new(r.x, r.y, w, r.h), Rect::new(r.x + r.w - w, r.y, w, r.h)] {
                    ui::fill(pm, side, 0x00A8A2);
                }
            };
            if let Some(t) = &self.typing {
                if let Some(mut pm) = Pixmap::new(vw as u32, vh as u32) {
                    let (left, top) = self.page_origin(d, t.page, s);
                    let (x, y) = ((left + t.at.0 as f64 * s) as f32, (top + t.at.1 as f64 * s) as f32);
                    let (s, size) = (s as f32, self.text_size);
                    let px = size * s;
                    let lines: Vec<&str> = t.text.split('\n').collect();
                    let mut widest = px * 3.0;
                    for (i, line) in lines.iter().enumerate() {
                        let base = y + (annot::TEXT_PAD + size * (annot::TEXT_ASCENT + i as f32 * annot::TEXT_LEADING)) * s;
                        let tw = self.ui.text(&mut pm, line, x + annot::TEXT_PAD * s, base - px * 0.36, px, self.text_color);
                        widest = widest.max(tw);
                        if i + 1 == lines.len() {
                            ui::fill(&mut pm, Rect::new(x + annot::TEXT_PAD * s + tw + 1.0, base - px * 0.8, k.max(1.0), px), self.text_color);
                        }
                    }
                    let h = (lines.len() as f32 * size * annot::TEXT_LEADING + 2.0 * annot::TEXT_PAD) * s;
                    outline(&mut pm, Rect::new(x, y, widest + 3.0 * annot::TEXT_PAD * s, h));
                    text_layer = Some(pm);
                }
            } else if let Some(m) = &self.text_move {
                let boxed = self.edits.annots.get(m.index).and_then(|a| Some((a.page, render::user_to_view_rect(&d.pdf_page(a.page)?, a.rect))));
                if let (Some((page, r)), Some(mut pm)) = (boxed, Pixmap::new(vw as u32, vh as u32)) {
                    let (left, top) = self.page_origin(d, page, s);
                    let (dx, dy) = (self.cursor.x - m.from.x, self.cursor.y - m.from.y);
                    outline(&mut pm, Rect::new((left + r[0] as f64 * s + dx) as f32, (top + r[1] as f64 * s + dy) as f32, ((r[2] - r[0]) as f64 * s) as f32, ((r[3] - r[1]) as f64 * s) as f32));
                    text_layer = Some(pm);
                }
            }
        }
        let (px, py, pw, ph) = self.pane_rect();
        let note_pane = self.pane.draw(&self.ui, pw, ph, k);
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
            let band = self
                .bands
                .iter()
                .find(|b| b.page == i && (b.scale - s).abs() < 1e-6)
                .or_else(|| self.bands.iter().find(|b| b.page == i));
            let thumb = if band.is_none() { self.thumbs.iter().find(|t| t.0 == i).map(|t| &t.1) } else { None };
            let (xa, xb) = ((left + cx0).max(cx0), (left + cx0 + pw).min(cx1));
            if xa >= xb {
                continue;
            }
            for y in (top + cy0).max(cy0)..(top + cy0 + ph).min(cy1) {
                let py = y - cy0 - top;
                let row = &mut buf[y as usize * bw..(y as usize + 1) * bw];
                // white where the band does not reach yet (still on the worker, or the page failed)
                row[xa as usize..xb as usize].fill(0xffffff);
                if let Some(b) = band {
                    if (b.scale - s).abs() < 1e-6 {
                        let (by, bwid) = (py - b.y0, b.pm.width() as i32);
                        if by < 0 || by >= b.pm.height() as i32 {
                            continue;
                        }
                        let bx = cx0 + left + b.x0;
                        let (x0, x1) = (bx.max(xa), (bx + bwid).min(xb));
                        if x0 >= x1 {
                            continue;
                        }
                        let src = &b.pm.pixels()[(by * bwid + x0 - bx) as usize..(by * bwid + x1 - bx) as usize];
                        for (d, c) in row[x0 as usize..x1 as usize].iter_mut().zip(src) {
                            *d = (c.red() as u32) << 16 | (c.green() as u32) << 8 | c.blue() as u32;
                        }
                    } else {
                        // Zooming placeholder: fast fixed-point stretch until the worker finishes the new scale.
                        let ratio = b.scale / s;
                        let step = (ratio * 65536.0).round() as i64;
                        let by = ((py as i64 * step) >> 16) as i32 - b.y0;
                        let (bwid, bhei) = (b.pm.width() as i32, b.pm.height() as i32);
                        if by >= 0 && by < bhei {
                            let px_row = &b.pm.pixels()[(by * bwid) as usize..((by + 1) * bwid) as usize];
                            let mut sx_fp = (xa - cx0 - left) as i64 * step;
                            for x in xa..xb {
                                let bx = (sx_fp >> 16) as i32 - b.x0;
                                sx_fp += step;
                                if bx >= 0 && bx < bwid {
                                    let c = px_row[bx as usize];
                                    row[x as usize] = (c.red() as u32) << 16 | (c.green() as u32) << 8 | c.blue() as u32;
                                }
                            }
                        }
                    }
                } else if let Some(th) = thumb {
                    let (tw, thei) = (th.width() as i32, th.height() as i32);
                    let ty = ((py as f64 * thei as f64) / ph.max(1) as f64).floor() as i32;
                    if ty >= 0 && ty < thei {
                        let px_row = &th.pixels()[(ty * tw) as usize..((ty + 1) * tw) as usize];
                        for x in xa..xb {
                            let tx = (((x - cx0 - left) as f64 * tw as f64) / pw.max(1) as f64).floor() as i32;
                            if tx >= 0 && tx < tw {
                                let c = px_row[tx as usize];
                                row[x as usize] = (c.red() as u32) << 16 | (c.green() as u32) << 8 | c.blue() as u32;
                            }
                        }
                    }
                }
            }
        }
        for r in &link_texts {
            ui::tint_text(&mut buf, bw, [r[0].max(ox), r[1].max(oy), r[2].min(ox + vw), r[3].min(oy + vh)], 0x2563EB);
        }
        for (r, c) in &tints {
            ui::tint(&mut buf, bw, [r[0].max(ox), r[1].max(oy), r[2].min(ox + vw), r[3].min(oy + vh)], *c);
        }
        if let Some(pm) = &pen {
            ui::blend(&mut buf, bw, bh, pm, ox as i32, oy as i32);
        }
        if let Some(pm) = &text_layer {
            ui::blend(&mut buf, bw, bh, pm, ox as i32, oy as i32);
        }
        if let Some(pm) = &note_pane {
            ui::blit(&mut buf, bw, bh, pm, px as i32, py as i32);
        }
        if let Some((nx, ny, pm)) = &note_card {
            ui::blit(&mut buf, bw, bh, pm, *nx, *ny);
        }
        if let Some((main_pm, extra_pm)) = &nav_pill {
            if let Some((nx, ny, pm)) = main_pm {
                ui::blit(&mut buf, bw, bh, pm, *nx, *ny);
            }
            if let Some((ex, ey, pm)) = extra_pm {
                ui::blit(&mut buf, bw, bh, pm, *ex, *ey);
            }
        }
        if let Some(pm) = &message {
            ui::blit(&mut buf, bw, bh, pm, ox as i32, (oy + vh / 2.0) as i32 - pm.height() as i32);
        }
        if let Some(pm) = &side {
            ui::blit(&mut buf, bw, bh, pm, 0, oy as i32);
        }
        if let Some((_, top)) = &self.top_cache {
            ui::blit(&mut buf, bw, bh, top, 0, 0);
        }
        if let Some((ox, oy, pm)) = &overflow_panel {
            ui::blit(&mut buf, bw, bh, pm, *ox, *oy);
        }
        if let Some((mx, my, pm)) = &color_menu {
            ui::blit(&mut buf, bw, bh, pm, *mx, *my);
        }
        if let Some((mx, my, pm)) = &ctx_menu {
            ui::blit(&mut buf, bw, bh, pm, *mx, *my);
        }
        if let Some((_, status)) = &self.status_cache {
            ui::blit(&mut buf, bw, bh, status, 0, status_y);
        }
        let _ = buf.present();
    }

    /// Keeps a band around each page near the screen, rendered ahead on the worker.
    /// Returns the pages on screen as (page, left, top, width, height) in view pixels.
    fn render_bands(&mut self) -> Vec<(usize, i32, i32, i32, i32)> {
        let s = self.scale();
        let (vw, vh) = self.view_size();
        let (vw, vh) = (vw as i32, vh as i32);
        let (cw, _) = self.content_size(s);
        if self.scroll_y != self.last_y {
            self.down = self.scroll_y > self.last_y;
            self.last_y = self.scroll_y;
        }
        let ahead = match (self.idle_done, self.down) {
            (true, _) => (0, 0, 0),
            (false, true) => (vw / 4, 0, vh / 4),
            (false, false) => (vw / 4, vh / 4, 0),
        };
        let reach = if self.down { (vw / 2, vh / 4, vh * 3 / 4) } else { (vw / 2, vh * 3 / 4, vh / 4) };
        let mut near = Vec::new();
        if let Some(d) = self.doc.as_ref() {
            for i in Self::page_at(d, (self.scroll_y - reach.1 as f64).max(0.0), s)..d.sizes.len() {
                let top = Self::page_top(d, i, s) - self.scroll_y;
                if top >= (vh + reach.2) as f64 {
                    break;
                }
                let (pw, ph) = (d.sizes[i].0 * s, d.sizes[i].1 * s);
                if top + ph <= -reach.1 as f64 {
                    continue;
                }
                let left = ((cw.max(vw as f64) - pw) / 2.0).floor() - self.scroll_x;
                near.push((i, left.round() as i32, top.round() as i32, pw.ceil() as i32, ph.ceil() as i32));
            }
        }
        // Keep exact-scale bands (plus recent off-screen ones up to ~10 MB) and old-scale placeholders for near pages.
        self.bands.retain(|b| (b.scale - s).abs() < 1e-6 || near.iter().any(|v| v.0 == b.page));
        let mut total_px: usize = self.bands.iter().map(|b| b.pm.width() as usize * b.pm.height() as usize).sum();
        while total_px > 2_500_000 {
            if let Some(pos) = self.bands.iter().position(|b| !near.iter().any(|v| v.0 == b.page)) {
                let rm = self.bands.remove(pos);
                total_px -= rm.pm.width() as usize * rm.pm.height() as usize;
            } else {
                break;
            }
        }
        let part = |left: i32, top: i32, pw: i32, ph: i32, (mx, up, dn): (i32, i32, i32)| {
            ((-left - mx).max(0), (-top - up).max(0), (vw - left + mx).min(pw), (vh - top + dn).min(ph))
        };
        let on_screen = |&(_, left, top, pw, ph): &(usize, i32, i32, i32, i32)| {
            let (x0, y0, x1, y1) = part(left, top, pw, ph, (0, 0, 0));
            x0 < x1 && y0 < y1
        };
        let mut order: Vec<_> = near.iter().copied().filter(on_screen).collect();
        order.extend(near.iter().copied().filter(|v| !on_screen(v)));
        for (i, left, top, pw, ph) in order {
            let (ax0, ay0, ax1, ay1) = part(left, top, pw, ph, ahead);
            if ax0 >= ax1 || ay0 >= ay1 {
                continue;
            }
            let exact = self.bands.iter().find(|b| b.page == i && (b.scale - s).abs() < 1e-6);
            if exact.is_some_and(|b| b.x0 <= ax0 && b.y0 <= ay0 && b.x0 + b.pm.width() as i32 >= ax1 && b.y0 + b.pm.height() as i32 >= ay1) {
                continue;
            }
            // Small/slide pages (<= 4 MB) are rendered whole once so scrolling across them never re-renders.
            let (x0, y0, w, h) = if (pw as i64) * (ph as i64) <= 1_000_000 {
                (0, 0, pw.max(1) as u32, ph.max(1) as u32)
            } else {
                let (x0, y0, x1, y1) = part(left, top, pw, ph, reach);
                (x0, y0, (x1 - x0).max(1) as u32, (y1 - y0).max(1) as u32)
            };
            let has_any = self.bands.iter().any(|b| b.page == i);
            if !has_any && on_screen(&(i, left, top, pw, ph)) {
                self.render_band_now(i, s, x0, y0, w, h);
            } else if self.worker.as_ref().is_some_and(|w| w.borrow().idle()) {
                self.send_job(i, s, x0, y0, w, h, false);
            }
        }
        near.into_iter().filter(on_screen).collect()
    }

    fn render_band_now(&mut self, i: usize, s: f64, x0: i32, y0: i32, w: u32, h: u32) {
        let extra = self.extras(i);
        let Some(d) = self.doc.as_ref() else { return };
        let pm = match d.render_region(i, s, x0, y0, w, h, &extra) {
            Some(pm) => Some(pm),
            None => {
                self.status = format!("Page {} could not be drawn", i + 1);
                // white, so a broken page shows blank instead of being tried again every frame
                Pixmap::new(w, h).map(|mut pm| {
                    pm.fill(tiny_skia::Color::WHITE);
                    pm
                })
            }
        };
        self.bands.retain(|b| b.page != i);
        if let Some(pm) = pm {
            self.bands.push(Band { page: i, scale: s, x0, y0, pm });
        }
    }

    fn send_job(&mut self, page: usize, scale: f64, x0: i32, y0: i32, w: u32, h: u32, thumb: bool) {
        let Some(t) = self.tabs.get(self.active) else { return };
        let annots = self.edits.annots.iter().filter(|a| a.page == page).cloned().collect();
        let html = match self.doc.as_ref().map(|d| &d.data) {
            Some(DocData::Html(h)) => Some(h.clone()),
            _ => None,
        };
        let job = Job { html, load: self.load, generation: self.generation, path: t.path.clone(), page, scale, x0, y0, w, h, annots, thumb };
        if let Some(wk) = self.worker.as_mut() {
            wk.borrow_mut().send(job);
        }
    }

    /// Puts one finished worker page in place when it still matches our generation.
    fn apply_done(&mut self, job: Job, pm: Option<Pixmap>) {
        if job.generation != self.generation {
            return;
        }
        match (job.thumb, pm) {
            (true, pm) => {
                let pm = pm.or_else(|| {
                    let extra = self.extras(job.page);
                    self.doc.as_ref()?.render_region(job.page, job.scale, 0, 0, job.w, job.h, &extra)
                });
                // a 1 px pixmap keeps a thumbnail that cannot be drawn from being asked for again
                if let Some(pm) = pm.or_else(|| Pixmap::new(1, 1)) {
                    self.thumbs.retain(|t| t.0 != job.page);
                    self.thumbs.push((job.page, pm));
                }
            }
            (false, Some(pm)) => {
                self.bands.retain(|b| b.page != job.page);
                self.bands.push(Band { page: job.page, scale: job.scale, x0: job.x0, y0: job.y0, pm });
            }
            (false, None) => self.render_band_now(job.page, job.scale, job.x0, job.y0, job.w, job.h),
        }
    }

    fn draw_toolbar_item(&self, pm: &mut Pixmap, r: Rect, a: Act, n_pages: usize) {
        let k = self.k() as f32;
        let rk = self.ribbon_unit();
        let fs = 12.5 * rk;
        let icon_sz = 15.0 * rk;
        let hover = self.hover == Some(a);
        if let Act::Field(f) = a {
            let focused = self.focus == Some(f);
            ui::round_rect(pm, r, 4.0 * rk, if focused { ui::YELLOW } else { ui::BORDER });
            ui::round_rect(pm, Rect::new(r.x + k, r.y + k, r.w - 2.0 * k, r.h - 2.0 * k), 3.0 * rk, ui::SURFACE);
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
                self.ui.icon(pm, ui::I_SEARCH, Rect::new(r.x, r.y, 26.0 * rk, r.h), 13.0 * rk, ui::MUTED);
                let room = (r.w - 32.0 * rk).max(0.0);
                let hint = if self.ui.width("Search (Ctrl+F)", fs) <= room { "Search (Ctrl+F)" } else { "Search" };
                let (t, c) = if t.is_empty() { (hint.to_string(), ui::MUTED) } else { (self.ui.fit(&t, fs, room), ui::TEXT) };
                self.ui.text(pm, &t, r.x + 26.0 * rk, r.y + r.h / 2.0, fs, c);
                return;
            }
            let tw = self.ui.width(&t, fs);
            self.ui.text(pm, &t, r.x + (r.w - tw) / 2.0, r.y + r.h / 2.0, fs, ui::TEXT);
            if f == Field::Page {
                self.ui.text(pm, &format!("/ {n_pages}"), r.x + r.w + 6.0 * rk, r.y + r.h / 2.0, fs, ui::MUTED);
            }
            return;
        }
        let on = (a == Act::Pane && self.sidebar)
            || (a == Act::FitWidth && self.zoom == Zoom::FitWidth)
            || (a == Act::FitPage && self.zoom == Zoom::FitPage)
            || (a == Act::ColorMenu && self.color_menu)
            || (a == Act::Overflow && self.overflow_menu)
            || (a == Act::Notebook && self.pane.paper.is_some())
            || a == Act::Tool(self.tool);
        let is_pdf = self.doc.as_ref().is_some_and(|d| d.is_pdf());
        let dim = match a {
            Act::Undo => self.edits.undo.is_empty(),
            Act::Redo => self.edits.redo.is_empty(),
            Act::Save => !is_pdf || self.edits.annots.is_empty(),
            Act::OpenBrowser => self.tabs.is_empty(),
            Act::ColorMenu | Act::TextSize | Act::Tool(Tool::Mark(_)) | Act::Tool(Tool::Ink) | Act::Tool(Tool::Shape(_)) | Act::Tool(Tool::Note) | Act::Tool(Tool::Text) => !is_pdf,
            Act::Notebook => self.tabs.is_empty(),
            Act::SearchPrev | Act::SearchNext => self.search.as_ref().is_none_or(|s| s.hits.is_empty()),
            _ => false,
        };
        if (hover && !dim) || on {
            ui::round_rect(pm, r, 4.0 * rk, if on { ui::SELECTION } else { ui::SURFACE });
        }
        let c = if on { ui::YELLOW } else if dim { ui::DIM } else { ui::TEXT };
        if let Act::Tool(t) = a {
            if let Some((_, ic)) = TOOLS.iter().find(|x| x.0 == t) {
                self.ui.icon(pm, *ic, r, icon_sz, c);
            }
            return;
        }
        if a == Act::ColorMenu {
            let cy = r.y + r.h / 2.0;
            // a black swatch needs a pale ring to show on the dark toolbar
            let black = self.tool == Tool::Text && self.text_color == annot::BLACK;
            ui::circle(pm, r.x + 12.0 * rk, cy, 6.5 * rk, if black { ui::MUTED } else { ui::BORDER });
            ui::circle(pm, r.x + 12.0 * rk, cy, 5.5 * rk, if self.tool == Tool::Text { self.text_color } else { self.color });
            self.ui.icon(pm, ui::I_DOWN, Rect::new(r.x + 18.0 * rk, r.y, r.w - 19.0 * rk, r.h), 10.0 * rk, ui::MUTED);
            return;
        }
        match a {
            Act::TextSize => {
                let t = format!("{} pt", self.text_size);
                let tw = self.ui.width(&t, fs);
                self.ui.text(pm, &t, r.x + (r.w - tw) / 2.0, r.y + r.h / 2.0, fs, c);
            }
            Act::Notebook => self.ui.icon(pm, ui::I_NOTEBOOK, r, icon_sz, c),
            Act::Overflow => self.ui.icon(pm, ui::I_MORE, r, icon_sz, c),
            Act::Undo => self.ui.icon(pm, ui::I_UNDO, r, icon_sz, c),
            Act::Redo => self.ui.icon(pm, ui::I_REDO, r, icon_sz, c),
            Act::Save => {
                self.ui.icon(pm, ui::I_SAVE, r, icon_sz, c);
                if !dim {
                    // unsaved edits: small yellow dot on the save button
                    ui::round_rect(pm, Rect::new(r.x + r.w - 9.0 * rk, r.y + 5.0 * rk, 5.0 * rk, 5.0 * rk), 2.5 * rk, ui::YELLOW);
                }
            }
            Act::OpenBrowser => self.ui.icon(pm, ui::I_BROWSER, r, icon_sz, if self.doc.as_ref().is_some_and(|d| !d.is_pdf()) && !dim { ui::AQUA } else { c }),
            Act::SearchPrev => self.ui.icon(pm, ui::I_UP, r, 13.0 * rk, c),
            Act::SearchNext => self.ui.icon(pm, ui::I_DOWN, r, 13.0 * rk, c),
            Act::Open => self.ui.icon(pm, ui::I_OPEN, r, icon_sz, c),
            Act::Pane => self.ui.icon(pm, ui::I_PANE, r, icon_sz, c),
            Act::ZoomOut => self.ui.icon(pm, ui::I_ZOOM_OUT, r, icon_sz, c),
            Act::ZoomIn => self.ui.icon(pm, ui::I_ZOOM_IN, r, icon_sz, c),
            Act::FitWidth | Act::FitPage => {
                let t = if a == Act::FitWidth { "Fit width" } else { "Fit page" };
                let tw = self.ui.width(t, fs);
                self.ui.text(pm, t, r.x + (r.w - tw) / 2.0, r.y + r.h / 2.0, fs, c);
            }
            _ => {}
        }
    }

    fn draw_top(&self) -> Pixmap {
        let k = self.k() as f32;
        let (w, _) = self.win_size();
        let th = self.tab_h() as f32;
        let tool_h = self.tool_h() as f32;
        let mut pm = Pixmap::new(w as u32, self.top_h() as u32).unwrap();
        ui::fill(&mut pm, Rect::new(0.0, 0.0, w as f32, th), ui::BG);
        if tool_h > 0.0 {
            ui::fill(&mut pm, Rect::new(0.0, th, w as f32, tool_h), ui::CHROME);
        }
        let ph = pm.height() as f32;
        let div_c = if self.ribbon_resize.is_some() { ui::YELLOW } else if self.divider_hover { ui::MUTED } else { ui::BORDER };
        let div_h = if self.divider_hover || self.ribbon_resize.is_some() { 2.0 * k } else { k };
        ui::fill(&mut pm, Rect::new(0.0, ph - div_h, w as f32, div_h), div_c);
        let tab_fs = 13.0 * k;
        let n_pages = self.doc.as_ref().map(|d| d.sizes.len()).unwrap_or(0);
        for (r, a) in self.layout() {
            let hover = self.hover == Some(a);
            match a {
                Act::Tab(i) => {
                    let active = i == self.active;
                    ui::round_rect(&mut pm, Rect::new(r.x, r.y, r.w, r.h + 6.0 * k), 6.0 * k, if active { ui::CHROME } else if hover { ui::SURFACE } else { ui::BG });
                    if active && r.w > 18.0 * k {
                        ui::fill(&mut pm, Rect::new(r.x + 8.0 * k, r.y, r.w - 16.0 * k, 2.0 * k), ui::YELLOW);
                    }
                    let room = if r.w >= 54.0 * k { r.w - 44.0 * k } else { r.w - 12.0 * k };
                    if room > 10.0 * k {
                        let name = self.ui.fit(&self.tabs[i].name(), tab_fs, room);
                        self.ui.text(&mut pm, &name, r.x + 8.0 * k, r.y + r.h / 2.0, tab_fs, if active { ui::TEXT } else { ui::MUTED });
                    }
                }
                Act::CloseTab(_) => {}
                Act::CompactRibbon => {
                    if hover || self.compact {
                        ui::round_rect(&mut pm, r, 4.0 * k, if self.compact { ui::SELECTION } else { ui::SURFACE });
                    }
                    let ic = if self.compact { ui::I_DOWN } else { ui::I_UP };
                    let c = if self.compact { ui::YELLOW } else if hover { ui::TEXT } else { ui::MUTED };
                    self.ui.icon(&mut pm, ic, r, 12.0 * k, c);
                }
                _ => self.draw_toolbar_item(&mut pm, r, a, n_pages),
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
            self.ui.text(&mut pm, "Editing note (Enter to keep, Esc to cancel)", x, h / 2.0, fs, ui::YELLOW);
        } else if self.typing.is_some() {
            let hint = format!("Typing {} pt (Enter to keep, Shift+Enter new line, Ctrl+[ ] size, Esc cancel)", self.text_size);
            self.ui.text(&mut pm, &hint, x, h / 2.0, fs, ui::YELLOW);
        } else if let Some(link) = &self.hover_link {
            let max_w = (w as f32 - x - self.ui.width(&self.ram, fs) - 24.0 * k).max(60.0 * k);
            let txt = self.ui.fit(link, fs, max_w);
            self.ui.text(&mut pm, &txt, x, h / 2.0, fs, ui::AQUA);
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

    /// Thumbnails on screen only, drawn on the worker so scrolling stays smooth.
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
        // one at a time on the worker, after the page bands; each finished one wakes the next frame
        if let Some(&(i, _, th)) = shown.iter().find(|s| !self.thumbs.iter().any(|t| t.0 == s.0)) {
            if self.worker.as_ref().is_some_and(|w| w.borrow().idle()) {
                self.send_job(i, ts, 0, 0, tw.ceil() as u32, th.ceil().max(1.0) as u32, true);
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
        self.glyphs.clear();
        self.glyphs.shrink_to_fit();
        self.links.clear();
        self.links.shrink_to_fit();
        self.thumbs.clear();
        self.thumbs.shrink_to_fit();
        self.bands.shrink_to_fit();
        self.remember_position();
        session::save(&self.tabs, self.active);
        platform::trim_memory();
    }

    fn tick(&mut self) {
        if self.nav_until.is_some_and(|t| Instant::now() >= t) && !is_nav_act(self.hover) {
            self.nav_until = None;
            self.nav_more = false;
            self.redraw();
        }
        let ram = platform::private_bytes().map(|b| format!("RAM {:.1} MB", b as f64 / 1048576.0)).unwrap_or_default();
        if ram != self.ram {
            self.ram = ram;
            self.redraw();
        }
        // typing in the note reaches the disk within a second
        let r = self.pane.flush();
        if r.as_ref().is_err_and(|e| *e != self.status) {
            self.report(r);
            self.redraw();
        }
        if !self.idle_done && self.last_input.elapsed() >= IDLE {
            self.idle_done = true;
            self.idle();
        }
    }
}

impl ReaderWin {
    fn open_os_window(&mut self, el: &ActiveEventLoop, pos: Option<PhysicalPosition<i32>>) -> bool {
        if self.window.is_some() {
            return true;
        }
        // 1100 x 850, shrunk to fit smaller or high DPI screens
        let (mw, mh) = el.primary_monitor().map(|m| {
            let s = m.size().to_logical::<f64>(m.scale_factor());
            (s.width, s.height)
        }).unwrap_or((1920.0, 1080.0));
        let size = LogicalSize::new(1100.0f64.min(mw * 0.9), 850.0f64.min(mh * 0.85));
        let mut attrs = Window::default_attributes().with_title("Azaro Reader").with_inner_size(size);
        if let Some(p) = pos {
            attrs = attrs.with_position(p);
        }
        #[cfg(windows)]
        let attrs = {
            use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
            use winit::window::Icon;
            // Icon 1 is brand/logo/apps/pdf/azaro-pdf.ico, put into the exe by build.rs
            attrs.with_window_icon(Icon::from_resource(1, None).ok()).with_taskbar_icon(Icon::from_resource(1, None).ok())
        };
        #[cfg(target_os = "linux")]
        let attrs = {
            use winit::platform::wayland::WindowAttributesExtWayland;
            use winit::platform::x11::WindowAttributesExtX11;
            // X11 shows this icon; Wayland takes it from linux/azaro-reader.desktop, matched by the app id
            let png = include_bytes!("../../../brand/logo/apps/pdf/hicolor/48x48/apps/azaro-pdf.png");
            let icon = Pixmap::decode_png(png).ok().and_then(|p| winit::window::Icon::from_rgba(p.data().to_vec(), p.width(), p.height()).ok());
            let attrs = WindowAttributesExtX11::with_name(attrs.with_window_icon(icon), "azaro-reader", "azaro-reader");
            WindowAttributesExtWayland::with_name(attrs, "azaro-reader", "azaro-reader")
        };
        let Ok(w) = el.create_window(attrs) else {
            return false;
        };
        if let Some(mhz) = w.current_monitor().and_then(|m| m.refresh_rate_millihertz()) {
            self.frame_time = Duration::from_secs_f64(1000.0 / mhz.max(24_000) as f64);
        }
        let w = Rc::new(w);
        let surface = softbuffer::Context::new(w.clone()).and_then(|c| softbuffer::Surface::new(&c, w.clone()));
        match surface {
            Ok(s) => self.surface = Some(s),
            Err(e) => {
                eprintln!("cannot draw to the window: {e}");
                return false;
            }
        }
        self.window = Some(w);
        self.redraw();
        true
    }

    fn handle_window_event(&mut self, event: WindowEvent) -> bool {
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
                        self.redraw();
                        return false;
                    }
                    self.stash.remove(&p);
                }
                self.pane.finish();
                if let Err(e) = self.pane.flush() {
                    if !std::mem::replace(&mut self.close_warned, true) {
                        self.status = format!("{e}. Close again to quit without it");
                        self.redraw();
                        return false;
                    }
                }
                return true;
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                if self.overflow_menu && self.overflow_menu_layout().is_none() {
                    self.overflow_menu = false;
                }
                self.clamp_scroll();
                self.redraw();
            }
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = position;
                if let Some((y0, s0)) = self.ribbon_resize {
                    self.ribbon_scale = (s0 + (position.y - y0) / (44.0 * self.k())).clamp(0.75, 1.45);
                    self.clamp_scroll();
                    self.redraw();
                    return false;
                }
                if self.pane.dragging() {
                    let (px, py, pw, ph) = self.pane_rect();
                    let k = self.k() as f32;
                    self.pane.drag(&self.ui, position.x as f32 - px, position.y as f32 - py, pw, ph, k);
                    self.redraw();
                    return false;
                }
                if self.text_move.is_some() {
                    self.redraw();
                    return false;
                }
                if self.page_slide(false) {
                    return false;
                }
                // nothing under the note pane reacts to the mouse
                if self.drag.is_none() && self.tdrag.is_none() && self.sel.as_ref().is_none_or(|s| !s.dragging) && self.in_pane() && self.hit().is_none() {
                    if self.hover.take().is_some() | self.hover_link.take().is_some() {
                        if let Some(w) = &self.window {
                            w.set_cursor(CursorIcon::Default);
                        }
                        self.redraw();
                    }
                    return false;
                }
                if let Some(d) = self.drag {
                    self.scroll_by(d.x - position.x, d.y - position.y);
                    self.drag = Some(position);
                    return false;
                }
                if self.sel.as_ref().is_some_and(|s| s.dragging) || self.tdrag.is_some() {
                    self.update_drag_selection(position.x, position.y);
                    self.redraw();
                    return false;
                }
                let (ox, oy) = self.view_origin();
                let (vw, vh) = self.view_size();
                let corner = position.x >= ox + vw - 110.0 * self.k()
                    && position.x <= ox + vw
                    && position.y >= oy + vh - 120.0 * self.k()
                    && position.y <= oy + vh;
                let was_nav = self.nav_pill_layout().is_some();
                if corner || (was_nav && is_nav_act(self.hit())) {
                    self.show_nav();
                }
                let on_div = self.tool_h() > 0.0 && (position.y - self.top_h()).abs() <= 5.0 * self.k() && !self.color_menu && !self.overflow_menu && self.ctx_menu.is_none();
                let h = if on_div { None } else { self.hit() };
                let over_page = !on_div && !self.color_menu && !self.overflow_menu && self.ctx_menu.is_none() && matches!(self.tool, Tool::Select | Tool::Pan) && h.is_none();
                let hand = over_page && self.page_hover();
                let link_msg = if over_page {
                    self.page_point(position.x, position.y).and_then(|(p, pt)| self.link_at(p, pt)).map(|t| Self::link_label(&t))
                } else {
                    None
                };
                let nav_hover_changed = is_nav_act(h) != is_nav_act(self.hover);
                let hand_changed = self.doc.as_ref().and_then(|d| d.scripted.as_ref()).is_some_and(|s| s.hand != hand);
                if on_div != self.divider_hover || link_msg != self.hover_link || nav_hover_changed || hand_changed {
                    self.divider_hover = on_div;
                    self.hover_link = link_msg;
                    if let Some(s) = self.doc.as_mut().and_then(|d| d.scripted.as_mut()) {
                        s.hand = hand;
                    }
                    if let Some(w) = &self.window {
                        let icon = if self.divider_hover {
                            CursorIcon::NsResize
                        } else if self.hover_link.is_some() || is_nav_act(h) || hand {
                            CursorIcon::Pointer
                        } else {
                            CursorIcon::Default
                        };
                        w.set_cursor(icon);
                    }
                    self.redraw();
                }
                if h != self.hover || (!was_nav && self.nav_pill_layout().is_some()) {
                    self.hover = h;
                    self.redraw();
                }
            }
            WindowEvent::CursorLeft { .. } => {
                self.hover = None;
                self.divider_hover = false;
                self.hover_link = None;
                self.redraw();
            }
            WindowEvent::MouseInput { state, button: MouseButton::Middle, .. } => {
                self.drag = if state == ElementState::Pressed { Some(self.cursor) } else { None };
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Right, .. } => {
                if self.in_pane() {
                    return false;
                }
                self.commit_text();
                self.overflow_menu = false;
                self.nav_more = false;
                self.open_ctx_menu(self.cursor.x, self.cursor.y);
                self.hover = self.hit();
                self.redraw();
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                if state == ElementState::Released {
                    self.drag = None;
                    if self.ribbon_resize.take().is_some() {
                        if let Some(w) = &self.window {
                            w.set_cursor(CursorIcon::Default);
                        }
                        self.redraw();
                        return false;
                    }
                    let r = self.pane.release();
                    self.report(r);
                    self.tool_up();
                    return false;
                }
                if self.tool_h() > 0.0 && (self.cursor.y - self.top_h()).abs() <= 5.0 * self.k() && !self.color_menu && !self.overflow_menu && self.ctx_menu.is_none() {
                    let now = Instant::now();
                    if self.divider_click.is_some_and(|t| now.duration_since(t) < Duration::from_millis(400)) {
                        self.ribbon_scale = 1.0;
                        self.divider_click = None;
                        self.clamp_scroll();
                    } else {
                        self.divider_click = Some(now);
                        self.ribbon_resize = Some((self.cursor.y, self.ribbon_scale));
                    }
                    self.redraw();
                    return false;
                }
                if let Some(a) = self.hit() {
                    self.act(a);
                    return false;
                }
                self.color_menu = false;
                self.nav_more = false;
                let in_overflow = self.overflow_menu_layout().is_some_and(|(p, _)| p.contains(self.cursor.x as f32, self.cursor.y as f32));
                if !in_overflow {
                    let closed_overflow = self.overflow_menu;
                    self.overflow_menu = false;
                    if closed_overflow {
                        self.redraw();
                        return false;
                    }
                } else {
                    self.redraw();
                    return false;
                }
                if self.ctx_menu.take().is_some() {
                    self.redraw();
                    return false;
                }
                let (ox, oy) = self.view_origin();
                let (x, y) = (self.cursor.x, self.cursor.y);
                // a click anywhere else keeps the text typed so far
                self.commit_text();
                if self.in_pane() {
                    if self.focus == Some(Field::Note) {
                        self.commit_field();
                    }
                    self.focus = None;
                    self.open_note = None;
                    let (px, py, pw, ph) = self.pane_rect();
                    let k = self.k() as f32;
                    let r = self.pane.press(&self.ui, x as f32 - px, y as f32 - py, pw, ph, k);
                    self.report(r);
                    self.clamp_scroll();
                    self.redraw();
                    return false;
                }
                self.pane.finish();
                self.pane.focused = false;
                if self.focus == Some(Field::Note) {
                    self.commit_field();
                }
                self.focus = None;
                if y > oy && x < ox {
                    self.open_note = None;
                    self.sidebar_click(y);
                } else if y > oy && x >= ox {
                    self.tool_down(x, y);
                }
                self.redraw();
            }
            WindowEvent::DroppedFile(p) => self.open(&p.to_string_lossy()),
            WindowEvent::MouseWheel { delta, .. } => {
                // touchpads send pixels and are smooth already, mouse wheels send notches that glide
                let (dx, dy, notch) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x as f64 * LINE, y as f64 * LINE, true),
                    MouseScrollDelta::PixelDelta(p) => (p.x, p.y, false),
                };
                if self.in_pane() {
                    let (_, _, pw, ph) = self.pane_rect();
                    let k = self.k() as f32;
                    self.pane.wheel(&self.ui, dy as f32, pw, ph, k);
                    self.redraw();
                } else if self.sidebar && self.cursor.x < self.side_w() {
                    self.side_scroll = (self.side_scroll - dy).max(0.0);
                    self.redraw();
                } else if self.mods.control_key() {
                    self.zoom_step(if dy > 0.0 { 1.1 } else { 1.0 / 1.1 });
                } else if self.mods.shift_key() {
                    self.scroll_by(-dy, 0.0);
                } else if notch {
                    self.scroll_by(-dx, 0.0);
                    self.glide_by(-dy);
                } else {
                    self.scroll_by(-dx, -dy);
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                self.key(&event.logical_key, event.text.as_deref());
            }
            _ => {}
        }
        false
    }
}

impl MultiApp {
    fn index_of(&self, id: WindowId) -> Option<usize> {
        self.wins.iter().position(|w| w.window.as_ref().is_some_and(|win| win.id() == id))
    }

    fn drain_worker(&mut self) {
        let Some(wk) = self.worker.as_ref() else { return };
        let mut items = Vec::new();
        while let Some(item) = wk.borrow_mut().take() {
            items.push(item);
        }
        for (job, pm) in items {
            if let Some(w) = self.wins.iter_mut().find(|w| w.load == job.load) {
                w.apply_done(job, pm);
                w.redraw();
            }
        }
    }

    fn screen_pos(w: &ReaderWin, pt: PhysicalPosition<f64>) -> Option<PhysicalPosition<f64>> {
        let win = w.window.as_ref()?;
        let pos = win.inner_position().or_else(|_| win.outer_position()).ok()?;
        Some(PhysicalPosition::new(pos.x as f64 + pt.x, pos.y as f64 + pt.y))
    }

    fn win_at_screen(&self, skip: usize, screen: PhysicalPosition<f64>) -> Option<(usize, PhysicalPosition<f64>)> {
        for (i, w) in self.wins.iter().enumerate() {
            if i == skip {
                continue;
            }
            let Some(win) = w.window.as_ref() else { continue };
            let Ok(pos) = win.inner_position().or_else(|_| win.outer_position()) else { continue };
            let sz = win.inner_size();
            let lx = screen.x - pos.x as f64;
            let ly = screen.y - pos.y as f64;
            if lx >= 0.0 && ly >= 0.0 && lx <= sz.width as f64 && ly <= sz.height as f64 {
                return Some((i, PhysicalPosition::new(lx, ly)));
            }
        }
        None
    }

    fn finish_tab_drag(&mut self, el: &ActiveEventLoop, src_idx: usize, td: TabDrag) {
        if let Some(w) = self.wins.get(src_idx).and_then(|w| w.window.as_ref()) {
            w.set_cursor(CursorIcon::Default);
        }
        if !td.moved {
            return;
        }
        let cursor = self.wins.get(src_idx).map(|w| w.cursor).unwrap_or(td.start);
        let screen = self.wins.get(src_idx).and_then(|w| Self::screen_pos(w, cursor));
        if let Some(sp) = screen {
            if let Some((dst_idx, local)) = self.win_at_screen(src_idx, sp) {
                let insert_at = if local.y <= self.wins[dst_idx].tab_h() {
                    self.wins[dst_idx].tab_drop_slot(local.x)
                } else {
                    self.wins[dst_idx].tabs.len()
                };
                if let Some(moved) = self.wins[src_idx].detach_tab_with(td.tab_index, open_doc) {
                    self.wins[dst_idx].attach_moved_tab_within(moved, insert_at, platform::MEM_LIMIT, open_doc);
                    if let Some(w) = &self.wins[dst_idx].window {
                        w.set_minimized(false);
                        w.focus_window();
                    }
                    if self.wins[src_idx].tabs.is_empty() && self.wins.len() > 1 {
                        self.wins.remove(src_idx);
                    }
                }
                return;
            }
        }
        // Tear out into a separate window when dropped outside the source window with other tabs remaining.
        let outside = self.wins.get(src_idx).is_some_and(|w| {
            let (sw, sh) = w.win_size();
            let m = 16.0 * w.k();
            cursor.x < -m || cursor.y < -m || cursor.x > sw + m || cursor.y > sh + m
        });
        if outside && self.wins[src_idx].tabs.len() > 1 {
            if let Some(moved) = self.wins[src_idx].detach_tab_with(td.tab_index, open_doc) {
                let mut nw = ReaderWin::new(self.ui.clone(), self.worker.clone(), self.next_load.clone(), self.wake.clone(), Vec::new(), 0);
                nw.attach_moved_tab_within(moved, 0, platform::MEM_LIMIT, open_doc);
                let win_pos = screen.map(|sp| PhysicalPosition::new((sp.x - 90.0).round() as i32, (sp.y - 16.0).round() as i32));
                if nw.open_os_window(el, win_pos) {
                    if let Some(w) = &nw.window {
                        w.focus_window();
                    }
                    self.wins.push(nw);
                } else if let Some(moved_back) = nw.detach_tab_with(0, open_doc) {
                    let at = self.wins[src_idx].tabs.len();
                    self.wins[src_idx].attach_moved_tab_within(moved_back, at, platform::MEM_LIMIT, open_doc);
                }
            }
        }
    }
}

impl ApplicationHandler<AppEvent> for MultiApp {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if let Some(w) = self.wins.first_mut() {
            if !w.open_os_window(el, None) {
                el.exit();
            }
        }
    }

    fn new_events(&mut self, _el: &ActiveEventLoop, cause: StartCause) {
        if let StartCause::ResumeTimeReached { .. } = cause {
            for w in &mut self.wins {
                let auto_dy = w.auto_scroll_dy();
                if auto_dy != 0.0 {
                    w.last_frame = Instant::now();
                    w.scroll_by(0.0, auto_dy);
                    w.update_drag_selection(w.cursor.x, w.cursor.y);
                    w.redraw();
                    continue;
                }
                if w.glide != 0.0 {
                    w.redraw();
                    continue;
                }
                w.tick();
            }
        }
    }

    /// The worker finished a page, or another instance asked us to open/focus.
    fn user_event(&mut self, _el: &ActiveEventLoop, ev: AppEvent) {
        match ev {
            AppEvent::Wake => {
                self.drain_worker();
                for w in &mut self.wins {
                    w.take_news();
                    w.redraw();
                }
            }
            AppEvent::Open(msg) => {
                let p = msg.trim();
                if let Some(win) = self.wins.first_mut() {
                    if !p.is_empty() && p != "FOCUS" {
                        win.open(p);
                    }
                    if let Some(w) = &win.window {
                        w.set_minimized(false);
                        w.focus_window();
                    }
                    win.redraw();
                }
            }
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let mut any_gliding = false;
        for w in &mut self.wins {
            let gliding = w.glide != 0.0 || w.auto_scroll_dy() != 0.0;
            w.set_hi_timer(gliding);
            if gliding {
                any_gliding = true;
                let target = w.last_frame + w.frame_time;
                if Instant::now() >= target {
                    w.redraw();
                } else {
                    el.set_control_flow(ControlFlow::WaitUntil(target));
                }
            }
        }
        if any_gliding {
            return;
        }
        if self.wins.iter_mut().any(ReaderWin::scan) {
            el.set_control_flow(ControlFlow::Poll);
            return;
        }
        let now = Instant::now();
        let next = self
            .wins
            .iter()
            .filter_map(|w| w.nav_until.filter(|_| !is_nav_act(w.hover)))
            .fold(now + Duration::from_secs(1), |acc, t| acc.min(t));
        el.set_control_flow(ControlFlow::WaitUntil(next));
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(idx) = self.index_of(id) else { return };
        if matches!(event, WindowEvent::RedrawRequested) {
            self.drain_worker();
        }
        if let WindowEvent::CursorMoved { position, .. } = &event {
            self.wins[idx].cursor = *position;
            if let Some(td) = self.tab_drag.as_mut().filter(|td| td.src_win == id) {
                let k = self.wins[idx].k();
                if !td.moved && ((position.x - td.start.x).abs() > 6.0 * k || (position.y - td.start.y).abs() > 6.0 * k) {
                    td.moved = true;
                }
                if td.moved {
                    let (sw, _) = self.wins[idx].win_size();
                    if position.y >= -16.0 * k && position.y <= self.wins[idx].tab_h() + 18.0 * k && position.x >= 0.0 && position.x <= sw {
                        let slot = self.wins[idx].tab_slot_at(position.x);
                        if slot != td.tab_index && self.wins[idx].reorder_tab(td.tab_index, slot) {
                            td.tab_index = slot;
                        }
                    }
                    if let Some(w) = &self.wins[idx].window {
                        w.set_cursor(CursorIcon::Grabbing);
                    }
                    return;
                }
            }
        }
        if let WindowEvent::MouseInput { state, button: MouseButton::Left, .. } = &event {
            match state {
                ElementState::Pressed => {
                    if let Some(Act::Tab(i)) = self.wins[idx].hit() {
                        let start = self.wins[idx].cursor;
                        self.wins[idx].act(Act::Tab(i));
                        if i < self.wins[idx].tabs.len() {
                            self.tab_drag = Some(TabDrag { src_win: id, tab_index: i, start, moved: false });
                        }
                        return;
                    }
                }
                ElementState::Released => {
                    if let Some(td) = self.tab_drag.take() {
                        self.finish_tab_drag(el, idx, td);
                        if td.moved {
                            return;
                        }
                    }
                }
            }
        }
        if self.wins[idx].handle_window_event(event) {
            if self.wins.len() <= 1 {
                session::save(&self.wins[idx].tabs, self.wins[idx].active);
                el.exit();
            } else {
                self.wins.remove(idx);
                if let Some(primary) = self.wins.first() {
                    session::save(&primary.tabs, primary.active);
                }
            }
        }
    }
}

impl Drop for ReaderWin {
    fn drop(&mut self) {
        self.set_hi_timer(false);
    }
}

#[cfg(test)]
mod mem_tests {
    use super::*;

    fn tmp(name: &str, data: &[u8]) -> String {
        let p = std::env::temp_dir().join(format!("azaro_mem_{}_{}", std::process::id(), name));
        std::fs::write(&p, data).unwrap();
        p.to_string_lossy().into_owned()
    }

    /// A plain PDF with `n` text pages, one content stream each.
    fn big_pdf(n: usize) -> Vec<u8> {
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offs = vec![];
        let mut add = |out: &mut Vec<u8>, body: String| {
            offs.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", offs.len(), body).as_bytes());
        };
        add(&mut out, "<< /Type /Catalog /Pages 2 0 R >>".into());
        let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 3 + i * 2)).collect();
        add(&mut out, format!("<< /Type /Pages /Kids [{}] /Count {} /MediaBox [0 0 612 792] /Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >> >>", kids.join(" "), n));
        for i in 0..n {
            add(&mut out, format!("<< /Type /Page /Parent 2 0 R /Contents {} 0 R >>", 4 + i * 2));
            let c = format!("BT /F1 12 Tf 72 720 Td (page {i} of a long memory test document) Tj ET");
            add(&mut out, format!("<< /Length {} >>\nstream\n{}\nendstream", c.len(), c));
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offs.len() + 1).as_bytes());
        for o in &offs {
            out.extend_from_slice(format!("{:010} 00000 n \n", o).as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n", offs.len() + 1, xref).as_bytes());
        out
    }

    /// HTML of at least `mb` MB. Words are pseudo random, since repeated text would deflate
    /// far better than a real file and hide the true cost.
    fn big_html(kind: &str, mb: usize) -> Vec<u8> {
        let mut seed = 12345u64;
        let mut word = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (0..2 + (seed >> 60) as usize % 9).map(|k| (b'a' + ((seed >> (8 + k * 5)) % 26) as u8) as char).collect::<String>()
        };
        let mut s = format!("<!doctype html><title>memory test</title><{kind}>");
        while s.len() < mb << 20 {
            match kind {
                "table" => s.push_str(&format!("<tr><td>{} {}</td><td>{}</td><td>{}</td></tr>", word(), word(), word(), word())),
                "pre" => s.push_str(&format!("{} {} {}\n", word(), word(), word())),
                _ => {
                    let line = (0..12).map(|_| word()).collect::<Vec<_>>().join(" ");
                    s.push_str(&format!("<p>{line} <b>{}</b> <a href=\"https://x.org/{}\">{}</a></p>", word(), word(), word()));
                }
            }
        }
        s.push_str(&format!("</{kind}>"));
        s.into_bytes()
    }

    /// Highest private memory so far. Linux has no such counter, so it gives the current value.
    fn peak_bytes() -> u64 {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::System::{ProcessStatus::*, Threading::GetCurrentProcess};
            let mut c: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
            let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            assert!(K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, size) != 0);
            c.PeakPagefileUsage as u64
        }
        #[cfg(not(windows))]
        platform::private_bytes().unwrap()
    }

    /// Does nothing in a normal run. open_alone starts it in its own process.
    #[test]
    fn child_opens_one_file() {
        let Ok(path) = std::env::var("AZARO_MEM_FILE") else { return };
        let result = match open_doc(&path) {
            Ok(d) => {
                // reading and drawing must fit too, on the first, middle and last page
                let n = d.sizes.len();
                for p in [0, n / 2, n - 1] {
                    assert!(d.render_region(p, 1.5, 0, 0, 960, 1263, &[]).is_some());
                    assert!(!d.extract_text(p).is_empty());
                }
                format!("opened {n} pages")
            }
            Err(e) => e,
        };
        println!("\nMEM {} {result}", peak_bytes());
    }

    /// Opens a file in a fresh process, so the peak belongs to that file and not to other tests.
    fn open_alone(name: &str, data: &[u8]) -> (u64, String) {
        let path = tmp(name, data);
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "viewer::mem_tests::child_opens_one_file", "--nocapture"])
            .env("AZARO_MEM_FILE", &path)
            .output()
            .unwrap();
        let _ = std::fs::remove_file(&path);
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(out.status.success(), "{name}: {text}{}", String::from_utf8_lossy(&out.stderr));
        let line = text.lines().find_map(|l| l.strip_prefix("MEM ")).expect("child must report");
        let (peak, result) = line.split_once(' ').unwrap();
        println!("{name}: peak {:.1} MB, {result}", peak.parse::<f64>().unwrap() / 1048576.0);
        (peak.parse().unwrap(), result.into())
    }

    #[test]
    fn large_pdf_and_html_stay_under_limit() {
        let files = [
            ("big.pdf", big_pdf(3000)),
            ("text.html", big_html("div", 4)),
            ("table.html", big_html("table", 4)),
            ("pre.html", big_html("pre", 4)),
        ];
        for (name, data) in files {
            let (peak, result) = open_alone(name, &data);
            assert!(result.starts_with("opened"), "{name}: {result}");
            assert!(peak <= platform::MEM_LIMIT, "{name}: peak {peak} bytes is over the limit");
        }
    }

    #[test]
    fn html_too_big_for_the_limit_is_refused_before_passing_it() {
        // 60 MB is refused on size alone, 30 MB partway through layout
        for (name, kind, mb) in [("size.html", "div", 60), ("text30.html", "div", 30), ("pre30.html", "pre", 30)] {
            let (peak, result) = open_alone(name, &big_html(kind, mb));
            assert!(result.contains("50 MB") && result.contains("not opened"), "{name}: {result}");
            // memory is sampled, so allow the little that is allocated between two samples
            assert!(peak <= platform::MEM_LIMIT + (2 << 20), "{name}: peak {peak} bytes");
        }
    }

    #[test]
    fn over_limit_file_is_refused_with_a_message() {
        // a 1 MB limit stands in for 50 MB so the test needs no 50 MB file
        let html = tmp("refused.html", &big_html("div", 1));
        let e = open_doc_within(&html, 1024 * 1024).err().expect("an over limit file must be refused");
        assert!(e.contains("1 MB") && e.contains("not opened"), "{e}");
        let _ = std::fs::remove_file(html);
    }

    #[test]
    fn over_limit_gives_a_clear_message() {
        assert!(platform::check_memory(Some(platform::MEM_LIMIT), platform::MEM_LIMIT).is_ok());
        assert!(platform::check_memory(None, platform::MEM_LIMIT).is_ok());
        let e = platform::check_memory(Some(platform::MEM_LIMIT + 1), platform::MEM_LIMIT).unwrap_err();
        assert!(e.contains("50 MB") && e.contains("not opened"), "{e}");
    }
}

#[cfg(test)]
mod tab_drag_tests {
    use super::*;
    use std::cell::Cell;

    fn fake_doc(mem_bytes: u64) -> Doc {
        let h = Arc::new(HtmlDoc::from_str("<!doctype html><p>hi</p>"));
        Doc::new(DocData::Html(h), vec![(600.0, 800.0)], None, mem_bytes)
    }

    fn test_win(paths: &[&str], active: usize, doc_mem: u64) -> ReaderWin {
        let ui = Rc::new(Ui::load());
        let next_load = Rc::new(Cell::new(1));
        let wake = Arc::new(std::sync::Mutex::new(None));
        let tabs: Vec<Tab> = paths.iter().map(|p| Tab::new(p)).collect();
        let mut w = ReaderWin::new(ui, None, next_load, wake, tabs, active);
        if !paths.is_empty() {
            w.doc = Some(fake_doc(doc_mem));
        }
        w
    }

    #[test]
    fn reorder_tab_moves_tabs_without_reloading_doc() {
        let mut w = test_win(&["a.pdf", "b.pdf", "c.pdf"], 0, 12_000_000);
        let load_before = w.load;
        assert!(w.reorder_tab(0, 2));
        assert_eq!(w.tabs.iter().map(|t| t.path.as_str()).collect::<Vec<_>>(), vec!["b.pdf", "c.pdf", "a.pdf"]);
        assert_eq!(w.active, 2);
        assert_eq!(w.load, load_before);
        assert!(w.doc.is_some());
    }

    #[test]
    fn move_tab_between_windows_transfers_ownership_without_loading_twice() {
        let mut src = test_win(&["stay.html", "move.html"], 1, 18 * 1024 * 1024);
        let band_pm = Pixmap::new(100, 100).unwrap();
        let band_bytes = band_pm.data().len() as u64;
        src.bands.push(Band { page: 0, scale: 1.0, x0: 0, y0: 0, pm: band_pm });
        src.scroll_y = 42.0;
        src.zoom = Zoom::Fixed(1.25);
        let mut dst = test_win(&["other.html"], 0, 5 * 1024 * 1024);

        let moved_loads = Cell::new(0usize);
        let stay_loads = Cell::new(0usize);
        let mut opener = |path: &str| {
            if path == "move.html" {
                moved_loads.set(moved_loads.get() + 1);
            } else if path == "stay.html" {
                stay_loads.set(stay_loads.get() + 1);
            }
            Ok(fake_doc(2 * 1024 * 1024))
        };

        let moved = src.detach_tab_with(1, &mut opener).expect("tab detached");
        dst.attach_moved_tab_within(moved, 1, platform::MEM_LIMIT, &mut opener);

        // The moved tab kept its Doc and rendered band by ownership and was never reopened even briefly.
        assert_eq!(moved_loads.get(), 0);
        assert_eq!(stay_loads.get(), 1);
        assert_eq!(src.tabs.iter().map(|t| t.path.as_str()).collect::<Vec<_>>(), vec!["stay.html"]);
        assert_eq!(dst.tabs.iter().map(|t| t.path.as_str()).collect::<Vec<_>>(), vec!["other.html", "move.html"]);
        assert_eq!(dst.active, 1);
        assert_eq!(dst.scroll_y, 42.0);
        assert_eq!(dst.zoom, Zoom::Fixed(1.25));
        assert_eq!(src.accounted_bytes(), 2 * 1024 * 1024);
        assert_eq!(dst.accounted_bytes(), 18 * 1024 * 1024 + band_bytes);
    }

    #[test]
    fn moved_tab_enforces_50mb_limit_on_destination_window() {
        let mut src = test_win(&["stay.html", "big.html"], 1, 60 * 1024 * 1024);
        let mut dst = test_win(&["small.html"], 0, 1024);
        let mut opener = |_path: &str| Ok(fake_doc(1024));
        let moved = src.detach_tab_with(1, &mut opener).unwrap();
        dst.attach_moved_tab_within(moved, 0, platform::MEM_LIMIT, &mut opener);
        assert!(dst.doc.is_none());
        assert_eq!(dst.accounted_bytes(), 0);
        assert!(dst.error.as_deref().unwrap_or("").contains("50 MB"));
    }
}
