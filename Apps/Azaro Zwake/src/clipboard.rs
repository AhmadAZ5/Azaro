// /copy: hands text to the system clipboard through the tool each system already has
use std::io::{Error, Result, Write};
use std::process::Stdio;

fn feed(program: &str, args: &[&str], bytes: &[u8]) -> Result<()> {
    let mut child = crate::link::new_hidden(program).args(args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    child.stdin.take().ok_or_else(|| Error::other("no input pipe"))?.write_all(bytes)?;
    if child.wait()?.success() { Ok(()) } else { Err(Error::other(format!("{program} failed"))) }
}

pub fn set(text: &str) -> Result<()> {
    if cfg!(windows) {
        // clip.exe reads UTF-16 correctly, plain bytes would break Arabic
        let wide: Vec<u8> = text.replace('\n', "\r\n").encode_utf16().flat_map(u16::to_le_bytes).collect();
        return feed("clip", &[], &wide);
    }
    feed("wl-copy", &[], text.as_bytes()).or_else(|_| feed("xclip", &["-selection", "clipboard"], text.as_bytes()))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Overwrites the clipboard, so only on request: cargo test clipboard -- --ignored
    #[test]
    #[ignore]
    fn text_comes_back_as_it_went() {
        set("one مرحبا ♛\ntwo").unwrap();
        let out = crate::link::new_hidden("powershell")
            .args(["-NoProfile", "-Command", "[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-Clipboard -Raw"])
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim_end().replace('\r', ""), "one مرحبا ♛\ntwo");
    }
}
