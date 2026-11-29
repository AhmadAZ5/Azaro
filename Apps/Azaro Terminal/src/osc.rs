//! Notifications and folder reports, read out of the shell output before alacritty_terminal
//! parses it, because alacritty drops OSC 9, 99 and 777 without telling us.

#[derive(Debug, PartialEq)]
pub enum Osc {
    Notify(String),
    Cwd(String),
}

#[derive(Default)]
pub struct Scanner {
    state: u8,
    buf: Vec<u8>,
}

const NORMAL: u8 = 0;
const ESC: u8 = 1;
const OSC: u8 = 2;
const OSC_ESC: u8 = 3;

impl Scanner {
    pub fn feed(&mut self, data: &[u8], out: &mut Vec<Osc>) {
        for &b in data {
            self.state = match (self.state, b) {
                (NORMAL, 0x1b) | (ESC, 0x1b) => ESC,
                (ESC, b']') => {
                    self.buf.clear();
                    OSC
                }
                (OSC, 0x07) | (OSC_ESC, b'\\') => {
                    out.extend(parse(&String::from_utf8_lossy(&self.buf)));
                    NORMAL
                }
                (OSC, 0x1b) => OSC_ESC,
                // a runaway sequence is dropped instead of growing forever
                (OSC, _) if self.buf.len() < 4096 => {
                    self.buf.push(b);
                    OSC
                }
                (OSC_ESC, 0x1b) => ESC,
                _ => NORMAL,
            };
        }
    }
}

fn parse(s: &str) -> Option<Osc> {
    let (code, rest) = s.split_once(';')?;
    match code {
        "7" => file_url_path(rest).map(Osc::Cwd),
        "9" => {
            // 9;9 is Windows Terminal's folder report, not a notification
            if let Some(p) = rest.strip_prefix("9;") {
                return Some(Osc::Cwd(p.trim_matches('"').to_string()));
            }
            // ConEmu's other OSC 9 commands (like 9;4 progress) start with a number
            let first = rest.split(';').next().unwrap_or("");
            if !first.is_empty() && first.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            Some(Osc::Notify(rest.to_string()))
        }
        "99" => {
            // kitty sends a title and body in chunks marked d=0, only the last chunk is shown
            let (meta, payload) = rest.split_once(';')?;
            (!meta.split(':').any(|m| m == "d=0")).then(|| Osc::Notify(payload.to_string()))
        }
        "777" => {
            let mut p = rest.splitn(3, ';');
            if p.next()? != "notify" {
                return None;
            }
            let (title, body) = (p.next().unwrap_or(""), p.next().unwrap_or(""));
            Some(Osc::Notify(if body.is_empty() { title.to_string() } else { format!("{title}: {body}") }))
        }
        _ => None,
    }
}

fn file_url_path(url: &str) -> Option<String> {
    let rest = url.strip_prefix("file://")?;
    let path = &rest[rest.find('/')?..];
    let mut out = Vec::new();
    let b = path.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let hex = b.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        match (b[i], hex) {
            (b'%', Some(v)) => {
                out.push(v);
                i += 3;
            }
            (c, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    let p = String::from_utf8_lossy(&out).into_owned();
    // file:///C:/x is C:/x on Windows
    Some(if p.as_bytes().get(2) == Some(&b':') { p[1..].to_string() } else { p })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(chunks: &[&[u8]]) -> Vec<Osc> {
        let mut s = Scanner::default();
        let mut out = Vec::new();
        for c in chunks {
            s.feed(c, &mut out);
        }
        out
    }

    #[test]
    fn sequences() {
        assert_eq!(scan(&[b"hi \x1b]9;Claude is waiting\x07 there"]), [Osc::Notify("Claude is waiting".into())]);
        assert_eq!(scan(&[b"\x1b]777;notify;Claude;Done\x1b\\"]), [Osc::Notify("Claude: Done".into())]);
        assert_eq!(scan(&[b"\x1b]99;i=1:d=0;Title\x1b\\\x1b]99;i=1;Body\x1b\\"]), [Osc::Notify("Body".into())]);
        assert_eq!(scan(&[b"\x1b]9;9;\"D:\\AZ\\Azaro\"\x1b\\"]), [Osc::Cwd("D:\\AZ\\Azaro".into())]);
        assert_eq!(scan(&[b"\x1b]7;file://pc/C:/My%20Docs\x07"]), [Osc::Cwd("C:/My Docs".into())]);
        assert_eq!(scan(&[b"\x1b]7;file://pc/home/az\x07"]), [Osc::Cwd("/home/az".into())]);
        // split across reads, progress ignored, titles ignored, colours untouched
        assert_eq!(scan(&[b"\x1b]9;wai", b"ting\x07"]), [Osc::Notify("waiting".into())]);
        assert!(scan(&[b"\x1b]9;4;1;50\x07\x1b]0;title\x07\x1b[31mred"]).is_empty());
        assert!(scan(&[b"\x1b]9;x\x1b[0m"]).is_empty());
    }
}
