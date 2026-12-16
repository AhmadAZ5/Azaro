// Token-protected local HTTP bridge so you can watch chats, review diffs, and approve/steer from a phone or browser
use crate::link::{Event, Msg};
use crate::worktree::DiffReport;
use serde_json::{Value, json};
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MAX_BODY: usize = 64 * 1024;
const MAX_HEADER: usize = 16 * 1024;
const MAX_CLIENTS: usize = 16;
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
}

impl RemoteSnapshot {
    pub fn to_json(&self) -> Value {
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

pub struct Bridge {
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
    let out = Command::new("tailscale").args(["ip", "-4"]).stdin(Stdio::null()).output().ok()?;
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
        let host = if lan { "0.0.0.0" } else { "127.0.0.1" };
        // Prefer stable ports 7730..7740 so phone bookmarks stay valid when available, else OS ephemeral port
        let listener = (7730..=7740)
            .find_map(|p| TcpListener::bind((host, p)).ok())
            .or_else(|| TcpListener::bind((host, 0)).ok())
            .ok_or_else(|| "could not open local web port".to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;

        let token = Arc::new(Mutex::new(generate_token()));
        let snapshot = Arc::new(Mutex::new(initial));
        let stop = Arc::new(AtomicBool::new(false));

        let t_tok = Arc::clone(&token);
        let t_snap = Arc::clone(&snapshot);
        let t_stop = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            let slots = Arc::new(());
            while !t_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        // Each live client holds one clone of `slots`, extra connections are dropped
                        if Arc::strong_count(&slots) > MAX_CLIENTS {
                            continue;
                        }
                        let slot = Arc::clone(&slots);
                        let (tok, snap, stop, tx) = (Arc::clone(&t_tok), Arc::clone(&t_snap), Arc::clone(&t_stop), tx.clone());
                        // Browsers open spare silent connections, which must not stall the others
                        thread::spawn(move || {
                            let _slot = slot;
                            let _ = stream.set_nonblocking(false);
                            let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
                            handle_client(&mut stream, &tok, &snap, &tx, &stop);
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

    pub fn rotate(&self) -> String {
        let fresh = generate_token();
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
    if content_len > MAX_BODY {
        return Err(Reject::Bad);
    }

    let mut body = buf[header_end + 4..].to_vec();
    while body.len() < content_len {
        let n = read_some(stream, &mut tmp, deadline)?;
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(content_len);

    Ok(HttpRequest { method, path, query, headers, body })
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

fn query_token(query: &str) -> Option<&str> {
    query.split('&').find_map(|pair| pair.split_once('=').filter(|(k, _)| *k == "token").map(|(_, v)| v))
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

fn handle_client(stream: &mut TcpStream, token: &Arc<Mutex<String>>, snapshot: &Arc<Mutex<RemoteSnapshot>>, tx: &Sender<Msg>, stop: &AtomicBool) {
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
    let supplied_query = query_token(&req.query);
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
        ("GET", "/") => write_response(stream, "200 OK", "text/html; charset=utf-8", &[], PAGE_HTML.as_bytes()),
        ("GET", "/api/state") => {
            let body = snapshot.lock().map(|s| s.to_json().to_string()).unwrap_or_else(|_| "{}".into());
            write_response(stream, "200 OK", "application/json; charset=utf-8", &[], body.as_bytes());
        }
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

const PAGE_HTML: &str = concat!(
    "<!doctype html>\n<html>\n<head>\n",
    app_head!(),
    r##"<style>
  :root{--bg:#0c0c0e;--panel:#15151a;--bar:#101014;--border:#2b2b34;--yellow:#fff601;--aqua:#00f1e7;--green:#3dff7a;--red:#ff4d5e;--text:#ebebeb;--muted:#888}
  *{box-sizing:border-box}
  body{margin:0;background:var(--bg);color:var(--text);font-family:ui-monospace,SFMono-Regular,Consolas,monospace;display:flex;flex-direction:column;height:100dvh;overflow:hidden;overflow-wrap:anywhere}
  button{min-height:44px;min-width:44px;border-radius:6px;padding:8px 14px;font:inherit;font-size:14px;cursor:pointer}
  button:disabled{opacity:.45;cursor:not-allowed}
  header{padding:8px 12px;border-bottom:1px solid var(--border);display:flex;align-items:center;gap:8px;background:var(--bar)}
  header img{width:32px;height:32px;image-rendering:pixelated}
  .brand{background:var(--yellow);color:#000;font-weight:700;padding:2px 8px;border-radius:4px;font-size:12px;white-space:nowrap}
  .proj{flex:1;min-width:0;color:var(--aqua);font-size:12px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
  .tabs{display:flex;flex-shrink:0;gap:6px;overflow-x:auto;padding:8px 12px;border-bottom:1px solid var(--border)}
  .tab{flex-shrink:0;border:1px solid var(--border);background:var(--panel);color:var(--text);white-space:nowrap}
  .tab.active{border-color:var(--yellow);color:var(--yellow)}
  .tab.needs{border-color:var(--red);color:var(--red)}
  .team{display:flex;flex-shrink:0;gap:6px;overflow-x:auto;padding:6px 12px;border-bottom:1px solid var(--border);font-size:11px;color:var(--muted);white-space:nowrap}
  .chip{padding:2px 7px;border-radius:99px;border:1px solid var(--border)}
  .chip.work{border-color:var(--aqua);color:var(--aqua)}
  .ask{margin:8px 12px 0;padding:10px;border:1px solid var(--red);border-radius:8px;background:#211216}
  .ask h4{margin:0 0 6px;color:var(--red);font-size:13px}
  .ask pre{margin:0 0 8px;white-space:pre-wrap;font-size:12px;max-height:22dvh;overflow:auto;color:#ddd}
  .btns{display:flex;flex-wrap:wrap;gap:8px}
  button.ok,button.no{border:0;color:#000;font-weight:700;flex:1}
  button.ok{background:var(--green)}
  button.no{background:var(--red)}
  button.sec{background:var(--panel);color:var(--aqua);border:1px solid var(--border)}
  main{flex:1;min-height:0;overflow:auto;padding:10px 12px;display:flex;flex-direction:column;gap:8px}
  .msg{padding:8px 10px;border-radius:8px;background:var(--panel);border:1px solid var(--border);font-size:13px;line-height:1.4;white-space:pre-wrap}
  .msg.ai{border-left:3px solid var(--aqua)}
  .msg .who{font-weight:700;color:var(--yellow);font-size:11px;margin-bottom:3px}
  .diff-line.add{color:var(--green)}.diff-line.del{color:var(--red)}.diff-line.hdr{color:var(--aqua)}
  .notice{margin:8px 12px 0;padding:8px 10px;border-radius:6px;font-size:12px;border:1px solid var(--aqua);background:#101c1c;color:var(--aqua);display:none}
  .notice.err{border-color:var(--red);background:#211216;color:var(--red)}
  .confirm{margin-top:8px;padding:8px;border:1px solid var(--yellow);border-radius:6px;background:#19180d;font-size:12px}
  form.bar{display:flex;gap:8px;padding:10px 12px;border-top:1px solid var(--border);background:var(--bar)}
  input.msgbox{flex:1;min-width:0;min-height:44px;padding:10px;border-radius:6px;border:1px solid var(--border);background:var(--panel);color:var(--text);font-family:inherit;font-size:16px}
  button.send{background:var(--yellow);color:#000;border:0;font-weight:700}
</style>
</head>
<body>
<header>
  <img src="/icon.png" alt="">
  <span class="brand">AZARO ZWAKE</span>
  <span class="proj" id="proj">connecting...</span>
  <button class="sec" onclick="toggleView()" id="viewbtn">Diff</button>
</header>
<div class="team" id="team"></div>
<div class="tabs" id="tabs"></div>
<div class="notice" id="notice"></div>
<div id="askbox"></div>
<main id="feed"></main>
<form class="bar" onsubmit="sendMsg(event)">
  <input class="msgbox" id="inp" placeholder="Message Zwake or type go..." autocomplete="off">
  <button class="send" id="sendbtn" type="submit">Send</button>
</form>
<script>
let state = null, room = 0, view = 'chat', pendingConfirm = null, shown = '';
// Redraw only what changed, so a refresh never moves what is being read
function paint(el, html){
  if(el._html === html) return false;
  const x = el.scrollLeft;
  el.innerHTML = el._html = html;
  el.scrollLeft = x;
  return true;
}
function paintFeed(html){
  const feed = document.getElementById('feed');
  const key = view + ':' + room;
  const fresh = shown !== key;
  const top = feed.scrollTop, edge = feed.getBoundingClientRect().top;
  const atBottom = feed.scrollHeight - top - feed.clientHeight < 60;
  // Old chat lines drop off the top, so hold on to the message being read, not the pixel offset
  const seen = [...feed.children].find(c => c.getBoundingClientRect().bottom > edge);
  const mark = seen && seen.outerHTML, off = seen && seen.getBoundingClientRect().top - edge;
  if(!paint(feed, html) && !fresh) return;
  shown = key;
  if(view === 'chat' && (fresh || atBottom)){feed.scrollTop = feed.scrollHeight;return}
  if(fresh){feed.scrollTop = 0;return}
  feed.scrollTop = top;
  const same = view === 'chat' && [...feed.children].find(c => c.outerHTML === mark);
  if(same) feed.scrollTop += same.getBoundingClientRect().top - edge - off;
}
function esc(s){return String(s).replace(/[&<>]/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;'}[c]))}
function showNotice(msg, isErr){
  const n = document.getElementById('notice');
  if(!msg){n.style.display='none';n.textContent='';return}
  n.className = 'notice' + (isErr ? ' err' : '');
  n.textContent = msg;
  n.style.display = 'block';
}
async function postJson(url, payload){
  const r = await fetch(url,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(payload)});
  if(r.status===401){location.reload();return {ok:false,error:'unauthorized'}}
  let data = {};
  try{data = await r.json()}catch(_){}
  if(!r.ok || !data.ok){
    showNotice(data.error || ('Request failed (' + r.status + ')'), true);
    return {ok:false, data};
  }
  if(data.message && data.message !== 'sent' && data.message !== 'refreshed'){showNotice(data.message, false)}
  return {ok:true, data};
}
async function selectRoom(i){
  room = i;
  pendingConfirm = null;
  if(view === 'diff'){
    await postJson('/api/diff',{action:'refresh',room});
    await poll();
    return;
  }
  render();
}
async function toggleView(){
  view = view === 'chat' ? 'diff' : 'chat';
  pendingConfirm = null;
  document.getElementById('viewbtn').textContent = view === 'chat' ? 'Diff' : 'Chat';
  if(view === 'diff'){
    await postJson('/api/diff',{action:'refresh',room});
    await poll();
    return;
  }
  render();
}
async function poll(){
  try{
    const r = await fetch('/api/state');
    if(r.status===401){location.reload();return}
    state = await r.json();
    if(room >= state.rooms.length) room = 0;
    render();
  }catch(_){document.getElementById('proj').textContent = 'cannot reach Zwake'}
}
function render(){
  if(!state)return;
  document.getElementById('proj').textContent = state.project + (state.busy ? ' (busy: AI working)' : '');
  document.getElementById('inp').placeholder = state.busy ? 'Busy, only /commands go through' : 'Message, /command or go...';
  paint(document.getElementById('team'), state.team.map(m =>
    `<span class="chip ${m.working?'work':''}">${m.promoted?'♛ ':''}${esc(m.name)} (${esc(m.model)})${m.working?' working':m.alive?'':' asleep'}</span>`
  ).join(''));
  paint(document.getElementById('tabs'), state.rooms.map((r,i) =>
    `<button class="tab ${i===room?'active':''} ${r.needs_you?'needs':''}" onclick="selectRoom(${i})">${esc(r.name)}${r.worktree?' [wt]':''}${r.unread?' *':''}</button>`
  ).join(''));
  paint(document.getElementById('askbox'), state.ask ? `<div class="ask"><h4>NEED ENG.AWNI: ${esc(state.ask.who)} wants ${esc(state.ask.name)}</h4><pre>${esc((state.ask.details||[]).join('\n'))}</pre><div class="btns"><button class="ok" onclick="answerAsk(${Number(state.ask.id)},true)">Allow</button><button class="no" onclick="answerAsk(${Number(state.ask.id)},false)">Deny</button></div></div>` : '');
  if(view === 'diff'){
    const d = state.diff;
    if(!d){paint(document.getElementById('feed'), '<div class="msg">Loading diff...</div>');return}
    const wt = (state.rooms[room]||{}).worktree;
    let wtBtns = '';
    if(wt){
      if(pendingConfirm && pendingConfirm.name === wt){
        const prompt = pendingConfirm.action === 'merge'
          ? `Merge worktree ${wt} into main?`
          : `Delete isolated worktree ${wt} and unmerged edits?`;
        const cls = pendingConfirm.action === 'merge' ? 'ok' : 'no';
        const lbl = pendingConfirm.action === 'merge' ? 'Confirm Merge' : 'Confirm Discard';
        wtBtns = `<div class="confirm"><div>${esc(prompt)}</div><div class="btns" style="margin-top:8px"><button class="${cls}" onclick="runWtAct()" ${state.busy?'disabled':''}>${lbl}</button><button class="sec" onclick="pendingConfirm=null;render()">Cancel</button></div></div>`;
      } else {
        const fp = esc(d.fingerprint || '');
        wtBtns = `<div class="btns" style="margin-top:8px"><button class="ok" onclick="askWtConfirm('merge','${esc(wt)}','${fp}')" ${state.busy?'disabled':''}>Approve &amp; Merge ${esc(wt)}</button><button class="no" onclick="askWtConfirm('discard','${esc(wt)}','')" ${state.busy?'disabled':''}>Discard</button></div>`;
      }
    }
    const files = (d.files||[]).map(f=>`<div>${esc(f.status)} ${esc(f.path)} (+${f.added}/-${f.removed})</div>`).join('');
    const patch = (d.patch||[]).map(l=>{
      const cls = l.startsWith('+')?'add':l.startsWith('-')?'del':l.startsWith('@@')?'hdr':'';
      return `<div class="diff-line ${cls}">${esc(l)}</div>`;
    }).join('');
    paintFeed(`<div class="msg"><div class="who">${esc(d.summary)}</div>${files}${wtBtns}</div><div class="msg">${patch||'Clean working tree'}</div>`);
    return;
  }
  const r = state.rooms[room] || {lines:[]};
  paintFeed(r.lines.map(l => `<div class="msg ${l.is_ai?'ai':''}"><div class="who">${esc(l.label)}</div>${esc(l.text)}</div>`).join(''));
}
async function sendMsg(e){
  e.preventDefault();
  const inp = document.getElementById('inp');
  const text = inp.value.trim();
  if(!text)return;
  if(state && state.busy && !text.startsWith('/')){showNotice('Busy: wait until the active AI finishes', true);return}
  const res = await postJson('/api/send',{room,text});
  if(res.ok){inp.value = '';showNotice('', false)}
  await poll();
}
async function answerAsk(id,allow){
  const res = await postJson('/api/ask',{id,allow});
  if(res.ok) showNotice('', false);
  await poll();
}
function askWtConfirm(action,name,fingerprint){
  pendingConfirm = {action,name,fingerprint};
  render();
}
async function runWtAct(){
  if(!pendingConfirm)return;
  const body = pendingConfirm.action === 'merge'
    ? {action:'merge',name:pendingConfirm.name,confirm:true,fingerprint:pendingConfirm.fingerprint}
    : {action:'discard',name:pendingConfirm.name,confirm:true};
  pendingConfirm = null;
  const res = await postJson('/api/diff', body);
  if(!res.ok){
    await postJson('/api/diff',{action:'refresh',room});
  }
  await poll();
}
poll();
setInterval(poll, 1200);
</script>
</body>
</html>"##
);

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
    fn constant_time_compare_checks_length_and_bytes() {
        assert!(eq_const_time(b"abc123", b"abc123"));
        assert!(!eq_const_time(b"abc123", b"abc124"));
        assert!(!eq_const_time(b"abc123", b"abc12"));
    }
}
