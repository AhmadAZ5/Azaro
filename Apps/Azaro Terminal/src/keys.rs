//! Turns a key press into the bytes a shell expects (xterm style).

use winit::keyboard::{Key, ModifiersState, NamedKey};

pub fn bytes(key: &Key, text: Option<&str>, m: ModifiersState, app_cursor: bool) -> Option<Vec<u8>> {
    let (shift, alt, ctrl) = (m.shift_key(), m.alt_key(), m.control_key());
    let modc = 1 + shift as u8 + 2 * alt as u8 + 4 * ctrl as u8;
    let csi = |fin: char| match (modc > 1, app_cursor) {
        (true, _) => format!("\x1b[1;{modc}{fin}"),
        (false, true) => format!("\x1bO{fin}"),
        (false, false) => format!("\x1b[{fin}"),
    };
    let tilde = |n: u8| if modc > 1 { format!("\x1b[{n};{modc}~") } else { format!("\x1b[{n}~") };
    let ss3 = |fin: char| if modc > 1 { format!("\x1b[1;{modc}{fin}") } else { format!("\x1bO{fin}") };
    let esc = |s: &str| if alt { format!("\x1b{s}") } else { s.to_string() };
    let s = match key {
        Key::Named(n) => match n {
            NamedKey::Enter => esc("\r"),
            NamedKey::Backspace => esc(if ctrl { "\x08" } else { "\x7f" }),
            NamedKey::Tab => (if shift { "\x1b[Z" } else { "\t" }).to_string(),
            NamedKey::Escape => "\x1b".to_string(),
            NamedKey::Space => esc(if ctrl { "\0" } else { " " }),
            NamedKey::ArrowUp => csi('A'),
            NamedKey::ArrowDown => csi('B'),
            NamedKey::ArrowRight => csi('C'),
            NamedKey::ArrowLeft => csi('D'),
            NamedKey::Home => csi('H'),
            NamedKey::End => csi('F'),
            NamedKey::Insert => tilde(2),
            NamedKey::Delete => tilde(3),
            NamedKey::PageUp => tilde(5),
            NamedKey::PageDown => tilde(6),
            NamedKey::F1 => ss3('P'),
            NamedKey::F2 => ss3('Q'),
            NamedKey::F3 => ss3('R'),
            NamedKey::F4 => ss3('S'),
            NamedKey::F5 => tilde(15),
            NamedKey::F6 => tilde(17),
            NamedKey::F7 => tilde(18),
            NamedKey::F8 => tilde(19),
            NamedKey::F9 => tilde(20),
            NamedKey::F10 => tilde(21),
            NamedKey::F11 => tilde(23),
            NamedKey::F12 => tilde(24),
            _ => return None,
        },
        // Ctrl+Alt is AltGr on Windows keyboards, so the typed text (like @ or €) is already right
        Key::Character(c) if ctrl && !alt => {
            let b = match c.chars().next()?.to_ascii_lowercase() {
                ch @ 'a'..='z' => ch as u8 - b'a' + 1,
                '@' | '2' | ' ' => 0,
                '[' | '3' => 0x1b,
                '\\' | '4' => 0x1c,
                ']' | '5' => 0x1d,
                '^' | '6' => 0x1e,
                '-' | '_' | '7' => 0x1f,
                '?' | '8' => 0x7f,
                _ => return text.map(|t| t.as_bytes().to_vec()),
            };
            return Some(vec![b]);
        }
        Key::Character(c) if alt && !ctrl => esc(text.unwrap_or(c)),
        _ => text?.to_string(),
    };
    Some(s.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(key: Key, text: Option<&str>, m: ModifiersState) -> Vec<u8> {
        bytes(&key, text, m, false).unwrap()
    }

    #[test]
    fn keys() {
        let none = ModifiersState::empty();
        assert_eq!(k(Key::Named(NamedKey::Enter), Some("\r"), none), b"\r");
        assert_eq!(k(Key::Named(NamedKey::ArrowUp), None, none), b"\x1b[A");
        assert_eq!(bytes(&Key::Named(NamedKey::ArrowUp), None, none, true).unwrap(), b"\x1bOA");
        assert_eq!(k(Key::Named(NamedKey::ArrowLeft), None, ModifiersState::CONTROL), b"\x1b[1;5D");
        assert_eq!(k(Key::Named(NamedKey::Tab), None, ModifiersState::SHIFT), b"\x1b[Z");
        assert_eq!(k(Key::Named(NamedKey::Delete), None, none), b"\x1b[3~");
        assert_eq!(k(Key::Character("c".into()), Some("c"), ModifiersState::CONTROL), [3]);
        assert_eq!(k(Key::Character("b".into()), Some("b"), ModifiersState::ALT), b"\x1bb");
        assert_eq!(k(Key::Character("@".into()), Some("@"), ModifiersState::CONTROL | ModifiersState::ALT), b"@");
        assert_eq!(k(Key::Character("é".into()), Some("é"), none), "é".as_bytes());
        assert_eq!(bytes(&Key::Named(NamedKey::Shift), None, ModifiersState::SHIFT, false), None);
    }
}
