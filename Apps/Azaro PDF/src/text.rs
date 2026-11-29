//! Page text from glyph boxes: search and selection. Boxes are in page points
//! with a top left origin (the page as shown), from render::extract_text.

#[derive(Clone, Debug)]
pub struct Glyph {
    pub ch: char,
    /// x0, y0, x1, y1
    pub r: [f32; 4],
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

/// One box per line covered by the glyphs `idx` (in content order).
pub fn line_rects(g: &[Glyph], idx: impl IntoIterator<Item = usize>) -> Vec<[f32; 4]> {
    let mut out: Vec<[f32; 4]> = Vec::new();
    for i in idx {
        let r = g[i].r;
        match out.last_mut() {
            Some(l) if same_line(l, &r) => {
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

/// Glyphs from the one nearest `a` to the one nearest `b`, in reading order.
pub fn select(g: &[Glyph], a: (f32, f32), b: (f32, f32)) -> Vec<usize> {
    let near = |p: (f32, f32)| {
        g.iter().enumerate().map(|(i, gl)| {
            let dx = (gl.r[0] - p.0).max(p.0 - gl.r[2]).max(0.0);
            let dy = (gl.r[1] - p.1).max(p.1 - gl.r[3]).max(0.0);
            (i, dx * dx + dy * dy * 4.0)
        }).min_by(|x, y| x.1.total_cmp(&y.1)).map(|x| x.0)
    };
    let (Some(i), Some(j)) = (near(a), near(b)) else { return vec![] };
    (i.min(j)..=i.max(j)).filter(|&k| !g[k].ch.is_whitespace()).collect()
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
}
