//! Page text from glyph boxes: search and selection. Boxes are in page points
//! with a top left origin (the page as shown), from render::extract_text.

#[derive(Clone, Debug)]
pub struct Glyph {
    pub ch: char,
    /// x0, y0, x1, y1
    pub r: [f32; 4],
}

#[derive(Clone, Debug, PartialEq)]
pub enum LinkTarget {
    Uri(String),
    Page(usize, Option<f64>),
    Anchor(String),
    File(String, Option<usize>),
}

#[derive(Clone, Debug)]
pub struct PageLink {
    /// Bounding box in page points (top left origin).
    pub rect: [f32; 4],
    pub target: LinkTarget,
}

fn same_line(a: &[f32; 4], b: &[f32; 4]) -> bool {
    let h = ((a[3] - a[1]) + (b[3] - b[1])) / 2.0;
    (((a[1] + a[3]) - (b[1] + b[3])) / 2.0).abs() < h * 0.5
}

/// Page text in content order, lower case, with one space wherever a word gap or line
/// break is; `map[i]` is the glyph behind char `i` (None for added spaces).
fn assemble(g: &[Glyph]) -> (Vec<char>, Vec<Option<usize>>) {
    let mut text = Vec::with_capacity(g.len());
    let mut map = Vec::with_capacity(g.len());
    let push = |c: char, m: Option<usize>, text: &mut Vec<char>, map: &mut Vec<Option<usize>>| {
        let c = if c.is_whitespace() { ' ' } else { c.to_lowercase().next().unwrap_or(c) };
        if c == ' ' && text.last().is_none_or(|&l| l == ' ') {
            return;
        }
        text.push(c);
        map.push(m);
    };
    for (i, gl) in g.iter().enumerate() {
        if let Some(p) = i.checked_sub(1).map(|j| &g[j]) {
            let h = (gl.r[3] - gl.r[1]).max(0.1);
            // PDFs often place words without a space glyph between them
            if !same_line(&p.r, &gl.r) || gl.r[0] - p.r[2] > h * 0.2 {
                push(' ', None, &mut text, &mut map);
            }
        }
        push(gl.ch, Some(i), &mut text, &mut map);
    }
    (text, map)
}

/// Glyphs filtered to non-whitespace and sorted in visual reading order (top-to-bottom
/// lines, left-to-right within each line).
pub fn visual_order(g: &[Glyph]) -> Vec<usize> {
    let mut idx: Vec<usize> = g.iter().enumerate().filter(|(_, gl)| !gl.ch.is_whitespace()).map(|(i, _)| i).collect();
    if idx.is_empty() {
        return idx;
    }
    // Assign each glyph a line bucket based on vertical overlap / center proximity.
    // Sort by y-center first so line grouping is stable regardless of PDF content order.
    idx.sort_by(|&a, &b| {
        let ca = (g[a].r[1] + g[a].r[3]) * 0.5;
        let cb = (g[b].r[1] + g[b].r[3]) * 0.5;
        ca.total_cmp(&cb).then_with(|| g[a].r[0].total_cmp(&g[b].r[0]))
    });
    let mut lines: Vec<(f32, f32, Vec<usize>)> = Vec::new();
    for i in idx {
        let r = g[i].r;
        let cy = (r[1] + r[3]) * 0.5;
        let h = (r[3] - r[1]).abs().max(1.0);
        if let Some(line) = lines.iter_mut().rev().find(|(lcy, lh, _)| (cy - *lcy).abs() < (*lh + h) * 0.25) {
            let n = line.2.len() as f32;
            line.0 = (line.0 * n + cy) / (n + 1.0);
            line.1 = (line.1 * n + h) / (n + 1.0);
            line.2.push(i);
        } else {
            lines.push((cy, h, vec![i]));
        }
    }
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::with_capacity(g.len());
    for (_, _, mut line) in lines {
        line.sort_by(|&a, &b| g[a].r[0].total_cmp(&g[b].r[0]));
        out.extend(line);
    }
    out
}

/// One box per contiguous run on a line covered by `idx` (splits across wide whitespace gaps).
pub fn line_rects(g: &[Glyph], idx: impl IntoIterator<Item = usize>) -> Vec<[f32; 4]> {
    let mut out: Vec<[f32; 4]> = Vec::new();
    for i in idx {
        let r = g[i].r;
        let h = (r[3] - r[1]).abs().max(4.0);
        match out.last_mut() {
            Some(l) if same_line(l, &r) && (r[0] - l[2]) <= h * 1.1 && (l[0] - r[2]) <= h * 1.1 => {
                l[0] = l[0].min(r[0]);
                l[1] = l[1].min(r[1]);
                l[2] = l[2].max(r[2]);
                l[3] = l[3].max(r[3]);
            }
            _ => out.push(r),
        }
    }
    out
}

/// Every match of `query` (case and spacing ignored), each as its line boxes.
pub fn find(g: &[Glyph], query: &str) -> Vec<Vec<[f32; 4]>> {
    let q: Vec<char> = query.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase().chars().collect();
    if q.is_empty() {
        return vec![];
    }
    let (text, map) = assemble(g);
    let mut hits = Vec::new();
    let mut i = 0;
    while i + q.len() <= text.len() {
        if text[i..i + q.len()] == q[..] {
            hits.push(line_rects(g, map[i..i + q.len()].iter().flatten().copied()));
            i += q.len();
        } else {
            i += 1;
        }
    }
    hits
}

fn nearest_in_order(g: &[Glyph], order: &[usize], p: (f32, f32)) -> Option<(usize, f32)> {
    order
        .iter()
        .enumerate()
        .map(|(pos, &gi)| {
            let r = g[gi].r;
            let dx = (r[0] - p.0).max(p.0 - r[2]).max(0.0);
            let dy = (r[1] - p.1).max(p.1 - r[3]).max(0.0);
            (pos, dx * dx + dy * dy * 4.0)
        })
        .min_by(|x, y| x.1.total_cmp(&y.1))
}

/// Glyphs from the one nearest `a` to the one nearest `b`, in visual reading order.
/// Returns empty when both endpoints are far from any glyph and the drag box hits no glyphs.
pub fn select(g: &[Glyph], a: (f32, f32), b: (f32, f32)) -> Vec<usize> {
    let order = visual_order(g);
    let (Some((pa, da)), Some((pb, db))) = (nearest_in_order(g, &order, a), nearest_in_order(g, &order, b)) else {
        return vec![];
    };
    let (bx0, by0, bx1, by1) = (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1));
    let touches_glyph = order.iter().any(|&gi| {
        let r = g[gi].r;
        r[2] >= bx0 && r[0] <= bx1 && r[3] >= by0 && r[1] <= by1
    });
    // Avoid highlighting arbitrary text when dragging purely in empty margin/whitespace.
    if da.min(db) > 36.0 * 36.0 && !touches_glyph {
        return vec![];
    }
    order[pa.min(pb)..=pa.max(pb)].to_vec()
}

/// Visual-order glyphs from the glyph nearest `a` through the end of the page.
pub fn select_from(g: &[Glyph], a: (f32, f32)) -> Vec<usize> {
    let order = visual_order(g);
    let Some((pa, _)) = nearest_in_order(g, &order, a) else { return vec![] };
    order[pa..].to_vec()
}

/// Visual-order glyphs from the start of the page through the glyph nearest `b`.
pub fn select_to(g: &[Glyph], b: (f32, f32)) -> Vec<usize> {
    let order = visual_order(g);
    let Some((pb, _)) = nearest_in_order(g, &order, b) else { return vec![] };
    order[..=pb].to_vec()
}

/// Word under point `p` (within a small hit radius), or empty if `p` is in whitespace.
pub fn word_at(g: &[Glyph], p: (f32, f32)) -> Vec<usize> {
    let order = visual_order(g);
    let Some((pos, dist2)) = nearest_in_order(g, &order, p) else { return vec![] };
    if dist2 > 14.0 * 14.0 {
        return vec![];
    }
    let is_sep = |c: char| c.is_whitespace();
    let mut lo = pos;
    while lo > 0 {
        let cur = &g[order[lo]];
        let prev = &g[order[lo - 1]];
        let h = (cur.r[3] - cur.r[1]).abs().max(4.0);
        if !same_line(&prev.r, &cur.r) || (cur.r[0] - prev.r[2]) > h * 0.22 || is_sep(prev.ch) {
            break;
        }
        lo -= 1;
    }
    let mut hi = pos;
    while hi + 1 < order.len() {
        let cur = &g[order[hi]];
        let next = &g[order[hi + 1]];
        let h = (cur.r[3] - cur.r[1]).abs().max(4.0);
        if !same_line(&cur.r, &next.r) || (next.r[0] - cur.r[2]) > h * 0.22 || is_sep(next.ch) {
            break;
        }
        hi += 1;
    }
    order[lo..=hi].to_vec()
}

/// Reconstructs copied text from selected glyph indices (preserving case, spaces, and line breaks).
pub fn selected_text(g: &[Glyph], idx: &[usize]) -> String {
    let mut out = String::new();
    let mut prev: Option<[f32; 4]> = None;
    for &i in idx {
        let gl = &g[i];
        if let Some(p) = prev {
            let h = (gl.r[3] - gl.r[1]).abs().max(4.0);
            if !same_line(&p, &gl.r) {
                out.push('\n');
            } else if gl.r[0] - p[2] > h * 0.2 {
                out.push(' ');
            }
        }
        out.push(gl.ch);
        prev = Some(gl.r);
    }
    out
}

/// True when `p` is right on or next to any selectable glyph.
pub fn hits_text(g: &[Glyph], p: (f32, f32)) -> bool {
    let order = visual_order(g);
    nearest_in_order(g, &order, p).is_some_and(|(_, d2)| d2 <= 10.0 * 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(s: &str, x: f32, y: f32) -> Vec<Glyph> {
        s.chars().enumerate().map(|(i, ch)| Glyph { ch, r: [x + i as f32 * 6.0, y, x + i as f32 * 6.0 + 6.0, y + 10.0] }).collect()
    }

    #[test]
    fn finds_across_word_gaps_and_lines_ignoring_case() {
        // "Data" and "Mining" placed apart without a space glyph, "mining" again on the next line
        let mut g = word("Data", 10.0, 10.0);
        g.extend(word("Mining", 40.0, 10.0));
        g.extend(word("mining", 10.0, 30.0));
        let hits = find(&g, "data  MINING");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].len(), 1); // one line box
        assert_eq!(find(&g, "mining").len(), 2);
        assert_eq!(find(&g, "mining data").len(), 0);
    }

    #[test]
    fn selection_runs_in_reading_order_over_lines() {
        let mut g = word("ab", 0.0, 0.0);
        g.extend(word("cd", 0.0, 20.0));
        let s = select(&g, (13.0, 25.0), (1.0, 2.0));
        assert_eq!(s, vec![0, 1, 2, 3]);
        assert_eq!(line_rects(&g, s).len(), 2);
    }

    #[test]
    fn line_rects_splits_large_whitespace_gaps() {
        let mut g = word("Left", 10.0, 10.0);
        g.extend(word("Right", 200.0, 10.0));
        let s = select(&g, (12.0, 15.0), (220.0, 15.0));
        let rects = line_rects(&g, s);
        assert_eq!(rects.len(), 2, "wide gap should stay two separate boxes, not fill whitespace");
        assert!(rects[0][2] < 40.0 && rects[1][0] >= 200.0);
    }

    #[test]
    fn selection_uses_visual_order_when_content_order_is_scrambled() {
        // Line 3 emitted before Line 1 in content stream
        let mut g = word("Bottom", 10.0, 50.0);
        g.extend(word("Top", 10.0, 10.0));
        g.extend(word("Middle", 10.0, 30.0));
        let s = select(&g, (12.0, 14.0), (44.0, 34.0));
        assert_eq!(selected_text(&g, &s), "Top\nMiddle");
    }

    #[test]
    fn empty_margin_drag_does_not_select_far_text() {
        let g = word("Hello", 10.0, 10.0);
        assert!(select(&g, (200.0, 200.0), (260.0, 220.0)).is_empty());
    }
}
