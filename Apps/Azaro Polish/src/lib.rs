pub mod check;
pub mod detector;
pub mod docx;
pub mod evolve;
pub mod io;
pub mod llm;
pub mod pdf;
pub mod polish;
pub mod rewrite;
pub mod view;
pub mod vocab;
pub mod zip;

// Single-line what's new summary for 0.5.0, shown by --version and --help.
pub const NEWS: &str = "Your document as a page with AI and human highlights, judged by two local detector models.";

// Azaro Reader's PDF parser, included from its folder so Polish and Reader read PDFs the same way.
// These files are not edited here; `document` finds its siblings through `crate::`.
#[allow(dead_code, clippy::all)]
#[path = "../../Azaro Reader/src/object.rs"]
mod object;
#[allow(dead_code, clippy::all)]
#[path = "../../Azaro Reader/src/filter.rs"]
mod filter;
#[allow(dead_code, clippy::all)]
#[path = "../../Azaro Reader/src/document.rs"]
mod document;
