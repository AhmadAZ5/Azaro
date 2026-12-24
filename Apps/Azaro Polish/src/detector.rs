//! Talks to `helper/detect.py`, which keeps the two detector models loaded between checks.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Mutex;

const SCRIPT: &str = include_str!("../helper/detect.py");
const TREES: &str = include_str!("../helper/gpthero_trees.json");

pub struct Detection {
    /// chance the whole text is AI, 0 to 1
    pub ai: f32,
    /// the same for each chunk sent, in order
    pub chunks: Vec<f32>,
}

struct Helper {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

static HELPER: Mutex<Option<Helper>> = Mutex::new(None);

fn start() -> Result<Helper, String> {
    let python = std::env::var("AZARO_POLISH_PYTHON").unwrap_or_else(|_| r"D:\Dev\venvs\polish\Scripts\python.exe".into());
    let dir: PathBuf = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("azaro-polish-data")))
        .ok_or("cannot find the app folder")?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    std::fs::write(dir.join("detect.py"), SCRIPT).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("gpthero_trees.json"), TREES).map_err(|e| e.to_string())?;
    let mut cmd = Command::new(&python);
    cmd.args(["-X", "utf8", "-I"]).arg(dir.join("detect.py"));
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    if std::env::var_os("HF_HOME").is_none() {
        cmd.env("HF_HOME", r"D:\Dev\hf");
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // no console window
    }
    let mut child = cmd.spawn().map_err(|e| format!("cannot start Python at {python}: {e}"))?;
    let input = child.stdin.take().ok_or("no pipe to the helper")?;
    let output = BufReader::new(child.stdout.take().ok_or("no pipe from the helper")?);
    Ok(Helper { child, input, output })
}

pub fn detect(doc: &str, chunks: &[String]) -> Result<Detection, String> {
    let mut slot = HELPER.lock().unwrap_or_else(|p| p.into_inner());
    if slot.is_none() {
        *slot = Some(start()?);
    }
    let helper = slot.as_mut().ok_or("helper not running")?;
    let list: Vec<String> = chunks.iter().map(|c| quote(c)).collect();
    let request = format!("{{\"doc\":{},\"chunks\":[{}]}}\n", quote(doc), list.join(","));
    let mut reply = String::new();
    let sent = helper.input.write_all(request.as_bytes()).and_then(|()| helper.input.flush());
    if sent.is_err() || helper.output.read_line(&mut reply).map_or(true, |n| n == 0) {
        let _ = helper.child.kill();
        *slot = None;
        return Err("the model helper stopped (missing Python packages or models, or not enough memory)".into());
    }
    parse_reply(&reply, chunks.len())
}

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn parse_reply(reply: &str, expected: usize) -> Result<Detection, String> {
    if reply.contains("\"error\"") {
        return Err(reply.trim().to_owned());
    }
    let bad = || "unreadable answer from the model helper".to_owned();
    let after = |key: &str| reply.split_once(key).map(|(_, rest)| rest.trim_start()).ok_or_else(bad);
    let ai = after("\"ai\":")?.split([',', '}']).next().and_then(|n| n.trim().parse().ok()).ok_or_else(bad)?;
    let list = after("\"chunks\":")?.trim_start_matches('[').split(']').next().ok_or_else(bad)?;
    let chunks: Vec<f32> = list.split(',').filter_map(|n| n.trim().parse().ok()).collect();
    if chunks.len() != expected {
        return Err(bad());
    }
    Ok(Detection { ai, chunks })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_and_reads_the_protocol() {
        assert_eq!(quote("a\"b\\c\n"), "\"a\\\"b\\\\c\\u000a\"");
        let d = parse_reply("{\"ai\": 0.25, \"chunks\": [0.5, 1e-05]}\n", 2).unwrap();
        assert!(d.ai == 0.25 && d.chunks == vec![0.5, 1e-05]);
        assert!(parse_reply("{\"ai\": 0.25, \"chunks\": []}", 1).is_err());
        assert!(parse_reply("{\"error\": \"boom\"}", 0).is_err());
    }
}
