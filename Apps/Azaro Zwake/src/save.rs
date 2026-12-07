// /save and /undo: dated copies of the project in .zwake/saves/, plain folders you can open yourself
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::SystemTime;

const MARK: &str = ".zwake-save";
const MAX_FILES: usize = 20_000;
const MAX_BYTES: u64 = 500 << 20;
const KEEP: usize = 20;
const SKIP: [&str; 11] = [".git", "saves", ".zwake", "node_modules", "target", "build", "dist", ".dart_tool", ".venv", "venv", "__pycache__"];

fn text<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// Secrets are not worth a second copy on disk, and /undo must never unsay what the AIs told each other
fn private(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n == crate::store::CONNECTION || (n.starts_with(".env") && n != ".env.example"))
}

/// Every file under `root`, relative to it. Links are skipped, they can point anywhere
pub fn walk(root: &Path, from: &Path, found: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in fs::read_dir(root.join(from)).map_err(text)? {
        let entry = entry.map_err(text)?;
        let kind = entry.file_type().map_err(text)?;
        let inside = from.join(entry.file_name());
        if kind.is_dir() && !SKIP.iter().any(|s| entry.file_name() == *s) {
            walk(root, &inside, found)?;
        } else if kind.is_file() && !private(&inside) {
            found.push(inside);
        }
        if found.len() > MAX_FILES {
            return Err(format!("more than {MAX_FILES} files"));
        }
    }
    Ok(())
}

/// What a save holds: in a git project whatever git does not ignore
fn files(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    if folder.join(".git").exists() {
        let out = Command::new("git").arg("-C").arg(folder).args(["ls-files", "-co", "--exclude-standard", "-z"]).stdin(Stdio::null()).output().map_err(text)?;
        if out.status.success() {
            for name in String::from_utf8_lossy(&out.stdout).split('\0').filter(|n| !n.is_empty()) {
                let path = PathBuf::from(name);
                if path.starts_with("saves") || path.starts_with(".zwake") || private(&path) {
                    continue;
                }
                match fs::symlink_metadata(folder.join(&path)) {
                    Ok(m) if m.is_file() => found.push(path),
                    // a project inside the project shows up as one folder
                    Ok(m) if m.is_dir() => walk(folder, &path, &mut found)?,
                    _ => {}
                }
            }
            return Ok(found);
        }
    }
    walk(folder, Path::new(""), &mut found)?;
    Ok(found)
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(text)?;
    }
    fs::copy(from, to).map(drop).map_err(text)
}

fn saves_dir(folder: &Path) -> PathBuf {
    folder.join(".zwake").join("saves")
}

/// Saves Zwake made, newest first
pub fn list(folder: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(saves_dir(folder))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().join(MARK).is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| name != TURN)
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    found
}

/// The autopilot's rollback copy for one turn, never offered by /undo
pub const TURN: &str = ".turn";

pub fn snapshot(folder: &Path) -> Result<String, String> {
    forget(folder);
    let name = save(folder, "turn", "", false)?;
    fs::rename(saves_dir(folder).join(name), saves_dir(folder).join(TURN)).map_err(text)?;
    Ok(TURN.into())
}

pub fn forget(folder: &Path) {
    let _ = fs::remove_dir_all(saves_dir(folder).join(TURN));
}

pub fn save(folder: &Path, stamp: &str, label: &str, prune: bool) -> Result<String, String> {
    let wanted = files(folder)?;
    let bytes: u64 = wanted.iter().filter_map(|f| fs::metadata(folder.join(f)).ok()).map(|m| m.len()).sum();
    if wanted.len() > MAX_FILES || bytes > MAX_BYTES {
        return Err("the project is too big to copy (500 MB or 20000 files)".into());
    }
    let zwake = folder.join(".zwake");
    let saves = saves_dir(folder);
    fs::create_dir_all(&saves).map_err(text)?;
    crate::store::hide_dir(&zwake);
    // copies of a project must never end up in its git
    if !zwake.join(".gitignore").exists() {
        fs::write(zwake.join(".gitignore"), "*\n").map_err(text)?;
    }
    let label: String = label.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { ' ' }).take(40).collect();
    let mut name = format!("{stamp} {}", label.trim()).trim().to_string();
    let mut again = 2;
    while saves.join(&name).exists() {
        name = format!("{stamp}-{again} {}", label.trim()).trim().to_string();
        again += 1;
    }
    let to = saves.join(&name);
    fs::create_dir_all(&to).map_err(text)?;
    for file in &wanted {
        copy(&folder.join(file), &to.join(file))?;
    }
    // written last, so a half made save is never offered
    fs::write(to.join(MARK), "").map_err(text)?;
    if prune {
        for old in list(folder).into_iter().skip(KEEP) {
            let _ = fs::remove_dir_all(saves.join(old));
        }
    }
    Ok(name)
}

#[derive(Default)]
pub struct Changes {
    pub restore: Vec<PathBuf>,
    pub delete: Vec<PathBuf>,
}

pub fn changes(folder: &Path, name: &str) -> Result<Changes, String> {
    let from = saves_dir(folder).join(name);
    let made: SystemTime = fs::metadata(from.join(MARK)).and_then(|m| m.modified()).map_err(text)?;
    let mut saved = Vec::new();
    walk(&from, Path::new(""), &mut saved)?;
    saved.retain(|f| f != Path::new(MARK));
    let restore = saved.iter().filter(|f| fs::read(from.join(f)).ok() != fs::read(folder.join(f)).ok()).cloned().collect();
    // only files born after the save: a changed .gitignore must not make older ignored files look new
    let delete = files(folder)?
        .into_iter()
        .filter(|f| !saved.contains(f))
        .filter(|f| fs::metadata(folder.join(f)).and_then(|m| m.created().or_else(|_| m.modified())).is_ok_and(|born| born >= made))
        .collect();
    Ok(Changes { restore, delete })
}

pub fn apply(folder: &Path, name: &str, changes: &Changes) -> Result<(), String> {
    let from = saves_dir(folder).join(name);
    for file in &changes.restore {
        copy(&from.join(file), &folder.join(file))?;
    }
    for file in &changes.delete {
        fs::remove_file(folder.join(file)).map_err(text)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::scratch;
    use std::thread::sleep;
    use std::time::Duration;

    #[test]
    fn undo_brings_back_edits_and_deletions_and_removes_only_new_files() {
        let folder = scratch();
        fs::create_dir_all(folder.join("src")).unwrap();
        fs::write(folder.join("src/a.txt"), "one").unwrap();
        fs::write(folder.join("b.txt"), "two").unwrap();
        fs::write(folder.join(".env"), "KEY=1").unwrap();
        sleep(Duration::from_millis(30));
        let name = save(&folder, "2026-12-04_01-00-00", "before ../x", true).unwrap();
        assert!(!saves_dir(&folder).join(&name).join(".env").exists() && !name.contains('.'));
        sleep(Duration::from_millis(30));
        fs::write(folder.join("src/a.txt"), "changed").unwrap();
        fs::remove_file(folder.join("b.txt")).unwrap();
        fs::write(folder.join("new.txt"), "new").unwrap();
        let found = changes(&folder, &name).unwrap();
        assert_eq!((found.restore.len(), found.delete.clone()), (2, vec![PathBuf::from("new.txt")]));
        apply(&folder, &name, &found).unwrap();
        assert_eq!(fs::read_to_string(folder.join("src/a.txt")).unwrap(), "one");
        assert!(folder.join("b.txt").exists() && !folder.join("new.txt").exists() && folder.join(".env").exists());
        assert_eq!(list(&folder), vec![name.clone()]);
        snapshot(&folder).unwrap();
        assert_eq!(list(&folder), vec![name], "the turn copy is not offered");
        forget(&folder);
        assert!(!saves_dir(&folder).join(TURN).exists());
        fs::remove_dir_all(folder).unwrap();
    }
}
