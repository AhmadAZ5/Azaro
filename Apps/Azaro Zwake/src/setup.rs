// /setup: Eng.Awni's folder layout, a git repo and a GitHub one. Nothing happens until the list was read and y pressed
use crate::save;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const FOLDERS: [&str; 3] = ["docs/plans", "brand", "Main Code"];
const HACKATHON: [&str; 3] = ["docs/research", "pitch", "dev"];
const IGNORE: [&str; 11] = ["CONNECTION.md", ".env", ".env.*", "!.env.example", ".zwake/", "saves/", "node_modules/", "target/", "build/", "dist/", "__pycache__/"];

pub struct Plan {
    pub folders: Vec<&'static str>,
    pub create: Vec<(&'static str, String)>,
    /// None when there is a repo already, then only what is missing gets added
    pub repo: Option<String>,
    pub public: bool,
    /// everything that would be pushed
    pub files: Vec<String>,
}

fn run_in(folder: &Path, program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program).args(args).current_dir(folder).stdin(Stdio::null()).output().map_err(|e| format!("{program}: {e}"))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    Err(format!("{program} {}: {}", args.first().unwrap_or(&""), String::from_utf8_lossy(&out.stderr).trim()))
}

pub fn looks_secret(name: &str, content: &str) -> bool {
    let file = name.rsplit('/').next().unwrap_or(name).to_lowercase();
    let by_name = (file.starts_with(".env") && file != ".env.example")
        || file.ends_with(".pem")
        || file.ends_with(".key")
        || file.starts_with("id_rsa")
        || (file.ends_with(".json") && (file.starts_with("credentials") || file.starts_with("service-account") || file.starts_with("client_secret")));
    // a known prefix followed by a long run of key characters
    let by_content = ["ghp_", "gho_", "github_pat_", "sk-", "AKIA", "AIza", "xoxb-", "sbp_"].iter().any(|prefix| {
        content.match_indices(prefix).any(|(at, _)| {
            let starts = !content[..at].chars().next_back().is_some_and(char::is_alphanumeric);
            starts && content[at + prefix.len()..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').count() >= 16
        })
    });
    by_name || by_content || content.contains("PRIVATE KEY-----")
}

fn repo_name(folder: &Path) -> String {
    let name = folder.file_name().and_then(|n| n.to_str()).unwrap_or("project");
    let plain: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '_' { c } else { '-' }).collect();
    plain.trim_matches(['-', '.']).to_string()
}

pub fn plan(folder: &Path, scratch: &Path, hackathon: bool, public: bool) -> Result<Plan, String> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from);
    if folder.parent().is_none() || home.as_deref() == Some(folder) {
        return Err("not in a whole drive or your home folder".into());
    }
    let folders: Vec<&str> = FOLDERS.iter().chain(HACKATHON.iter().filter(|_| hackathon)).copied().filter(|f| !folder.join(f).exists()).collect();
    let title = folder.file_name().and_then(|n| n.to_str()).unwrap_or("Project");
    let mut ignore = IGNORE.join("\n") + "\n";
    if hackathon {
        ignore.push_str("dev/\n");
    }
    let agents = format!(
        "# {title}\n\n\
         Project workspace following Zwake ICM layout.\n\n\
         ## Where things live\n\n\
         | Folder / File | What it holds |\n\
         |---|---|\n\
         | `Main Code/` | application source code |\n\
         | `docs/plans/` | dated plans (`date-topic.md`) |\n\
         | `brand/` | logos, palette, icons |\n\
         | `.zwake/saves/` | Zwake save points (hidden, never committed) |\n\
         | `dropoff.md` | where work stopped, newest on top |\n\n\
         ## Rules\n\n\
         1- Read `dropoff.md` first when resuming; add a dated entry at the top on stop (Done, State, Next)\n\
         2- Plans go in `docs/plans/` as `date-topic.md`\n\
         3- Brand files live in `brand/`\n\
         4- Keep code in `Main Code/`\n"
    );
    let create: Vec<(&str, String)> = [
        ("README.md", format!("# {title}\n")),
        ("AGENTS.md", agents),
        ("CLAUDE.md", "@AGENTS.md\n".into()),
        ("GEMINI.md", "@./AGENTS.md\n".into()),
        ("dropoff.md", "# Dropoff\n\nWhere work stopped, newest on top. Done, State, Next\n".into()),
        (".gitignore", ignore),
    ]
    .into_iter()
    .filter(|(name, _)| !folder.join(name).exists())
    .collect();

    // inside any repo already: leave its history and remote alone
    let inside = run_in(folder, "git", &["rev-parse", "--is-inside-work-tree"]).is_ok();
    let has_commit = inside && run_in(folder, "git", &["rev-parse", "HEAD"]).is_ok();
    if has_commit {
        return Ok(Plan { folders, create, repo: None, public, files: Vec::new() });
    }

    // a throwaway git dir lets git itself say what would go up, without touching the folder
    let preview = scratch.join("setup-preview.git");
    let _ = fs::remove_dir_all(&preview);
    run_in(folder, "git", &["init", "-q", "--bare", &preview.display().to_string()])?;
    let git_dir = format!("--git-dir={}", preview.display());
    let mut args = vec![git_dir.as_str(), "--work-tree=.", "-c", "core.bare=false", "ls-files", "-o", "--exclude-standard", "-z"];
    let new_ignore = create.iter().any(|(name, _)| *name == ".gitignore");
    let excludes: Vec<String> = IGNORE.iter().chain(["dev/"].iter().filter(|_| hackathon)).map(|p| format!("--exclude={p}")).collect();
    if new_ignore {
        args.extend(excludes.iter().map(String::as_str));
    }
    let listed = run_in(folder, "git", &args);
    let _ = fs::remove_dir_all(&preview);
    let mut files: Vec<String> = listed?.split('\0').filter(|f| !f.is_empty() && !f.starts_with(".zwake/")).map(String::from).collect();
    if files.len() > 5000 {
        return Err(format!("{} files would go up, add a .gitignore first", files.len()));
    }
    if let Some(inner) = files.iter().find(|f| f.ends_with('/')) {
        return Err(format!("{inner} is its own git project, move it out or ignore it first"));
    }
    let secret: Vec<&String> = files
        .iter()
        .filter(|f| {
            let path = folder.join(f);
            let small = fs::metadata(&path).is_ok_and(|m| m.len() < 1 << 20);
            looks_secret(f, &if small { String::from_utf8_lossy(&fs::read(&path).unwrap_or_default()).into_owned() } else { String::new() })
        })
        .collect();
    if !secret.is_empty() {
        return Err(format!("these look like secrets, ignore or remove them first: {}", secret.iter().take(8).map(|s| s.as_str()).collect::<Vec<_>>().join(", ")));
    }
    files.extend(create.iter().map(|(name, _)| name.to_string()));
    files.extend(folders.iter().filter(|f| !matches!(**f, "saves" | "dev")).map(|f| format!("{f}/.gitkeep")));
    files.sort();
    files.dedup();
    Ok(Plan { folders, create, repo: Some(repo_name(folder)), public, files })
}

/// The folders and files only
pub fn lay_out(folder: &Path, plan: &Plan) -> Result<(), String> {
    for name in &plan.folders {
        fs::create_dir_all(folder.join(name)).map_err(|e| e.to_string())?;
        // git keeps no empty folders
        let mut inside = Vec::new();
        if !matches!(*name, "saves" | "dev") && save::walk(&folder.join(name), Path::new(""), &mut inside).is_ok() && inside.is_empty() {
            fs::write(folder.join(name).join(".gitkeep"), "").map_err(|e| e.to_string())?;
        }
    }
    for (name, content) in &plan.create {
        if !folder.join(name).exists() {
            fs::write(folder.join(name), content).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

pub fn run(folder: &Path, plan: &Plan) -> Result<String, String> {
    lay_out(folder, plan)?;
    let Some(repo) = &plan.repo else { return Ok("added what was missing, your repo is untouched".into()) };
    if run_in(folder, "git", &["rev-parse", "--is-inside-work-tree"]).is_err() {
        run_in(folder, "git", &["init", "-q", "-b", "main"])?;
    }
    run_in(folder, "git", &["add", "-A", "--", "."])?;
    // what is staged must be what was shown, nothing more
    let staged = run_in(folder, "git", &["diff", "--cached", "--name-only", "-z", "--relative"])?;
    if let Some(extra) = staged.split('\0').find(|f| !f.is_empty() && !plan.files.iter().any(|p| p == f)) {
        let _ = run_in(folder, "git", &["rm", "-r", "-q", "--cached", "--", "."]);
        return Err(format!("{extra} appeared after the list, nothing was committed, run /setup again"));
    }
    run_in(folder, "git", &["commit", "-q", "-m", "First commit"])?;
    if run_in(folder, "git", &["remote", "get-url", "origin"]).is_ok() {
        return Ok("committed. It has a remote already, push it yourself".into());
    }
    let visibility = if plan.public { "--public" } else { "--private" };
    let made = run_in(folder, "gh", &["repo", "create", repo, visibility, "--source=.", "--remote=origin", "--push"]).map_err(|e| format!("committed here, but GitHub failed: {e}"))?;
    Ok(format!("pushed: {}", made.lines().find(|l| l.starts_with("http")).unwrap_or(repo)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::scratch;

    #[test]
    fn lists_what_would_go_up_and_refuses_secrets_without_touching_the_folder() {
        let root = scratch();
        // outside any git repo would be ideal, so a repo of its own with no commit stands in
        let folder = root.join("My Project");
        fs::create_dir_all(&folder).unwrap();
        run_in(&folder, "git", &["init", "-q"]).unwrap();
        fs::write(folder.join("main.py"), "print('task-force')").unwrap();
        fs::write(folder.join(".env"), "KEY=1").unwrap();
        let plan1 = plan(&folder, &root, true, false).unwrap();
        assert_eq!(plan1.repo.as_deref(), Some("My-Project"));
        assert!(plan1.files.contains(&"main.py".into()) && plan1.files.contains(&"pitch/.gitkeep".into()) && !plan1.files.contains(&".env".into()));
        assert!(!folder.join("brand").exists(), "planning changes nothing");
        lay_out(&folder, &plan1).unwrap();
        assert!(folder.join("docs/plans").is_dir() && folder.join("Main Code").is_dir());
        assert!(folder.join("AGENTS.md").is_file());
        assert_eq!(fs::read_to_string(folder.join("CLAUDE.md")).unwrap(), "@AGENTS.md\n");
        assert_eq!(fs::read_to_string(folder.join("GEMINI.md")).unwrap(), "@./AGENTS.md\n");

        // existing AGENTS, CLAUDE or GEMINI files must never be overwritten
        fs::write(folder.join("CLAUDE.md"), "custom claude").unwrap();
        fs::write(folder.join("GEMINI.md"), "custom gemini").unwrap();
        let plan_keep = plan(&folder, &root, false, false).unwrap();
        assert!(!plan_keep.create.iter().any(|(name, _)| matches!(*name, "AGENTS.md" | "CLAUDE.md" | "GEMINI.md")));
        lay_out(&folder, &plan_keep).unwrap();
        assert_eq!(fs::read_to_string(folder.join("CLAUDE.md")).unwrap(), "custom claude");
        assert_eq!(fs::read_to_string(folder.join("GEMINI.md")).unwrap(), "custom gemini");

        fs::write(folder.join("config.py"), format!("TOKEN = 'ghp_{}'", "a1".repeat(18))).unwrap();
        assert!(plan(&folder, &root, false, false).err().unwrap().contains("config.py"));
        assert!(!looks_secret("a.rs", "let risk-assessment-of-the-whole = 1;"));

        // a remote that exists means commit only, so this never reaches GitHub
        run_in(&folder, "git", &["remote", "add", "origin", "https://example.invalid/x.git"]).unwrap();
        assert!(run(&folder, &plan1).unwrap_err().contains("config.py"), "a file that was not on the list");
        run_in(&folder, "git", &["reset", "-q"]).ok();
        fs::remove_file(folder.join("config.py")).unwrap();
        assert!(run(&folder, &plan1).unwrap().starts_with("committed"));
        let committed = run_in(&folder, "git", &["ls-files"]).unwrap();
        assert!(committed.contains("main.py") && committed.contains("Main Code/.gitkeep") && !committed.lines().any(|f| f == ".env"));
        fs::remove_dir_all(root).unwrap();
    }
}
