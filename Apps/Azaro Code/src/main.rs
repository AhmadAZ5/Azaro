// No console window behind the editor in release builds
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod buffer;
mod draw;
mod font;
mod markdown;
mod mem;
mod syntax;

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use buffer::{Buffer, char_at, screen_col};
use draw::{BG, BORDER, CHROME, Canvas, DIM, FG, MUTED, Rect, SURFACE, YELLOW};
use syntax::{Grammars, Syntax};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

const FONT_PX: f32 = 15.0;
const PAD: f32 = 8.0;
const TITLE: &str = "Azaro Code";
/// Preview headings H1 and H2 are this much bigger than the text.
const BIG: f32 = 1.5;

/// The rendered markdown page, laid out for one window width.
struct Preview {
    lines: Vec<markdown::Line>,
    top: usize,
    width: i32,
}

struct App {
    window: Option<Rc<Window>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    fonts: font::Fonts,
    /// Same fonts at heading size, for the markdown preview.
    big: font::Fonts,
    grammars: Grammars,
    /// Colour per byte of a markdown file, redone after every edit.
    md: Option<Vec<u32>>,
    preview: Option<Preview>,
    preview_on: bool,
    buf: Option<Buffer>,
    syntax: Option<Syntax>,
    language: &'static str,
    /// First line on screen.
    top: usize,
    mods: ModifiersState,
    mouse: PhysicalPosition<f64>,
    message: String,
    /// When the last key came in, to show how long it took to reach the screen.
    key_at: Option<Instant>,
    key_ms: f64,
}

impl App {
    fn open(&mut self, path: PathBuf) {
        match Buffer::open(path.clone()) {
            Ok(b) => {
                self.language = syntax::language_of(&path).unwrap_or(if markdown::is_markdown(&path) { "markdown" } else { "text" });
                self.md = markdown::is_markdown(&path).then(|| markdown::source_colours(&b.rope.to_string(), &mut self.grammars));
                (self.preview, self.preview_on) = (None, false);
                self.syntax = syntax::language_of(&path).and_then(|l| self.grammars.get(l)).and_then(|g| Syntax::new(g, &b.rope));
                self.buf = Some(b);
                self.top = 0;
            }
            Err(e) => self.message = format!("cannot open {}: {e}", path.display()),
        }
    }

    fn scale(&self) -> f32 {
        self.window.as_ref().map_or(1.0, |w| w.scale_factor() as f32)
    }

    fn pad(&self) -> i32 {
        (PAD * self.scale()) as i32
    }

    fn size(&self) -> (i32, i32) {
        self.window.as_ref().map_or((0, 0), |w| (w.inner_size().width as i32, w.inner_size().height as i32))
    }

    fn status_h(&self) -> i32 {
        self.fonts.cell_h as i32 + self.pad()
    }

    fn rows(&self) -> usize {
        ((self.size().1 - self.status_h() - self.pad()).max(0) / self.fonts.cell_h as i32) as usize
    }

    /// x where code starts, after the line numbers.
    fn text_x(&self) -> i32 {
        let digits = self.buf.as_ref().map_or(1, |b| b.rope.len_lines().to_string().len());
        self.pad() + (digits as i32 + 2) * self.fonts.cell_w as i32
    }

    fn redraw(&self) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn keep_cursor_visible(&mut self) {
        let rows = self.rows().max(1);
        if let Some(b) = &self.buf {
            let line = b.line_col().0;
            if line < self.top {
                self.top = line;
            } else if line >= self.top + rows {
                self.top = line + 1 - rows;
            }
        }
    }

    /// Lays the preview out again when the window width changed, keeping the same block on top.
    fn fit_preview(&mut self) {
        let (Some(b), Some(_)) = (&self.buf, &self.md) else { return };
        let width = self.size().0 - 2 * self.pad();
        if self.preview.as_ref().is_some_and(|p| p.width == width) {
            return;
        }
        let at = self.preview.as_ref().and_then(|p| p.lines.get(p.top)).map_or_else(|| b.rope.line_to_byte(self.top), |l| l.src);
        let cols = (width / self.fonts.cell_w as i32).max(10) as usize;
        let big_cols = (width / self.big.cell_w as i32).max(10) as usize;
        let lines = markdown::layout(&b.rope.to_string(), cols, big_cols, &mut self.grammars);
        self.preview = Some(Preview { top: top_for(&lines, at), lines, width });
    }

    /// Ctrl+Shift+V: one view at a time, each opening where the other was.
    fn toggle_preview(&mut self) {
        if self.md.is_none() {
            return;
        }
        if self.preview_on {
            if let (Some(b), Some(l)) = (&self.buf, self.preview.as_ref().and_then(|p| p.lines.get(p.top))) {
                self.top = b.rope.byte_to_line(l.src.min(b.rope.len_bytes()));
            }
        } else {
            // the source may have changed since the last preview: lay it out again from the editor's top line
            self.preview = None;
            self.fit_preview();
        }
        self.preview_on = !self.preview_on;
        self.redraw();
    }

    fn scroll_preview(&mut self, by: isize) {
        if let Some(p) = self.preview.as_mut() {
            p.top = p.top.saturating_add_signed(by).min(p.lines.len().saturating_sub(1));
        }
        self.redraw();
    }

    fn key(&mut self, ev: &winit::event::KeyEvent) {
        let rows = self.rows().max(1) as isize;
        if self.mods.control_key() && self.mods.shift_key() && matches!(&ev.logical_key, Key::Character(s) if s.eq_ignore_ascii_case("v")) {
            return self.toggle_preview();
        }
        if self.preview_on {
            return match &ev.logical_key {
                Key::Named(NamedKey::ArrowUp) => self.scroll_preview(-1),
                Key::Named(NamedKey::ArrowDown) => self.scroll_preview(1),
                Key::Named(NamedKey::PageUp) => self.scroll_preview(-rows),
                Key::Named(NamedKey::PageDown) => self.scroll_preview(rows),
                Key::Named(NamedKey::Home) => self.scroll_preview(isize::MIN / 2),
                Key::Named(NamedKey::End) => self.scroll_preview(isize::MAX / 2),
                _ => {}
            };
        }
        let (Some(b), ctrl) = (self.buf.as_mut(), self.mods.control_key()) else { return };
        let edit = match &ev.logical_key {
            Key::Named(NamedKey::ArrowLeft) => { b.left(); None }
            Key::Named(NamedKey::ArrowRight) => { b.right(); None }
            Key::Named(NamedKey::ArrowUp) => { b.vertical(-1); None }
            Key::Named(NamedKey::ArrowDown) => { b.vertical(1); None }
            Key::Named(NamedKey::PageUp) => { b.vertical(-rows); None }
            Key::Named(NamedKey::PageDown) => { b.vertical(rows); None }
            Key::Named(NamedKey::Home) if ctrl => { b.cursor = 0; None }
            Key::Named(NamedKey::End) if ctrl => { b.cursor = b.rope.len_chars(); None }
            Key::Named(NamedKey::Home) => { b.home(); None }
            Key::Named(NamedKey::End) => { b.end(); None }
            Key::Named(NamedKey::Enter) => Some(b.newline()),
            Key::Named(NamedKey::Backspace) => b.backspace(),
            Key::Named(NamedKey::Delete) => b.delete(),
            Key::Named(NamedKey::Tab) => Some(b.insert("    ")),
            Key::Character(s) if ctrl && s.eq_ignore_ascii_case("s") => {
                self.message = match b.save() {
                    Ok(()) => "saved".into(),
                    Err(e) => format!("cannot save: {e}"),
                };
                None
            }
            _ if ctrl => return,
            _ => match ev.text.as_deref().filter(|t| !t.chars().any(char::is_control)) {
                Some(t) => Some(b.insert(t)),
                None => return,
            },
        };
        if let (Some(e), Some(s)) = (&edit, self.syntax.as_mut()) {
            s.edit(e, &b.rope);
        }
        if edit.is_some() && self.md.is_some() {
            self.md = Some(markdown::source_colours(&b.rope.to_string(), &mut self.grammars));
        }
        self.key_at = Some(Instant::now());
        self.keep_cursor_visible();
        self.redraw();
    }

    fn click(&mut self) {
        let (pad, ch, cw, tx, top) = (self.pad(), self.fonts.cell_h as f64, self.fonts.cell_w as f64, self.text_x(), self.top);
        let Some(b) = self.buf.as_mut() else { return };
        let line = top + ((self.mouse.y - pad as f64).max(0.0) / ch) as usize;
        let line = line.min(b.rope.len_lines().saturating_sub(1));
        let x = ((self.mouse.x - tx as f64).max(0.0) / cw + 0.5) as usize;
        b.move_to(line, char_at(b.rope.line(line), x));
        self.redraw();
    }

    fn draw(&mut self) {
        if self.preview_on {
            self.fit_preview();
        }
        let (w, h) = self.size();
        let (rows, pad, status_h, tx, scale) = (self.rows(), self.pad(), self.status_h(), self.text_x(), self.scale());
        let (Some(surface), Some(nw), Some(nh)) = (self.surface.as_mut(), NonZeroU32::new(w as u32), NonZeroU32::new(h as u32)) else { return };
        if surface.resize(nw, nh).is_err() {
            return;
        }
        let Ok(mut px) = surface.buffer_mut() else { return };
        let mut cv = Canvas { buf: &mut px, w: w as usize, h: h as usize };
        cv.rect(Rect { x: 0, y: 0, w, h }, BG);
        let (cw, ch) = (self.fonts.cell_w as i32, self.fonts.cell_h as i32);
        let code = Rect { x: 0, y: 0, w, h: h - status_h };
        let mut status = self.message.clone();
        if let (true, Some(b), Some(p)) = (self.preview_on, &self.buf, &self.preview) {
            draw_preview(&mut cv, &mut self.fonts, &mut self.big, p, code, pad, scale);
            let name = b.path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
            status = format!("{name}   preview   Ctrl+Shift+V source   RAM {:.1} MB   {status}", mem::private_mb());
        } else if let Some(b) = &self.buf {
            let (cur_line, cur_col) = b.line_col();
            let (first, last) = (self.top, (self.top + rows + 1).min(b.rope.len_lines()));
            let start = b.rope.line_to_byte(first);
            let range = start..b.rope.line_to_byte(last);
            let colours = match (&self.md, self.syntax.as_mut()) {
                (Some(m), _) => m.get(range.clone()).map_or_else(|| vec![FG; range.len()], <[u32]>::to_vec),
                (None, Some(s)) => s.colours(&b.rope, range.clone()),
                (None, None) => vec![FG; range.len()],
            };
            for (row, line) in (first..last).enumerate() {
                let y = pad + row as i32 * ch;
                if line == cur_line {
                    cv.rect(Rect { x: 0, y, w, h: ch }, SURFACE);
                }
                let num = format!("{:>1$}", line + 1, tx as usize / cw as usize - 2);
                cv.text(&mut self.fonts, &num, pad, y, if line == cur_line { MUTED } else { DIM }, code);
                let mut byte = b.rope.line_to_byte(line);
                let mut col = 0usize;
                for c in b.rope.line(line).chars() {
                    match c {
                        '\n' | '\r' => {}
                        '\t' => col = col / buffer::TAB * buffer::TAB + buffer::TAB,
                        _ => {
                            let x = tx + col as i32 * cw;
                            if x > w {
                                break;
                            }
                            cv.glyph(&mut self.fonts, c, false, false, x, y, colours.get(byte - start).copied().unwrap_or(FG), code);
                            col += 1;
                        }
                    }
                    byte += c.len_utf8();
                }
            }
            if cur_line >= first && cur_line < last {
                let x = tx + screen_col(b.rope.line(cur_line), cur_col) as i32 * cw;
                cv.rect(Rect { x, y: pad + (cur_line - first) as i32 * ch, w: (2.0 * scale) as i32, h: ch }, YELLOW);
            }
            let name = b.path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
            let mut parse = self.syntax.as_ref().map_or(String::new(), |s| format!("   parse {:.2} ms", s.parse_ms));
            if self.md.is_some() {
                parse = "   Ctrl+Shift+V preview".into();
            }
            status = format!(
                "{name}{}   Ln {} Col {}   {}{parse}   key {:.1} ms   RAM {:.1} MB   {status}",
                if b.dirty { " *" } else { "" }, cur_line + 1, cur_col + 1, self.language, self.key_ms, mem::private_mb()
            );
        } else if status.is_empty() {
            status = "open a file: \"Azaro Code.exe\" <file>".into();
        }
        if let Some(wn) = &self.grammars.warning {
            status = format!("{status}   {wn}");
        }
        let bar = Rect { x: 0, y: h - status_h, w, h: status_h };
        cv.rect(bar, CHROME);
        cv.text(&mut self.fonts, &status, pad, h - status_h + pad / 2, MUTED, bar);
        let _ = px.present();
        if let Some(t) = self.key_at.take() {
            self.key_ms = t.elapsed().as_secs_f64() * 1000.0;
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let title = self.buf.as_ref().and_then(|b| b.path.file_name()).map_or(TITLE.into(), |n| format!("{} - {TITLE}", n.to_string_lossy()));
        // 1100 x 720, shrunk to fit and centred, so the status bar never hides under the taskbar
        let (mx, my, mw, mh) = el.primary_monitor().map(|m| {
            let (p, s) = (m.position().to_logical::<f64>(m.scale_factor()), m.size().to_logical::<f64>(m.scale_factor()));
            (p.x, p.y, s.width, s.height)
        }).unwrap_or((0.0, 0.0, 1920.0, 1080.0));
        let (w, h) = (1100.0f64.min(mw * 0.85), 720.0f64.min(mh * 0.72));
        let attrs = Window::default_attributes()
            .with_title(title)
            .with_inner_size(LogicalSize::new(w, h))
            .with_position(LogicalPosition::new(mx + (mw - w) / 2.0, my + ((mh - h) / 2.0 - 40.0).max(0.0)));
        #[cfg(windows)]
        let attrs = {
            use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
            use winit::window::Icon;
            // Icon 1 is brand/logo/apps/code/azaro-code.ico, put into the exe by build.rs
            attrs.with_window_icon(Icon::from_resource(1, None).ok()).with_taskbar_icon(Icon::from_resource(1, None).ok())
        };
        let Ok(w) = el.create_window(attrs) else { return el.exit() };
        let w = Rc::new(w);
        match softbuffer::Context::new(w.clone()).and_then(|c| softbuffer::Surface::new(&c, w.clone())) {
            Ok(s) => self.surface = Some(s),
            Err(e) => {
                eprintln!("cannot draw to the window: {e}");
                return el.exit();
            }
        }
        self.window = Some(w);
        self.fonts.set_size(FONT_PX * self.scale());
        self.big.set_size(FONT_PX * BIG * self.scale());
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::Resized(_) => self.redraw(),
            WindowEvent::ScaleFactorChanged { .. } => {
                self.fonts.set_size(FONT_PX * self.scale());
                self.big.set_size(FONT_PX * BIG * self.scale());
                self.preview = None;
                self.fit_preview();
                self.redraw();
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => self.key(&event),
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => (y * 3.0) as isize,
                    MouseScrollDelta::PixelDelta(p) => (p.y / self.fonts.cell_h as f64) as isize,
                };
                if self.preview_on {
                    return self.scroll_preview(-lines);
                }
                let max = self.buf.as_ref().map_or(0, |b| b.rope.len_lines().saturating_sub(1));
                self.top = self.top.saturating_add_signed(-lines).min(max);
                self.redraw();
            }
            WindowEvent::CursorMoved { position, .. } => self.mouse = position,
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } if !self.preview_on => self.click(),
            _ => {}
        }
    }
}

/// The first preview line of the block holding source byte `at`.
fn top_for(lines: &[markdown::Line], at: usize) -> usize {
    let block = lines.iter().map(|l| l.src).filter(|&s| s <= at).max().unwrap_or(0);
    lines.iter().position(|l| l.src == block).unwrap_or(0)
}

fn draw_preview(cv: &mut Canvas, fonts: &mut font::Fonts, big: &mut font::Fonts, p: &Preview, area: Rect, pad: i32, scale: f32) {
    use markdown::Kind;
    let cw = fonts.cell_w as i32;
    let right = area.w - pad;
    let mut y = pad;
    for l in &p.lines[p.top.min(p.lines.len())..] {
        if y >= area.h {
            break;
        }
        let f = if l.big { &mut *big } else { &mut *fonts };
        let (lw, ch) = (f.cell_w as i32, f.cell_h as i32);
        // prose gets a quarter line of air, code blocks stay tight like the editor
        let lh = if l.kind == Kind::Code { ch } else { ch + ch / 4 };
        for q in 0..l.quote as i32 {
            cv.rect(Rect { x: pad + q * 2 * cw, y, w: (3.0 * scale) as i32, h: lh }, DIM);
        }
        let mut x = pad + l.indent as i32 * cw;
        match l.kind {
            Kind::Code => {
                cv.rect(Rect { x, y, w: right - x, h: lh }, SURFACE);
                x += cw;
            }
            Kind::Rule => cv.rect(Rect { x, y: y + lh / 2, w: right - x, h: scale.max(1.0) as i32 }, BORDER),
            Kind::Text => {}
        }
        let top = y + (lh - ch) / 2;
        for &(c, s) in &l.cells {
            if s.code {
                cv.rect(Rect { x, y: top, w: lw, h: ch }, SURFACE);
            }
            cv.glyph(f, c, s.bold, s.italic, x, top, s.fg, area);
            if s.strike {
                cv.rect(Rect { x, y: top + ch / 2, w: lw, h: scale.max(1.0) as i32 }, s.fg);
            }
            x += lw;
        }
        y += lh;
    }
}

fn main() {
    let Some(fonts) = font::Fonts::load(FONT_PX) else {
        eprintln!("no monospace font found (Cascadia Mono, Consolas or DejaVu Sans Mono)");
        return;
    };
    let el = match EventLoop::new() {
        Ok(el) => el,
        Err(e) => return eprintln!("cannot start: {e}"),
    };
    let mut app = App {
        window: None,
        surface: None,
        big: fonts.sized(FONT_PX * BIG),
        fonts,
        grammars: Grammars::default(),
        md: None,
        preview: None,
        preview_on: false,
        buf: None,
        syntax: None,
        language: "text",
        top: 0,
        mods: ModifiersState::empty(),
        mouse: PhysicalPosition::new(0.0, 0.0),
        message: String::new(),
        key_at: None,
        key_ms: 0.0,
    };
    // "Azaro Code.exe" [--preview] <file>, --preview opens a markdown file straight into the preview
    let mut args: Vec<_> = std::env::args_os().skip(1).collect();
    let preview = args.first().is_some_and(|a| a == "--preview");
    if preview {
        args.remove(0);
    }
    if let Some(p) = args.into_iter().next() {
        app.open(PathBuf::from(p));
        app.preview_on = preview && app.md.is_some();
    }
    let _ = el.run_app(&mut app);
}
