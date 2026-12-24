// The Phone page: what the PC and the phone pass each other, and whether the phone is there. No AI reads any of it.
use crate::state::unix_now;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub const INBOX: &str = r"D:\AZ\Zwake Inbox";
/// The phone asks for news about every second while it shows the Zwake tab, a few missed asks still count as there
const CONNECTED_SECS: u64 = 6;

#[derive(Default)]
pub struct PhoneState {
    /// the switch was pressed, the window loop turns the link on or off
    pub want: Option<bool>,
    pub on: bool,
    /// the pairing link holds the key, so it goes to the PC's page only, never to the phone
    pub link: String,
    pub seen: u64,
    /// the Phone page is open, dropped files go to the phone
    pub aim: bool,
    msgs: Vec<(bool, String)>,
    got: Vec<String>,
    sent: Vec<String>,
}

/// The newest files of a folder, by name
fn newest(folder: &Path) -> Vec<String> {
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()) && e.file_name() != "desktop.ini")
        .map(|e| (e.metadata().and_then(|m| m.modified()).ok(), e.file_name().to_string_lossy().into_owned()))
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files.into_iter().take(8).map(|(_, name)| name).collect()
}

impl PhoneState {
    pub fn say(&mut self, from_pc: bool, text: &str) {
        let text = text.trim();
        if !text.is_empty() {
            self.msgs.push((from_pc, text.chars().take(4000).collect()));
            self.msgs.drain(..self.msgs.len().saturating_sub(100));
        }
    }

    pub fn look(&mut self) {
        self.got = newest(Path::new(INBOX));
        self.sent = newest(&Path::new(INBOX).join("To phone"));
    }

    /// Copies off the screen's thread, a big file must not freeze the window
    pub fn send_files(paths: Vec<PathBuf>) {
        std::thread::spawn(move || {
            let folder = Path::new(INBOX).join("To phone");
            let _ = std::fs::create_dir_all(&folder);
            for path in paths.iter().filter(|p| p.is_file()) {
                if let Some(name) = path.file_name() {
                    let _ = std::fs::copy(path, folder.join(name));
                }
            }
        });
    }

    pub fn messages(&self) -> Value {
        self.msgs.iter().map(|(pc, text)| json!({"pc": pc, "text": text})).collect()
    }

    pub fn page(&self) -> Value {
        let connected = self.on && unix_now().saturating_sub(self.seen) < CONNECTED_SECS;
        // the time is left out while connected, or the page would be sent again every second
        json!({"on": self.on, "connected": connected, "seen": (!connected).then_some(self.seen), "link": self.link, "msgs": self.messages(), "got": self.got, "sent": self.sent})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_last_hundred_messages_and_never_sends_the_link_to_the_phone() {
        let mut phone = PhoneState { link: "http://secret".into(), ..Default::default() };
        phone.say(true, "   ");
        for n in 0..120 {
            phone.say(n % 2 == 0, &n.to_string());
        }
        let msgs = phone.messages();
        assert_eq!((msgs.as_array().unwrap().len(), msgs[0]["text"].as_str()), (100, Some("20")));
        assert!(!msgs.to_string().contains("secret"));
    }
}
