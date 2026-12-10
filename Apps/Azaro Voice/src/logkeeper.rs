//! Log Keeper: one meeting's transcript, its note file, and summaries from a local Ollama.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

use crate::stt::{RATE, rms};

/// A piece is cut at a pause once it is this long, and by force at the maximum
const MIN_PIECE: usize = RATE as usize * 6;
const MAX_PIECE: usize = RATE as usize * 25;
const PAUSE: usize = RATE as usize * 3 / 10;
const QUIET: f32 = 0.006;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Who {
    You,
    Them,
}

#[derive(Debug)]
pub struct Line {
    pub secs: u64,
    pub who: Who,
    pub text: String,
}

#[derive(Default)]
pub struct Log {
    pub title: String,
    pub lines: Vec<Line>,
    pub summary: String,
    /// How many lines the summary already covers
    pub covered: usize,
    pub path: PathBuf,
}

pub fn clock(secs: u64) -> String {
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{:02}:{:02}", secs / 60, secs % 60)
    }
}

impl Line {
    pub fn show(&self) -> String {
        let who = if self.who == Who::You { "You" } else { "Them" };
        format!("{} {who}: {}", clock(self.secs), self.text)
    }
}

impl Log {
    /// The two sides are transcribed one after the other, so lines are placed by time.
    /// A late line moves the covered mark back, so no line is left out of the summary.
    pub fn add(&mut self, line: Line) {
        let at = self.lines.partition_point(|l| l.secs <= line.secs);
        self.covered = self.covered.min(at);
        self.lines.insert(at, line);
    }

    pub fn note(&self) -> String {
        let mut out = format!("# {}\n\n## Summary\n\n", self.title);
        out.push_str(if self.summary.is_empty() { "No summary yet" } else { &self.summary });
        out.push_str("\n\n## Transcript\n\n");
        for line in &self.lines {
            out.push_str(&line.show());
            out.push_str("\n\n");
        }
        out
    }

    /// Saved after every change, so a crash loses at most the last few seconds
    pub fn save(&self) -> Result<(), String> {
        let fail = |e: std::io::Error| format!("Cannot save {}: {e}", self.path.display());
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(fail)?;
        }
        std::fs::write(&self.path, self.note()).map_err(fail)
    }

    /// Builds on the previous summary, so a long meeting never outgrows the model
    pub fn summary_prompt(&self) -> String {
        let new: Vec<String> = self.lines[self.covered..].iter().map(Line::show).collect();
        format!(
            "You keep the notes of a meeting. \"You\" is the note owner, \"Them\" is everyone else. \
             The transcript was made by speech recognition and may contain mistakes. \
             Update the notes so far with the new lines. Use only what was said, invent nothing. \
             Write in the main language of the meeting. Answer with these sections only, as short bullet points: \
             Summary, Decisions, Action items (who does what, by when if said), Open questions. \
             Write \"none\" in a section with nothing in it.\n\n\
             Notes so far:\n{}\n\nNew lines:\n{}\n",
            if self.summary.is_empty() { "none" } else { &self.summary },
            new.join("\n")
        )
    }
}

/// Where to cut the next piece off a growing recording: in the latest pause, so words stay whole
pub fn cut_point(audio: &[f32]) -> Option<usize> {
    if audio.len() < MIN_PIECE {
        return None;
    }
    let mut at = audio.len().min(MAX_PIECE);
    while at >= MIN_PIECE {
        if rms(&audio[at - PAUSE..at]) < QUIET {
            return Some(at - PAUSE / 2);
        }
        at -= PAUSE / 2;
    }
    (audio.len() >= MAX_PIECE).then_some(MAX_PIECE)
}

const OLLAMA: ([u8; 4], u16) = ([127, 0, 0, 1], 11434);

/// Plain HTTP to this computer only. HTTP/1.0 keeps the reply in one piece
fn request(method: &str, path: &str, body: &str) -> Result<String, String> {
    let offline = |_| "Open Ollama to get summaries".to_string();
    let mut stream = TcpStream::connect_timeout(&SocketAddr::from(OLLAMA), Duration::from_secs(3)).map_err(offline)?;
    stream.set_read_timeout(Some(Duration::from_secs(300))).map_err(offline)?;
    let head = format!(
        "{method} {path} HTTP/1.0\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(body.as_bytes())).map_err(|e| format!("Ollama: {e}"))?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply).map_err(|e| format!("Ollama: {e}"))?;
    let (head, body) = reply.split_once("\r\n\r\n").ok_or("Ollama sent no answer")?;
    if head.split_whitespace().nth(1) != Some("200") {
        return Err(format!("Ollama: {}", json_strings(body, "error").pop().unwrap_or_else(|| "request failed".into())));
    }
    Ok(body.to_string())
}

pub fn models() -> Vec<String> {
    request("GET", "/api/tags", "").map(|b| json_strings(&b, "name")).unwrap_or_default()
}

pub fn summarize(model: &str, prompt: &str) -> Result<String, String> {
    // keep_alive frees the graphics memory soon after, Whisper needs room too
    let body = format!(
        "{{\"model\":{},\"prompt\":{},\"stream\":false,\"keep_alive\":\"2m\",\"options\":{{\"num_ctx\":8192,\"temperature\":0.2}}}}",
        json_quote(model),
        json_quote(prompt)
    );
    let reply = request("POST", "/api/generate", &body)?;
    let text = json_strings(&reply, "response").pop().unwrap_or_default().trim().to_string();
    if text.is_empty() { Err("Ollama gave an empty summary".into()) } else { Ok(text) }
}

fn json_quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Every string value stored under `key`. Enough for Ollama's replies without a JSON library
fn json_strings(json: &str, key: &str) -> Vec<String> {
    let mark = format!("\"{key}\":\"");
    json.match_indices(&mark).filter_map(|(i, _)| json_unquote(&json[i + mark.len()..])).collect()
}

/// Reads up to the closing quote
fn json_unquote(s: &str) -> Option<String> {
    // Pairs of \u escapes make one character, so collect UTF-16 and decode at the end
    let mut out: Vec<u16> = Vec::new();
    let mut chars = s.chars();
    loop {
        let c = match chars.next()? {
            '"' => return Some(String::from_utf16_lossy(&out)),
            '\\' => match chars.next()? {
                'n' => '\n',
                't' => '\t',
                'r' => continue,
                'b' | 'f' => ' ',
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    out.push(u16::from_str_radix(&hex, 16).ok()?);
                    continue;
                }
                other => other,
            },
            c => c,
        };
        out.extend_from_slice(c.encode_utf16(&mut [0; 2]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_in_a_pause_or_at_the_maximum() {
        let second = RATE as usize;
        let mut audio = vec![0.2; second * 10];
        assert_eq!(cut_point(&audio[..second * 3]), None);
        assert_eq!(cut_point(&audio), None); // still talking
        audio[second * 8..second * 9].fill(0.0);
        let at = cut_point(&audio).unwrap();
        assert!((second * 8..second * 9).contains(&at));
        assert_eq!(cut_point(&vec![0.2; second * 30]), Some(MAX_PIECE));
    }

    #[test]
    fn lines_stay_in_time_order_and_unsummarised() {
        let line = |secs, text: &str| Line { secs, who: Who::Them, text: text.into() };
        let mut log = Log::default();
        log.add(line(10, "b"));
        log.covered = 1;
        log.add(line(4, "a"));
        assert_eq!(log.covered, 0);
        assert_eq!(log.lines[0].show(), "00:04 Them: a");
        assert!(log.note().contains("## Transcript"));
        assert_eq!(clock(3725), "1:02:05");
    }

    #[test]
    fn json_both_ways() {
        let text = "a \"quote\" \\ and\nمرحبا";
        let json = format!("{{\"response\":{},\"x\":1}}", json_quote(text));
        assert_eq!(json_strings(&json, "response"), [text]);
        assert_eq!(json_strings(r#"{"response":"😀<"}"#, "response"), ["😀<"]);
        assert!(json_strings(r#"{"response":"cut"#, "response").is_empty());
    }

    /// Needs Ollama running: `cargo test --release asks_ollama -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn asks_ollama() {
        let model = models().into_iter().find(|m| m.contains("7b")).expect("no model");
        let mut log = Log::default();
        log.add(Line { secs: 1, who: Who::Them, text: "Can you send the budget by Thursday?".into() });
        log.add(Line { secs: 5, who: Who::You, text: "Yes, I will send it Thursday morning.".into() });
        println!("{}", summarize(&model, &log.summary_prompt()).unwrap());
    }
}
