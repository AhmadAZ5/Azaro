//! The document page: blocks of styled text, their sentences, and line layout. Knows nothing about detectors
//! beyond "a sentence may have a probability".

use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Block {
    pub runs: Vec<Run>,
    /// 0 is body text, 1 to 3 are headings
    pub heading: u8,
    pub list: bool,
}

impl Block {
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }
}

/// Blocks of a file: Word keeps headings, lists, bold and italic, the rest are plain paragraphs.
pub fn load_blocks(path: &Path) -> Result<Vec<Block>, String> {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("docx")) {
        return crate::docx::read_blocks(path);
    }
    Ok(plain_blocks(&crate::io::read_any(path)?))
}

pub fn plain_blocks(text: &str) -> Vec<Block> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|line| {
            let hashes = line.chars().take_while(|&c| c == '#').count();
            let heading = if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') { hashes.min(3) as u8 } else { 0 };
            let list = line.starts_with("- ") || line.starts_with("* ");
            let body = if heading > 0 { &line[hashes + 1..] } else if list { &line[2..] } else { line };
            Block { runs: vec![Run { text: body.to_owned(), ..Run::default() }], heading, list }
        })
        .collect()
}

#[derive(Clone, Debug)]
pub struct Sentence {
    pub block: usize,
    /// byte range inside the block's text
    pub start: usize,
    pub end: usize,
}

pub fn sentences(blocks: &[Block]) -> Vec<Sentence> {
    let mut out = Vec::new();
    for (block, b) in blocks.iter().enumerate() {
        let text = b.text();
        let mut start = 0;
        let mut chars = text.char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            let ends = matches!(c, '.' | '!' | '?') && chars.peek().is_none_or(|&(_, n)| n.is_whitespace());
            if ends || chars.peek().is_none() {
                let end = i + c.len_utf8();
                let lead = text[start..end].len() - text[start..end].trim_start().len();
                if !text[start..end].trim().is_empty() {
                    out.push(Sentence { block, start: start + lead, end });
                }
                start = end;
            }
        }
    }
    out
}

/// What the models score for each sentence: the sentence with up to two neighbours on each side from the same
/// block, because a lone sentence gives an unreliable score.
pub fn chunks(blocks: &[Block], sentences: &[Sentence]) -> Vec<String> {
    let texts: Vec<String> = blocks.iter().map(Block::text).collect();
    (0..sentences.len())
        .map(|i| {
            let s = &sentences[i];
            let near = |j: &usize| sentences[*j].block == s.block;
            let first = (i.saturating_sub(2)..=i).find(near).unwrap_or(i);
            let last = (i..(i + 3).min(sentences.len())).rev().find(near).unwrap_or(i);
            texts[s.block][sentences[first].start..sentences[last].end].to_owned()
        })
        .collect()
}

pub struct Piece {
    pub x: f32,
    pub w: f32,
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub sentence: Option<usize>,
}

pub struct Line {
    pub y: f32,
    pub h: f32,
    pub size: f32,
    pub pieces: Vec<Piece>,
}

/// Word-wraps the blocks into `width`. Pieces split where the style or the sentence changes; a space
/// stays with the sentence it is inside so highlights run without gaps.
pub fn layout(blocks: &[Block], sentences: &[Sentence], width: f32, k: f32, measure: impl Fn(&str, f32, bool, bool) -> f32) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut y = 0.0;
    for (bi, block) in blocks.iter().enumerate() {
        let size = k * match block.heading { 1 => 22.0, 2 => 18.0, 3 => 15.0, _ => 13.5 };
        let h = (size * 1.65).round();
        let indent = if block.list { 18.0 * k } else { 0.0 };
        let mut pieces: Vec<Piece> = Vec::new();
        if block.list {
            pieces.push(Piece { x: 4.0 * k, w: 8.0 * k, text: "•".into(), bold: false, italic: false, sentence: None });
        }
        let mut x = indent;
        let mut offset = 0;
        for run in &block.runs {
            let bold = run.bold || block.heading > 0;
            // tokens are words with their trailing spaces, further cut at sentence borders
            for token in run.text.split_inclusive(char::is_whitespace) {
                let sentence = sentences.iter().position(|s| s.block == bi && offset >= s.start && offset < s.end);
                offset += token.len();
                let text: String = token.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).collect();
                let w = measure(&text, size, bold, run.italic);
                if x + measure(text.trim_end(), size, bold, run.italic) > width && x > indent {
                    lines.push(Line { y, h, size, pieces: std::mem::take(&mut pieces) });
                    y += h;
                    x = indent;
                }
                match pieces.last_mut() {
                    Some(p) if p.sentence == sentence && p.bold == bold && p.italic == run.italic && p.text != "•" => {
                        p.text.push_str(&text);
                        p.w += w;
                    }
                    _ => pieces.push(Piece { x, w, text, bold, italic: run.italic, sentence }),
                }
                x += w;
            }
        }
        lines.push(Line { y, h, size, pieces });
        y += h + size * 0.6;
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentences_chunks_and_wrapping() {
        let blocks = plain_blocks("# Title\nOne is here. Two is here. Three. Four. Five.\n- item");
        assert!(blocks[0].heading == 1 && blocks[2].list);
        let s = sentences(&blocks);
        assert_eq!(s.len(), 7);
        let c = chunks(&blocks, &s);
        assert_eq!(c[0], "Title");
        assert_eq!(c[1], "One is here. Two is here. Three.");
        assert_eq!(c[3], "One is here. Two is here. Three. Four. Five.");
        let lines = layout(&blocks, &s, 100.0, 1.0, |t, _, _, _| t.chars().count() as f32 * 7.0);
        assert!(lines.len() > 3);
        assert!(lines.iter().flat_map(|l| &l.pieces).all(|p| p.x >= 0.0));
    }
}
