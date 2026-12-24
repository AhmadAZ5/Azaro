// Token-protected local HTTP bridge so you can watch chats, review diffs, and approve/steer from a phone or browser
use crate::link::{Event, Msg};
use crate::worktree::DiffReport;
use serde_json::{Value, json};
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MAX_BODY: usize = 64 * 1024;
const MAX_HEADER: usize = 16 * 1024;
const MAX_CLIENTS: usize = 16;
const MAX_UPLOAD: u64 = 500 * 1024 * 1024;
/// Whatever is dropped in this folder of the inbox shows on the phone
const TO_PHONE: &str = "To phone";
const READ_LIMIT: Duration = Duration::from_secs(5);
// The exe's own icon, so the phone home screen matches the PC
const ICON_PNG: &[u8] = include_bytes!("../docs/icon/azaro-zwake-256.png");
const MANIFEST: &str = r##"{"name":"Azaro Zwake","short_name":"Zwake","start_url":"/","display":"standalone","background_color":"#0c0c0e","theme_color":"#0c0c0e","icons":[{"src":"/icon.png","sizes":"256x256","type":"image/png"}]}"##;

#[derive(Clone, Debug)]
pub enum RemoteAction {
    Send { room: usize, text: String, reply: Sender<Result<String, String>> },
    AnswerAsk { id: u64, allow: bool, reply: Sender<Result<String, String>> },
    RefreshDiff { room: usize, reply: Sender<Result<String, String>> },
    MergeWorktree { name: String, expected_fingerprint: String, reply: Sender<Result<String, String>> },
    DiscardWorktree { name: String, reply: Sender<Result<String, String>> },
    /// a command from the Zwake tab, the window app decides what it allows
    Cmd { raw: String, reply: Sender<Result<String, String>> },
}

#[derive(Clone, Debug, Default)]
pub struct RemoteLine {
    pub label: String,
    pub text: String,
    pub is_ai: bool,
}

#[derive(Clone, Debug, Default)]
pub struct RemoteRoom {
    pub name: String,
    pub unread: bool,
    pub needs_you: bool,
    pub worktree: Option<String>,
    pub lines: Vec<RemoteLine>,
}

#[derive(Clone, Debug, Default)]
pub struct RemoteMember {
    pub name: String,
    pub model: String,
    pub alive: bool,
    pub working: bool,
    pub promoted: bool,
}

#[derive(Clone, Debug, Default)]
pub struct RemoteAsk {
    pub id: u64,
    pub who: String,
    pub name: String,
    pub details: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct RemoteSnapshot {
    pub project: String,
    pub active_room: usize,
    pub busy: bool,
    pub rooms: Vec<RemoteRoom>,
    pub team: Vec<RemoteMember>,
    pub ask: Option<RemoteAsk>,
    pub diff: Option<DiffReport>,
    pub worktrees: Vec<String>,
    /// the window app's own state, served as it is in place of the rest
    pub raw: Option<Value>,
}

impl RemoteSnapshot {
    pub fn to_json(&self) -> Value {
        if let Some(raw) = &self.raw {
            return raw.clone();
        }
        let rooms: Vec<Value> = self
            .rooms
            .iter()
            .map(|r| {
                let lines: Vec<Value> = r
                    .lines
                    .iter()
                    .rev()
                    .take(80)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .map(|l| json!({"label": l.label, "text": l.text, "is_ai": l.is_ai}))
                    .collect();
                json!({
                    "name": r.name,
                    "unread": r.unread,
                    "needs_you": r.needs_you,
                    "worktree": r.worktree,
                    "lines": lines,
                })
            })
            .collect();
        let team: Vec<Value> = self
            .team
            .iter()
            .map(|m| json!({"name": m.name, "model": m.model, "alive": m.alive, "working": m.working, "promoted": m.promoted}))
            .collect();
        let ask = self.ask.as_ref().map(|a| json!({"id": a.id, "who": a.who, "name": a.name, "details": a.details}));
        let diff = self.diff.as_ref().map(|d| {
            json!({
                "label": d.label,
                "branch": d.branch,
                "summary": d.summary(),
                "fingerprint": d.fingerprint,
                "files": d.files.iter().map(|f| json!({"status": f.status.to_string(), "path": f.path, "added": f.added, "removed": f.removed})).collect::<Vec<_>>(),
                "patch": d.patch,
            })
        });
        json!({
            "project": self.project,
            "active_room": self.active_room,
            "busy": self.busy,
            "rooms": rooms,
            "team": team,
            "ask": ask,
            "diff": diff,
            "worktrees": self.worktrees,
        })
    }
}

/// Where files from the phone land, and which ones the PC offers it
#[derive(Default)]
pub struct Places {
    pub inbox: PathBuf,
    pub agent: PathBuf,
    /// the phone app, its version number is in the .version file beside it
    apk: PathBuf,
    out: Vec<PathBuf>,
    /// served in place of the Code page when set
    page: String,
    tailnet_only: bool,
    /// when the phone last asked for news
    seen: u64,
}

/// This PC, or a Tailscale address (100.64.0.0/10)
fn tailnet(peer: std::net::IpAddr) -> bool {
    peer.is_loopback() || matches!(peer, std::net::IpAddr::V4(ip) if ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]))
}

/// A page of the phone app: the shared head, style and script around its own body
pub fn page(body: &str) -> String {
    [PAGE_HEAD, body].concat()
}

pub struct Bridge {
    places: Arc<Mutex<Places>>,
    token_file: Option<PathBuf>,
    pub port: u16,
    pub lan: bool,
    token: Arc<Mutex<String>>,
    snapshot: Arc<Mutex<RemoteSnapshot>>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

fn generate_token() -> String {
    let mut out = String::with_capacity(32);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let pid = std::process::id() as u64;
    for i in 0..2 {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(nanos);
        h.write_u64(pid.wrapping_add(i));
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

fn eq_const_time(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn detect_lan_ip() -> Option<String> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    let ip = sock.local_addr().ok()?.ip();
    (!ip.is_loopback()).then(|| ip.to_string())
}

fn detect_tailscale_ip() -> Option<String> {
    // the full path too: a program started before Tailscale was installed does not have it on PATH
    let out = ["tailscale", r"C:\Program Files\Tailscale\tailscale.exe"].iter().find_map(|exe| crate::link::new_hidden(exe).args(["ip", "-4"]).stdin(Stdio::null()).output().ok())?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(String::from)
}

impl Bridge {
    pub fn start(lan: bool, tx: Sender<Msg>, initial: RemoteSnapshot) -> Result<Self, String> {
        Self::start_on(7730, lan, tx, initial)
    }

    pub fn start_on(first: u16, lan: bool, tx: Sender<Msg>, initial: RemoteSnapshot) -> Result<Self, String> {
        let host = if lan { "0.0.0.0" } else { "127.0.0.1" };
        // Prefer stable ports so phone bookmarks stay valid when available, else OS ephemeral port
        let listener = (first..=first + 10)
            .find_map(|p| TcpListener::bind((host, p)).ok())
            .or_else(|| TcpListener::bind((host, 0)).ok())
            .ok_or_else(|| "could not open local web port".to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;

        let token = Arc::new(Mutex::new(generate_token()));
        let snapshot = Arc::new(Mutex::new(initial));
        let stop = Arc::new(AtomicBool::new(false));
        let places = Arc::new(Mutex::new(Places::default()));

        let t_places = Arc::clone(&places);
        let t_tok = Arc::clone(&token);
        let t_snap = Arc::clone(&snapshot);
        let t_stop = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            let slots = Arc::new(());
            while !t_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, peer)) => {
                        if t_places.lock().is_ok_and(|p| p.tailnet_only) && !tailnet(peer.ip()) {
                            continue;
                        }
                        // Each live client holds one clone of `slots`, extra connections are dropped
                        if Arc::strong_count(&slots) > MAX_CLIENTS {
                            continue;
                        }
                        let slot = Arc::clone(&slots);
                        let (tok, snap, stop, tx) = (Arc::clone(&t_tok), Arc::clone(&t_snap), Arc::clone(&t_stop), tx.clone());
                        let places = Arc::clone(&t_places);
                        // Browsers open spare silent connections, which must not stall the others
                        thread::spawn(move || {
                            let _slot = slot;
                            let _ = stream.set_nonblocking(false);
                            let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
                            handle_client(&mut stream, &tok, &snap, &tx, &stop, &places);
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(60));
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            places,
            token_file: None,
            port,
            lan,
            token,
            snapshot,
            stop,
            handle: Some(handle),
        })
    }

    pub fn update(&self, snap: RemoteSnapshot) {
        if let Ok(mut guard) = self.snapshot.lock() {
            *guard = snap;
        }
    }

    /// The token is saved so a paired phone stays paired after Zwake restarts, /remote rotate drops it
    pub fn keep_token(&mut self, file: PathBuf) {
        match std::fs::read_to_string(&file) {
            Ok(saved) if saved.trim().len() == 32 => {
                if let Ok(mut guard) = self.token.lock() {
                    *guard = saved.trim().to_string();
                }
            }
            _ => {
                let _ = std::fs::write(&file, self.token());
            }
        }
        self.token_file = Some(file);
    }

    pub fn folders(&self, inbox: PathBuf, agent: PathBuf, apk: PathBuf) {
        if let Ok(mut places) = self.places.lock() {
            let _ = std::fs::create_dir_all(inbox.join(TO_PHONE));
            places.inbox = inbox;
            places.agent = agent;
            places.apk = apk;
        }
    }

    /// Checked here and not left to the firewall, which may hold older rules that let anyone in
    pub fn tailnet_only(&self) {
        if let Ok(mut places) = self.places.lock() {
            places.tailnet_only = true;
        }
    }

    pub fn seen(&self) -> u64 {
        self.places.lock().map_or(0, |p| p.seen)
    }

    pub fn serve(&self, html: String) {
        if let Ok(mut places) = self.places.lock() {
            places.page = html;
        }
    }

    pub fn offer(&self, file: PathBuf) {
        if let Ok(mut places) = self.places.lock() {
            places.out.push(file);
        }
    }

    pub fn rotate(&self) -> String {
        let fresh = generate_token();
        if let Some(file) = &self.token_file {
            let _ = std::fs::write(file, &fresh);
        }
        if let Ok(mut guard) = self.token.lock() {
            *guard = fresh.clone();
        }
        fresh
    }

    pub fn token(&self) -> String {
        self.token.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn urls(&self) -> Vec<String> {
        let tok = self.token();
        let mut out = vec![format!("http://127.0.0.1:{}/?token={tok}", self.port)];
        if self.lan {
            if let Some(ip) = detect_lan_ip() {
                out.push(format!("http://{ip}:{}/?token={tok}", self.port));
            }
            if let Some(ts) = detect_tailscale_ip() {
                out.push(format!("http://{ts}:{}/?token={tok}", self.port));
            }
        }
        out
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.stop();
    }
}

struct HttpRequest {
    method: String,
    path: String,
    query: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    length: usize,
}

enum Reject {
    // Silent, half sent or too slow: close without a reply
    Gone,
    Bad,
}

fn read_some(stream: &mut TcpStream, buf: &mut [u8], deadline: Instant) -> Result<usize, Reject> {
    // One limit for the whole request, so a trickling sender cannot hold a slot
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() || stream.set_read_timeout(Some(left)).is_err() {
        return Err(Reject::Gone);
    }
    match stream.read(buf) {
        Ok(0) | Err(_) => Err(Reject::Gone),
        Ok(n) => Ok(n),
    }
}

fn read_request(stream: &mut TcpStream) -> Result<HttpRequest, Reject> {
    let deadline = Instant::now() + READ_LIMIT;
    let mut buf = Vec::new();
    let mut tmp = [0u8; 2048];
    let header_end = loop {
        let n = read_some(stream, &mut tmp, deadline)?;
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        if buf.len() > MAX_HEADER {
            return Err(Reject::Bad);
        }
    };

    let head = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = head.lines();
    let first = lines.next().ok_or(Reject::Bad)?;
    let mut parts = first.split_whitespace();
    let method = parts.next().ok_or(Reject::Bad)?.to_string();
    let raw_target = parts.next().ok_or(Reject::Bad)?;
    let (path, query) = raw_target.split_once('?').map_or((raw_target.to_string(), String::new()), |(p, q)| (p.to_string(), q.to_string()));

    let mut headers = Vec::new();
    let mut content_len = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let k_low = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if k_low == "content-length" {
                content_len = val.parse::<usize>().map_err(|_| Reject::Bad)?;
            }
            headers.push((k_low, val));
        }
    }
    let upload = method == "POST" && path == "/api/upload";
    if content_len as u64 > if upload { MAX_UPLOAD } else { MAX_BODY as u64 } {
        return Err(Reject::Bad);
    }

    let mut body = buf[header_end + 4..].to_vec();
    while !upload && body.len() < content_len {
        let n = read_some(stream, &mut tmp, deadline)?;
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(content_len);

    Ok(HttpRequest { method, path, query, headers, body, length: content_len })
}

fn write_response(stream: &mut TcpStream, status: &str, content_type: &str, extra_headers: &[String], body: &[u8]) {
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n",
        body.len()
    );
    for h in extra_headers {
        head.push_str(h);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
}

fn query_value<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    query.split('&').find_map(|pair| pair.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v))
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%').then(|| text.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        out.push(hex.unwrap_or(bytes[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The name comes from the network: it must stay one plain file inside the inbox
fn clean_name(raw: &str) -> String {
    let name: String = raw.chars().map(|c| if c.is_control() || r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).take(120).collect();
    let name = name.trim_matches(|c| c == '.' || c == ' ');
    let stem = name.split('.').next().unwrap_or("").trim().to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()));
    match name {
        "" => "file".into(),
        _ if device => format!("_{name}"),
        _ => name.into(),
    }
}

/// Opens a new file, never over one that is there
fn create_new(folder: &Path, name: &str) -> std::io::Result<(PathBuf, std::fs::File)> {
    std::fs::create_dir_all(folder)?;
    let (stem, ext) = name.rsplit_once('.').map_or((name, String::new()), |(s, e)| (s, format!(".{e}")));
    for n in 1..1000 {
        let path = folder.join(if n == 1 { name.to_string() } else { format!("{stem} ({n}){ext}") });
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("too many files with that name"))
}

fn receive(stream: &mut TcpStream, req: &HttpRequest, file: &mut std::fs::File) -> std::io::Result<()> {
    let start = &req.body[..req.body.len().min(req.length)];
    file.write_all(start)?;
    // a slow mobile upload is fine, only a silent one is dropped
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    let want = (req.length - start.len()) as u64;
    if std::io::copy(&mut stream.take(want), file)? != want {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    Ok(())
}

fn upload(stream: &mut TcpStream, req: &HttpRequest, places: &Mutex<Places>) {
    let agent = query_value(&req.query, "to") == Some("agent");
    let folder = places.lock().map(|p| if agent { p.agent.clone() } else { p.inbox.clone() }).unwrap_or_default();
    if folder.as_os_str().is_empty() {
        return json_err(stream, "503 Service Unavailable", "no inbox set");
    }
    let name = clean_name(&percent_decode(query_value(&req.query, "name").unwrap_or("")));
    let saved = create_new(&folder, &name).and_then(|(path, mut file)| {
        receive(stream, req, &mut file).inspect_err(|_| {
            let _ = std::fs::remove_file(&path);
        })?;
        Ok(path)
    });
    match saved {
        Ok(path) => {
            let body = json!({"ok": true, "path": path.display().to_string()}).to_string();
            write_response(stream, "200 OK", "application/json", &[], body.as_bytes());
        }
        Err(e) => json_err(stream, "500 Internal Server Error", &format!("could not save: {e}")),
    }
}

/// The only files the phone can fetch: what /send offered and what sits in the To phone folder, newest first
fn shared(places: &Mutex<Places>) -> Vec<PathBuf> {
    let (mut files, folder) = match places.lock() {
        Ok(p) => (p.out.iter().rev().cloned().collect::<Vec<_>>(), p.inbox.join(TO_PHONE)),
        Err(_) => return Vec::new(),
    };
    let mut dropped: Vec<_> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        // a link in the folder is not followed
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()) && e.file_name() != "desktop.ini")
        .map(|e| (e.metadata().and_then(|m| m.modified()).ok(), e.path()))
        .collect();
    dropped.sort_by(|a, b| b.0.cmp(&a.0));
    files.extend(dropped.into_iter().map(|(_, path)| path));
    files.truncate(60);
    files
}

fn shown_name(file: &Path) -> String {
    file.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn download(stream: &mut TcpStream, query: &str, places: &Mutex<Places>) {
    let wanted = percent_decode(query_value(query, "name").unwrap_or(""));
    send_file(stream, shared(places).into_iter().find(|f| shown_name(f) == wanted));
}

fn send_file(stream: &mut TcpStream, path: Option<PathBuf>) {
    let opened = path.as_ref().and_then(|p| std::fs::File::open(p).ok());
    let (Some(path), Some(mut file)) = (path, opened) else {
        return write_response(stream, "404 Not Found", "text/plain; charset=utf-8", &[], b"not found");
    };
    let Ok(length) = file.metadata().map(|m| m.len()) else { return };
    let name = clean_name(&path.file_name().unwrap_or_default().to_string_lossy());
    let plain: String = name.chars().map(|c| if c.is_ascii() { c } else { '_' }).collect();
    let encoded: String = name.bytes().map(|b| if b.is_ascii_alphanumeric() || b == b'.' { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    // Android only reads the name when nothing follows it, so the second form is kept for names that need it
    let extra = if plain == name { String::new() } else { format!("; filename*=UTF-8''{encoded}") };
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {length}\r\nContent-Disposition: attachment; filename=\"{plain}\"{extra}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
    );
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    if stream.write_all(head.as_bytes()).is_ok() {
        let _ = std::io::copy(&mut file, stream);
    }
}

fn cookie_token(headers: &[(String, String)]) -> Option<&str> {
    headers.iter().find(|(k, _)| k == "cookie").and_then(|(_, v)| {
        v.split(';').find_map(|part| part.trim().split_once('=').filter(|(k, _)| *k == "zwake_tok").map(|(_, val)| val.trim()))
    })
}

fn bearer_token(headers: &[(String, String)]) -> Option<&str> {
    headers
        .iter()
        .find(|(k, _)| k == "authorization")
        .and_then(|(_, v)| v.strip_prefix("Bearer ").map(str::trim))
        .or_else(|| headers.iter().find(|(k, _)| k == "x-zwake-token").map(|(_, v)| v.trim()))
}

fn json_err(stream: &mut TcpStream, status: &str, msg: &str) {
    let body = json!({"ok": false, "error": msg}).to_string();
    write_response(stream, status, "application/json", &[], body.as_bytes());
}

fn dispatch_action(
    stream: &mut TcpStream,
    tx: &Sender<Msg>,
    action: RemoteAction,
    reply_rx: std::sync::mpsc::Receiver<Result<String, String>>,
) {
    if tx.send(Msg::From("remote".into(), Event::Remote(action))).is_err() {
        json_err(stream, "503 Service Unavailable", "Zwake closed");
        return;
    }
    match reply_rx.recv_timeout(Duration::from_secs(10)) {
        Ok(Ok(msg)) => {
            let body = json!({"ok": true, "message": msg}).to_string();
            write_response(stream, "200 OK", "application/json", &[], body.as_bytes());
        }
        Ok(Err(err)) => json_err(stream, "409 Conflict", &err),
        Err(_) => json_err(stream, "504 Gateway Timeout", "Zwake did not respond in time"),
    }
}

fn handle_client(stream: &mut TcpStream, token: &Arc<Mutex<String>>, snapshot: &Arc<Mutex<RemoteSnapshot>>, tx: &Sender<Msg>, stop: &AtomicBool, places: &Mutex<Places>) {
    let req = match read_request(stream) {
        Ok(req) => req,
        Err(Reject::Gone) => return,
        Err(Reject::Bad) => return write_response(stream, "400 Bad Request", "text/plain; charset=utf-8", &[], b"bad request"),
    };
    // /remote off may have happened while this request was still arriving
    if stop.load(Ordering::Relaxed) {
        return;
    }
    // Browsers fetch these without the cookie, and neither holds anything private
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/icon.png") => return write_response(stream, "200 OK", "image/png", &[], ICON_PNG),
        ("GET", "/manifest.webmanifest") => return write_response(stream, "200 OK", "application/manifest+json", &[], MANIFEST.as_bytes()),
        _ => {}
    }

    let expected = token.lock().map(|g| g.clone()).unwrap_or_default();
    let supplied_query = query_value(&req.query, "token");
    let supplied = supplied_query
        .or_else(|| bearer_token(&req.headers))
        .or_else(|| cookie_token(&req.headers));

    let authed = supplied.is_some_and(|s| eq_const_time(s.as_bytes(), expected.as_bytes()));
    if !authed {
        write_response(stream, "401 Unauthorized", "text/html; charset=utf-8", &[], UNAUTH_HTML.as_bytes());
        return;
    }

    // Strip the token from the URL bar once paired, keeping it in an HttpOnly cookie
    if req.method == "GET" && req.path == "/" && supplied_query.is_some() {
        let cookie = format!("Set-Cookie: zwake_tok={expected}; HttpOnly; SameSite=Lax; Path=/; Max-Age=2592000");
        let loc = "Location: /".to_string();
        write_response(stream, "302 Found", "text/plain; charset=utf-8", &[cookie, loc], b"redirecting");
        return;
    }

    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/") => {
            let own = places.lock().map(|p| p.page.clone()).unwrap_or_default();
            let html = if own.is_empty() { PAGE_HTML } else { &own };
            write_response(stream, "200 OK", "text/html; charset=utf-8", &[], html.as_bytes());
        }
        ("POST", "/api/cmd") => {
            if !snapshot.lock().is_ok_and(|s| s.raw.is_some()) {
                return json_err(stream, "404 Not Found", "not this app");
            }
            let raw = String::from_utf8_lossy(&req.body).into_owned();
            let (reply_tx, reply_rx) = std::sync::mpsc::channel();
            dispatch_action(stream, tx, RemoteAction::Cmd { raw, reply: reply_tx }, reply_rx);
        }
        ("GET", "/api/state") => {
            if let Ok(mut p) = places.lock() {
                p.seen = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
            }
            let mut state = snapshot.lock().map(|s| s.to_json()).unwrap_or_else(|_| json!({}));
            state["files"] = json!(shared(places).iter().map(|f| shown_name(f)).collect::<Vec<_>>());
            let body = state.to_string();
            write_response(stream, "200 OK", "application/json; charset=utf-8", &[], body.as_bytes());
        }
        ("GET", "/api/app") => {
            let apk = places.lock().map(|p| p.apk.clone()).unwrap_or_default();
            let version = std::fs::read_to_string(apk.with_extension("version")).ok().and_then(|v| v.trim().parse::<u64>().ok());
            let body = json!({"version": version.unwrap_or(0)}).to_string();
            write_response(stream, "200 OK", "application/json", &[], body.as_bytes());
        }
        ("GET", "/app.apk") => send_file(stream, places.lock().ok().map(|p| p.apk.clone())),
        ("POST", "/api/upload") => upload(stream, &req, places),
        ("GET", "/api/file") => download(stream, &req.query, places),
        ("POST", "/api/send") => {
            let Ok(v) = serde_json::from_slice::<Value>(&req.body) else {
                return json_err(stream, "400 Bad Request", "invalid request body");
            };
            let Some(room_u64) = v["room"].as_u64() else {
                return json_err(stream, "400 Bad Request", "room is required");
            };
            let room = room_u64 as usize;
            let text = v["text"].as_str().unwrap_or("").trim().to_string();
            if text.is_empty() {
                return json_err(stream, "400 Bad Request", "message cannot be empty");
            }
            if let Ok(snap) = snapshot.lock() {
                if snap.busy {
                    return json_err(stream, "409 Conflict", "Zwake is busy while an AI is working");
                }
                if room >= snap.rooms.len() {
                    return json_err(stream, "400 Bad Request", "unknown room");
                }
            }
            let (reply_tx, reply_rx) = std::sync::mpsc::channel();
            dispatch_action(stream, tx, RemoteAction::Send { room, text, reply: reply_tx }, reply_rx);
        }
        ("POST", "/api/ask") => {
            let Ok(v) = serde_json::from_slice::<Value>(&req.body) else {
                return json_err(stream, "400 Bad Request", "invalid request body");
            };
            let (Some(id), Some(allow)) = (v["id"].as_u64(), v["allow"].as_bool()) else {
                return json_err(stream, "400 Bad Request", "question id and allow flag required");
            };
            {
                let Ok(mut snap) = snapshot.lock() else {
                    return json_err(stream, "500 Internal Server Error", "state unavailable");
                };
                if snap.ask.as_ref().is_some_and(|a| a.id == id) {
                    // Consume immediately so repeated phone taps cannot slip in before the next state sync
                    snap.ask = None;
                } else {
                    return json_err(stream, "409 Conflict", "question is no longer waiting");
                }
            }
            let (reply_tx, reply_rx) = std::sync::mpsc::channel();
            dispatch_action(stream, tx, RemoteAction::AnswerAsk { id, allow, reply: reply_tx }, reply_rx);
        }
        ("POST", "/api/diff") => {
            let Ok(v) = serde_json::from_slice::<Value>(&req.body) else {
                return json_err(stream, "400 Bad Request", "invalid request body");
            };
            match v["action"].as_str().unwrap_or("") {
                "refresh" => {
                    let room = v["room"].as_u64().unwrap_or(0) as usize;
                    if let Ok(snap) = snapshot.lock()
                        && room >= snap.rooms.len()
                    {
                        return json_err(stream, "400 Bad Request", "unknown room");
                    }
                    let (reply_tx, reply_rx) = std::sync::mpsc::channel();
                    dispatch_action(stream, tx, RemoteAction::RefreshDiff { room, reply: reply_tx }, reply_rx);
                }
                "merge" => {
                    if v["confirm"].as_bool() != Some(true) {
                        return json_err(stream, "400 Bad Request", "confirmation required");
                    }
                    let Some(name) = v["name"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from) else {
                        return json_err(stream, "400 Bad Request", "worktree name required");
                    };
                    let Some(expected_fingerprint) = v["fingerprint"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from) else {
                        return json_err(stream, "400 Bad Request", "diff fingerprint required; refresh diff first");
                    };
                    if snapshot.lock().is_ok_and(|s| s.busy) {
                        return json_err(stream, "409 Conflict", "Zwake is busy while an AI is working");
                    }
                    let (reply_tx, reply_rx) = std::sync::mpsc::channel();
                    dispatch_action(
                        stream,
                        tx,
                        RemoteAction::MergeWorktree { name, expected_fingerprint, reply: reply_tx },
                        reply_rx,
                    );
                }
                "discard" => {
                    if v["confirm"].as_bool() != Some(true) {
                        return json_err(stream, "400 Bad Request", "confirmation required");
                    }
                    let Some(name) = v["name"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from) else {
                        return json_err(stream, "400 Bad Request", "worktree name required");
                    };
                    if snapshot.lock().is_ok_and(|s| s.busy) {
                        return json_err(stream, "409 Conflict", "Zwake is busy while an AI is working");
                    }
                    let (reply_tx, reply_rx) = std::sync::mpsc::channel();
                    dispatch_action(stream, tx, RemoteAction::DiscardWorktree { name, reply: reply_tx }, reply_rx);
                }
                _ => json_err(stream, "400 Bad Request", "unknown diff action"),
            }
        }
        _ => write_response(stream, "404 Not Found", "text/plain; charset=utf-8", &[], b"not found"),
    }
}

macro_rules! app_head {
    () => {
        r##"<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="theme-color" content="#0c0c0e">
<meta name="apple-mobile-web-app-capable" content="yes">
<meta name="apple-mobile-web-app-title" content="Zwake">
<link rel="manifest" href="/manifest.webmanifest">
<link rel="icon" type="image/png" href="/icon.png">
<link rel="apple-touch-icon" href="/icon.png">
<title>Azaro Zwake</title>
"##
    };
}

const UNAUTH_HTML: &str = concat!(
    "<!doctype html><html><head>",
    app_head!(),
    r##"<style>body{background:#0c0c0e;color:#ebebeb;font-family:ui-monospace,Consolas,monospace;display:flex;align-items:center;justify-content:center;min-height:100dvh;margin:0}form{box-sizing:border-box;background:#15151a;border:1px solid #2b2b34;border-radius:10px;padding:20px;max-width:340px;width:92%;font-size:14px;line-height:1.5}img{width:56px;height:56px;image-rendering:pixelated}h2{margin:8px 0;color:#fff601;font-size:18px}input,button{width:100%;box-sizing:border-box;min-height:44px;border-radius:6px;font:inherit;font-size:16px}input{padding:10px;border:1px solid #2b2b34;background:#0c0c0e;color:#fff;margin:12px 0}button{border:0;background:#fff601;color:#000;font-weight:700}</style></head><body><form method="GET" action="/" onsubmit="pair(event)"><img src="/icon.png" alt="Azaro Zwake logo"><h2>AZARO ZWAKE</h2><div>This phone is not paired. Open the new link from Zwake, or paste it here.</div><input name="token" id="link" placeholder="Paste the link" autocomplete="off" required><button type="submit">Connect</button></form><script>function pair(e){e.preventDefault();const v=document.getElementById('link').value.trim();const m=v.match(/token=([0-9a-f]+)/i);location.href='/?token='+encodeURIComponent(m?m[1]:v)}</script></body></html>"##
);

macro_rules! page_head {
    () => {
        concat!("<!doctype html>\n<html>\n<head>\n", app_head!(), "<style>\n", include_str!("web/style.css"), "</style>\n<script>\n", include_str!("web/common.js"), "</script>\n")
    };
}
const PAGE_HEAD: &str = page_head!();
const PAGE_HTML: &str = concat!(page_head!(), include_str!("web/page.html"));

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    fn http_roundtrip(port: u16, req: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(req.as_bytes()).unwrap();
        let mut resp = String::new();
        let _ = s.read_to_string(&mut resp);
        resp
    }

    #[test]
    fn rejects_unauthenticated_and_pairs_with_token() {
        let (tx, rx) = channel();
        let snap = RemoteSnapshot {
            project: "Azaro".into(),
            rooms: vec![RemoteRoom { name: "global".into(), ..Default::default() }],
            ..Default::default()
        };
        let mut bridge = Bridge::start(false, tx, snap).unwrap();
        let tok = bridge.token();

        let unauth = http_roundtrip(bridge.port, "GET /api/state HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
        assert!(unauth.starts_with("HTTP/1.1 401"));

        let unauth_post = http_roundtrip(bridge.port, "POST /api/send HTTP/1.1\r\nHost: localhost\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}");
        assert!(unauth_post.starts_with("HTTP/1.1 401"));

        let wrong = http_roundtrip(bridge.port, "GET /api/state HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer bad\r\nConnection: close\r\n\r\n");
        assert!(wrong.starts_with("HTTP/1.1 401"));

        let redirect = http_roundtrip(bridge.port, &format!("GET /?token={tok} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"));
        assert!(redirect.starts_with("HTTP/1.1 302") && redirect.contains(&format!("zwake_tok={tok}")));

        let ok = http_roundtrip(bridge.port, &format!("GET /api/state HTTP/1.1\r\nHost: localhost\r\nCookie: zwake_tok={tok}\r\nConnection: close\r\n\r\n"));
        assert!(ok.starts_with("HTTP/1.1 200") && ok.contains("\"project\":\"Azaro\""));

        let worker = thread::spawn(move || {
            match rx.recv().unwrap() {
                Msg::From(_, Event::Remote(RemoteAction::Send { room: 0, text, reply })) => {
                    let _ = reply.send(Ok("sent".into()));
                    text
                }
                _ => panic!("expected remote send action"),
            }
        });
        let post = "POST /api/send HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer ".to_string()
            + &tok
            + "\r\nContent-Type: application/json\r\nContent-Length: 23\r\nConnection: close\r\n\r\n{\"room\":0,\"text\":\"go!\"}";
        let sent = http_roundtrip(bridge.port, &post);
        assert!(sent.starts_with("HTTP/1.1 200") && sent.contains("\"ok\":true"));
        assert_eq!(worker.join().unwrap(), "go!");

        bridge.stop();
    }

    fn post_json(port: u16, tok: &str, path: &str, body: &str) -> String {
        let req = format!(
            "POST {path} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {tok}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        http_roundtrip(port, &req)
    }

    #[test]
    fn old_or_repeated_allow_cannot_approve_newer_question() {
        let (tx, rx) = channel();
        let mut snap = RemoteSnapshot {
            project: "Azaro".into(),
            rooms: vec![RemoteRoom { name: "global".into(), ..Default::default() }],
            ask: Some(RemoteAsk { id: 1, who: "claude".into(), name: "Bash".into(), details: vec![] }),
            ..Default::default()
        };
        let mut bridge = Bridge::start(false, tx, snap.clone()).unwrap();
        let tok = bridge.token();

        let no_id = post_json(bridge.port, &tok, "/api/ask", r#"{"allow":true}"#);
        assert!(no_id.starts_with("HTTP/1.1 400") && no_id.contains("\"ok\":false"));
        assert!(rx.try_recv().is_err());

        let wrong_id = post_json(bridge.port, &tok, "/api/ask", r#"{"id":99,"allow":true}"#);
        assert!(wrong_id.starts_with("HTTP/1.1 409") && wrong_id.contains("\"ok\":false"));
        assert!(rx.try_recv().is_err());

        let responder = thread::spawn(move || {
            let mut got = Vec::new();
            while let Ok(msg) = rx.recv() {
                if let Msg::From(_, Event::Remote(RemoteAction::AnswerAsk { id, allow, reply })) = msg {
                    got.push((id, allow));
                    let _ = reply.send(Ok("ok".into()));
                }
            }
            got
        });

        let first = post_json(bridge.port, &tok, "/api/ask", r#"{"id":1,"allow":true}"#);
        assert!(first.starts_with("HTTP/1.1 200") && first.contains("\"ok\":true"));

        let repeated = post_json(bridge.port, &tok, "/api/ask", r#"{"id":1,"allow":true}"#);
        assert!(repeated.starts_with("HTTP/1.1 409") && repeated.contains("\"ok\":false"));

        snap.ask = Some(RemoteAsk { id: 2, who: "claude".into(), name: "Write".into(), details: vec![] });
        bridge.update(snap);

        let stale = post_json(bridge.port, &tok, "/api/ask", r#"{"id":1,"allow":true}"#);
        assert!(stale.starts_with("HTTP/1.1 409") && stale.contains("\"ok\":false"));

        let second = post_json(bridge.port, &tok, "/api/ask", r#"{"id":2,"allow":false}"#);
        assert!(second.starts_with("HTTP/1.1 200") && second.contains("\"ok\":true"));

        bridge.stop();
        assert_eq!(responder.join().unwrap(), vec![(1, true), (2, false)]);
    }

    #[test]
    fn rejects_actions_when_busy_or_unconfirmed() {
        let (tx, rx) = channel();
        let snap = RemoteSnapshot {
            project: "Azaro".into(),
            busy: true,
            rooms: vec![RemoteRoom { name: "global".into(), worktree: Some("feat".into()), ..Default::default() }],
            worktrees: vec!["feat".into()],
            ..Default::default()
        };
        let mut bridge = Bridge::start(false, tx, snap).unwrap();
        let tok = bridge.token();

        let busy_send = post_json(bridge.port, &tok, "/api/send", r#"{"room":0,"text":"hi"}"#);
        assert!(busy_send.starts_with("HTTP/1.1 409") && busy_send.contains("busy"));

        let no_confirm_merge = post_json(bridge.port, &tok, "/api/diff", r#"{"action":"merge","name":"feat","fingerprint":"abc"}"#);
        assert!(no_confirm_merge.starts_with("HTTP/1.1 400") && no_confirm_merge.contains("confirmation"));

        let no_fp_merge = post_json(bridge.port, &tok, "/api/diff", r#"{"action":"merge","name":"feat","confirm":true}"#);
        assert!(no_fp_merge.starts_with("HTTP/1.1 400") && no_fp_merge.contains("fingerprint"));

        let busy_merge = post_json(bridge.port, &tok, "/api/diff", r#"{"action":"merge","name":"feat","confirm":true,"fingerprint":"abc"}"#);
        assert!(busy_merge.starts_with("HTTP/1.1 409") && busy_merge.contains("busy"));

        let no_confirm_discard = post_json(bridge.port, &tok, "/api/diff", r#"{"action":"discard","name":"feat"}"#);
        assert!(no_confirm_discard.starts_with("HTTP/1.1 400") && no_confirm_discard.contains("confirmation"));

        let busy_discard = post_json(bridge.port, &tok, "/api/diff", r#"{"action":"discard","name":"feat","confirm":true}"#);
        assert!(busy_discard.starts_with("HTTP/1.1 409") && busy_discard.contains("busy"));

        assert!(rx.try_recv().is_err());
        bridge.stop();
    }

    #[test]
    fn silent_or_half_sent_connections_do_not_stall_or_get_bad_request() {
        let (tx, _rx) = channel();
        let mut bridge = Bridge::start(false, tx, RemoteSnapshot::default()).unwrap();
        let get = format!("GET /api/state HTTP/1.1\r\nAuthorization: Bearer {}\r\n\r\n", bridge.token());

        let mut silent = TcpStream::connect(("127.0.0.1", bridge.port)).unwrap();
        let started = Instant::now();
        assert!(http_roundtrip(bridge.port, &get).starts_with("HTTP/1.1 200"));
        assert!(started.elapsed() < Duration::from_secs(1));

        let mut half = TcpStream::connect(("127.0.0.1", bridge.port)).unwrap();
        half.write_all(b"GET / HT").unwrap();
        half.shutdown(std::net::Shutdown::Write).unwrap();
        for s in [&mut silent, &mut half] {
            let mut resp = String::new();
            let _ = s.read_to_string(&mut resp);
            assert_eq!(resp, "");
        }

        for bad in ["nonsense\r\n\r\n", "GET / HTTP/1.1\r\nContent-Length: x\r\n\r\n", "GET / HTTP/1.1\r\nContent-Length: 999999\r\n\r\n"] {
            assert!(http_roundtrip(bridge.port, bad).starts_with("HTTP/1.1 400"), "{bad}");
        }
        bridge.stop();
    }

    #[test]
    fn connections_over_the_cap_are_closed() {
        let (tx, _rx) = channel();
        let mut bridge = Bridge::start(false, tx, RemoteSnapshot::default()).unwrap();
        let held: Vec<_> = (0..MAX_CLIENTS).map(|_| TcpStream::connect(("127.0.0.1", bridge.port)).unwrap()).collect();
        assert_eq!(http_roundtrip(bridge.port, "GET /icon.png HTTP/1.1\r\n\r\n"), "");
        drop(held);
        bridge.stop();
    }

    #[test]
    fn only_icon_and_manifest_load_without_the_token() {
        let (tx, _rx) = channel();
        let snap = RemoteSnapshot { project: "SecretProject".into(), ..Default::default() };
        let mut bridge = Bridge::start(false, tx, snap).unwrap();
        let tok = bridge.token();
        let get = |path: &str| {
            let mut s = TcpStream::connect(("127.0.0.1", bridge.port)).unwrap();
            s.write_all(format!("GET {path} HTTP/1.1\r\n\r\n").as_bytes()).unwrap();
            let mut resp = Vec::new();
            let _ = s.read_to_end(&mut resp);
            String::from_utf8_lossy(&resp).into_owned()
        };

        assert!(get("/icon.png").starts_with("HTTP/1.1 200"));
        let manifest = get("/manifest.webmanifest");
        assert!(manifest.starts_with("HTTP/1.1 200") && !manifest.contains(&tok) && !manifest.contains("SecretProject"));
        assert!(serde_json::from_str::<Value>(MANIFEST).is_ok());
        for path in ["/", "/api/state", "/favicon.ico", "/icon.png/..", "/other"] {
            assert!(get(path).starts_with("HTTP/1.1 401"), "{path}");
        }
        assert!(post_json(bridge.port, "wrong", "/icon.png", "{}").starts_with("HTTP/1.1 401"));
        assert!(get(&format!("/?token={tok}")).contains("Max-Age="));
        for page in [UNAUTH_HTML, PAGE_HTML] {
            assert!(page.contains("/manifest.webmanifest") && page.contains("apple-touch-icon"));
        }
        bridge.stop();
    }

    #[test]
    fn files_go_both_ways_and_stay_inside_the_inbox() {
        let root = std::env::temp_dir().join(format!("zwake-files-{}", generate_token()));
        let (tx, _rx) = channel();
        let mut bridge = Bridge::start(false, tx, RemoteSnapshot::default()).unwrap();
        bridge.keep_token(std::env::temp_dir().join(format!("zwake-tok-{}", generate_token())));
        bridge.folders(root.join("pc"), root.join("agent"), root.join("app.apk"));
        let tok = bridge.token();

        let denied = post_json(bridge.port, "wrong", "/api/upload?name=a.txt", "no");
        assert!(denied.starts_with("HTTP/1.1 401") && !root.join("pc").join("a.txt").exists());
        for _ in 0..2 {
            assert!(post_json(bridge.port, &tok, "/api/upload?to=pc&name=..%2F..%5Ca%20b.txt", "hello").starts_with("HTTP/1.1 200"));
        }
        let names: Vec<_> = std::fs::read_dir(root.join("pc")).unwrap().map(|e| e.unwrap()).filter(|e| e.path().is_file()).map(|e| e.file_name()).collect();
        assert_eq!(names.len(), 2, "{names:?}");
        assert_eq!(std::fs::read_to_string(root.join("pc").join("_.._a b.txt")).unwrap(), "hello");
        assert_eq!(clean_name("NUL.txt"), "_NUL.txt");
        assert_eq!(clean_name(".."), "file");

        std::fs::write(root.join("app.apk"), "APK").unwrap();
        std::fs::write(root.join("app.version"), "600\r\n").unwrap();
        let get = |path: &str| http_roundtrip(bridge.port, &format!("GET {path} HTTP/1.1\r\nAuthorization: Bearer {tok}\r\n\r\n"));
        assert!(get("/api/app").ends_with(r#"{"version":600}"#));
        assert!(get("/app.apk").ends_with("APK"));
        assert!(http_roundtrip(bridge.port, "GET /app.apk HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 401"));

        bridge.offer(root.join("pc").join("_.._a b.txt"));
        let got = http_roundtrip(bridge.port, &format!("GET /api/file?name=_.._a%20b.txt HTTP/1.1\r\nAuthorization: Bearer {tok}\r\n\r\n"));
        assert!(got.starts_with("HTTP/1.1 200") && got.ends_with("hello"), "{got}");
        assert!(got.contains("filename=\"_.._a b.txt\"\r\n"), "{got}");
        let missing = http_roundtrip(bridge.port, &format!("GET /api/file?name=..%2Fapp.apk HTTP/1.1\r\nAuthorization: Bearer {tok}\r\n\r\n"));
        assert!(missing.starts_with("HTTP/1.1 404"));
        std::fs::write(root.join("pc").join(TO_PHONE).join("cat.jpg"), "meow").unwrap();
        assert!(get("/api/state").contains("cat.jpg"));
        assert!(get("/api/file?name=cat.jpg").ends_with("meow"));
        bridge.stop();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_saved_token_survives_a_restart_and_rotate_replaces_it() {
        let file = std::env::temp_dir().join(format!("zwake-tok-{}", generate_token()));
        let start = || {
            let (tx, _rx) = channel();
            let mut bridge = Bridge::start(false, tx, RemoteSnapshot::default()).unwrap();
            bridge.keep_token(file.clone());
            bridge
        };
        let first = start().token();
        let again = start();
        assert_eq!(again.token(), first);
        let fresh = again.rotate();
        assert_eq!(start().token(), fresh);
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn constant_time_compare_checks_length_and_bytes() {
        for (ip, ours) in [("127.0.0.1", true), ("100.101.102.103", true), ("192.168.1.100", false), ("100.128.0.1", false), ("8.8.8.8", false)] {
            assert_eq!(tailnet(ip.parse().unwrap()), ours, "{ip}");
        }
        assert!(eq_const_time(b"abc123", b"abc123"));
        assert!(!eq_const_time(b"abc123", b"abc124"));
        assert!(!eq_const_time(b"abc123", b"abc12"));
    }
}
