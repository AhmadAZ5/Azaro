use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

/// Cap input files at 50 MB so malformed or huge files never exhaust memory.
pub const MAX_FILE_BYTES: u64 = 50 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Docx,
    Pdf,
}

/// Which supported format a path is, judged by its extension.
pub fn kind_of(path: &Path) -> Result<Kind, String> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    match ext.to_ascii_lowercase().as_str() {
        "" | "txt" | "md" => Ok(Kind::Text),
        "docx" => Ok(Kind::Docx),
        "pdf" => Ok(Kind::Pdf),
        _ => Err(format!(
            "'{}': unsupported file type '.{ext}'; supported types are .txt, .md, .docx and .pdf",
            path.display()
        )),
    }
}

/// Validates a file picked or dropped in the desktop window. Unlike the CLI's `kind_of`,
/// files without an extension are rejected so accidental binaries or config files stay out.
pub fn check_gui_input(path: &Path) -> Result<u64, String> {
    let meta = fs::metadata(path).map_err(|e| format!("cannot read '{}': {e}", path.display()))?;
    if meta.is_dir() {
        return Err(format!("'{}' is a folder, not a file", path.display()));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(ext.as_str(), "txt" | "md" | "docx" | "pdf") {
        let shown = if ext.is_empty() {
            "no extension".to_owned()
        } else {
            format!("'.{ext}'")
        };
        return Err(format!(
            "'{}': unsupported file type ({shown}); use .txt, .md, .docx or .pdf",
            path.display()
        ));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!(
            "'{}' is {} MB, which exceeds the 50 MB limit",
            path.display(),
            meta.len() / (1024 * 1024)
        ));
    }
    Ok(meta.len())
}

/// Reads the text of a `.txt`, `.md`, `.docx` or `.pdf` file.
pub fn read_any(path: &Path) -> Result<String, String> {
    match kind_of(path)? {
        Kind::Text => read_text_file(path),
        Kind::Docx => crate::docx::read_text(path),
        Kind::Pdf => crate::pdf::extract_text(path),
    }
}

/// Reads a UTF-8 `.txt` or `.md` file up to `MAX_FILE_BYTES`, rejecting binary or oversized files.
pub fn read_text_file(path: &Path) -> Result<String, String> {
    let meta = fs::metadata(path).map_err(|e| format!("cannot read '{}': {e}", path.display()))?;
    if meta.is_dir() {
        return Err(format!("'{}' is a folder, not a file", path.display()));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!(
            "'{}' is {} bytes, which exceeds the 50 MB limit",
            path.display(),
            meta.len()
        ));
    }
    check_extension(path)?;

    let file = File::open(path).map_err(|e| format!("cannot open '{}': {e}", path.display()))?;
    // Read one byte past the cap so a growing file cannot bypass the limit.
    let mut bytes = Vec::with_capacity(meta.len().min(MAX_FILE_BYTES) as usize);
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("cannot read '{}': {e}", path.display()))?;

    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(format!(
            "'{}' exceeds the 50 MB limit",
            path.display()
        ));
    }

    validate_utf8_text(path, &bytes)
}

fn check_extension(path: &Path) -> Result<(), String> {
    match kind_of(path)? {
        Kind::Text => Ok(()),
        _ => Err(format!("'{}' is not a plain text file", path.display())),
    }
}

/// Rejects NUL bytes, binary control characters, non-UTF-8 sequences, and empty text.
pub fn validate_utf8_text(path: &Path, bytes: &[u8]) -> Result<String, String> {
    if bytes.contains(&0)
        || bytes
            .iter()
            .any(|&b| (b < 0x20 && !matches!(b, b'\n' | b'\r' | b'\t')) || b == 0x7f)
    {
        return Err(format!(
            "'{}' appears to be a binary file; only plain UTF-8 text is supported",
            path.display()
        ));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| {
        format!(
            "'{}' is not valid UTF-8 text (binary or unsupported encoding)",
            path.display()
        )
    })?;
    if text.trim().is_empty() {
        return Err(format!("'{}' has no text to process", path.display()));
    }
    Ok(text.to_owned())
}

/// Builds a safe output path (`name.polished.ext`) and refuses any path that matches `input`.
pub fn resolve_output_path(input: &Path, explicit_out: Option<&Path>) -> Result<PathBuf, String> {
    let out = match explicit_out {
        Some(p) => p.to_path_buf(),
        None => default_polished_path(input)?,
    };
    if paths_match(input, &out) {
        return Err(format!(
            "refusing to overwrite input file '{}'; choose a different output path",
            input.display()
        ));
    }
    Ok(out)
}

pub fn default_polished_path(input: &Path) -> Result<PathBuf, String> {
    let file_name = input
        .file_name()
        .ok_or_else(|| format!("invalid input path '{}'", input.display()))?;
    let name = match (
        input.file_stem().and_then(|s| s.to_str()),
        input.extension().and_then(|e| e.to_str()),
    ) {
        // a PDF cannot be edited in place, so its polished copy is a Word file
        (Some(stem), Some(ext)) if ext.eq_ignore_ascii_case("pdf") => format!("{stem}.polished.docx"),
        (Some(stem), Some(ext)) => format!("{stem}.polished.{ext}"),
        _ => format!("{}.polished", file_name.to_string_lossy()),
    };
    Ok(match input.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(name),
        _ => PathBuf::from(name),
    })
}

/// Returns the default polished path if unused, otherwise `name.polished 2.ext`, `3`, etc.
/// Used by the desktop window so polishing twice never overwrites an earlier polished copy.
pub fn next_free_polished_path(input: &Path) -> Result<PathBuf, String> {
    let first = default_polished_path(input)?;
    if !first.exists() && !paths_match(input, &first) {
        return Ok(first);
    }
    let parent = input.parent().filter(|p| !p.as_os_str().is_empty());
    let ext = input.extension().and_then(|e| e.to_str()).unwrap_or("");
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| format!("invalid input path '{}'", input.display()))?;
    let out_ext = if ext.eq_ignore_ascii_case("pdf") {
        "docx"
    } else {
        ext
    };
    for n in 2..10_000usize {
        let name = if out_ext.is_empty() {
            format!("{stem}.polished {n}")
        } else {
            format!("{stem}.polished {n}.{out_ext}")
        };
        let cand = match parent {
            Some(p) => p.join(name),
            None => PathBuf::from(name),
        };
        if !cand.exists() && !paths_match(input, &cand) {
            return Ok(cand);
        }
    }
    Err(format!(
        "could not find a free output name beside '{}'",
        input.display()
    ))
}

/// Writes output text while enforcing the non-overwrite guard.
pub fn write_output(input: &Path, output: &Path, content: &str) -> Result<(), String> {
    if paths_match(input, output) {
        return Err(format!(
            "refusing to overwrite input file '{}'",
            input.display()
        ));
    }
    fs::write(output, content).map_err(|e| format!("cannot write '{}': {e}", output.display()))
}

/// Writes output bytes while enforcing the non-overwrite guard.
pub fn write_output_bytes(input: &Path, output: &Path, content: &[u8]) -> Result<(), String> {
    if paths_match(input, output) {
        return Err(format!(
            "refusing to overwrite input file '{}'",
            input.display()
        ));
    }
    fs::write(output, content).map_err(|e| format!("cannot write '{}': {e}", output.display()))
}

fn paths_match(a: &Path, b: &Path) -> bool {
    if let (Ok(ca), Ok(cb)) = (fs::canonicalize(a), fs::canonicalize(b)) {
        return ca == cb;
    }
    normalize_path(a) == normalize_path(b)
}

fn normalize_path(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let mut out = PathBuf::new();
    for comp in abs.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    #[cfg(windows)]
    {
        PathBuf::from(out.to_string_lossy().to_ascii_lowercase())
    }
    #[cfg(not(windows))]
    {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("azaro_polish_{label}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn default_path_adds_polished_suffix() {
        assert_eq!(
            default_polished_path(Path::new("notes/draft.md")).unwrap(),
            PathBuf::from("notes/draft.polished.md")
        );
        assert_eq!(
            default_polished_path(Path::new("essay.txt")).unwrap(),
            PathBuf::from("essay.polished.txt")
        );
        assert_eq!(
            default_polished_path(Path::new("plain")).unwrap(),
            PathBuf::from("plain.polished")
        );
    }

    #[test]
    fn refuses_to_overwrite_input_path() {
        let dir = temp_dir("no_overwrite");
        let input = dir.join("sample.txt");
        fs::write(&input, "Hello world.").unwrap();

        let err = resolve_output_path(&input, Some(&input)).unwrap_err();
        assert!(err.contains("refusing to overwrite"));

        // Relative path to the same file must also be rejected.
        let same = dir.join(".").join("sample.txt");
        let err = write_output(&input, &same, "changed").unwrap_err();
        assert!(err.contains("refusing to overwrite"));
        assert_eq!(fs::read_to_string(&input).unwrap(), "Hello world.");

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rejects_binary_and_non_utf8_files() {
        let dir = temp_dir("binary");
        let nul_file = dir.join("bad.txt");
        fs::write(&nul_file, b"hello\0world").unwrap();
        let err = read_text_file(&nul_file).unwrap_err();
        assert!(err.contains("binary"));

        let bad_utf8 = dir.join("latin.md");
        fs::write(&bad_utf8, [0xff, 0xfe, 0x41, 0x42]).unwrap();
        let err = read_text_file(&bad_utf8).unwrap_err();
        assert!(err.contains("UTF-8"));

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rejects_oversized_file() {
        let dir = temp_dir("oversized");
        let big = dir.join("big.txt");
        let file = File::create(&big).unwrap();
        file.set_len(MAX_FILE_BYTES + 1).unwrap();

        let err = read_text_file(&big).unwrap_err();
        assert!(err.contains("50 MB"));

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rejects_unsupported_extensions_and_routes_known_ones() {
        let dir = temp_dir("ext");
        let xlsx = dir.join("sheet.xlsx");
        fs::write(&xlsx, b"nope").unwrap();
        let err = read_any(&xlsx).unwrap_err();
        assert!(err.contains("unsupported"));

        assert_eq!(kind_of(Path::new("a.DOCX")).unwrap(), Kind::Docx);
        assert_eq!(kind_of(Path::new("a.pdf")).unwrap(), Kind::Pdf);
        assert_eq!(kind_of(Path::new("a.md")).unwrap(), Kind::Text);

        // fake containers fail cleanly instead of being read as text
        let docx = dir.join("paper.docx");
        fs::write(&docx, b"not really a docx").unwrap();
        assert!(read_any(&docx).unwrap_err().contains("docx"));
        let pdf = dir.join("paper.pdf");
        fs::write(&pdf, b"%PDF-1.4").unwrap();
        assert!(read_any(&pdf).is_err());

        assert_eq!(
            default_polished_path(Path::new("dir/paper.pdf")).unwrap(),
            PathBuf::from("dir/paper.polished.docx")
        );

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn gui_input_rejects_no_extension_folders_other_types_and_oversized() {
        let dir = temp_dir("gui_input");
        let no_ext = dir.join("README");
        fs::write(&no_ext, b"hello").unwrap();
        assert!(check_gui_input(&no_ext).unwrap_err().contains("no extension"));

        assert!(check_gui_input(&dir).unwrap_err().contains("folder"));

        let csv = dir.join("data.csv");
        fs::write(&csv, b"a,b\n1,2\n").unwrap();
        assert!(check_gui_input(&csv).unwrap_err().contains("unsupported"));

        let big = dir.join("big.md");
        File::create(&big).unwrap().set_len(MAX_FILE_BYTES + 1).unwrap();
        assert!(check_gui_input(&big).unwrap_err().contains("50 MB"));

        let ok_txt = dir.join("notes.TXT");
        fs::write(&ok_txt, b"hello world").unwrap();
        assert_eq!(check_gui_input(&ok_txt).unwrap(), 11);

        let missing = dir.join("nope.docx");
        assert!(check_gui_input(&missing).unwrap_err().contains("cannot read"));

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn next_free_polished_path_increments_without_overwriting() {
        let dir = temp_dir("next_free");
        let input = dir.join("essay.md");
        fs::write(&input, "draft").unwrap();

        let p1 = next_free_polished_path(&input).unwrap();
        assert_eq!(p1, dir.join("essay.polished.md"));
        fs::write(&p1, "first").unwrap();

        let p2 = next_free_polished_path(&input).unwrap();
        assert_eq!(p2, dir.join("essay.polished 2.md"));
        fs::write(&p2, "second").unwrap();

        let p3 = next_free_polished_path(&input).unwrap();
        assert_eq!(p3, dir.join("essay.polished 3.md"));

        let pdf = dir.join("paper.pdf");
        fs::write(&pdf, "%PDF-1.4").unwrap();
        let pdf1 = next_free_polished_path(&pdf).unwrap();
        assert_eq!(pdf1, dir.join("paper.polished.docx"));
        fs::write(&pdf1, "docx").unwrap();
        assert_eq!(
            next_free_polished_path(&pdf).unwrap(),
            dir.join("paper.polished 2.docx")
        );

        fs::remove_dir_all(&dir).ok();
    }
}
