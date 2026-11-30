//! One open file: its text as a rope, the cursor, and the edits tree-sitter needs to reparse.

use ropey::Rope;
use std::path::PathBuf;
use tree_sitter::{InputEdit, Point};

pub const TAB: usize = 4;

pub struct Buffer {
    pub rope: Rope,
    pub path: PathBuf,
    /// Cursor as a char index into the rope.
    pub cursor: usize,
    pub dirty: bool,
    /// Column kept while moving up and down through shorter lines.
    goal: Option<usize>,
    newline: &'static str,
}

impl Buffer {
    pub fn open(path: PathBuf) -> std::io::Result<Buffer> {
        let text = std::fs::read_to_string(&path)?;
        let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
        Ok(Buffer { rope: Rope::from_str(&text), path, cursor: 0, dirty: false, goal: None, newline })
    }

    pub fn save(&mut self) -> std::io::Result<()> {
        let mut f = std::io::BufWriter::new(std::fs::File::create(&self.path)?);
        self.rope.write_to(&mut f)?;
        self.dirty = false;
        Ok(())
    }

    fn point(&self, byte: usize) -> Point {
        let row = self.rope.byte_to_line(byte);
        Point::new(row, byte - self.rope.line_to_byte(row))
    }

    /// Replaces chars `start..end` with `text` and returns the edit in bytes and rows for tree-sitter.
    fn replace(&mut self, start: usize, end: usize, text: &str) -> InputEdit {
        let start_byte = self.rope.char_to_byte(start);
        let old_end_byte = self.rope.char_to_byte(end);
        let (start_position, old_end_position) = (self.point(start_byte), self.point(old_end_byte));
        self.rope.remove(start..end);
        self.rope.insert(start, text);
        let new_end_byte = start_byte + text.len();
        self.cursor = start + text.chars().count();
        self.dirty = true;
        self.goal = None;
        InputEdit { start_byte, old_end_byte, new_end_byte, start_position, old_end_position, new_end_position: self.point(new_end_byte) }
    }

    pub fn insert(&mut self, text: &str) -> InputEdit {
        self.replace(self.cursor, self.cursor, text)
    }

    /// Enter keeps the file's own line ending and the current line's indent.
    pub fn newline(&mut self) -> InputEdit {
        let line = self.rope.line(self.rope.char_to_line(self.cursor));
        let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        self.insert(&format!("{}{indent}", self.newline))
    }

    pub fn backspace(&mut self) -> Option<InputEdit> {
        let c = self.cursor;
        // a CRLF is one line break, so it goes in one press
        let n = if c >= 2 && self.rope.slice(c - 2..c) == "\r\n" { 2 } else { 1 };
        (c >= n).then(|| self.replace(c - n, c, ""))
    }

    pub fn delete(&mut self) -> Option<InputEdit> {
        let (c, len) = (self.cursor, self.rope.len_chars());
        let n = if c + 2 <= len && self.rope.slice(c..c + 2) == "\r\n" { 2 } else { 1 };
        (c + n <= len).then(|| self.replace(c, c + n, ""))
    }

    /// Line and column (in chars) of the cursor, both from 0.
    pub fn line_col(&self) -> (usize, usize) {
        let line = self.rope.char_to_line(self.cursor);
        (line, self.cursor - self.rope.line_to_char(line))
    }

    /// Chars on `line` without its line break.
    pub fn line_len(&self, line: usize) -> usize {
        let l = self.rope.line(line);
        let mut n = l.len_chars();
        while n > 0 && matches!(l.char(n - 1), '\n' | '\r') {
            n -= 1;
        }
        n
    }

    pub fn move_to(&mut self, line: usize, col: usize) {
        let line = line.min(self.rope.len_lines().saturating_sub(1));
        self.cursor = self.rope.line_to_char(line) + col.min(self.line_len(line));
    }

    pub fn left(&mut self) {
        let (line, col) = self.line_col();
        if col > 0 {
            self.cursor -= 1;
        } else if line > 0 {
            self.move_to(line - 1, usize::MAX);
        }
        self.goal = None;
    }

    pub fn right(&mut self) {
        let (line, col) = self.line_col();
        if col < self.line_len(line) {
            self.cursor += 1;
        } else if line + 1 < self.rope.len_lines() {
            self.cursor = self.rope.line_to_char(line + 1);
        }
        self.goal = None;
    }

    /// Moves `by` lines up (negative) or down, keeping the column it started at.
    pub fn vertical(&mut self, by: isize) {
        let (line, col) = self.line_col();
        let goal = *self.goal.get_or_insert(col);
        self.move_to(line.saturating_add_signed(by), goal);
        self.goal = Some(goal);
    }

    pub fn home(&mut self) {
        let (line, col) = self.line_col();
        // first press goes to the first letter, the second to the very start, like VS Code
        let first = self.rope.line(line).chars().take_while(|c| *c == ' ' || *c == '\t').count();
        self.move_to(line, if col == first { 0 } else { first });
        self.goal = None;
    }

    pub fn end(&mut self) {
        self.move_to(self.line_col().0, usize::MAX);
        self.goal = None;
    }
}

/// Screen column of char `col` on `line`, with tabs to the next multiple of TAB.
pub fn screen_col(line: ropey::RopeSlice, col: usize) -> usize {
    line.chars().take(col).fold(0, |x, c| if c == '\t' { x / TAB * TAB + TAB } else { x + 1 })
}

/// The char on `line` nearest screen column `x`, the inverse of `screen_col`.
pub fn char_at(line: ropey::RopeSlice, x: usize) -> usize {
    let mut sx = 0;
    for (i, c) in line.chars().enumerate() {
        if matches!(c, '\n' | '\r') {
            return i;
        }
        let w = if c == '\t' { sx / TAB * TAB + TAB - sx } else { 1 };
        if x < sx + w.div_ceil(2) {
            return i;
        }
        sx += w;
    }
    line.len_chars()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buf(text: &str) -> Buffer {
        let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
        Buffer { rope: Rope::from_str(text), path: PathBuf::new(), cursor: 0, dirty: false, goal: None, newline }
    }

    #[test]
    fn edits_report_bytes_and_points() {
        let mut b = buf("fn é() {\n}\n");
        b.move_to(1, 0);
        let e = b.insert("x");
        // é is 2 bytes, so line 1 starts at byte 10, not char 9
        assert_eq!((e.start_byte, e.old_end_byte, e.new_end_byte), (10, 10, 11));
        assert_eq!((e.start_position, e.new_end_position), (Point::new(1, 0), Point::new(1, 1)));
        let e = b.backspace().unwrap();
        assert_eq!((e.start_byte, e.old_end_byte, e.new_end_byte), (10, 11, 10));
        assert_eq!(b.rope.to_string(), "fn é() {\n}\n");
    }

    #[test]
    fn crlf_goes_in_one_press_and_enter_keeps_indent() {
        let mut b = buf("    a\r\nb");
        b.end();
        b.newline();
        assert_eq!(b.rope.to_string(), "    a\r\n    \r\nb");
        b.move_to(2, 0);
        b.backspace();
        assert_eq!(b.rope.to_string(), "    a\r\n    b");
    }

    #[test]
    fn up_down_keep_the_column_and_tabs_line_up() {
        let mut b = buf("abcdef\nab\nabcdef");
        b.move_to(0, 5);
        b.vertical(1);
        assert_eq!(b.line_col(), (1, 2));
        b.vertical(1);
        assert_eq!(b.line_col(), (2, 5));
        let r = Rope::from_str("\tx");
        assert_eq!(screen_col(r.line(0), 1), 4);
        assert_eq!(char_at(r.line(0), 4), 1);
    }
}
