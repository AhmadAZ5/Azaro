// What the typing box remembers: earlier prompts, undo and redo, and where words start and end

const KEPT: usize = 200;

#[derive(Default)]
pub struct Memory {
    /// oldest first
    pub prompts: Vec<String>,
    /// which prompt is shown while walking back, None is your own line
    at: Option<usize>,
    draft: String,
    /// (text, characters after the cursor)
    undo: Vec<(String, usize)>,
    redo: Vec<(String, usize)>,
    /// the last change was typing inside a word, so the next letter undoes with it
    in_word: bool,
}

impl Memory {
    pub fn new(prompts: Vec<String>) -> Self {
        Self { prompts: prompts[prompts.len().saturating_sub(KEPT)..].to_vec(), ..Self::default() }
    }

    /// A line was sent. true when it is new and worth saving
    pub fn sent(&mut self, line: &str) -> bool {
        self.at = None;
        if line.is_empty() || self.prompts.last().is_some_and(|last| last == line) {
            return false;
        }
        self.prompts.push(line.to_string());
        if self.prompts.len() > KEPT {
            self.prompts.remove(0);
        }
        true
    }

    pub fn browsing(&self) -> bool {
        self.at.is_some()
    }

    pub fn older(&mut self, current: &str) -> Option<String> {
        let to = match self.at {
            None => self.prompts.len().checked_sub(1)?,
            Some(at) => at.checked_sub(1)?,
        };
        if self.at.is_none() {
            self.draft = current.to_string();
        }
        self.at = Some(to);
        Some(self.prompts[to].clone())
    }

    pub fn newer(&mut self) -> Option<String> {
        let at = self.at?;
        if at + 1 < self.prompts.len() {
            self.at = Some(at + 1);
            return Some(self.prompts[at + 1].clone());
        }
        self.at = None;
        Some(std::mem::take(&mut self.draft))
    }

    /// Call after the text changed, with what it was before
    pub fn changed(&mut self, before: (String, usize), now: &str) {
        // one more letter, not a space
        let typed = now.chars().count() == before.0.chars().count() + 1 && now.split_whitespace().count() == before.0.split_whitespace().count() && !now.ends_with(' ');
        let first = now.split_whitespace().count() > before.0.split_whitespace().count() && now.chars().count() == before.0.chars().count() + 1;
        if !(typed && self.in_word) {
            self.undo.push(before);
            if self.undo.len() > KEPT {
                self.undo.remove(0);
            }
        }
        self.in_word = typed || first;
        self.redo.clear();
    }

    pub fn undo(&mut self, current: (String, usize)) -> Option<(String, usize)> {
        let back = self.undo.pop()?;
        self.redo.push(current);
        self.in_word = false;
        Some(back)
    }

    pub fn redo(&mut self, current: (String, usize)) -> Option<(String, usize)> {
        let forward = self.redo.pop()?;
        self.undo.push(current);
        self.in_word = false;
        Some(forward)
    }
}

/// Where the word before `at` starts. Positions count characters
pub fn word_left(text: &str, at: usize) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let mut at = at.min(chars.len());
    while at > 0 && chars[at - 1].is_whitespace() {
        at -= 1;
    }
    while at > 0 && !chars[at - 1].is_whitespace() {
        at -= 1;
    }
    at
}

/// Where the next word starts
pub fn word_right(text: &str, at: usize) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let mut at = at.min(chars.len());
    while at < chars.len() && !chars[at].is_whitespace() {
        at += 1;
    }
    while at < chars.len() && chars[at].is_whitespace() {
        at += 1;
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_walks_back_and_returns_your_line_and_undo_takes_words() {
        let mut memory = Memory::new(vec!["one".into(), "two".into()]);
        assert_eq!(memory.older("draft").as_deref(), Some("two"));
        assert_eq!(memory.older("two").as_deref(), Some("one"));
        assert_eq!(memory.older("one"), None);
        assert_eq!(memory.newer().as_deref(), Some("two"));
        assert_eq!(memory.newer().as_deref(), Some("draft"));
        assert!(memory.newer().is_none() && !memory.sent("two") && memory.sent("three"));

        let mut text = String::new();
        for c in "ab cd".chars() {
            let before = text.clone();
            text.push(c);
            memory.changed((before, 0), &text);
        }
        let back = memory.undo((text.clone(), 0)).unwrap();
        assert_eq!(back.0, "ab ");
        assert_eq!(memory.redo(back).unwrap().0, "ab cd");
        assert_eq!((word_left("ab cd", 5), word_left("ab cd", 3), word_right("ab cd", 0)), (3, 0, 3));
    }
}
