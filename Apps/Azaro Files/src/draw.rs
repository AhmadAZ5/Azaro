//! Software pixel renderer for Azaro Files using the Azaro palette and tiny-skia/ttf-parser glyphs.

use std::path::PathBuf;

use crate::font::Fonts;
use crate::fs::{Entry, FileKind, SortKey, TreeNode, breadcrumbs, flatten_tree, format_date, format_size, kind_label};
use crate::platform::Pin;

// Azaro palette, from brand/palette.md
pub const BG: u32 = 0x000000;
pub const CHROME: u32 = 0x0B0B0B;
pub const SURFACE: u32 = 0x121212;
pub const SURFACE_ALT: u32 = 0x171717;
pub const BORDER: u32 = 0x262626;
pub const SELECTION: u32 = 0x2B2B2B;
pub const HOVER: u32 = 0x1D1D1D;
pub const FG: u32 = 0xEDEDED;
pub const MUTED: u32 = 0x9A9A9A;
pub const DIM: u32 = 0x565656;
pub const YELLOW: u32 = 0xFFF601;
pub const DARK_YELLOW: u32 = 0xD9A400;
pub const AQUA: u32 = 0x00F1E7;
pub const GREEN: u32 = 0x3DFF7A;
pub const RED: u32 = 0xFF4D5E;

#[derive(Clone, Copy, Default, Debug)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

pub struct Canvas<'a> {
    pub buf: &'a mut [u32],
    pub w: usize,
    pub h: usize,
}

impl Canvas<'_> {
    pub fn rect(&mut self, r: Rect, c: u32) {
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        let x0 = r.x.clamp(0, self.w as i32) as usize;
        let x1 = (r.x + r.w).clamp(0, self.w as i32) as usize;
        if x0 >= x1 {
            return;
        }
        for y in r.y.max(0)..(r.y + r.h).min(self.h as i32) {
            self.buf[y as usize * self.w + x0..y as usize * self.w + x1].fill(c);
        }
    }

    pub fn frame(&mut self, r: Rect, t: i32, c: u32) {
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        self.rect(Rect { h: t, ..r }, c);
        self.rect(Rect { y: r.y + r.h - t, h: t, ..r }, c);
        self.rect(Rect { w: t, ..r }, c);
        self.rect(Rect { x: r.x + r.w - t, w: t, ..r }, c);
    }

    fn glyph(&mut self, fonts: &mut Fonts, c: char, bold: bool, x: i32, y: i32, fg: u32, clip: Rect) -> i32 {
        let space = (fonts.size * 0.28).round().max(3.0) as i32;
        if c == ' ' {
            return space;
        }
        let fallback_adv = fonts.em_w as i32 / 2;
        let Some(g) = fonts.glyph(c, bold) else { return fallback_adv };
        let cx0 = clip.x.max(0);
        let cy0 = clip.y.max(0);
        let cx1 = (clip.x + clip.w).min(self.w as i32);
        let cy1 = (clip.y + clip.h).min(self.h as i32);
        for gy in 0..g.h as i32 {
            let py = y + gy;
            if py < cy0 || py >= cy1 {
                continue;
            }
            for gx in 0..g.w as i32 {
                let px = x + gx;
                if px < cx0 || px >= cx1 {
                    continue;
                }
                let a = g.alpha[gy as usize * g.w + gx as usize];
                if a != 0 {
                    let i = py as usize * self.w + px as usize;
                    self.buf[i] = blend(self.buf[i], fg, a);
                }
            }
        }
        g.adv
    }

    pub fn text(&mut self, fonts: &mut Fonts, s: &str, x: i32, y: i32, fg: u32, bold: bool, max_w: i32) {
        if max_w <= 4 || s.is_empty() {
            return;
        }
        let clip = Rect { x, y, w: max_w, h: fonts.line_h as i32 };
        let full_w = fonts.measure(s, bold);
        let ell_w = if full_w > max_w { fonts.measure("…", bold) } else { 0 };
        let limit = x + max_w - ell_w;
        let fallback_adv = fonts.em_w as i32 / 2;
        let mut cx = x;
        for c in s.chars() {
            if c.is_control() {
                continue;
            }
            let w = if c == ' ' {
                (fonts.size * 0.28).round().max(3.0) as i32
            } else {
                fonts.glyph(c, bold).map_or(fallback_adv, |g| g.adv)
            };
            if full_w > max_w && cx + w > limit {
                self.glyph(fonts, '…', bold, cx, y, fg, clip);
                break;
            }
            cx += self.glyph(fonts, c, bold, cx, y, fg, clip);
        }
    }

    pub fn text_right(&mut self, fonts: &mut Fonts, s: &str, right_x: i32, y: i32, fg: u32, bold: bool, max_w: i32) {
        let w = fonts.measure(s, bold).min(max_w);
        self.text(fonts, s, right_x - w, y, fg, bold, max_w);
    }

    fn diagonal(&mut self, x: i32, y: i32, n: i32, left: bool, c: u32) {
        for i in 0..n {
            let px = if left { x - i } else { x + i };
            self.rect(Rect { x: px, y: y + i, w: 2, h: 1 }, c);
        }
    }
}

pub fn blend(bg: u32, fg: u32, a: u8) -> u32 {
    let a = a as u32;
    let ch = |s: u32| {
        let (b, f) = ((bg >> s) & 0xFF, (fg >> s) & 0xFF);
        ((b * (255 - a) + f * a) / 255) << s
    };
    ch(16) | ch(8) | ch(0)
}

#[derive(Clone, Copy)]
pub enum TopBtn {
    Back,
    Forward,
    Up,
    Refresh,
    Hidden,
    Terminal,
}

#[derive(Clone, Copy)]
pub enum MenuAction {
    Open,
    OpenTerminal,
    CopyPath,
}

#[derive(Default)]
pub struct HitMap {
    pub top_btns: Vec<(Rect, TopBtn)>,
    pub path_bar: Rect,
    pub crumbs: Vec<(Rect, PathBuf)>,
    pub filter_box: Rect,
    pub sidebar_rect: Rect,
    pub pin_hits: Vec<(Rect, PathBuf)>,
    pub tree_rows: Vec<(Rect, Rect, PathBuf)>,
    pub list_rect: Rect,
    pub col_headers: Vec<(Rect, SortKey)>,
    pub rows: Vec<(Rect, usize)>,
    pub scroll_track: Rect,
    pub scroll_thumb: Rect,
    pub menu_items: Vec<(Rect, MenuAction)>,
}

pub struct ViewState<'a> {
    pub w: i32,
    pub h: i32,
    pub scale: f32,
    pub cwd: &'a std::path::Path,
    pub entries: &'a [Entry],
    pub visible: &'a [usize],
    pub selected: Option<usize>,
    pub hover_row: Option<usize>,
    pub scroll_y: i32,
    pub side_scroll: i32,
    pub can_back: bool,
    pub can_fwd: bool,
    pub can_up: bool,
    pub show_hidden: bool,
    pub sort_key: SortKey,
    pub sort_asc: bool,
    pub editing_path: Option<&'a str>,
    pub filter: &'a str,
    pub filter_focused: bool,
    pub drives: &'a [Pin],
    pub pins: &'a [Pin],
    pub tree: &'a [TreeNode],
    pub error: Option<&'a str>,
    pub status_msg: Option<&'a str>,
    pub ram_bytes: Option<u64>,
    pub mouse: (i32, i32),
    pub menu: Option<(i32, i32, usize)>,
}

pub fn row_height(fonts: &Fonts, scale: f32) -> i32 {
    fonts.line_h as i32 + (10.0 * scale).round() as i32
}

pub fn render(cv: &mut Canvas, fonts: &mut Fonts, st: &ViewState) -> HitMap {
    let mut hits = HitMap::default();
    let s = st.scale;
    let pad = (8.0 * s).round() as i32;
    let lh = fonts.line_h as i32;
    let top_h = lh + (18.0 * s).round() as i32;
    let status_h = lh + (10.0 * s).round() as i32;
    let side_w = ((230.0 * s).round() as i32).min(st.w / 3);
    let rh = row_height(fonts, s);

    cv.rect(Rect { x: 0, y: 0, w: st.w, h: st.h }, BG);

    // 1. Top bar
    let top_r = Rect { x: 0, y: 0, w: st.w, h: top_h };
    cv.rect(top_r, CHROME);
    cv.rect(Rect { x: 0, y: top_h - 1, w: st.w, h: 1 }, BORDER);

    let btn_s = top_h - pad;
    let btn_y = (top_h - btn_s) / 2;
    let mut x = pad;
    let nav = [
        (TopBtn::Back, st.can_back),
        (TopBtn::Forward, st.can_fwd),
        (TopBtn::Up, st.can_up),
        (TopBtn::Refresh, true),
    ];
    for (kind, enabled) in nav {
        let r = Rect { x, y: btn_y, w: btn_s, h: btn_s };
        if enabled && r.contains(st.mouse.0, st.mouse.1) {
            cv.rect(r, HOVER);
        }
        draw_top_icon(cv, r, kind, if enabled { FG } else { DIM });
        hits.top_btns.push((r, kind));
        x += btn_s + (4.0 * s).round() as i32;
    }

    let filter_w = ((190.0 * s).round() as i32).min((st.w / 4).max(110));
    let right_btns = 2;
    let right_w = right_btns * (btn_s + (4.0 * s).round() as i32) + filter_w + pad;
    let path_w = (st.w - x - right_w - pad).max(80);
    let path_r = Rect { x, y: btn_y, w: path_w, h: btn_s };
    hits.path_bar = path_r;
    cv.rect(path_r, SURFACE);
    cv.frame(path_r, 1, if st.editing_path.is_some() { YELLOW } else { BORDER });

    let ty = path_r.y + (path_r.h - lh) / 2;
    if let Some(txt) = st.editing_path {
        cv.text(fonts, txt, path_r.x + pad, ty, FG, false, path_r.w - 2 * pad);
        let cw = fonts.measure(txt, false).min(path_r.w - 2 * pad);
        cv.rect(Rect { x: path_r.x + pad + cw + 1, y: path_r.y + 4, w: 2, h: path_r.h - 8 }, YELLOW);
    } else {
        let mut cx = path_r.x + pad;
        let crumbs = breadcrumbs(st.cwd);
        let total_crumbs = crumbs.len();
        for (idx, (label, full)) in crumbs.into_iter().enumerate() {
            let lw = fonts.measure(&label, idx + 1 == total_crumbs) + pad;
            if cx + lw > path_r.x + path_r.w - pad {
                break;
            }
            let cr = Rect { x: cx, y: path_r.y + 2, w: lw, h: path_r.h - 4 };
            if cr.contains(st.mouse.0, st.mouse.1) {
                cv.rect(cr, HOVER);
            }
            let is_last = idx + 1 == total_crumbs;
            cv.text(fonts, &label, cr.x + pad / 2, ty, if is_last { FG } else { MUTED }, is_last, lw);
            hits.crumbs.push((cr, full));
            cx += lw;
            if !is_last && cx + 12 < path_r.x + path_r.w - pad {
                cv.text(fonts, "/", cx, ty, DIM, false, 12);
                cx += fonts.measure("/", false) + 2;
            }
        }
    }

    // Filter box + right action buttons
    let fx = path_r.x + path_r.w + pad;
    let filter_r = Rect { x: fx, y: btn_y, w: filter_w, h: btn_s };
    hits.filter_box = filter_r;
    cv.rect(filter_r, SURFACE);
    cv.frame(filter_r, 1, if st.filter_focused { YELLOW } else { BORDER });
    if st.filter.is_empty() {
        cv.text(fonts, "Filter (Ctrl+F)", filter_r.x + pad, ty, DIM, false, filter_r.w - 2 * pad);
    } else {
        cv.text(fonts, st.filter, filter_r.x + pad, ty, FG, false, filter_r.w - 2 * pad);
        if st.filter_focused {
            let fw = fonts.measure(st.filter, false).min(filter_r.w - 2 * pad);
            cv.rect(Rect { x: filter_r.x + pad + fw + 1, y: filter_r.y + 4, w: 2, h: filter_r.h - 8 }, YELLOW);
        }
    }

    let mut rx = filter_r.x + filter_r.w + (6.0 * s).round() as i32;
    for kind in [TopBtn::Hidden, TopBtn::Terminal] {
        let r = Rect { x: rx, y: btn_y, w: btn_s, h: btn_s };
        let active = matches!(kind, TopBtn::Hidden) && st.show_hidden;
        if active {
            cv.rect(r, SELECTION);
            cv.frame(r, 1, YELLOW);
        } else if r.contains(st.mouse.0, st.mouse.1) {
            cv.rect(r, HOVER);
        }
        draw_top_icon(cv, r, kind, if active { YELLOW } else { FG });
        hits.top_btns.push((r, kind));
        rx += btn_s + (4.0 * s).round() as i32;
    }

    // 2. Sidebar
    let body_h = (st.h - top_h - status_h).max(1);
    let side_r = Rect { x: 0, y: top_h, w: side_w, h: body_h };
    hits.sidebar_rect = side_r;
    cv.rect(side_r, CHROME);
    cv.rect(Rect { x: side_w - 1, y: top_h, w: 1, h: body_h }, BORDER);

    let mut sy = top_h + pad - st.side_scroll;
    let side_row_h = lh + (8.0 * s).round() as i32;

    if !st.pins.is_empty() {
        draw_section_title(cv, fonts, "PLACES", pad, sy, side_w - 2 * pad, side_r);
        sy += lh + 4;
        for pin in st.pins {
            let r = Rect { x: 4, y: sy, w: side_w - 9, h: side_row_h };
            if r.y + r.h >= top_h && r.y < top_h + body_h {
                let active = st.cwd == pin.path;
                if active {
                    cv.rect(r, SELECTION);
                    cv.rect(Rect { x: r.x, y: r.y + 3, w: 3, h: r.h - 6 }, YELLOW);
                } else if r.contains(st.mouse.0, st.mouse.1) {
                    cv.rect(r, HOVER);
                }
                let icon_r = Rect { x: r.x + pad, y: r.y + (r.h - 14) / 2, w: 14, h: 14 };
                draw_entry_icon(cv, icon_r, FileKind::Dir);
                cv.text(fonts, &pin.label, icon_r.x + 20, r.y + (r.h - lh) / 2, if active { FG } else { MUTED }, active, r.w - 30);
                hits.pin_hits.push((r, pin.path.clone()));
            }
            sy += side_row_h;
        }
        sy += pad;
    }

    if !st.drives.is_empty() {
        draw_section_title(cv, fonts, "DRIVES", pad, sy, side_w - 2 * pad, side_r);
        sy += lh + 4;
        for d in st.drives {
            let r = Rect { x: 4, y: sy, w: side_w - 9, h: side_row_h };
            if r.y + r.h >= top_h && r.y < top_h + body_h {
                let active = st.cwd == d.path;
                if active {
                    cv.rect(r, SELECTION);
                    cv.rect(Rect { x: r.x, y: r.y + 3, w: 3, h: r.h - 6 }, YELLOW);
                } else if r.contains(st.mouse.0, st.mouse.1) {
                    cv.rect(r, HOVER);
                }
                let icon_r = Rect { x: r.x + pad, y: r.y + (r.h - 12) / 2, w: 14, h: 12 };
                cv.frame(icon_r, 1, AQUA);
                cv.rect(Rect { x: icon_r.x + 3, y: icon_r.y + icon_r.h - 4, w: 3, h: 2 }, AQUA);
                cv.text(fonts, &d.label, icon_r.x + 20, r.y + (r.h - lh) / 2, if active { FG } else { MUTED }, active, r.w - 30);
                hits.pin_hits.push((r, d.path.clone()));
            }
            sy += side_row_h;
        }
        sy += pad;
    }

    // Lazy folder tree
    draw_section_title(cv, fonts, "FOLDERS", pad, sy, side_w - 2 * pad, side_r);
    sy += lh + 4;
    let mut flat = Vec::new();
    flatten_tree(st.tree, &mut flat);
    for node in flat {
        let r = Rect { x: 4, y: sy, w: side_w - 9, h: side_row_h };
        if r.y + r.h >= top_h && r.y < top_h + body_h {
            let active = st.cwd == node.path;
            if active {
                cv.rect(r, SELECTION);
                cv.rect(Rect { x: r.x, y: r.y + 3, w: 3, h: r.h - 6 }, YELLOW);
            } else if r.contains(st.mouse.0, st.mouse.1) {
                cv.rect(r, HOVER);
            }
            let indent = (node.depth as i32 * 12).min(side_w / 2);
            let chev_r = Rect { x: r.x + 6 + indent, y: r.y + (r.h - 12) / 2, w: 12, h: 12 };
            draw_chevron(cv, chev_r, node.expanded, MUTED);
            let icon_r = Rect { x: chev_r.x + 15, y: r.y + (r.h - 13) / 2, w: 14, h: 13 };
            draw_entry_icon(cv, icon_r, FileKind::Dir);
            let tx = icon_r.x + 19;
            cv.text(fonts, &node.label, tx, r.y + (r.h - lh) / 2, if active { FG } else { MUTED }, active, r.x + r.w - tx - 4);
            hits.tree_rows.push((r, chev_r, node.path.clone()));
        }
        sy += side_row_h;
    }

    // 3. Main list view (virtualized)
    let list_x = side_w;
    let list_w = (st.w - side_w).max(1);
    let col_h = lh + (10.0 * s).round() as i32;
    let hdr_r = Rect { x: list_x, y: top_h, w: list_w, h: col_h };
    cv.rect(hdr_r, SURFACE);
    cv.rect(Rect { x: list_x, y: top_h + col_h - 1, w: list_w, h: 1 }, BORDER);

    let scroll_w = (10.0 * s).round() as i32;
    let usable_w = (list_w - scroll_w - pad).max(120);
    let size_w = (88.0 * s).round() as i32;
    let kind_w = (82.0 * s).round() as i32;
    let mod_w = (145.0 * s).round() as i32;
    let name_w = (usable_w - size_w - kind_w - mod_w - pad * 2).max(140);

    let name_x = list_x + pad;
    let mod_x = name_x + name_w;
    let kind_x = mod_x + mod_w;
    let size_x = kind_x + kind_w;

    let cols = [
        (Rect { x: name_x, y: top_h, w: name_w, h: col_h }, SortKey::Name, "Name", false),
        (Rect { x: mod_x, y: top_h, w: mod_w, h: col_h }, SortKey::Modified, "Modified", false),
        (Rect { x: kind_x, y: top_h, w: kind_w, h: col_h }, SortKey::Kind, "Type", false),
        (Rect { x: size_x, y: top_h, w: size_w, h: col_h }, SortKey::Size, "Size", true),
    ];
    for (r, key, label, right) in cols {
        let active = st.sort_key == key;
        let lbl = if active {
            format!("{label} {}", if st.sort_asc { "^" } else { "v" })
        } else {
            label.to_string()
        };
        let hy = r.y + (r.h - lh) / 2;
        if right {
            cv.text_right(fonts, &lbl, r.x + r.w - 4, hy, if active { YELLOW } else { MUTED }, active, r.w);
        } else {
            cv.text(fonts, &lbl, r.x + 4, hy, if active { YELLOW } else { MUTED }, active, r.w - 4);
        }
        hits.col_headers.push((r, key));
    }

    let rows_top = top_h + col_h;
    let rows_h = (st.h - rows_top - status_h).max(1);
    let list_r = Rect { x: list_x, y: rows_top, w: list_w, h: rows_h };
    hits.list_rect = list_r;

    if let Some(err) = st.error {
        cv.text(fonts, err, list_x + 2 * pad, rows_top + 2 * pad, RED, false, list_w - 4 * pad);
    } else if st.visible.is_empty() {
        let msg = if st.filter.is_empty() { "Empty folder" } else { "No matching files" };
        cv.text(fonts, msg, list_x + 2 * pad, rows_top + 2 * pad, MUTED, false, list_w - 4 * pad);
    } else {
        let total_h = st.visible.len() as i32 * rh;
        let first = (st.scroll_y / rh).max(0) as usize;
        let count = (rows_h / rh + 2) as usize;
        let last = (first + count).min(st.visible.len());

        for vi in first..last {
            let entry = &st.entries[st.visible[vi]];
            let ry = rows_top + vi as i32 * rh - st.scroll_y;
            let row_r = Rect { x: list_x, y: ry, w: list_w - scroll_w, h: rh };
            if row_r.y + row_r.h <= rows_top || row_r.y >= rows_top + rows_h {
                continue;
            }
            let is_sel = st.selected == Some(vi);
            let is_hov = st.hover_row == Some(vi);
            if is_sel {
                cv.rect(row_r, SELECTION);
                cv.rect(Rect { x: row_r.x, y: row_r.y + 2, w: 3, h: row_r.h - 4 }, YELLOW);
            } else if is_hov {
                cv.rect(row_r, HOVER);
            } else if vi % 2 == 1 {
                cv.rect(row_r, SURFACE_ALT);
            }

            let icon_s = (14.0 * s).round() as i32;
            let icon_r = Rect { x: name_x + 4, y: ry + (rh - icon_s) / 2, w: icon_s, h: icon_s };
            draw_entry_icon(cv, icon_r, entry.kind);

            let text_y = ry + (rh - lh) / 2;
            let text_x = icon_r.x + icon_s + (8.0 * s).round() as i32;
            let name_col = if entry.is_dir { FG } else if entry.hidden { MUTED } else { FG };
            cv.text(fonts, &entry.name, text_x, text_y, name_col, entry.is_dir, name_w - (text_x - name_x) - 8);
            cv.text(fonts, &format_date(entry.modified), mod_x + 4, text_y, MUTED, false, mod_w - 8);
            cv.text(fonts, &kind_label(entry), kind_x + 4, text_y, MUTED, false, kind_w - 8);
            if !entry.is_dir {
                cv.text_right(fonts, &format_size(entry.size), size_x + size_w - 4, text_y, MUTED, false, size_w - 8);
            }
            hits.rows.push((row_r, vi));
        }

        // Scrollbar
        if total_h > rows_h {
            let track = Rect { x: list_x + list_w - scroll_w, y: rows_top, w: scroll_w, h: rows_h };
            cv.rect(track, CHROME);
            let thumb_h = ((rows_h as i64 * rows_h as i64) / total_h as i64).max(24) as i32;
            let max_scroll = (total_h - rows_h).max(1);
            let thumb_y = rows_top + ((st.scroll_y as i64 * (rows_h - thumb_h) as i64) / max_scroll as i64) as i32;
            let thumb = Rect { x: track.x + 2, y: thumb_y, w: scroll_w - 4, h: thumb_h };
            cv.rect(thumb, DIM);
            hits.scroll_track = track;
            hits.scroll_thumb = thumb;
        }
    }

    // 4. Status bar
    let stat_y = st.h - status_h;
    let stat_r = Rect { x: 0, y: stat_y, w: st.w, h: status_h };
    cv.rect(stat_r, CHROME);
    cv.rect(Rect { x: 0, y: stat_y, w: st.w, h: 1 }, BORDER);

    let ram_txt = st.ram_bytes.map(|b| format!("{:.1} MB", b as f64 / 1_048_576.0)).unwrap_or_default();
    let ram_w = if ram_txt.is_empty() { 0 } else { fonts.measure(&ram_txt, false) + 2 * pad };
    if !ram_txt.is_empty() {
        cv.text_right(fonts, &ram_txt, st.w - pad, stat_y + (status_h - lh) / 2, MUTED, false, ram_w);
    }

    let left_info = if let Some(msg) = st.status_msg {
        msg.to_string()
    } else if let Some(vi) = st.selected.filter(|&i| i < st.visible.len()) {
        let e = &st.entries[st.visible[vi]];
        if e.is_dir {
            format!("{} items   |   Selected: {}", st.visible.len(), e.name)
        } else {
            format!("{} items   |   Selected: {} ({})", st.visible.len(), e.name, format_size(e.size))
        }
    } else {
        format!("{} items", st.visible.len())
    };
    cv.text(fonts, &left_info, pad, stat_y + (status_h - lh) / 2, if st.status_msg.is_some() { YELLOW } else { MUTED }, false, st.w - ram_w - 2 * pad);

    // 5. Context menu overlay
    if let Some((mx, my, _vi)) = st.menu {
        let mw = (170.0 * s).round() as i32;
        let item_h = lh + (10.0 * s).round() as i32;
        let items = [
            (MenuAction::Open, "Open"),
            (MenuAction::OpenTerminal, "Open in Terminal"),
            (MenuAction::CopyPath, "Copy Path"),
        ];
        let mh = items.len() as i32 * item_h + 6;
        let ox = mx.min(st.w - mw - 4).max(4);
        let oy = my.min(st.h - mh - 4).max(4);
        let mr = Rect { x: ox, y: oy, w: mw, h: mh };
        cv.rect(mr, SURFACE);
        cv.frame(mr, 1, BORDER);
        for (i, (act, label)) in items.into_iter().enumerate() {
            let ir = Rect { x: ox + 3, y: oy + 3 + i as i32 * item_h, w: mw - 6, h: item_h };
            if ir.contains(st.mouse.0, st.mouse.1) {
                cv.rect(ir, SELECTION);
            }
            cv.text(fonts, label, ir.x + pad, ir.y + (ir.h - lh) / 2, FG, false, ir.w - 2 * pad);
            hits.menu_items.push((ir, act));
        }
    }

    hits
}

fn draw_section_title(cv: &mut Canvas, fonts: &mut Fonts, label: &str, x: i32, y: i32, max_w: i32, clip: Rect) {
    if y >= clip.y && y + (fonts.line_h as i32) < clip.y + clip.h {
        cv.text(fonts, label, x, y, DIM, true, max_w);
    }
}

fn draw_chevron(cv: &mut Canvas, r: Rect, expanded: bool, c: u32) {
    let cx = r.x + r.w / 2;
    let cy = r.y + r.h / 2;
    if expanded {
        for i in 0..4 {
            cv.rect(Rect { x: cx - 3 + i, y: cy - 1 + i, w: (7 - 2 * i).max(1), h: 1 }, c);
        }
    } else {
        for i in 0..4 {
            cv.rect(Rect { x: cx - 1 + i, y: cy - 3 + i, w: 1, h: (7 - 2 * i).max(1) }, c);
        }
    }
}

fn draw_top_icon(cv: &mut Canvas, r: Rect, kind: TopBtn, c: u32) {
    let cx = r.x + r.w / 2;
    let cy = r.y + r.h / 2;
    match kind {
        TopBtn::Back => {
            cv.rect(Rect { x: cx - 4, y: cy, w: 9, h: 2 }, c);
            cv.diagonal(cx - 4, cy, 4, false, c);
            cv.diagonal(cx - 1, cy - 3, 4, true, c);
        }
        TopBtn::Forward => {
            cv.rect(Rect { x: cx - 5, y: cy, w: 9, h: 2 }, c);
            cv.diagonal(cx + 1, cy - 3, 4, false, c);
            cv.diagonal(cx + 4, cy, 4, true, c);
        }
        TopBtn::Up => {
            cv.rect(Rect { x: cx, y: cy - 4, w: 2, h: 9 }, c);
            cv.diagonal(cx, cy - 4, 4, true, c);
            cv.diagonal(cx, cy - 4, 4, false, c);
        }
        TopBtn::Refresh => {
            let b = Rect { x: cx - 5, y: cy - 5, w: 10, h: 10 };
            cv.rect(Rect { h: 2, ..b }, c);
            cv.rect(Rect { y: b.y + b.h - 2, h: 2, ..b }, c);
            cv.rect(Rect { w: 2, h: 6, ..b }, c);
            cv.rect(Rect { x: b.x + b.w - 2, y: b.y + 4, w: 2, h: 6 }, c);
        }
        TopBtn::Hidden => {
            cv.frame(Rect { x: cx - 5, y: cy - 3, w: 10, h: 7 }, 1, c);
            cv.rect(Rect { x: cx - 1, y: cy - 1, w: 3, h: 3 }, c);
        }
        TopBtn::Terminal => {
            cv.frame(Rect { x: cx - 6, y: cy - 5, w: 12, h: 10 }, 1, c);
            cv.rect(Rect { x: cx - 4, y: cy - 2, w: 3, h: 2 }, YELLOW);
            cv.rect(Rect { x: cx, y: cy + 1, w: 4, h: 2 }, c);
        }
    }
}

fn draw_entry_icon(cv: &mut Canvas, r: Rect, kind: FileKind) {
    match kind {
        FileKind::Dir => {
            cv.rect(Rect { x: r.x, y: r.y + 1, w: r.w / 2, h: 3 }, DARK_YELLOW);
            cv.rect(Rect { x: r.x, y: r.y + 3, w: r.w, h: r.h - 3 }, YELLOW);
        }
        FileKind::Image => {
            cv.frame(r, 1, AQUA);
            cv.rect(Rect { x: r.x + 3, y: r.y + 3, w: 3, h: 3 }, YELLOW);
            cv.rect(Rect { x: r.x + 2, y: r.y + r.h - 5, w: r.w - 4, h: 3 }, AQUA);
        }
        FileKind::Doc => {
            cv.frame(r, 1, FG);
            cv.rect(Rect { x: r.x + 3, y: r.y + 4, w: r.w - 6, h: 1 }, MUTED);
            cv.rect(Rect { x: r.x + 3, y: r.y + 7, w: r.w - 6, h: 1 }, MUTED);
            cv.rect(Rect { x: r.x + 3, y: r.y + 10, w: (r.w - 6) / 2, h: 1 }, MUTED);
        }
        FileKind::Code => {
            cv.frame(r, 1, GREEN);
            cv.rect(Rect { x: r.x + 3, y: r.y + 4, w: r.w - 6, h: 2 }, GREEN);
            cv.rect(Rect { x: r.x + 3, y: r.y + 8, w: (r.w - 6) / 2, h: 2 }, AQUA);
        }
        FileKind::Archive => {
            cv.frame(r, 1, DARK_YELLOW);
            cv.rect(Rect { x: r.x + r.w / 2 - 1, y: r.y + 2, w: 2, h: r.h - 4 }, DARK_YELLOW);
        }
        FileKind::Exe => {
            cv.frame(r, 1, RED);
            cv.rect(Rect { x: r.x + 4, y: r.y + 4, w: r.w - 8, h: r.h - 8 }, RED);
        }
        FileKind::Other => {
            cv.frame(r, 1, MUTED);
        }
    }
}
