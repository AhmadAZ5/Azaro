//! Spike: what tree-sitter costs for the same files as giallo. `cargo run --release --example measure_treesitter -- <lang> <file>`

use std::time::Instant;
use tree_sitter::{InputEdit, Parser, Point};
use tree_sitter_highlight::{HighlightConfiguration, HighlightEvent, Highlighter};

#[path = "../src/mem.rs"]
mod colours;

const NAMES: [&str; 12] = ["keyword", "function", "type", "string", "comment", "number", "constant", "variable", "property", "operator", "punctuation", "attribute"];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (lang, path) = (args[0].as_str(), &args[1]);
    let text = std::fs::read_to_string(path).expect("read sample");
    println!("start                      {:6.1} MB", colours::private_mb());
    let (language, hl) = match lang {
        "rust" => (tree_sitter_rust::LANGUAGE, tree_sitter_rust::HIGHLIGHTS_QUERY),
        "python" => (tree_sitter_python::LANGUAGE, tree_sitter_python::HIGHLIGHTS_QUERY),
        "javascript" => (tree_sitter_javascript::LANGUAGE, tree_sitter_javascript::HIGHLIGHT_QUERY),
        "cpp" => (tree_sitter_cpp::LANGUAGE, tree_sitter_cpp::HIGHLIGHT_QUERY),
        _ => panic!("unknown language"),
    };
    let t = Instant::now();
    let mut cfg = HighlightConfiguration::new(language.into(), lang, hl, "", "").expect("query");
    cfg.configure(&NAMES);
    println!("query {:5} ms              {:6.1} MB", t.elapsed().as_millis(), colours::private_mb());

    let mut parser = Parser::new();
    parser.set_language(&language.into()).expect("language");
    let t = Instant::now();
    let mut tree = parser.parse(&text, None).expect("parse");
    println!("parse {:5} ms  {:5} lines  {:6.1} MB (tree kept)", t.elapsed().as_millis(), text.lines().count(), colours::private_mb());

    // one letter typed in the middle, the way an editor reparses on each key
    let mid = text.len() / 2;
    let mid = (mid..text.len()).find(|&i| text.is_char_boundary(i)).unwrap();
    let mut edited = text.clone();
    edited.insert(mid, ' ');
    let row = text[..mid].matches('\n').count();
    let col = mid - text[..mid].rfind('\n').map_or(0, |i| i + 1);
    tree.edit(&InputEdit {
        start_byte: mid, old_end_byte: mid, new_end_byte: mid + 1,
        start_position: Point::new(row, col), old_end_position: Point::new(row, col), new_end_position: Point::new(row, col + 1),
    });
    let t = Instant::now();
    let tree2 = parser.parse(&edited, Some(&tree)).expect("reparse");
    println!("reparse after a key {:5.2} ms      {:6.1} MB", t.elapsed().as_secs_f64() * 1000.0, colours::private_mb());

    let mut h = Highlighter::new();
    let t = Instant::now();
    let spans = h.highlight(&cfg, text.as_bytes(), None, |_| None).expect("highlight").filter(|e| matches!(e, Ok(HighlightEvent::HighlightStart(_)))).count();
    println!("highlight whole file {:5} ms  {spans} spans  {:6.1} MB", t.elapsed().as_millis(), colours::private_mb());
    drop((tree, tree2));
}
