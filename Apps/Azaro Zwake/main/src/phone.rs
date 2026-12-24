// The Zwake tab of the phone app: the same commands the window's page sends, but only the ones that are safe from away.
use crate::link_phone::INBOX;
use crate::page::{self, Cmd};
use crate::state::{List, MainState};
use azaro_zwake::link::{Event, Msg};
use azaro_zwake::web::{self, RemoteAction, RemoteSnapshot};
use serde_json::{Map, Value};
use std::path::Path;

const PORT: u16 = 7750;
const BODY: &str = include_str!("../ui/phone.html");

/// On when /remote was left on in Zwake Code, the two share that and the pairing key so the phone pairs once
pub fn start(data: &Path, workspace: &Path, forward: impl Fn(RemoteAction) -> bool + Send + 'static) -> Option<web::Bridge> {
    let left = std::fs::read_to_string(data.join("remote.txt")).unwrap_or_default();
    if !matches!(left.trim(), "lan" | "on") || std::net::TcpStream::connect(("127.0.0.1", PORT)).is_ok() {
        return None;
    }
    let (tx, messages) = std::sync::mpsc::channel();
    let first = RemoteSnapshot { raw: Some(Value::Object(Map::new())), ..Default::default() };
    let mut bridge = web::Bridge::start_on(PORT, left.trim() == "lan", tx, first).ok()?;
    bridge.keep_token(data.join("remote-token.txt"));
    bridge.folders(Path::new(INBOX).into(), workspace.join("DropPoint"), data.with_file_name("Azaro Zwake.apk"));
    bridge.serve(web::page(BODY));
    bridge.tailnet_only();
    std::thread::spawn(move || {
        for message in messages {
            if let Msg::From(_, Event::Remote(action)) = message
                && !forward(action)
            {
                break;
            }
        }
    });
    Some(bridge)
}

/// What the Phone page shows about the link. Worked out once per switch: finding the Tailscale address runs a program
pub fn note(state: &mut MainState, bridge: Option<&web::Bridge>) {
    state.phone.on = bridge.is_some();
    state.phone.link = bridge.and_then(|b| b.urls().into_iter().find(|u| u.starts_with("http://100."))).unwrap_or_default();
}

pub fn snapshot(state: &MainState) -> RemoteSnapshot {
    let mut out = Map::new();
    for (name, mut value) in page::sections(state) {
        if !matches!(name, "chat" | "turn" | "asks" | "cards" | "desk") {
            continue;
        }
        if let (true, Some(all)) = (name == "chat", value.as_array_mut()) {
            all.drain(..all.len().saturating_sub(80));
        }
        out.insert(name.into(), value);
    }
    out.insert("pc".into(), state.phone.messages());
    RemoteSnapshot { raw: Some(out.into()), ..Default::default() }
}

/// An allowed list, not a blocked one: a new window command stays off the phone until it is added here
fn allowed(cmd: &Cmd) -> bool {
    match cmd {
        Cmd::Send { text, .. } => !text.trim().is_empty() && !text.trim_start().starts_with('/'),
        Cmd::PcSay(_) => true,
        Cmd::Stop | Cmd::Plan(_) | Cmd::Gate { .. } | Cmd::Answer { .. } => true,
        Cmd::CardStop(_) | Cmd::CardGo(_) | Cmd::CardClear(_) => true,
        Cmd::Add { list, .. } | Cmd::Toggle { list, .. } => matches!(list, List::Task | List::Reminder),
        _ => false,
    }
}

pub fn apply(state: &mut MainState, raw: &str) -> Result<String, String> {
    match Cmd::parse(raw).filter(allowed) {
        Some(Cmd::Send { text, .. }) => state.send_from_phone(&text),
        Some(cmd) => page::apply(state, cmd),
        None => return Err("that can only be done on the PC".into()),
    }
    Ok("done".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phone_cannot_open_run_or_reconfigure_anything() {
        for no in [
            r#"{"cmd":"send","text":" /terminal del x","cid":1}"#,
            r#"{"cmd":"card_folder","id":"job:1"}"#,
            r#"{"cmd":"open_droppoint"}"#,
            r#"{"cmd":"end_app","name":"x"}"#,
            r#"{"cmd":"save_rules","text":"x"}"#,
            r#"{"cmd":"add_calendar","url":"x"}"#,
            r#"{"cmd":"room_run","i":0,"text":"a","goal":"b"}"#,
            r#"{"cmd":"add","list":"room","text":"x"}"#,
            r#"{"cmd":"quit"}"#,
            r#"{"cmd":"phone_link","on":false}"#,
            r#"{"cmd":"phone_open"}"#,
        ] {
            assert!(Cmd::parse(no).filter(allowed).is_none(), "{no}");
        }
        for yes in [r#"{"cmd":"send","text":"hi","cid":1}"#, r#"{"cmd":"gate","id":1,"yes":true}"#, r#"{"cmd":"add","list":"task","text":"x"}"#] {
            assert!(Cmd::parse(yes).filter(allowed).is_some(), "{yes}");
        }
    }
}
