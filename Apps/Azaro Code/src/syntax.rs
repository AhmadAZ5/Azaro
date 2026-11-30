//! Code colours from tree-sitter grammars kept as DLLs in `grammars/`, loaded the first time a
//! file of that language opens.

use ropey::Rope;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;
use tree_sitter::{InputEdit, Language, Parser, Query, QueryCursor, StreamingIterator, Tree};
use tree_sitter_language::LanguageFn;

use crate::draw::{BLUE, FG, GREEN, GREY, MAGENTA, MUTED, AQUA, YELLOW};

/// File endings to grammar names. A new language is a row here plus a feature in grammar/Cargo.toml.
const LANGUAGES: &[(&str, &[&str])] = &[
    ("rust", &["rs"]),
    ("python", &["py", "pyi", "pyw"]),
    ("javascript", &["js", "mjs", "cjs", "jsx"]),
];

pub fn language_of(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    LANGUAGES.iter().find(|(_, exts)| exts.contains(&ext.as_str())).map(|(name, _)| *name)
}

/// A grammar name from a code fence tag like `rust`, `rs`, `py` or `rust,ignore`.
pub fn language_named(tag: &str) -> Option<&'static str> {
    let t = tag.split([',', ' ', '{']).next()?.to_ascii_lowercase();
    LANGUAGES.iter().find(|(n, exts)| *n == t || exts.contains(&t.as_str())).map(|(n, _)| *n)
}

/// Colours of a standalone snippet, for code blocks inside markdown.
pub fn colour_text(grammar: Rc<Grammar>, text: &str) -> Vec<u32> {
    let rope = Rope::from_str(text);
    match Syntax::new(grammar, &rope) {
        Some(mut s) => s.colours(&rope, 0..rope.len_bytes()),
        None => vec![FG; text.len()],
    }
}

/// tree-sitter's shared capture names to Azaro palette colours. The longest known prefix wins,
/// so `function.method` uses `function` and `variable.builtin` keeps its own colour.
fn colour_of(capture: &str) -> u32 {
    let mut name = capture;
    loop {
        let c = match name {
            "comment" => Some(GREY),
            "keyword" | "conditional" | "repeat" | "include" | "storageclass" | "exception" => Some(YELLOW),
            "function" | "method" | "constructor" | "function.macro" => Some(AQUA),
            "type" | "namespace" | "module" | "tag" => Some(BLUE),
            "string" | "character" | "escape" | "string.special" => Some(GREEN),
            "number" | "float" | "boolean" | "constant" | "variable.builtin" | "label" => Some(MAGENTA),
            "operator" | "punctuation" | "attribute" | "embedded" => Some(MUTED),
            "variable" | "property" | "field" | "parameter" => Some(FG),
            _ => None,
        };
        match (c, name.rfind('.')) {
            (Some(c), _) => return c,
            (None, Some(i)) => name = &name[..i],
            (None, None) => return FG,
        }
    }
}

pub struct Grammar {
    language: Language,
    query: Query,
    /// Colour per capture index of `query`.
    colours: Vec<u32>,
}

#[derive(Default)]
pub struct Grammars {
    loaded: HashMap<&'static str, Option<Rc<Grammar>>>,
    /// Why the last grammar failed to load, shown in the status bar.
    pub warning: Option<String>,
}

/// `grammars/` next to the exe, as shipped. A dev build falls back to this crate's dist folder.
fn grammar_dir() -> PathBuf {
    let shipped = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.join("grammars")));
    shipped.filter(|d| d.is_dir()).unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("dist/grammars"))
}

impl Grammars {
    pub fn get(&mut self, name: &'static str) -> Option<Rc<Grammar>> {
        if !self.loaded.contains_key(name) {
            let g = load(name).map_err(|e| self.warning = Some(format!("no colours for {name}: {e}"))).ok();
            self.loaded.insert(name, g.map(Rc::new));
        }
        self.loaded[name].clone()
    }
}

fn load(name: &str) -> Result<Grammar, String> {
    let path = grammar_dir().join(format!("{name}.{}", std::env::consts::DLL_EXTENSION));
    let lib = unsafe { libloading::Library::new(&path) }.map_err(|e| format!("{}: {e}", path.display()))?;
    let (language, highlights) = unsafe {
        let lang = lib.get::<unsafe extern "C" fn() -> *const ()>(b"azaro_language").map_err(|e| e.to_string())?;
        let hl = lib.get::<unsafe extern "C" fn(*mut usize) -> *const u8>(b"azaro_highlights").map_err(|e| e.to_string())?;
        let mut len = 0;
        let ptr = hl(&mut len);
        let text = std::str::from_utf8(std::slice::from_raw_parts(ptr, len)).map_err(|e| e.to_string())?.to_owned();
        (Language::new(LanguageFn::from_raw(*lang)), text)
    };
    // the Language points into the DLL's tables, so the DLL stays loaded for the life of the app
    std::mem::forget(lib);
    let abi = language.abi_version();
    if !(tree_sitter::MIN_COMPATIBLE_LANGUAGE_VERSION..=tree_sitter::LANGUAGE_VERSION).contains(&abi) {
        return Err(format!("grammar built for tree-sitter ABI {abi}, this editor reads {}", tree_sitter::LANGUAGE_VERSION));
    }
    let query = Query::new(&language, &highlights).map_err(|e| e.to_string())?;
    let colours = query.capture_names().iter().map(|n| colour_of(n)).collect();
    Ok(Grammar { language, query, colours })
}

/// Rope text handed to tree-sitter chunk by chunk, so the file is never copied into one string.
fn read_at(rope: &Rope, byte: usize) -> &[u8] {
    if byte >= rope.len_bytes() {
        return &[];
    }
    let (chunk, start, _, _) = rope.chunk_at_byte(byte);
    &chunk.as_bytes()[byte - start..]
}

pub struct Syntax {
    grammar: Rc<Grammar>,
    parser: Parser,
    tree: Option<Tree>,
    cursor: QueryCursor,
    /// Time of the last parse, shown in the status bar.
    pub parse_ms: f64,
}

impl Syntax {
    pub fn new(grammar: Rc<Grammar>, rope: &Rope) -> Option<Syntax> {
        let mut parser = Parser::new();
        parser.set_language(&grammar.language).ok()?;
        let mut s = Syntax { grammar, parser, tree: None, cursor: QueryCursor::new(), parse_ms: 0.0 };
        s.reparse(rope);
        Some(s)
    }

    fn reparse(&mut self, rope: &Rope) {
        let t = Instant::now();
        self.tree = self.parser.parse_with_options(&mut |byte, _| read_at(rope, byte), self.tree.as_ref(), None);
        self.parse_ms = t.elapsed().as_secs_f64() * 1000.0;
    }

    /// Called after every change to the rope, with the edit the buffer returned.
    pub fn edit(&mut self, edit: &InputEdit, rope: &Rope) {
        if let Some(t) = self.tree.as_mut() {
            t.edit(edit);
        }
        self.reparse(rope);
    }

    /// Colour of every byte in `range`, the lines on screen. Only that range gets queried, so
    /// the cost doesn't grow with the file.
    pub fn colours(&mut self, rope: &Rope, range: Range<usize>) -> Vec<u32> {
        let mut out = vec![FG; range.len()];
        let Some(tree) = self.tree.as_ref() else { return out };
        let g = &self.grammar;
        self.cursor.set_byte_range(range.clone());
        let text = |n: tree_sitter::Node| rope.byte_slice(n.byte_range()).chunks().map(str::as_bytes);
        let mut caps = self.cursor.captures(&g.query, tree.root_node(), text);
        // the same node matched by two patterns keeps the first, the way highlights.scm is written;
        // a smaller node inside a bigger one paints over it
        let mut painted = HashSet::new();
        while let Some((m, i)) = caps.next() {
            let cap = m.captures[*i];
            let r = cap.node.byte_range();
            if !painted.insert((r.start, r.end)) {
                continue;
            }
            let (s, e) = (r.start.max(range.start) - range.start, r.end.min(range.end).saturating_sub(range.start));
            if s < e {
                out[s..e].fill(g.colours[cap.index as usize]);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_names_fall_back_to_their_family() {
        assert_eq!(colour_of("function.method.call"), AQUA);
        assert_eq!(colour_of("variable.builtin"), MAGENTA);
        assert_eq!(colour_of("variable.parameter"), FG);
        assert_eq!(colour_of("something.unknown"), FG);
    }

    #[test]
    fn rust_grammar_dll_colours_a_keyword_and_a_string() {
        let Some(g) = Grammars::default().get("rust") else {
            return eprintln!("skipped: run ./build-grammars.sh first");
        };
        let mut rope = Rope::from_str("fn main() { let s = \"hi\"; }\n");
        let mut s = Syntax::new(g, &rope).unwrap();
        let c = s.colours(&rope, 0..rope.len_bytes());
        assert_eq!(c[0], YELLOW, "fn");
        assert_eq!(c[21], GREEN, "inside the string");
        // typing goes through edit + reparse and the colours follow
        let at = rope.byte_to_char(0);
        rope.insert(at, "pub ");
        s.edit(&InputEdit {
            start_byte: 0, old_end_byte: 0, new_end_byte: 4,
            start_position: tree_sitter::Point::new(0, 0), old_end_position: tree_sitter::Point::new(0, 0), new_end_position: tree_sitter::Point::new(0, 4),
        }, &rope);
        assert_eq!(s.colours(&rope, 0..rope.len_bytes())[0], YELLOW, "pub");
    }
}
