//! Directory reading, natural sorting, filtering, lazy sidebar tree, and formatting.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FileKind {
    Dir,
    Image,
    Doc,
    Code,
    Archive,
    Exe,
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortKey {
    Name,
    Modified,
    Kind,
    Size,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size: u64,
    pub modified: i64,
    pub ext: String,
    pub kind: FileKind,
    pub hidden: bool,
}

pub fn classify_ext(ext: &str) -> FileKind {
    match ext {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "ico" | "svg" => FileKind::Image,
        "pdf" | "md" | "markdown" | "txt" | "html" | "htm" | "docx" | "rtf" | "csv" => FileKind::Doc,
        "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "c" | "cpp" | "h" | "hpp" | "java" | "cs" | "go" | "dart"
        | "json" | "toml" | "yaml" | "yml" | "css" | "sql" | "sh" | "ps1" | "bat" | "ipynb" => FileKind::Code,
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" => FileKind::Archive,
        "exe" | "msi" | "dll" | "so" | "appimage" => FileKind::Exe,
        _ => FileKind::Other,
    }
}

pub fn kind_label(e: &Entry) -> String {
    if e.is_dir {
        "Folder".into()
    } else if e.ext.is_empty() {
        "File".into()
    } else {
        e.ext.to_ascii_uppercase()
    }
}

pub fn read_dir(dir: &Path, show_hidden: bool) -> Result<Vec<Entry>, String> {
    let iter = std::fs::read_dir(dir).map_err(|e| format!("Cannot open {}: {e}", dir.display()))?;
    let mut out = Vec::new();
    for item in iter {
        let Ok(de) = item else { continue };
        let path = de.path();
        let name = de.file_name().to_string_lossy().into_owned();
        let meta = de.metadata().ok();
        let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or_else(|| de.file_type().is_ok_and(|t| t.is_dir()));
        let hidden = is_hidden(&name, meta.as_ref());
        if !show_hidden && hidden {
            continue;
        }
        let size = if is_dir { 0 } else { meta.as_ref().map_or(0, |m| m.len()) };
        let modified = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs() as i64);
        let ext = if is_dir {
            String::new()
        } else {
            path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase()
        };
        let kind = if is_dir { FileKind::Dir } else { classify_ext(&ext) };
        out.push(Entry { name, path, is_dir, size, modified, ext, kind, hidden });
    }
    Ok(out)
}

fn is_hidden(name: &str, meta: Option<&std::fs::Metadata>) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if let Some(m) = meta {
            if m.file_attributes() & 0x2 != 0 {
                return true;
            }
        }
    }
    #[cfg(not(windows))]
    let _ = meta;
    name.starts_with('.')
}

pub fn sort_entries(entries: &mut [Entry], key: SortKey, asc: bool) {
    entries.sort_by(|a, b| {
        // Folders always stay grouped before files.
        match (a.is_dir, b.is_dir) {
            (true, false) => return Ordering::Less,
            (false, true) => return Ordering::Greater,
            _ => {}
        }
        let ord = match key {
            SortKey::Name => natural_cmp(&a.name, &b.name),
            SortKey::Size => a.size.cmp(&b.size).then_with(|| natural_cmp(&a.name, &b.name)),
            SortKey::Modified => a.modified.cmp(&b.modified).then_with(|| natural_cmp(&a.name, &b.name)),
            SortKey::Kind => a.ext.cmp(&b.ext).then_with(|| natural_cmp(&a.name, &b.name)),
        };
        if asc { ord } else { ord.reverse() }
    });
}

/// Natural case-insensitive comparison: "file2.png" comes before "file10.png".
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (ab, bb) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < ab.len() && j < bb.len() {
        if ab[i].is_ascii_digit() && bb[j].is_ascii_digit() {
            let (mut ei, mut ej) = (i, j);
            while ei < ab.len() && ab[ei].is_ascii_digit() {
                ei += 1;
            }
            while ej < bb.len() && bb[ej].is_ascii_digit() {
                ej += 1;
            }
            let sa = trim_zeros(&ab[i..ei]);
            let sb = trim_zeros(&bb[j..ej]);
            match sa.len().cmp(&sb.len()).then_with(|| sa.cmp(sb)) {
                Ordering::Equal => {
                    // Prefer fewer leading zeros when numeric values tie.
                    let ord = (ei - i).cmp(&(ej - j));
                    if ord != Ordering::Equal {
                        return ord;
                    }
                }
                non_eq => return non_eq,
            }
            i = ei;
            j = ej;
        } else {
            let ca = ab[i].to_ascii_lowercase();
            let cb = bb[j].to_ascii_lowercase();
            if ca != cb {
                return ca.cmp(&cb);
            }
            i += 1;
            j += 1;
        }
    }
    ab.len().cmp(&bb.len())
}

fn trim_zeros(s: &[u8]) -> &[u8] {
    let k = s.iter().position(|&c| c != b'0').unwrap_or(s.len());
    &s[k..]
}

pub fn filter_entries(entries: &[Entry], query: &str) -> Vec<usize> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return (0..entries.len()).collect();
    }
    let terms: Vec<&str> = q.split_whitespace().collect();
    entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let lower = e.name.to_ascii_lowercase();
            terms.iter().all(|t| lower.contains(t)).then_some(i)
        })
        .collect()
}

pub fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let kb = bytes as f64 / 1024.0;
    if kb < 1024.0 {
        return format!("{kb:.1} KB");
    }
    let mb = kb / 1024.0;
    if mb < 1024.0 {
        return format!("{mb:.1} MB");
    }
    format!("{:.2} GB", mb / 1024.0)
}

/// Formats UTC-adjusted local-friendly YYYY-MM-DD HH:MM without external date crates.
pub fn format_date(unix_secs: i64) -> String {
    if unix_secs <= 0 {
        return "-".into();
    }
    let days = unix_secs.div_euclid(86_400);
    let rem = unix_secs.rem_euclid(86_400);
    let (h, m) = (rem / 3600, (rem % 3600) / 60);
    let (y, mo, d) = civil_from_days(days);
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{m:02}")
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    (y + if m <= 2 { 1 } else { 0 }, m, d)
}

/// Lazy-loaded directory tree node for the sidebar.
#[derive(Clone, Debug)]
pub struct TreeNode {
    pub label: String,
    pub path: PathBuf,
    pub depth: usize,
    pub expanded: bool,
    pub loaded: bool,
    pub children: Vec<TreeNode>,
}

impl TreeNode {
    pub fn new(label: String, path: PathBuf, depth: usize) -> Self {
        Self { label, path, depth, expanded: false, loaded: false, children: Vec::new() }
    }

    pub fn load_children(&mut self, show_hidden: bool) {
        if self.loaded {
            return;
        }
        let mut kids = Vec::new();
        if let Ok(iter) = std::fs::read_dir(&self.path) {
            for item in iter.flatten() {
                let p = item.path();
                let meta = item.metadata().ok();
                let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or_else(|| item.file_type().is_ok_and(|t| t.is_dir()));
                if !is_dir {
                    continue;
                }
                let name = item.file_name().to_string_lossy().into_owned();
                if !show_hidden && is_hidden(&name, meta.as_ref()) {
                    continue;
                }
                kids.push(TreeNode::new(name, p, self.depth + 1));
            }
        }
        kids.sort_by(|a, b| natural_cmp(&a.label, &b.label));
        self.children = kids;
        self.loaded = true;
    }

    pub fn toggle(&mut self, show_hidden: bool) {
        if !self.expanded {
            self.load_children(show_hidden);
            self.expanded = true;
        } else {
            self.expanded = false;
        }
    }
}

pub fn flatten_tree<'a>(nodes: &'a [TreeNode], out: &mut Vec<&'a TreeNode>) {
    for n in nodes {
        out.push(n);
        if n.expanded {
            flatten_tree(&n.children, out);
        }
    }
}

pub fn toggle_tree_at(nodes: &mut [TreeNode], target: &Path, show_hidden: bool) -> bool {
    for n in nodes {
        if n.path == target {
            n.toggle(show_hidden);
            return true;
        }
        if n.expanded && toggle_tree_at(&mut n.children, target, show_hidden) {
            return true;
        }
    }
    false
}

/// Expands tree nodes along `target` when already rooted under one of `nodes`.
pub fn expand_tree_to(nodes: &mut [TreeNode], target: &Path, show_hidden: bool) {
    for n in nodes {
        if target.starts_with(&n.path) && target != n.path {
            n.load_children(show_hidden);
            n.expanded = true;
            expand_tree_to(&mut n.children, target, show_hidden);
            break;
        }
    }
}

/// Splits a path into clickable breadcrumb segments `(label, full_path)`.
pub fn breadcrumbs(path: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut acc = PathBuf::new();
    for comp in path.components() {
        use std::path::Component;
        match comp {
            Component::Prefix(p) => {
                acc.push(p.as_os_str());
                let lbl = p.as_os_str().to_string_lossy().into_owned();
                out.push((lbl, acc.clone()));
            }
            Component::RootDir => {
                acc.push(comp.as_os_str());
                if out.is_empty() {
                    out.push(("/".into(), acc.clone()));
                } else if let Some(last) = out.last_mut() {
                    last.0.push('\\');
                    last.1 = acc.clone();
                }
            }
            Component::Normal(s) => {
                acc.push(s);
                out.push((s.to_string_lossy().into_owned(), acc.clone()));
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order() {
        let mut names = vec!["img10.png", "img2.png", "img1.png", "Alpha.md", "beta.md"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(names, ["Alpha.md", "beta.md", "img1.png", "img2.png", "img10.png"]);
    }

    #[test]
    fn sizes_and_dates() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(2048), "2.0 KB");
        assert_eq!(format_size(5 * 1048576), "5.0 MB");
        assert_eq!(format_date(0), "-");
        assert_eq!(format_date(1_700_000_000), "2023-11-14 22:13");
    }

    #[test]
    fn filtering() {
        let mk = |name: &str, is_dir: bool| Entry {
            name: name.into(),
            path: PathBuf::from(name),
            is_dir,
            size: 0,
            modified: 0,
            ext: String::new(),
            kind: if is_dir { FileKind::Dir } else { FileKind::Other },
            hidden: false,
        };
        let list = vec![mk("diagram_v2.png", false), mk("notes.md", false), mk("Assets", true)];
        assert_eq!(filter_entries(&list, "v2 png"), [0]);
        assert_eq!(filter_entries(&list, ""), [0, 1, 2]);
    }

    #[test]
    fn crumbs_and_lazy_tree() {
        let crumbs = breadcrumbs(Path::new("D:\\AZ\\AZaro"));
        assert_eq!(crumbs.len(), 3);
        assert_eq!(crumbs[0].0, "D:\\");
        assert_eq!(crumbs[2].0, "AZaro");
        let dir = std::env::current_dir().unwrap();
        let entries = read_dir(&dir, true).unwrap();
        assert!(!entries.is_empty());
    }
}
