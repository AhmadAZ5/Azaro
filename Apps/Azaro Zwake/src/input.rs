// The typing box: where each row of a long message starts, and where the cursor goes. Positions count characters

/// (start, end) of every row. A new line ends a row, long rows break at the last space
pub fn rows(text: &str, width: usize) -> Vec<(usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let width = width.max(1);
    let mut rows = Vec::new();
    let mut from = 0;
    loop {
        let line_end = chars[from..].iter().position(|c| *c == '\n').map_or(chars.len(), |at| from + at);
        while line_end - from > width {
            let space = chars[from..from + width].iter().rposition(|c| *c == ' ').filter(|at| *at > width / 2);
            let to = from + space.map_or(width, |at| at + 1);
            rows.push((from, to));
            from = to;
        }
        rows.push((from, line_end));
        if line_end == chars.len() {
            return rows;
        }
        from = line_end + 1;
    }
}

/// (row, column) of the cursor
pub fn place(rows: &[(usize, usize)], at: usize) -> (usize, usize) {
    let row = rows.iter().rposition(|(start, _)| *start <= at).unwrap_or(0);
    (row, at - rows[row].0)
}

/// The last position that still shows on this row
fn last(rows: &[(usize, usize)], row: usize) -> usize {
    let (start, end) = rows[row];
    // a cut row's end is already the next row's start
    if rows.get(row + 1).is_some_and(|next| next.0 == end) { end.saturating_sub(1).max(start) } else { end }
}

pub fn home(rows: &[(usize, usize)], at: usize) -> usize {
    rows[place(rows, at).0].0
}

pub fn end(rows: &[(usize, usize)], at: usize) -> usize {
    last(rows, place(rows, at).0)
}

/// One row up or down, None past the first or last one
pub fn vertical(rows: &[(usize, usize)], at: usize, up: bool) -> Option<usize> {
    let (row, column) = place(rows, at);
    let to = if up { row.checked_sub(1)? } else { Some(row + 1).filter(|r| *r < rows.len())? };
    Some((rows[to].0 + column).min(last(rows, to)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_wrap_downward_and_the_cursor_follows() {
        let text = "one two three four\nfive";
        let found = rows(text, 8);
        assert_eq!(found, vec![(0, 8), (8, 14), (14, 18), (19, 23)]);
        assert_eq!(place(&found, 10), (1, 2));
        assert_eq!((home(&found, 10), end(&found, 10)), (8, 13));
        assert_eq!(end(&found, 15), 18, "a line that ends keeps its end");
        assert_eq!(vertical(&found, 10, true), Some(2));
        assert_eq!(vertical(&found, 2, true), None);
        assert_eq!(vertical(&found, 21, false), None);
        assert_eq!(rows("", 8), vec![(0, 0)]);
        assert_eq!(rows("a\n", 8), vec![(0, 1), (2, 2)]);
    }
}
