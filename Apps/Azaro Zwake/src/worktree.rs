// Isolated git worktrees, diff review and safe merge/commit prep (adapted from T3 Code's MIT workflow)
use crate::setup::looks_secret;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorktreeInfo {
    pub name: String,
    pub branch: String,
    pub path: PathBuf,
    pub base_branch: String,
    pub dirty_files: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileStat {
    pub status: char,
    pub path: String,
    pub added: usize,
    pub removed: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffReport {
    pub label: String,
    pub branch: String,
    pub files: Vec<FileStat>,
    pub patch: Vec<String>,
    pub total_added: usize,
    pub total_removed: usize,
    pub fingerprint: String,
}

impl DiffReport {
    pub fn summary(&self) -> String {
        if self.files.is_empty() {
            return format!("{}: clean, no uncommitted changes", self.label);
        }
        format!(
            "{}: {} file(s) changed (+{} / -{})",
            self.label,
            self.files.len(),
            self.total_added,
            self.total_removed
        )
    }

    pub fn render_lines(&self) -> Vec<String> {
        let mut out = vec![self.summary(), format!("Branch: {}", self.branch), String::new()];
        if self.files.is_empty() {
            out.push("Working tree is clean.".into());
            return out;
        }
        out.push("Changed files:".into());
        for f in &self.files {
            out.push(format!("  {}  {}  (+{} / -{})", f.status, f.path, f.added, f.removed));
        }
        if !self.patch.is_empty() {
            out.push(String::new());
            out.extend(self.patch.iter().cloned());
        }
        out
    }
}

fn run_git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = crate::link::new_hidden("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Err(if err.is_empty() { stdout } else { err })
}

/// Safe branch/folder fragment matching git ref rules and Windows reserved device names
pub fn sanitize_name(raw: &str) -> Result<String, String> {
    let mut clean = String::new();
    let mut prev_dash = false;
    for ch in raw.trim().to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            clean.push(ch);
            prev_dash = false;
        } else if (ch == '-' || ch == ' ' || ch == '/' || ch == '.') && !clean.is_empty() && !prev_dash {
            clean.push('-');
            prev_dash = true;
        }
    }
    let clean = clean.trim_matches(['-', '_', '.']).to_string();
    let windows_device = clean == "nul"
        || clean == "con"
        || clean == "prn"
        || clean == "aux"
        || (clean.len() == 4 && (clean.starts_with("com") || clean.starts_with("lpt")) && clean.ends_with(|c: char| c.is_ascii_digit()));
    if clean.is_empty() || clean.len() > 48 || windows_device {
        return Err("pick a short plain name like login or api-fix".into());
    }
    Ok(clean)
}

fn plain_path(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(rest),
        None => p,
    }
}

fn canon_plain(p: &Path) -> PathBuf {
    plain_path(fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()))
}

pub fn repo_root(folder: &Path) -> Result<PathBuf, String> {
    let top = run_git(folder, &["rev-parse", "--show-toplevel"])
        .map_err(|_| "this folder is not a git repo yet, /setup sets one up".to_string())?;
    Ok(canon_plain(Path::new(top.trim())))
}

pub fn current_branch(repo: &Path) -> String {
    run_git(repo, &["rev-parse", "--abbrev-ref", "HEAD"])
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "HEAD".into())
}

pub fn worktree_dir(repo: &Path, name: &str) -> PathBuf {
    repo.join(".zwake").join("worktrees").join(name)
}

pub fn branch_name(name: &str) -> String {
    format!("zwake/{name}")
}

fn dirty_count(dir: &Path) -> usize {
    run_git(dir, &["status", "--porcelain"])
        .map(|s| {
            s.lines()
                .filter(|l| {
                    let t = l.trim();
                    !t.is_empty() && !t.ends_with(".zwake/") && !t.contains(".zwake\\") && !t.ends_with("CONNECTION.md")
                })
                .count()
        })
        .unwrap_or(0)
}

pub fn create(folder: &Path, raw_name: &str) -> Result<WorktreeInfo, String> {
    let repo = repo_root(folder)?;
    let name = sanitize_name(raw_name)?;
    let path = worktree_dir(&repo, &name);
    let branch = branch_name(&name);
    let base_branch = current_branch(&repo);

    if path.exists() {
        // Reuse an already-registered Zwake worktree for this name
        let registered = list(&repo).unwrap_or_default();
        if let Some(existing) = registered.into_iter().find(|w| w.name == name) {
            return Ok(existing);
        }
        return Err(format!("folder for worktree {name} already exists, discard or pick another name"));
    }

    // Ensure repo has at least one commit so HEAD resolves for worktree add
    if run_git(&repo, &["rev-parse", "--verify", "HEAD"]).is_err() {
        return Err("make one first commit before creating an isolated worktree".into());
    }

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("could not prepare worktrees folder: {e}"))?;
    }

    let path_str = path.to_string_lossy().into_owned();
    let branch_exists = run_git(&repo, &["rev-parse", "--verify", &format!("refs/heads/{branch}")]).is_ok();
    if branch_exists {
        run_git(&repo, &["worktree", "add", &path_str, &branch])?;
    } else {
        run_git(&repo, &["worktree", "add", "-b", &branch, &path_str, "HEAD"])?;
    }

    Ok(WorktreeInfo {
        name,
        branch,
        path: canon_plain(&path),
        base_branch,
        dirty_files: 0,
    })
}

pub fn list(folder: &Path) -> Result<Vec<WorktreeInfo>, String> {
    let repo = repo_root(folder)?;
    let base_branch = current_branch(&repo);
    let raw = run_git(&repo, &["worktree", "list", "--porcelain"])?;
    let wt_root = canon_plain(&repo.join(".zwake").join("worktrees"));

    let mut out = Vec::new();
    let mut cur_path: Option<PathBuf> = None;
    let mut cur_branch = String::new();

    let flush = |cur_path: &mut Option<PathBuf>, cur_branch: &mut String, out: &mut Vec<WorktreeInfo>| {
        if let Some(p) = cur_path.take() {
            let canon = canon_plain(&p);
            if canon.starts_with(&wt_root)
                && let Some(name) = canon.file_name().and_then(|n| n.to_str())
            {
                let dirty_files = dirty_count(&canon);
                out.push(WorktreeInfo {
                    name: name.to_string(),
                    branch: cur_branch.strip_prefix("refs/heads/").unwrap_or(cur_branch).to_string(),
                    path: canon,
                    base_branch: base_branch.clone(),
                    dirty_files,
                });
            }
        }
        cur_branch.clear();
    };

    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() {
            flush(&mut cur_path, &mut cur_branch, &mut out);
        } else if let Some(rest) = line.strip_prefix("worktree ") {
            cur_path = Some(PathBuf::from(rest));
        } else if let Some(rest) = line.strip_prefix("branch ") {
            cur_branch = rest.to_string();
        }
    }
    flush(&mut cur_path, &mut cur_branch, &mut out);
    Ok(out)
}

pub fn discard(folder: &Path, raw_name: &str) -> Result<(), String> {
    let repo = repo_root(folder)?;
    let name = sanitize_name(raw_name)?;
    let path = worktree_dir(&repo, &name);
    let branch = branch_name(&name);
    let branch_exists = run_git(&repo, &["rev-parse", "--verify", &format!("refs/heads/{branch}")]).is_ok();
    if !path.exists() && !branch_exists {
        return Err(format!("no active worktree named {name}"));
    }
    if path.exists() {
        let path_str = path.to_string_lossy().into_owned();
        run_git(&repo, &["worktree", "remove", "--force", &path_str])?;
    }
    let _ = run_git(&repo, &["worktree", "prune"]);
    if branch_exists {
        run_git(&repo, &["branch", "-D", &branch])?;
    }
    Ok(())
}

fn fnv_mix(hash: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *hash ^= b as u64;
        *hash = hash.wrapping_mul(0x100000001b3);
    }
    *hash ^= 0xff;
    *hash = hash.wrapping_mul(0x100000001b3);
}

fn in_progress_op(repo: &Path) -> Option<&'static str> {
    for (ref_name, label) in [
        ("MERGE_HEAD", "merge"),
        ("REBASE_HEAD", "rebase"),
        ("CHERRY_PICK_HEAD", "cherry-pick"),
    ] {
        if run_git(repo, &["rev-parse", "--verify", "-q", ref_name]).is_ok() {
            return Some(label);
        }
    }
    None
}

/// Inspects uncommitted edits (and commits ahead of base if in a worktree) for review
pub fn diff_report(dir: &Path, label: &str, base_ref: Option<&str>) -> Result<DiffReport, String> {
    let branch = current_branch(dir);
    let mut files = Vec::new();
    let mut total_added = 0usize;
    let mut total_removed = 0usize;

    let compare_target = base_ref.filter(|b| !b.is_empty() && *b != "HEAD" && *b != branch);
    let has_head = run_git(dir, &["rev-parse", "--verify", "HEAD"]).is_ok();
    let diff_target = compare_target.unwrap_or("HEAD");

    let mut fp_hash: u64 = 0xcbf29ce484222325;
    if let Ok(head) = run_git(dir, &["rev-parse", "HEAD"]) {
        fnv_mix(&mut fp_hash, head.trim().as_bytes());
    }
    if let Some(target) = compare_target
        && let Ok(base_oid) = run_git(dir, &["rev-parse", target])
    {
        fnv_mix(&mut fp_hash, base_oid.trim().as_bytes());
    }

    let mut patch = Vec::new();
    if has_head {
        let numstat = run_git(dir, &["diff", "--numstat", diff_target]).unwrap_or_default();
        let name_status = run_git(dir, &["diff", "--name-status", diff_target]).unwrap_or_default();
        let mut status_map = std::collections::HashMap::new();
        for line in name_status.lines() {
            let mut parts = line.split('\t');
            if let (Some(st), Some(path)) = (parts.next(), parts.next()) {
                status_map.insert(path.to_string(), st.chars().next().unwrap_or('M'));
            }
        }
        for line in numstat.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() == 3 {
                let added = parts[0].parse::<usize>().unwrap_or(0);
                let removed = parts[1].parse::<usize>().unwrap_or(0);
                let path = parts[2].to_string();
                let status = *status_map.get(&path).unwrap_or(&'M');
                total_added += added;
                total_removed += removed;
                files.push(FileStat { status, path, added, removed });
            }
        }
        let raw_diff = run_git(dir, &["diff", "--no-color", diff_target]).unwrap_or_default();
        // Hash full diff before truncating display lines so late-file edits still change the fingerprint
        fnv_mix(&mut fp_hash, raw_diff.as_bytes());
        patch.extend(raw_diff.lines().take(600).map(String::from));
        if raw_diff.lines().count() > 600 {
            patch.push("... (diff truncated at 600 lines)".into());
        }
    }

    // Include untracked files (respecting gitignore) so brand-new AI files appear in review
    let untracked = run_git(dir, &["ls-files", "--others", "--exclude-standard"]).unwrap_or_default();
    for rel in untracked.lines().map(str::trim).filter(|s| !s.is_empty()) {
        if rel.starts_with(".zwake/") || rel == crate::store::CONNECTION {
            continue;
        }
        let full = dir.join(rel);
        fnv_mix(&mut fp_hash, rel.as_bytes());
        if let Ok(raw_bytes) = fs::read(&full) {
            fnv_mix(&mut fp_hash, &raw_bytes);
        }
        let content = fs::read_to_string(&full).ok();
        let line_count = content.as_ref().map_or(0, |c| c.lines().count());
        total_added += line_count;
        files.push(FileStat { status: '?', path: rel.to_string(), added: line_count, removed: 0 });
        patch.push(format!("+++ new file: {rel}"));
        if let Some(text) = content {
            for l in text.lines().take(80) {
                patch.push(format!("+{l}"));
            }
            if line_count > 80 {
                patch.push(format!("... ({} more lines)", line_count - 80));
            }
        } else {
            patch.push("  (binary or non-UTF8 file)".into());
        }
    }

    Ok(DiffReport {
        label: label.to_string(),
        branch,
        files,
        patch,
        total_added,
        total_removed,
        fingerprint: format!("{fp_hash:016x}"),
    })
}

fn check_secrets_in_changes(dir: &Path) -> Result<(), String> {
    let status = run_git(dir, &["status", "--porcelain", "-uall"])?;
    for line in status.lines() {
        if line.len() < 4 {
            continue;
        }
        let code = &line[..2];
        let rel = line[3..].trim().trim_matches('"');
        if rel.starts_with(".zwake/") || rel == crate::store::CONNECTION || code.contains('D') {
            continue;
        }
        let body = fs::read_to_string(dir.join(rel)).unwrap_or_default();
        if looks_secret(rel, &body) {
            return Err(format!("refused to stage possible secret in {rel}"));
        }
    }
    Ok(())
}

/// Stages non-secret edits and commits cleanly without AI co-author lines
pub fn commit_dir(dir: &Path, message: &str) -> Result<String, String> {
    let msg = message.trim();
    if msg.is_empty() {
        return Err("write a short commit message".into());
    }
    check_secrets_in_changes(dir)?;
    // Never stage Zwake state or CONNECTION.md
    let _ = run_git(dir, &["add", "-A", "--", ".", ":!.zwake", ":!CONNECTION.md"]);
    let staged = run_git(dir, &["diff", "--cached", "--name-only"])?;
    if staged.trim().is_empty() {
        return Err("nothing changed to commit".into());
    }
    run_git(dir, &["commit", "-m", msg])?;
    let hash = run_git(dir, &["rev-parse", "--short", "HEAD"]).unwrap_or_default();
    Ok(format!("committed {} ({})", hash.trim(), msg))
}

fn changed_files_between(repo: &Path, base: &str, branch: &str) -> Vec<String> {
    run_git(repo, &["diff", "--name-only", &format!("{base}...{branch}")])
        .unwrap_or_default()
        .lines()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Commits any pending worktree edits, guards the main checkout against collisions, merges, and cleans up
pub fn approve_and_merge(folder: &Path, raw_name: &str, message: Option<&str>) -> Result<String, String> {
    let repo = repo_root(folder)?;
    let name = sanitize_name(raw_name)?;
    let wt_path = worktree_dir(&repo, &name);
    let branch = branch_name(&name);
    if !wt_path.exists() {
        return Err(format!("no active worktree named {name}"));
    }
    // Never start or abort if the main folder already has a half-done merge/rebase/cherry-pick
    if let Some(op) = in_progress_op(&repo) {
        return Err(format!("main folder already has a {op} in progress, finish or abort it first"));
    }

    if dirty_count(&wt_path) > 0 {
        let fallback = format!("zwake: merge {name}");
        let msg = message.map(str::trim).filter(|m| !m.is_empty()).unwrap_or(&fallback);
        commit_dir(&wt_path, msg)?;
    }

    let main_branch = current_branch(&repo);
    let wt_files = changed_files_between(&repo, &main_branch, &branch);
    if wt_files.is_empty() {
        return Err(format!("worktree {name} has no changes to merge"));
    }

    // Guard main checkout: never merge over dirty edits touching the same files (T3 Code sharedCheckoutGuard)
    let main_dirty: Vec<String> = run_git(&repo, &["status", "--porcelain", "-uall"])?
        .lines()
        .filter_map(|l| {
            (l.len() >= 4).then(|| {
                let raw = l[3..].trim().trim_matches('"');
                raw.split_once(" -> ").map_or(raw, |(_, new_p)| new_p).trim_matches('"').to_string()
            })
        })
        .collect();
    if let Some(clash) = wt_files.iter().find(|f| main_dirty.contains(f)) {
        return Err(format!("main folder has uncommitted edits to {clash}, save or commit there first"));
    }

    let merge_msg = message
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(String::from)
        .unwrap_or_else(|| format!("Merge worktree {name}"));

    if let Err(e) = run_git(&repo, &["merge", "--no-ff", &branch, "-m", &merge_msg]) {
        // Only abort if this merge actually left MERGE_HEAD behind
        if run_git(&repo, &["rev-parse", "--verify", "-q", "MERGE_HEAD"]).is_ok() {
            let _ = run_git(&repo, &["merge", "--abort"]);
        }
        return Err(format!("merge hit a conflict and rolled back cleanly: {e}"));
    }

    discard(&repo, &name)?;
    Ok(format!("merged {} file(s) from {name} into {main_branch}", wt_files.len()))
}

/// Prepares commit/PR summary without ever pushing unasked
pub fn pr_prep(folder: &Path) -> Result<String, String> {
    let repo = repo_root(folder)?;
    let branch = current_branch(&repo);
    let dirty = dirty_count(&repo);
    let remote = run_git(&repo, &["remote", "get-url", "origin"]).ok().map(|s| s.trim().to_string());
    let ahead = run_git(&repo, &["log", "--oneline", "-n", "5"]).unwrap_or_default();
    let has_gh = crate::link::new_hidden("gh").arg("--version").stdin(Stdio::null()).output().is_ok_and(|o| o.status.success());

    let mut lines = vec![format!("Branch: {branch}")];
    if dirty > 0 {
        lines.push(format!("Uncommitted files: {dirty} (press c in /diff or /worktree merge to commit first)"));
    }
    if let Some(url) = remote {
        lines.push(format!("Remote: {url}"));
    } else {
        lines.push("Remote: none yet (/setup sets up GitHub)".into());
    }
    lines.push("Recent commits:".into());
    for c in ahead.lines().take(5) {
        lines.push(format!("  {c}"));
    }
    if has_gh {
        lines.push("Ready for PR once you push: git push -u origin HEAD && gh pr create --fill".into());
    } else {
        lines.push("GitHub CLI (gh) not found; push when ready and open the PR on GitHub".into());
    }
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::scratch;

    fn init_repo() -> PathBuf {
        let dir = scratch();
        run_git(&dir, &["init"]).unwrap();
        run_git(&dir, &["config", "user.email", "test@azaro.dev"]).unwrap();
        run_git(&dir, &["config", "user.name", "Azaro Test"]).unwrap();
        fs::write(dir.join("hello.txt"), "hello\n").unwrap();
        run_git(&dir, &["add", "."]).unwrap();
        run_git(&dir, &["commit", "-m", "init"]).unwrap();
        dir
    }

    #[test]
    fn sanitizes_names_and_blocks_bad_refs() {
        assert_eq!(sanitize_name("Login Flow!").unwrap(), "login-flow");
        assert!(sanitize_name("..").is_err());
        assert!(sanitize_name("nul").is_err());
        assert!(sanitize_name("com1").is_err());
    }

    #[test]
    fn creates_diffs_guards_secrets_and_merges_worktree() {
        let repo = init_repo();
        let wt = create(&repo, "feat-1").unwrap();
        assert_eq!(wt.name, "feat-1");
        assert_eq!(wt.branch, "zwake/feat-1");
        assert!(wt.path.exists());
        assert_eq!(list(&repo).unwrap().len(), 1);

        // Secret guard refuses committing .env
        fs::write(wt.path.join(".env"), "API_KEY=secret").unwrap();
        assert!(commit_dir(&wt.path, "bad").is_err());
        fs::remove_file(wt.path.join(".env")).unwrap();

        fs::write(wt.path.join("hello.txt"), "hello\nworld\n").unwrap();
        fs::write(wt.path.join("new.txt"), "added\n").unwrap();
        let diff = diff_report(&wt.path, "feat-1", Some(&wt.base_branch)).unwrap();
        assert_eq!(diff.files.len(), 2);
        assert!(diff.total_added >= 2);

        // Shared checkout guard blocks merge when main repo edited same file
        fs::write(repo.join("hello.txt"), "dirty main\n").unwrap();
        assert!(approve_and_merge(&repo, "feat-1", Some("add world")).is_err());
        run_git(&repo, &["checkout", "--", "hello.txt"]).unwrap();

        let merged = approve_and_merge(&repo, "feat-1", Some("add world")).unwrap();
        assert!(merged.contains("merged 2 file(s)"));
        assert!(!wt.path.exists());
        assert!(fs::read_to_string(repo.join("hello.txt")).unwrap().contains("world"));
        assert_eq!(fs::read_to_string(repo.join("new.txt")).unwrap().trim(), "added");
    }

    #[test]
    fn aborts_cleanly_on_merge_conflict_and_supports_discard() {
        let repo = init_repo();
        let wt = create(&repo, "clash").unwrap();
        fs::write(wt.path.join("hello.txt"), "from worktree\n").unwrap();
        commit_dir(&wt.path, "wt edit").unwrap();

        fs::write(repo.join("hello.txt"), "from main\n").unwrap();
        commit_dir(&repo, "main edit").unwrap();

        let err = approve_and_merge(&repo, "clash", None).unwrap_err();
        assert!(err.contains("conflict") && err.contains("rolled back"));
        // Main repo is clean after merge --abort
        assert_eq!(dirty_count(&repo), 0);

        discard(&repo, "clash").unwrap();
        assert!(list(&repo).unwrap().is_empty());
        assert!(discard(&repo, "clash").is_err());
    }

    #[test]
    fn refuses_merge_when_main_has_half_done_merge_and_tracks_diff_fingerprint() {
        let repo = init_repo();
        run_git(&repo, &["checkout", "-b", "other"]).unwrap();
        fs::write(repo.join("hello.txt"), "from other\n").unwrap();
        run_git(&repo, &["commit", "-am", "other edit"]).unwrap();

        run_git(&repo, &["checkout", "-"]).unwrap();
        fs::write(repo.join("hello.txt"), "from main\n").unwrap();
        run_git(&repo, &["commit", "-am", "main edit"]).unwrap();

        let wt = create(&repo, "feat").unwrap();
        fs::write(wt.path.join("note.txt"), "v1\n").unwrap();
        let d1 = diff_report(&wt.path, "feat", Some(&wt.base_branch)).unwrap();
        fs::write(wt.path.join("note.txt"), "v2\n").unwrap();
        let d2 = diff_report(&wt.path, "feat", Some(&wt.base_branch)).unwrap();
        assert_ne!(d1.fingerprint, d2.fingerprint);
        commit_dir(&wt.path, "wt note").unwrap();

        // Leave main repo in an in-progress conflicted merge
        let _ = run_git(&repo, &["merge", "other"]);
        assert!(run_git(&repo, &["rev-parse", "--verify", "-q", "MERGE_HEAD"]).is_ok());
        let conflicted = fs::read_to_string(repo.join("hello.txt")).unwrap();

        let err = approve_and_merge(&repo, "feat", None).unwrap_err();
        assert!(err.contains("merge in progress"));
        assert!(run_git(&repo, &["rev-parse", "--verify", "-q", "MERGE_HEAD"]).is_ok());
        assert_eq!(fs::read_to_string(repo.join("hello.txt")).unwrap(), conflicted);
        assert!(wt.path.exists());
    }
}
