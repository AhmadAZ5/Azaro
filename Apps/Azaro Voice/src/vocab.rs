//! The user's own words, from `data/vocab.md`. Read again for every sentence, so edits apply at once.

/// Whisper only reads a short prompt, longer lists would be cut anyway
const PROMPT_MAX: usize = 600;

pub const TEMPLATE: &str = "# My words
#
# One entry per line, lines starting with # are ignored
# A word or name on its own helps the app recognise it
# heard => written   fixes something it keeps getting wrong
# !no final period   leaves the last full stop off

Azaro
";

#[derive(Default, Debug, PartialEq)]
pub struct Vocab {
    words: Vec<String>,
    fixes: Vec<(String, String)>,
    no_final_period: bool,
}

impl Vocab {
    pub fn parse(text: &str) -> Vocab {
        let mut v = Vocab::default();
        for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line == "!no final period" {
                v.no_final_period = true;
            } else if let Some((heard, written)) = line.split_once("=>") {
                if !heard.trim().is_empty() {
                    v.fixes.push((heard.trim().into(), written.trim().into()));
                    v.words.push(written.trim().into());
                }
            } else {
                v.words.push(line.into());
            }
        }
        v
    }

    /// The words as a hint for Whisper
    pub fn prompt(&self) -> String {
        let mut out = String::new();
        for word in self.words.iter().filter(|w| !w.is_empty() && !w.contains('\0')) {
            if out.len() + word.len() + 2 > PROMPT_MAX {
                break;
            }
            if !out.is_empty() {
                out.push_str(", ");
            }
            out.push_str(word);
        }
        out
    }

    pub fn apply(&self, text: &str) -> String {
        let mut out = text.to_string();
        for (heard, written) in &self.fixes {
            out = replace_word(&out, heard, written);
        }
        if self.no_final_period && out.ends_with('.') && !out.ends_with("..") {
            out.pop();
        }
        out
    }
}

/// Replaces `from` where it stands as whole words, ignoring case
fn replace_word(text: &str, from: &str, to: &str) -> String {
    let t: Vec<char> = text.chars().collect();
    let f: Vec<char> = from.chars().collect();
    let boundary = |i: Option<usize>| i.and_then(|i| t.get(i)).is_none_or(|c| !c.is_alphanumeric());
    let mut out = String::new();
    let mut i = 0;
    while i < t.len() {
        let found = i + f.len() <= t.len()
            && t[i..i + f.len()].iter().zip(&f).all(|(a, b)| a.to_lowercase().eq(b.to_lowercase()))
            && boundary(i.checked_sub(1))
            && boundary(Some(i + f.len()));
        if found {
            out.push_str(to);
            i += f.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_fixes_and_final_period() {
        let v = Vocab::parse("\u{feff}# note\nZwake\ntriple a => TripleA\n!no final period\n => x\n");
        assert_eq!(v.prompt(), "Zwake, TripleA");
        assert_eq!(v.apply("Open Triple A now."), "Open TripleA now");
        assert_eq!(v.apply("a triple axle..."), "a triple axle...");
        assert_eq!(Vocab::parse("").apply("Keep it."), "Keep it.");
    }
}
