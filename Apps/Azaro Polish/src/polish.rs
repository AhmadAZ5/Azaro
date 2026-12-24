use std::path::{Path, PathBuf};

use crate::check::{CheckReport, check_text};
use crate::docx;
use crate::io::{Kind, kind_of, read_any, resolve_output_path, write_output};
use crate::llm::{Backend, Llm, LlmStats, Style};
use crate::rewrite::polish_text;

/// `--ai local|cloud` with its optional `--model` and `--style`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiOpts {
    pub backend: Backend,
    pub model: Option<String>,
    pub style: Style,
}

pub struct Polished {
    pub changes: usize,
    /// text of the polished file, for the after score
    pub text: String,
    pub note: String,
    pub llm_stats: Option<LlmStats>,
    pub llm_error: Option<String>,
}

pub struct PolishReport {
    pub input: PathBuf,
    pub output: PathBuf,
    pub changes: usize,
    pub note: String,
    pub before: CheckReport,
    pub after: CheckReport,
    pub llm_stats: Option<LlmStats>,
    pub llm_error: Option<String>,
}

/// Polishes `input` into `out`: text and markdown stay in their format, Word keeps its
/// styles, and a PDF becomes a Word file (or text when `out` ends in .txt or .md).
pub fn polish_file(input: &Path, out: &Path, ai: Option<AiOpts>) -> Result<Polished, String> {
    let llm = match ai {
        Some(a) => Some(Llm::new(a.backend, a.model, a.style)?),
        None => None,
    };
    // the rule pass alone, or the model pass on top of it
    let rewrite = |text: &str| -> (String, usize) {
        match &llm {
            Some(l) => l.rewrite_text(text),
            None => {
                let r = polish_text(text);
                (r.text, r.changes)
            }
        }
    };
    let out_ext = out
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match kind_of(input)? {
        Kind::Text => {
            let (text, changes) = rewrite(&read_any(input)?);
            write_output(input, out, &text)?;
            let (llm_stats, llm_error, note) = finish_llm_note(llm.as_ref(), String::new());
            Ok(Polished {
                changes,
                text,
                note,
                llm_stats,
                llm_error,
            })
        }
        Kind::Docx => {
            if out_ext != "docx" {
                return Err("a .docx input needs a .docx output path".to_owned());
            }
            let stats = docx::polish(input, out, |p| match &llm {
                Some(l) => l.rewrite_paragraph(p),
                None => {
                    let r = polish_text(p);
                    (r.text, r.changes)
                }
            })?;
            let mut note = format!("\nParagraphs: {}", stats.paragraphs);
            if stats.skipped > 0 {
                note.push_str(&format!(
                    " ({} left as they were: headings, links, fields, notes or tracked changes)",
                    stats.skipped
                ));
            }
            let (llm_stats, llm_error, note) = finish_llm_note(llm.as_ref(), note);
            Ok(Polished {
                changes: stats.changes,
                text: docx::read_text(out)?,
                note,
                llm_stats,
                llm_error,
            })
        }
        Kind::Pdf => {
            let (text, changes) = rewrite(&read_any(input)?);
            match out_ext.as_str() {
                "docx" => docx::write_plain(input, out, &text)?,
                "txt" | "md" => write_output(input, out, &text)?,
                _ => return Err("a .pdf input writes a .docx, .md or .txt output".to_owned()),
            }
            let base_note = "\nPDF text only: layout and images are not carried over".to_owned();
            let (llm_stats, llm_error, note) = finish_llm_note(llm.as_ref(), base_note);
            Ok(Polished {
                changes,
                text,
                note,
                llm_stats,
                llm_error,
            })
        }
    }
}

/// Checks `input`, polishes it into `out` (never overwriting `input`), and checks the output.
pub fn polish_with_report(
    input: &Path,
    explicit_out: Option<&Path>,
    ai: Option<AiOpts>,
) -> Result<PolishReport, String> {
    let before = check_text(&read_any(input)?);
    let output = resolve_output_path(input, explicit_out)?;
    let done = polish_file(input, &output, ai)?;
    let after = check_text(&done.text);
    Ok(PolishReport {
        input: input.to_path_buf(),
        output,
        changes: done.changes,
        note: done.note,
        before,
        after,
        llm_stats: done.llm_stats,
        llm_error: done.llm_error,
    })
}

fn finish_llm_note(llm: Option<&Llm>, mut note: String) -> (Option<LlmStats>, Option<String>, String) {
    let Some(l) = llm else {
        return (None, None, note);
    };
    let stats = l.stats();
    let err = l.last_error();
    note.push('\n');
    note.push_str(&stats.summary());
    if stats.rewritten == 0 && stats.failed > 0 {
        if let Some(ref e) = err {
            note.push_str(&format!(" ({e})"));
        }
    }
    (Some(stats), err, note)
}
