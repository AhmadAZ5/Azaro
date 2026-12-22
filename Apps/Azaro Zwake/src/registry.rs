// Status and control file registry shared with Zwake Main's Operations tab.
// Matches main/src/board.rs exactly: one `key: value` line per field under `<data>/status/<name>`.
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const STATES: [&str; 5] = ["running", "waiting", "done", "stopped", "dead"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusRecord {
    pub name: String,
    pub folder: String,
    pub foreman: String,
    pub task: String,
    pub state: String,
    pub cost: String,
    pub last_ping: u64,
    pub needs_you: String,
}

impl StatusRecord {
    pub fn format(&self) -> String {
        let state = if STATES.contains(&self.state.as_str()) { self.state.as_str() } else { "dead" };
        format!(
            "folder: {}\nforeman: {}\ntask: {}\nstate: {state}\ncost: {}\nlast_ping: {}\nneeds_you: {}\n",
            one_line(&self.folder),
            one_line(&self.foreman),
            one_line(&self.task),
            one_line(&self.cost),
            self.last_ping,
            one_line(&self.needs_you),
        )
    }

    pub fn parse(name: &str, text: &str) -> Self {
        let mut rec = Self {
            name: name.to_string(),
            folder: String::new(),
            foreman: String::new(),
            task: String::new(),
            state: String::new(),
            cost: String::new(),
            last_ping: 0,
            needs_you: String::new(),
        };
        for line in text.lines() {
            let Some((k, v)) = line.split_once(':') else { continue };
            let v = v.trim().to_string();
            match k.trim() {
                "folder" => rec.folder = v,
                "foreman" => rec.foreman = v,
                "task" => rec.task = v,
                "state" => rec.state = v.to_ascii_lowercase(),
                "cost" => rec.cost = v,
                "last_ping" => rec.last_ping = v.parse().unwrap_or(0),
                "needs_you" => rec.needs_you = v,
                _ => {}
            }
        }
        if !STATES.contains(&rec.state.as_str()) {
            rec.state = "dead".into();
        }
        rec
    }
}

fn one_line(s: &str) -> String {
    s.replace(['\r', '\n'], " ").trim().to_string()
}

fn safe_name(name: &str) -> io::Result<&str> {
    let trimmed = name.trim();
    let valid = !trimmed.is_empty()
        && !trimmed.contains("..")
        && !trimmed.contains(['/', '\\', ':'])
        && trimmed.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if valid {
        Ok(trimmed)
    } else {
        Err(io::Error::new(io::ErrorKind::InvalidInput, format!("invalid session name: {name}")))
    }
}

pub fn status_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("status")
}

pub fn control_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("control")
}

pub fn write(data_dir: &Path, record: &StatusRecord) -> io::Result<PathBuf> {
    let name = safe_name(&record.name)?;
    let dir = status_dir(data_dir);
    fs::create_dir_all(&dir)?;
    let path = dir.join(name);
    fs::write(&path, record.format())?;
    Ok(path)
}

pub fn read(data_dir: &Path, name: &str) -> io::Result<StatusRecord> {
    let name = safe_name(name)?;
    let text = fs::read_to_string(status_dir(data_dir).join(name))?;
    Ok(StatusRecord::parse(name, &text))
}

pub fn list(data_dir: &Path) -> Vec<StatusRecord> {
    let Ok(rd) = fs::read_dir(status_dir(data_dir)) else { return Vec::new() };
    let mut out: Vec<StatusRecord> = rd
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            fs::read_to_string(e.path()).ok().map(|t| StatusRecord::parse(&name, &t))
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub fn write_control(data_dir: &Path, name: &str, command: &str) -> io::Result<PathBuf> {
    let name = safe_name(name)?;
    let dir = control_dir(data_dir);
    fs::create_dir_all(&dir)?;
    let path = dir.join(name);
    fs::write(&path, one_line(command))?;
    Ok(path)
}

pub fn read_control(data_dir: &Path, name: &str) -> Option<String> {
    let name = safe_name(name).ok()?;
    let text = fs::read_to_string(control_dir(data_dir).join(name)).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_files_round_trip_and_match_board_format() {
        let root = crate::store::tests::scratch();
        let a = StatusRecord {
            name: "azaro".into(),
            folder: "D:/AZ/Azaro".into(),
            foreman: "Z".into(),
            task: "build the plug".into(),
            state: "running".into(),
            cost: "$0.12".into(),
            last_ping: 1000,
            needs_you: String::new(),
        };
        let b = StatusRecord {
            name: "uni".into(),
            folder: "D:/AZ/Uni".into(),
            foreman: "Sara".into(),
            task: "essay".into(),
            state: "waiting".into(),
            cost: "$0.03".into(),
            last_ping: 990,
            needs_you: "pick a or b".into(),
        };
        let path_a = write(&root, &a).unwrap();
        write(&root, &b).unwrap();
        let raw_a = fs::read_to_string(&path_a).unwrap();
        assert_eq!(
            raw_a,
            "folder: D:/AZ/Azaro\nforeman: Z\ntask: build the plug\nstate: running\ncost: $0.12\nlast_ping: 1000\nneeds_you: \n"
        );
        assert_eq!(read(&root, "uni").unwrap(), b);
        assert_eq!(list(&root), vec![a, b]);
        assert_eq!(StatusRecord::parse("x", "state: sleeping").state, "dead");
        assert!(write(&root, &StatusRecord { name: "../bad".into(), ..StatusRecord::parse("bad", "") }).is_err());

        write_control(&root, "azaro", "stop").unwrap();
        assert_eq!(read_control(&root, "azaro").as_deref(), Some("stop"));
        let _ = fs::remove_dir_all(&root);
    }
}
