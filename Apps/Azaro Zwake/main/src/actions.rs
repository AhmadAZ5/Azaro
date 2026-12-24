// Things Zwake does on the laptop itself, with no model and no tokens: open, find, close, how much space
use crate::state::{AppMsg, MainState, MsgRole, PendingGate};
use crate::{platform, usage};
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;

const SKIP: [&str; 7] = [".zwake", ".git", "node_modules", ".venv", "target", "__pycache__", "appdata"];
/// Opening one of these runs it, so a file found by name never is one
const RUNS: [&str; 12] = ["exe", "bat", "cmd", "ps1", "vbs", "js", "msi", "scr", "com", "py", "jar", "reg"];
// shortcut: walks the folders on each ask, index them when a room is too big to answer in a second
const MOST: usize = 20_000;

fn words_of(text: &str) -> Vec<String> {
    const FILLER: [&str; 6] = ["my", "the", "a", "an", "please", "file"];
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty() && !FILLER.contains(w)).map(String::from).collect()
}

/// Files and folders under the roots whose path holds every word, the name holding at least one. Newest first
pub fn search(roots: &[PathBuf], words: &[String]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut seen = 0;
    let mut queue: Vec<(PathBuf, usize)> = roots.iter().map(|r| (r.clone(), 0)).collect();
    let mut at = 0;
    while at < queue.len() && seen < MOST {
        let (folder, depth) = queue[at].clone();
        at += 1;
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            seen += 1;
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if SKIP.contains(&name.as_str()) || name.starts_with("~$") {
                continue;
            }
            let full = path.to_string_lossy().to_lowercase();
            if words.iter().all(|w| full.contains(w)) && words.iter().any(|w| name.contains(w)) {
                let when = entry.metadata().and_then(|m| m.modified()).ok();
                found.push((when, path.clone()));
            }
            if depth < 5 && entry.file_type().is_ok_and(|t| t.is_dir()) {
                queue.push((path, depth + 1));
            }
        }
    }
    found.sort_by(|a, b| b.cmp(a));
    found.dedup_by(|a, b| a.1 == b.1);
    found.into_iter().map(|(_, p)| p).collect()
}

fn start_menu() -> Vec<PathBuf> {
    [("ProgramData", "Microsoft/Windows/Start Menu/Programs"), ("APPDATA", "Microsoft/Windows/Start Menu/Programs")].iter().filter_map(|(var, rest)| std::env::var_os(var).map(|v| PathBuf::from(v).join(rest))).collect()
}

/// The shortcut whose name holds every word, the shortest name is the closest
fn app(words: &[String]) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = search(&start_menu(), words).into_iter().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"))).collect();
    found.retain(|p| {
        let name = p.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
        words.iter().all(|w| name.contains(w)) && !name.contains("uninstall")
    });
    found.into_iter().min_by_key(|p| p.file_name().map_or(0, |n| n.len()))
}

fn safe_to_open(path: &Path) -> bool {
    path.is_dir() || !path.extension().is_some_and(|e| RUNS.iter().any(|r| e.eq_ignore_ascii_case(r)))
}

impl MainState {
    fn roots(&self) -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = self.desk.rooms.iter().map(|r| PathBuf::from(&r.path)).filter(|p| p.is_dir()).collect();
        if let Some(home) = std::env::var_os("USERPROFILE") {
            roots.extend(["Desktop", "Documents", "Downloads"].iter().map(|d| Path::new(&home).join(d)).filter(|p| p.is_dir()));
        }
        roots
    }

    /// true when the line was a plain order this file can carry out, anything looser goes to the model
    pub fn action(&mut self, text: &str) -> bool {
        let low = text.trim().trim_end_matches(['.', '!', '?']).to_lowercase();
        let (verb, rest) = low.split_once(' ').unwrap_or((low.as_str(), ""));
        // a long sentence is a request for the model, not an order
        if low.split_whitespace().count() > 7 {
            return false;
        }
        let said = match verb {
            "open" | "find" => {
                let words = words_of(rest);
                if words.is_empty() || self.offline && verb == "open" {
                    return false;
                }
                match (verb, app(&words).filter(|_| verb == "open")) {
                    ("open", Some(shortcut)) => {
                        platform::open_path(&shortcut);
                        format!("Opened {}", shortcut.file_stem().unwrap_or_default().to_string_lossy())
                    }
                    _ => {
                        let mut found = search(&self.roots(), &words);
                        found.retain(|p| verb == "find" || safe_to_open(p));
                        let Some(best) = found.first() else { return false };
                        let others: Vec<String> = found.iter().skip(usize::from(verb == "open")).take(8).map(|p| p.display().to_string()).collect();
                        if verb == "open" {
                            platform::open_path(best);
                            let more = if others.is_empty() { String::new() } else { format!("\nAlso found:\n{}", others.join("\n")) };
                            format!("Opened {}{more}", best.display())
                        } else {
                            format!("{} found, newest first:\n{}", found.len(), others.join("\n"))
                        }
                    }
                }
            }
            "close" => return self.ask_to_close(text, rest),
            "how" if low.starts_with("how much space") || low.starts_with("how much memory") || low.starts_with("how much ram") => {
                let read = usage::Sampler::default().sample();
                let gb = |mb: u64| mb as f64 / 1024.0;
                let mut lines = vec![format!("Memory: {:.1} GB free of {:.1}", gb(read["memory"][2].as_u64().unwrap_or(0)), gb(read["memory"][1].as_u64().unwrap_or(0)))];
                lines.extend(read["disks"].as_array().into_iter().flatten().map(|d| format!("{} {} GB free of {}", d[0].as_str().unwrap_or(""), d[2], d[1])));
                lines.join("\n")
            }
            _ => return false,
        };
        self.push_chat(MsgRole::You, "You", text);
        self.push_chat(MsgRole::System, "Zwake", &said);
        true
    }

    /// A polite close, the app can still ask to save. It waits for his yes
    fn ask_to_close(&mut self, text: &str, rest: &str) -> bool {
        let wanted = words_of(rest).join("");
        if wanted.is_empty() {
            return false;
        }
        let names: Vec<String> = usage::running().into_iter().filter(|n| {
            let stem = n.to_lowercase().trim_end_matches(".exe").replace([' ', '-', '_'], "");
            stem == wanted || wanted.len() >= 4 && stem.contains(&wanted)
        }).collect();
        let [name] = names.as_slice() else {
            if names.is_empty() {
                return false;
            }
            self.push_chat(MsgRole::You, "You", text);
            self.push_chat(MsgRole::System, "Zwake", &format!("Which one? {}", names.join(", ")));
            return true;
        };
        let name = name.clone();
        let (reply, answer) = channel();
        self.push_chat(MsgRole::You, "You", text);
        self.ask_you(crate::state::DESK, PendingGate::Approval { room: "Zwake".into(), who: "Zwake".into(), name: "close an app".into(), details: vec![format!("taskkill /IM \"{name}\"")], reply });
        let (tx, wake) = (self.tx.clone(), self.wake_cb.clone());
        std::thread::spawn(move || {
            if answer.recv().unwrap_or(false) {
                let ok = azaro_zwake::link::new_hidden("taskkill").args(["/IM", &name]).output().is_ok_and(|o| o.status.success());
                let _ = tx.send(AppMsg::Note(if ok { format!("Asked {name} to close") } else { format!("{name} would not close, Usage can end it") }));
                wake();
            }
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn finds_by_words_and_never_opens_a_program_by_file_name() {
        let root = std::env::temp_dir().join(format!("zwake-find-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join("Data Mining/FINAL");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("WikiPath_Report.docx"), "x").unwrap();
        let words = words_of("my data mining report");
        assert_eq!(words, ["data", "mining", "report"]);
        assert_eq!(search(std::slice::from_ref(&root), &words), [folder.join("WikiPath_Report.docx")]);
        assert!(!safe_to_open(Path::new("x/setup.EXE")) && safe_to_open(Path::new("x/a.pdf")));
        let mut s = MainState::with_paths(root.join("data"), root.join("ws"), None, true, Arc::new(|| {}));
        assert!(!s.action("find out why the build of my app is failing on the second machine"), "a sentence goes to the model");
        assert!(!s.action("close the issue about zzqq"), "no such app");
        assert!(s.action("how much space on D"));
        let _ = std::fs::remove_dir_all(root);
    }
}
