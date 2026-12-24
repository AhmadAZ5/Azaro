//! Reads and rewrites Word (.docx) files. A polished copy keeps every part of the package
//! (styles, headings, lists, images, headers) and only swaps the text of plain paragraphs.

use crate::io::{MAX_FILE_BYTES, write_output_bytes};
use crate::view::{Block, Run};
use crate::zip::{self, Entry};
use std::fs;
use std::path::Path;

const DOC_PART: &str = "word/document.xml";

/// Paragraphs holding any of these are left exactly as they are, because moving their
/// text into one run would break links, fields, notes, tracked changes or layout.
const KEEP_AS_IS: &[&str] = &[
    "<w:hyperlink", "<w:fldChar", "<w:fldSimple", "<w:instrText", "<w:footnoteReference",
    "<w:endnoteReference", "<w:drawing", "<w:pict", "<w:br", "<w:tab/", "<w:tab ", "<w:ins ",
    "<w:del ", "<w:sdt", "<w:object", "<w:sym",
];

#[derive(Debug, Default, PartialEq, Eq)]
pub struct DocxStats {
    pub changes: usize,
    pub paragraphs: usize,
    pub skipped: usize,
}

fn load_document_xml(path: &Path) -> Result<(Vec<Entry>, usize, String), String> {
    let meta = fs::metadata(path).map_err(|e| format!("cannot read '{}': {e}", path.display()))?;
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!("'{}' exceeds the 50 MB limit", path.display()));
    }
    let bytes = fs::read(path).map_err(|e| format!("cannot read '{}': {e}", path.display()))?;
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        return Err(format!(
            "'{}' is a password protected or old format Word file; save it as an unprotected .docx first",
            path.display()
        ));
    }
    let entries = zip::read_zip(&bytes).map_err(|e| format!("'{}': {e}", path.display()))?;
    let idx = entries
        .iter()
        .position(|e| e.name == DOC_PART)
        .ok_or_else(|| format!("'{}' has no document body, is it really a .docx?", path.display()))?;
    let xml = zip::inflate(&entries[idx], MAX_FILE_BYTES)?;
    let xml = String::from_utf8(xml).map_err(|_| format!("'{}' has an unreadable document body", path.display()))?;
    Ok((entries, idx, xml))
}

/// Plain text of the document, paragraphs separated by a blank line.
pub fn read_text(path: &Path) -> Result<String, String> {
    let (_, _, xml) = load_document_xml(path)?;
    let paras: Vec<String> = paragraph_ranges(&xml)
        .into_iter()
        .map(|(s, e)| text_of(&xml[s..e]))
        .filter(|t| !t.trim().is_empty())
        .collect();
    if paras.is_empty() {
        return Err(format!("'{}' has no text to process", path.display()));
    }
    Ok(paras.join("\n\n"))
}

/// Paragraphs with their headings, list marks, bold and italic, for the on screen page.
pub fn read_blocks(path: &Path) -> Result<Vec<Block>, String> {
    let (_, _, xml) = load_document_xml(path)?;
    let blocks: Vec<Block> = paragraph_ranges(&xml).into_iter().filter_map(|(s, e)| block_of(&xml[s..e])).collect();
    if blocks.is_empty() {
        return Err(format!("'{}' has no text to process", path.display()));
    }
    Ok(blocks)
}

fn block_of(p: &str) -> Option<Block> {
    // the paragraph's own properties can carry <w:b/> that belongs to no run
    let (props, body) = p.split_once("</w:pPr>").unwrap_or(("", p));
    let heading = match () {
        _ if !is_heading(p) => 0,
        _ if props.contains("Title\"") || props.contains("eading1\"") => 1,
        _ if props.contains("eading2\"") => 2,
        _ => 3,
    };
    let on = |run: &str, tag: char| run.contains(&format!("<w:{tag}/>")) || run.contains(&format!("<w:{tag} w:val=\"1\"")) || run.contains(&format!("<w:{tag} w:val=\"true\""));
    let runs: Vec<Run> = body
        .split_inclusive("</w:r>")
        .map(|r| Run { text: text_of(r), bold: on(r, 'b'), italic: on(r, 'i') })
        .filter(|r| !r.text.is_empty())
        .collect();
    let block = Block { runs, heading, list: props.contains("<w:numPr") };
    (!block.text().trim().is_empty()).then_some(block)
}

/// Writes a polished copy of `input` to `out`, rewriting each plain paragraph with `f`
/// (which returns the new text and how many changes it made).
pub fn polish(input: &Path, out: &Path, f: impl Fn(&str) -> (String, usize)) -> Result<DocxStats, String> {
    let (mut entries, idx, xml) = load_document_xml(input)?;
    let (new_xml, stats) = rewrite_xml(&xml, f);
    if stats.paragraphs == 0 {
        return Err(format!("'{}' has no text to process", input.display()));
    }
    entries[idx] = zip::new_entry(DOC_PART, new_xml.as_bytes());
    write_output_bytes(input, out, &zip::write_zip(&entries))?;
    Ok(stats)
}

/// Builds a fresh, plain .docx from text (paragraphs split on blank lines).
pub fn write_plain(input: &Path, out: &Path, text: &str) -> Result<(), String> {
    let mut body = String::new();
    for p in text.split("\n\n") {
        let p = p.split_whitespace().collect::<Vec<_>>().join(" ");
        if p.is_empty() {
            continue;
        }
        body.push_str("<w:p><w:r><w:t xml:space=\"preserve\">");
        body.push_str(&escape(&p));
        body.push_str("</w:t></w:r></w:p>");
    }
    let doc = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>{body}</w:body></w:document>"
    );
    let types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>";
    let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>";
    let entries = [
        zip::new_entry("[Content_Types].xml", types.as_bytes()),
        zip::new_entry("_rels/.rels", rels.as_bytes()),
        zip::new_entry(DOC_PART, doc.as_bytes()),
    ];
    write_output_bytes(input, out, &zip::write_zip(&entries))
}

/// Byte ranges of every top level `<w:p>...</w:p>` (nested ones, as in text boxes, are skipped).
fn paragraph_ranges(xml: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(rel) = xml[i..].find("<w:p") {
        let start = i + rel;
        let after = xml.as_bytes().get(start + 4).copied();
        let Some(tag_end) = xml[start..].find('>').map(|n| start + n) else { break };
        i = tag_end + 1;
        if !matches!(after, Some(b'>' | b' ' | b'/')) || xml.as_bytes()[tag_end - 1] == b'/' {
            continue;
        }
        let Some(close) = xml[i..].find("</w:p>").map(|n| i + n) else { break };
        let inner = &xml[i..close];
        if inner.contains("<w:p>") || inner.contains("<w:p ") {
            continue;
        }
        out.push((start, close + 6));
        i = close + 6;
    }
    out
}

/// Positions of every `<w:t>` element in a paragraph: (tag start, content start, content end, element end).
fn text_runs(p: &str) -> Vec<(usize, usize, usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(rel) = p[i..].find("<w:t") {
        let start = i + rel;
        let after = p.as_bytes().get(start + 4).copied();
        let Some(tag_end) = p[start..].find('>').map(|n| start + n) else { break };
        i = tag_end + 1;
        if !matches!(after, Some(b'>' | b' ')) || p.as_bytes()[tag_end - 1] == b'/' {
            continue;
        }
        let Some(close) = p[i..].find("</w:t>").map(|n| i + n) else { break };
        out.push((start, i, close, close + 6));
        i = close + 6;
    }
    out
}

fn text_of(p: &str) -> String {
    text_runs(p).iter().map(|&(_, a, b, _)| unescape(&p[a..b])).collect()
}

fn is_heading(p: &str) -> bool {
    let Some(at) = p.find("<w:pStyle") else { return false };
    let tag = &p[at..p[at..].find('>').map_or(p.len(), |n| at + n)];
    let l = tag.to_ascii_lowercase();
    l.contains("val=\"heading") || l.contains("val=\"title") || l.contains("val=\"subtitle")
}

fn rewrite_xml(xml: &str, f: impl Fn(&str) -> (String, usize)) -> (String, DocxStats) {
    let mut out = String::with_capacity(xml.len());
    let mut stats = DocxStats::default();
    let mut last = 0;
    for (s, e) in paragraph_ranges(xml) {
        let p = &xml[s..e];
        let runs = text_runs(p);
        let text = text_of(p);
        if text.trim().is_empty() {
            continue;
        }
        stats.paragraphs += 1;
        if is_heading(p) || KEEP_AS_IS.iter().any(|m| p.contains(m)) {
            stats.skipped += 1;
            continue;
        }
        let (new_text, n) = f(&text);
        if n == 0 || new_text == text {
            continue;
        }
        stats.changes += n;
        out.push_str(&xml[last..s]);
        let mut at = 0;
        for (k, &(tag, a, b, end)) in runs.iter().enumerate() {
            out.push_str(&p[at..tag]);
            if k == 0 {
                out.push_str("<w:t xml:space=\"preserve\">");
                out.push_str(&escape(&new_text));
                out.push_str("</w:t>");
            } else {
                out.push_str("<w:t></w:t>");
            }
            let _ = (a, b);
            at = end;
        }
        out.push_str(&p[at..]);
        last = e;
    }
    out.push_str(&xml[last..]);
    (out, stats)
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(semi) = rest.find(';').filter(|&n| n <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..semi];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => ent
                .strip_prefix("#x")
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir() -> std::path::PathBuf {
        let n = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("azaro_polish_docx_{n}"));
        fs::create_dir_all(&d).unwrap();
        d
    }

    const BODY: &str = "<w:document xmlns:w=\"x\"><w:body>\
        <w:p><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr><w:r><w:t>It is important to note</w:t></w:r></w:p>\
        <w:p><w:pPr><w:pStyle w:val=\"ListBullet\"/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t>We cannot </w:t></w:r><w:r><w:t>utilize this &amp; that.</w:t></w:r></w:p>\
        <w:p><w:hyperlink r:id=\"rId9\"><w:r><w:t>We cannot utilize the link.</w:t></w:r></w:hyperlink></w:p>\
        <w:p/></w:body></w:document>";

    fn sample(dir: &Path) -> std::path::PathBuf {
        let entries = [
            zip::new_entry("[Content_Types].xml", b"<Types/>"),
            zip::new_entry("word/styles.xml", b"<styles-stay-as-is/>"),
            zip::new_entry(DOC_PART, BODY.as_bytes()),
        ];
        let p = dir.join("in.docx");
        fs::write(&p, zip::write_zip(&entries)).unwrap();
        p
    }

    fn fake_polish(t: &str) -> (String, usize) {
        let new = t.replace("cannot", "can't").replace("utilize", "use");
        let n = usize::from(new != t);
        (new, n)
    }

    #[test]
    fn reads_paragraph_text_and_unescapes() {
        let dir = temp_dir();
        let text = read_text(&sample(&dir)).unwrap();
        assert_eq!(
            text,
            "It is important to note\n\nWe cannot utilize this & that.\n\nWe cannot utilize the link."
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn polish_rewrites_plain_paragraphs_and_keeps_the_rest() {
        let dir = temp_dir();
        let input = sample(&dir);
        let out = dir.join("out.docx");
        let stats = polish(&input, &out, fake_polish).unwrap();
        assert_eq!(stats, DocxStats { changes: 1, paragraphs: 3, skipped: 2 });

        let back = read_text(&out).unwrap();
        assert!(back.contains("We can't use this & that."));
        // heading and hyperlink paragraphs are untouched
        assert!(back.contains("It is important to note"));
        assert!(back.contains("We cannot utilize the link."));

        let entries = zip::read_zip(&fs::read(&out).unwrap()).unwrap();
        let styles = entries.iter().find(|e| e.name == "word/styles.xml").unwrap();
        assert_eq!(zip::inflate(styles, 1000).unwrap(), b"<styles-stay-as-is/>");
        let xml = String::from_utf8(zip::inflate(entries.iter().find(|e| e.name == DOC_PART).unwrap(), 10_000).unwrap()).unwrap();
        assert!(xml.contains("ListBullet"));
        assert!(!fs::read(&input).unwrap().is_empty());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn plain_docx_round_trips_and_input_is_protected() {
        let dir = temp_dir();
        let src = dir.join("a.pdf");
        fs::write(&src, b"%PDF").unwrap();
        let out = dir.join("a.polished.docx");
        write_plain(&src, &out, "First line\nsame para & more.\n\nSecond para.").unwrap();
        assert_eq!(read_text(&out).unwrap(), "First line same para & more.\n\nSecond para.");
        assert!(write_plain(&src, &src, "x").unwrap_err().contains("refusing to overwrite"));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn unescape_handles_numeric_entities() {
        assert_eq!(unescape("a&#65;&#x42;&lt;&bogus; &"), "aAB<&bogus; &");
    }
}
