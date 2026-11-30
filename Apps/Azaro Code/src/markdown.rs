//! Markdown: colours for the source view and a laid-out page for the preview, both from one
//! pulldown-cmark parse. A parser instead of a grammar DLL, because the preview needs it anyway.

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::ops::Range;
use std::path::Path;

use crate::draw::{AQUA, BLUE, DIM, FG, GREEN, MAGENTA, MUTED, YELLOW};
use crate::syntax::{self, Grammars};

fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_WIKILINKS
        | Options::ENABLE_GFM
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
}

pub fn is_markdown(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"))
}

/// Colours of `range` in `text`, a fenced block's code, from its language's grammar when we have one.
fn code_colours(text: &str, range: Range<usize>, lang: Option<&'static str>, grammars: &mut Grammars) -> Vec<u32> {
    match lang.and_then(|l| grammars.get(l)) {
        Some(g) => syntax::colour_text(g, &text[range]),
        None => vec![GREEN; range.len()],
    }
}

fn fence_lang(kind: &CodeBlockKind) -> Option<&'static str> {
    match kind {
        CodeBlockKind::Fenced(tag) => syntax::language_named(tag),
        CodeBlockKind::Indented => None,
    }
}

/// Colour of every byte of `text`, for the source view. Inner pieces come after the block
/// around them, so they paint over it.
pub fn source_colours(text: &str, grammars: &mut Grammars) -> Vec<u32> {
    let mut out = vec![FG; text.len()];
    let mut code: Option<Option<&'static str>> = None;
    for (ev, r) in Parser::new_ext(text, options()).into_offset_iter() {
        let c = match &ev {
            Event::Start(Tag::Heading { .. }) => YELLOW,
            Event::Start(Tag::CodeBlock(kind)) => {
                code = Some(fence_lang(kind));
                MUTED
            }
            Event::End(TagEnd::CodeBlock) => {
                code = None;
                continue;
            }
            Event::Text(_) if code.is_some() => {
                let cols = code_colours(text, r.clone(), code.flatten(), grammars);
                out[r].copy_from_slice(&cols);
                continue;
            }
            Event::Start(Tag::Strong) => AQUA,
            Event::Start(Tag::Emphasis) => MAGENTA,
            Event::Start(Tag::Strikethrough) | Event::Rule => DIM,
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => BLUE,
            Event::Start(Tag::BlockQuote(_) | Tag::MetadataBlock(_)) | Event::Html(_) | Event::InlineHtml(_) => MUTED,
            Event::Code(_) | Event::InlineMath(_) | Event::DisplayMath(_) => GREEN,
            Event::TaskListMarker(_) => MAGENTA,
            Event::Start(Tag::Item) => {
                // only the marker ("-", "1.") is muted, the item's text keeps its own colours
                let end = text[r.clone()].find(char::is_whitespace).map_or(r.end, |i| r.start + i);
                out[r.start..end].fill(MUTED);
                continue;
            }
            Event::Start(Tag::Table(_)) => {
                for (i, b) in text[r.clone()].bytes().enumerate() {
                    if b == b'|' {
                        out[r.start + i] = MUTED;
                    }
                }
                continue;
            }
            _ => continue,
        };
        out[r].fill(c);
    }
    out
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Style {
    pub fg: u32,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    /// Inline code, drawn on a dark box.
    pub code: bool,
}

const PLAIN: Style = Style { fg: FG, bold: false, italic: false, strike: false, code: false };

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Text,
    /// A line of a code block: dark box, never wrapped.
    Code,
    Rule,
}

/// One line of the preview, ready to draw.
#[derive(Debug)]
pub struct Line {
    pub cells: Vec<(char, Style)>,
    /// Drawn with the big heading font.
    pub big: bool,
    pub kind: Kind,
    /// Columns before the text, in normal letter widths.
    pub indent: usize,
    pub quote: usize,
    /// Where its block starts in the source, to keep the same spot when switching views.
    pub src: usize,
}

struct Builder<'g> {
    lines: Vec<Line>,
    cols: usize,
    big_cols: usize,
    grammars: &'g mut Grammars,
    styles: Vec<Style>,
    pending: Vec<(char, Style)>,
    heading: Option<HeadingLevel>,
    lists: Vec<Option<u64>>,
    /// Marker for the next text of a list item, "• " or "3. ".
    marker: Option<String>,
    quote: usize,
    code: Option<(Option<&'static str>, String)>,
    table: Option<Vec<Vec<Vec<(char, Style)>>>>,
    head_rows: usize,
    src: usize,
}

impl Builder<'_> {
    fn style(&self) -> Style {
        *self.styles.last().unwrap_or(&PLAIN)
    }

    fn push_style(&mut self, f: impl FnOnce(&mut Style)) {
        let mut s = self.style();
        f(&mut s);
        self.styles.push(s);
    }

    fn push_text(&mut self, t: &str, s: Style) {
        let chars = t.chars().map(|c| (if c == '\n' { ' ' } else { c }, s));
        match self.table.as_mut().and_then(|t| t.last_mut()).and_then(|row| row.last_mut()) {
            Some(cell) => cell.extend(chars),
            None => self.pending.extend(chars),
        }
    }

    fn indent(&self) -> usize {
        self.quote * 2 + self.lists.len().saturating_sub(1) * 3
    }

    fn blank(&mut self) {
        if self.lines.last().is_some_and(|l| !l.cells.is_empty() || l.kind != Kind::Text) {
            self.lines.push(Line { cells: Vec::new(), big: false, kind: Kind::Text, indent: 0, quote: self.quote, src: self.src });
        }
    }

    /// Wraps the pending text into lines. A list marker goes on the first line, later lines hang under the text.
    fn flush(&mut self) {
        let marker = self.marker.take();
        if self.pending.is_empty() && marker.is_none() {
            return;
        }
        let big = matches!(self.heading, Some(HeadingLevel::H1 | HeadingLevel::H2));
        let hang = marker.as_ref().map_or(0, |m| m.chars().count());
        let indent = self.indent();
        let width = if big { self.big_cols } else { self.cols.saturating_sub(indent + hang) }.max(10);
        let mut text = std::mem::take(&mut self.pending);
        if let Some(m) = &marker {
            let s = Style { fg: MUTED, ..PLAIN };
            text.splice(0..0, m.chars().map(|c| (c, s)));
        }
        for (i, mut cells) in wrap(&text, width + hang).into_iter().enumerate() {
            if i > 0 {
                cells.splice(0..0, std::iter::repeat_n((' ', PLAIN), hang));
            }
            self.lines.push(Line { cells, big, kind: Kind::Text, indent, quote: self.quote, src: self.src });
        }
    }

    fn event(&mut self, ev: Event, r: Range<usize>) {
        match ev {
            Event::Start(tag) => self.start(tag, r),
            Event::End(tag) => self.end(tag),
            Event::Text(t) => match self.code.as_mut() {
                Some((_, buf)) => buf.push_str(&t),
                None => self.push_text(&t, self.style()),
            },
            Event::Code(t) => self.push_text(&t, Style { fg: GREEN, code: true, ..self.style() }),
            Event::InlineMath(t) | Event::DisplayMath(t) => self.push_text(&t, Style { fg: GREEN, ..self.style() }),
            Event::Html(t) | Event::InlineHtml(t) => self.push_text(t.trim_end(), Style { fg: MUTED, ..self.style() }),
            Event::FootnoteReference(t) => self.push_text(&format!("[{t}]"), Style { fg: BLUE, ..self.style() }),
            // single line breaks stay line breaks, like Obsidian, so "1-" and "a-" lists keep one item a line
            Event::SoftBreak | Event::HardBreak => self.flush(),
            Event::Rule => {
                self.flush();
                self.lines.push(Line { cells: Vec::new(), big: false, kind: Kind::Rule, indent: self.indent(), quote: self.quote, src: r.start });
                self.blank();
            }
            Event::TaskListMarker(done) => {
                if self.marker.is_some() {
                    self.marker = Some(if done { "☑ " } else { "☐ " }.into());
                }
            }
        }
    }

    fn start(&mut self, tag: Tag, r: Range<usize>) {
        match tag {
            Tag::Paragraph => self.src = r.start,
            Tag::Heading { level, .. } => {
                self.src = r.start;
                self.heading = Some(level);
                self.push_style(|s| {
                    s.fg = YELLOW;
                    s.bold = true;
                });
            }
            Tag::BlockQuote(_) => {
                self.flush();
                self.quote += 1;
                self.push_style(|s| s.fg = MUTED);
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                self.src = r.start;
                self.code = Some((fence_lang(&kind), String::new()));
            }
            Tag::MetadataBlock(_) => {
                self.src = r.start;
                self.code = Some((None, String::new()));
            }
            Tag::List(first) => {
                self.flush();
                self.lists.push(first);
            }
            Tag::Item => {
                self.flush();
                self.src = r.start;
                let n = self.lists.last_mut().and_then(|l| l.as_mut().map(|n| { *n += 1; *n - 1 }));
                self.marker = Some(n.map_or("• ".into(), |n| format!("{n}. ")));
            }
            Tag::Emphasis => self.push_style(|s| s.italic = true),
            Tag::Strong => self.push_style(|s| s.bold = true),
            Tag::Strikethrough => self.push_style(|s| {
                s.strike = true;
                s.fg = MUTED;
            }),
            Tag::Link { .. } => self.push_style(|s| s.fg = BLUE),
            Tag::Image { .. } => {
                // pictures aren't decoded yet, the alt text stands in for them
                self.push_style(|s| s.fg = MUTED);
                self.push_text("[image: ", self.style());
            }
            Tag::Table(_) => {
                self.flush();
                self.src = r.start;
                self.table = Some(Vec::new());
                self.head_rows = 0;
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some(t) = self.table.as_mut() {
                    t.push(Vec::new());
                }
            }
            Tag::TableCell => {
                if let Some(row) = self.table.as_mut().and_then(|t| t.last_mut()) {
                    row.push(Vec::new());
                }
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => {
                self.flush();
                if self.lists.is_empty() {
                    self.blank();
                }
            }
            TagEnd::Heading(level) => {
                self.flush();
                self.heading = None;
                self.styles.pop();
                if level == HeadingLevel::H1 {
                    self.lines.push(Line { cells: Vec::new(), big: false, kind: Kind::Rule, indent: self.indent(), quote: self.quote, src: self.src });
                }
                self.blank();
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quote -= 1;
                // the gap after the quote's last paragraph sits outside the bar
                if let Some(l) = self.lines.last_mut().filter(|l| l.cells.is_empty() && l.kind == Kind::Text) {
                    l.quote = self.quote;
                }
                self.styles.pop();
                self.blank();
            }
            TagEnd::CodeBlock | TagEnd::MetadataBlock(_) => {
                let Some((lang, code)) = self.code.take() else { return };
                let colours = match lang.and_then(|l| self.grammars.get(l)) {
                    Some(g) => syntax::colour_text(g, &code),
                    None => vec![if lang.is_none() && tag != TagEnd::CodeBlock { MUTED } else { FG }; code.len()],
                };
                let mut at = 0;
                for line in code.trim_end_matches('\n').split('\n') {
                    let mut byte = at;
                    let cells = line.trim_end_matches('\r').chars().map(|c| {
                        let s = Style { fg: colours.get(byte).copied().unwrap_or(FG), ..PLAIN };
                        byte += c.len_utf8();
                        (if c == '\t' { ' ' } else { c }, s)
                    });
                    self.lines.push(Line { cells: cells.collect(), big: false, kind: Kind::Code, indent: self.indent(), quote: self.quote, src: self.src });
                    at += line.len() + 1;
                }
                self.blank();
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
                if self.lists.is_empty() {
                    self.blank();
                }
            }
            TagEnd::Item => self.flush(),
            TagEnd::Image => {
                self.push_text("]", self.style());
                self.styles.pop();
            }
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link => {
                self.styles.pop();
            }
            TagEnd::TableHead => self.head_rows = self.table.as_ref().map_or(0, Vec::len),
            TagEnd::Table => {
                if let Some(rows) = self.table.take() {
                    self.table_lines(rows);
                }
                self.blank();
            }
            _ => {}
        }
    }

    /// Columns padded to their widest cell, split by │, a ─┼─ line under the header. Not wrapped.
    fn table_lines(&mut self, rows: Vec<Vec<Vec<(char, Style)>>>) {
        let n = rows.iter().map(Vec::len).max().unwrap_or(0);
        let widths: Vec<usize> = (0..n).map(|c| rows.iter().filter_map(|r| r.get(c)).map(Vec::len).max().unwrap_or(0)).collect();
        let sep = Style { fg: DIM, ..PLAIN };
        for (i, row) in rows.iter().enumerate() {
            let mut cells = Vec::new();
            for (c, w) in widths.iter().enumerate() {
                if c > 0 {
                    cells.extend(" │ ".chars().map(|ch| (ch, sep)));
                }
                let cell = row.get(c).map_or(&[][..], Vec::as_slice);
                let head = i < self.head_rows;
                cells.extend(cell.iter().map(|&(ch, s)| (ch, Style { bold: s.bold || head, ..s })));
                cells.extend(std::iter::repeat_n((' ', PLAIN), w - cell.len()));
            }
            self.lines.push(Line { cells, big: false, kind: Kind::Text, indent: self.indent(), quote: self.quote, src: self.src });
            if i + 1 == self.head_rows {
                let rule: String = widths.iter().map(|w| "─".repeat(*w)).collect::<Vec<_>>().join("─┼─");
                self.lines.push(Line { cells: rule.chars().map(|c| (c, sep)).collect(), big: false, kind: Kind::Text, indent: self.indent(), quote: self.quote, src: self.src });
            }
        }
    }
}

/// Greedy word wrap to `width` letters, breaking at the last space, or mid word when there is none.
fn wrap(text: &[(char, Style)], width: usize) -> Vec<Vec<(char, Style)>> {
    let mut lines = Vec::new();
    let mut line: Vec<(char, Style)> = Vec::new();
    for &cell in text {
        if line.is_empty() && cell.0 == ' ' && !lines.is_empty() {
            continue;
        }
        line.push(cell);
        if line.len() > width {
            let cut = line.iter().rposition(|(c, _)| *c == ' ').filter(|&i| i > 0).unwrap_or(width);
            let rest = line.split_off(cut);
            lines.push(std::mem::take(&mut line));
            line = rest.into_iter().skip_while(|(c, _)| *c == ' ').collect();
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

/// The preview of `text` laid out for `cols` normal letters (or `big_cols` heading letters) per line.
pub fn layout(text: &str, cols: usize, big_cols: usize, grammars: &mut Grammars) -> Vec<Line> {
    let mut b = Builder {
        lines: Vec::new(),
        cols,
        big_cols,
        grammars,
        styles: Vec::new(),
        pending: Vec::new(),
        heading: None,
        lists: Vec::new(),
        marker: None,
        quote: 0,
        code: None,
        table: None,
        head_rows: 0,
        src: 0,
    };
    for (ev, r) in Parser::new_ext(text, options()).into_offset_iter() {
        b.event(ev, r);
    }
    b.flush();
    b.lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(l: &Line) -> String {
        l.cells.iter().map(|(c, _)| c).collect::<String>().trim_end().to_string()
    }

    #[test]
    fn wraps_at_spaces_and_breaks_long_words() {
        let cells: Vec<_> = "aaa bbb ccc".chars().map(|c| (c, PLAIN)).collect();
        let lines: Vec<String> = wrap(&cells, 7).iter().map(|l| l.iter().map(|(c, _)| c).collect()).collect();
        assert_eq!(lines, ["aaa bbb", "ccc"]);
        let long: Vec<_> = "abcdefghij".chars().map(|c| (c, PLAIN)).collect();
        assert_eq!(wrap(&long, 4).len(), 3);
    }

    #[test]
    fn preview_blocks() {
        let md = "# Title\n\nSome **bold** and *it*.\n1- one\n2- two\n\n- [x] done\n- todo\n  1. sub\n\n> quote\n\n| a | bb |\n|---|---|\n| 1 | 2 |\n\n```rust\nfn x() {}\n```\n";
        let lines = layout(md, 40, 30, &mut Grammars::default());
        let all: Vec<String> = lines.iter().map(text).collect();
        assert_eq!(all[0], "Title");
        assert!(lines[0].big && lines[1].kind == Kind::Rule);
        let p = lines.iter().find(|l| text(l).starts_with("Some")).unwrap();
        assert!(p.cells.iter().any(|(c, s)| *c == 'b' && s.bold));
        assert!(p.cells.iter().any(|(c, s)| *c == 'i' && s.italic));
        assert!(all.contains(&"1- one".to_string()) && all.contains(&"2- two".to_string()));
        assert!(all.contains(&"☑ done".to_string()) && all.contains(&"• todo".to_string()));
        let sub = lines.iter().find(|l| text(l) == "1. sub").unwrap();
        assert_eq!(sub.indent, 3);
        assert!(lines.iter().any(|l| l.quote == 1 && text(l) == "quote"));
        assert!(!lines.iter().any(|l| l.quote == 1 && text(l).is_empty()), "no bar on the gap after a quote");
        assert!(all.contains(&"a │ bb".to_string()) && all.contains(&"──┼───".to_string()), "{all:#?}");
        let code = lines.iter().find(|l| l.kind == Kind::Code).unwrap();
        assert_eq!(text(code), "fn x() {}");
        assert_eq!(code.src, md.find("```").unwrap());
    }

    #[test]
    fn source_colours_mark_headings_code_and_list_marks() {
        let md = "# T\n\n- `x` [l](u)\n";
        let c = source_colours(md, &mut Grammars::default());
        assert_eq!(c[0], YELLOW);
        assert_eq!(c[md.find('-').unwrap()], MUTED);
        assert_eq!(c[md.find('`').unwrap()], GREEN);
        assert_eq!(c[md.find('[').unwrap()], BLUE);
    }
}
