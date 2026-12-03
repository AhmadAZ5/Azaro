// /skilladd and /skilldel: Zwake keeps its own copy, your originals are never touched
use crate::save;
use std::fs;
use std::path::{Path, PathBuf};

fn yours() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).unwrap_or_default();
    Path::new(&home).join(".claude").join("skills")
}

/// One folder name, never a path
fn plain(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', ':'])
}

/// Folders holding a SKILL.md, or single .md files
pub fn list(folder: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().join("SKILL.md").is_file() || e.path().extension().is_some_and(|x| x == "md"))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    found.sort();
    found
}

pub fn available() -> Vec<String> {
    list(&yours())
}

/// `wanted` is a name from your .claude skills, or a folder with a SKILL.md
pub fn add(wanted: &str, into: &Path) -> Result<String, String> {
    let wanted = wanted.trim_matches('"');
    let from = if plain(wanted) && yours().join(wanted).join("SKILL.md").is_file() { yours().join(wanted) } else { PathBuf::from(wanted) };
    if !from.join("SKILL.md").is_file() {
        return Err(format!("no SKILL.md for {wanted}, /skilladd alone lists yours"));
    }
    let name = from.file_name().and_then(|n| n.to_str()).filter(|n| plain(n)).ok_or("that folder has no usable name")?.to_string();
    let to = into.join(&name);
    if to.exists() {
        return Err(format!("{name} is added already, /skilldel it first to refresh it"));
    }
    let mut files = Vec::new();
    save::walk(&from, Path::new(""), &mut files)?;
    for file in files {
        let target = to.join(&file);
        fs::create_dir_all(target.parent().unwrap_or(&to)).and_then(|()| fs::copy(from.join(&file), &target)).map_err(|e| e.to_string())?;
    }
    Ok(name)
}

pub fn remove(name: &str, from: &Path) -> Result<(), String> {
    if !plain(name) {
        return Err("give the skill's name, not a path".into());
    }
    let target = from.join(name);
    if target.is_dir() {
        fs::remove_dir_all(target).map_err(|e| e.to_string())
    } else if target.is_file() {
        fs::remove_file(target).map_err(|e| e.to_string())
    } else {
        Err(format!("{name} is not added there"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::scratch;

    #[test]
    fn adds_a_copy_and_removes_only_the_copy() {
        let root = scratch();
        let (source, into) = (root.join("tidy"), root.join("zwake"));
        fs::create_dir_all(source.join("data")).unwrap();
        fs::write(source.join("SKILL.md"), "x").unwrap();
        fs::write(source.join("data/a.csv"), "y").unwrap();
        assert_eq!(add(&source.display().to_string(), &into).unwrap(), "tidy");
        assert!(into.join("tidy/data/a.csv").is_file() && list(&into) == ["tidy"]);
        assert!(add(&source.display().to_string(), &into).is_err());
        assert!(remove("../tidy", &into).is_err() && remove("..", &into).is_err());
        remove("tidy", &into).unwrap();
        assert!(source.join("SKILL.md").is_file() && !into.join("tidy").exists());
        fs::remove_dir_all(root).unwrap();
    }
}
