//! Right to left text, at drawing time only: the grid, copy and what programs read stay in typing order.

use ar_reshaper::prelude::{ArabicReshaper, LigatureNames, ReshaperConfig};
use unicode_bidi::{BidiClass, BidiInfo, bidi_class};

/// The second column of a wide letter.
pub const SPACER: char = '\0';

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    /// Screen column this grid column is drawn at.
    pub col: usize,
    /// Letter to draw there, joined form for Arabic.
    pub c: char,
    pub rtl: bool,
}

fn is_rtl(c: char) -> bool {
    matches!(bidi_class(c), BidiClass::R | BidiClass::AL)
}

/// Where each column of one row is drawn. `None` when the row has nothing right to left.
pub fn layout(row: &[char]) -> Option<Vec<Cell>> {
    if !row.iter().any(|&c| is_rtl(c)) {
        return None;
    }
    let mut out: Vec<Cell> = row.iter().enumerate().map(|(col, &c)| Cell { col, c, rtl: false }).collect();
    let units: Vec<usize> = (0..row.len()).filter(|&i| row[i] != SPACER).collect();
    let text: Vec<char> = units.iter().map(|&i| if row[i] == '\t' { ' ' } else { row[i] }).collect();
    for (unit, c) in shape(&text).into_iter().enumerate() {
        out[units[unit]].c = c;
    }

    // Each side of a box border or a wide gap is ordered on its own, so TUI panels and columns stay put
    let border = |c: char| c == '|' || ('\u{2500}'..='\u{259F}').contains(&c);
    let gap = |i: usize| text[i] == ' ' && (text.get(i + 1) == Some(&' ') || (i > 0 && text[i - 1] == ' '));
    let mut start = 0;
    for end in 0..=text.len() {
        if end < text.len() && !border(text[end]) && !gap(end) {
            continue;
        }
        reorder(&text, &units, start, end, &mut out);
        start = end + 1;
    }
    Some(out)
}

fn reorder(text: &[char], units: &[usize], mut start: usize, mut end: usize, out: &mut [Cell]) {
    while start < end && text[start] == ' ' {
        start += 1;
    }
    while start < end && text[end - 1] == ' ' {
        end -= 1;
    }
    // prompts and bullets stay on the left, or an Arabic command would carry them to the right
    while start + 1 < end && ">$#❯›•●⏺⎿*-".contains(text[start]) && text[start + 1] == ' ' {
        start += 2;
    }
    if !text[start..end].iter().any(|&c| is_rtl(c)) {
        return;
    }
    let part: String = text[start..end].iter().collect();
    // no forced direction: the first real letter decides
    let info = BidiInfo::new(&part, None);
    let Some(para) = info.paragraphs.first() else { return };
    let levels = info.reordered_levels_per_char(para, para.range.clone());
    let mut col = units[start];
    for i in BidiInfo::reorder_visual(&levels) {
        let at = units[start + i];
        let width = units.get(start + i + 1).map_or(out.len(), |&next| next) - at;
        let rtl = levels[i].is_rtl();
        let c = if rtl { mirror(out[at].c) } else { out[at].c };
        out[at] = Cell { col, c, rtl };
        for k in 1..width {
            out[at + k] = Cell { col: col + k, c: SPACER, rtl };
        }
        col += width;
    }
}

/// Lam-alef is one shape drawn across the two cells its letters were typed in.
pub fn is_lam_alef(c: char) -> bool {
    ('\u{FEF5}'..='\u{FEFC}').contains(&c)
}

/// Joined letter forms, one for one with the input. Lam-alef sits on the alef's cell, which is the left one.
fn shape(text: &[char]) -> Vec<char> {
    static RESHAPER: std::sync::LazyLock<ArabicReshaper> = std::sync::LazyLock::new(|| {
        let mut config = ReshaperConfig::default();
        // the Allah ligature would squeeze four cells into one
        config.update_ligature(LigatureNames::ARABIC_LIGATURE_ALLAH, false);
        ArabicReshaper::new(config)
    });
    let mut joined = RESHAPER.reshape(text.iter().collect::<String>()).chars().collect::<Vec<_>>().into_iter();
    let mut out = Vec::with_capacity(text.len());
    while out.len() < text.len() {
        let c = joined.next().unwrap_or(text[out.len()]);
        // blank first: the wide shape is drawn from the alef's cell, after the lam's background
        if is_lam_alef(c) && out.len() + 1 < text.len() {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

fn mirror(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        _ => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The row as it appears on screen
    fn shown(s: &str) -> String {
        let row: Vec<char> = s.chars().collect();
        let Some(cells) = layout(&row) else { return s.into() };
        let mut out = vec![' '; row.len()];
        for cell in cells {
            out[cell.col] = cell.c;
        }
        out.into_iter().collect()
    }

    #[test]
    fn english_is_left_alone() {
        assert_eq!(layout(&"ls -la | grep x".chars().collect::<Vec<_>>()), None);
    }

    #[test]
    fn arabic_is_reversed_and_joined() {
        // beh beh beh: final, medial, initial from the left
        assert_eq!(shown("ببب"), "\u{FE90}\u{FE92}\u{FE91}");
    }

    #[test]
    fn prompts_borders_and_columns_stay_put() {
        assert_eq!(shown("> بب  "), "> \u{FE90}\u{FE91}  ");
        assert_eq!(shown("│ بب │ ok"), "│ \u{FE90}\u{FE91} │ ok");
        assert_eq!(shown("بب   x"), "\u{FE90}\u{FE91}   x");
    }

    #[test]
    fn english_inside_arabic_keeps_its_order() {
        assert_eq!(shown("بب ab بب"), "\u{FE90}\u{FE91} ab \u{FE90}\u{FE91}");
        assert_eq!(shown("ab بب cd"), "ab \u{FE90}\u{FE91} cd");
    }

    #[test]
    fn lam_alef_keeps_its_two_cells() {
        // the shape starts in the left cell and covers the blank one
        assert_eq!(shown("لا"), "\u{FEFB} ");
    }

    #[test]
    fn wide_letters_keep_their_second_column() {
        let cells = layout(&['ب', ' ', '漢', SPACER]).unwrap();
        let wide = cells[2].col;
        assert_eq!((cells[3].col, cells[3].c), (wide + 1, SPACER));
    }
}
