//! One tree-sitter grammar as its own DLL, so the editor exe stays small and an unused
//! language costs nothing. The DLL also carries its colour rules, one file per language.

#[cfg(feature = "rust")]
use tree_sitter_rust::{HIGHLIGHTS_QUERY as HIGHLIGHTS, LANGUAGE};
#[cfg(feature = "python")]
use tree_sitter_python::{HIGHLIGHTS_QUERY as HIGHLIGHTS, LANGUAGE};
#[cfg(feature = "javascript")]
use tree_sitter_javascript::{HIGHLIGHT_QUERY as HIGHLIGHTS, LANGUAGE};

/// The grammar's TSLanguage pointer, the same thing `LANGUAGE` builds inside a normal Rust build.
#[unsafe(no_mangle)]
pub extern "C" fn azaro_language() -> *const () {
    unsafe { LANGUAGE.into_raw()() }
}

/// The highlights.scm text, UTF-8, `len` bytes long.
#[unsafe(no_mangle)]
pub extern "C" fn azaro_highlights(len: *mut usize) -> *const u8 {
    unsafe { *len = HIGHLIGHTS.len() };
    HIGHLIGHTS.as_ptr()
}
