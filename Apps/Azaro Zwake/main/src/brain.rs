// Zwake picks the model for each job from what was asked and what is left of the week, and the file of his general rules
use crate::state::MainState;
use azaro_zwake::pick::{self, Tier};
use serde_json::json;
use std::path::PathBuf;

/// Under this much of the Claude week, nothing gets opus and small things get haiku
const LOW: u64 = 15;
/// A file in the data folder means he pins the models himself
const PINNED: &str = "main/models-pinned";

/// The Claude model for one job, and why in a few words
pub fn choose(goal: &str, week_left: Option<u64>, coursework: bool) -> (&'static str, &'static str) {
    let low = week_left.is_some_and(|left| left < LOW);
    match pick::rules(goal).map(|(tier, _)| tier) {
        Some(Tier::Cheap | Tier::Free) if coursework => ("sonnet", "coursework never gets the small model"),
        Some(Tier::Cheap | Tier::Free) => ("haiku", "a small ask"),
        Some(Tier::Opus) if !low => ("opus", "security, architecture or a big rewrite"),
        Some(Tier::Opus) => ("sonnet", "a heavy ask, but your Claude week is nearly gone"),
        _ if low => ("sonnet", "your Claude week is nearly gone, so no opus"),
        _ => ("sonnet", "normal work"),
    }
}

impl MainState {
    pub fn auto_models(&self) -> bool {
        !self.data_dir.join(PINNED).exists()
    }

    pub fn set_auto_models(&mut self, on: bool) {
        let file = self.data_dir.join(PINNED);
        let done = if on { std::fs::remove_file(&file).or_else(|e| if file.exists() { Err(e) } else { Ok(()) }) } else { std::fs::create_dir_all(self.data_dir.join("main")).and_then(|()| std::fs::write(&file, "")) };
        if let Err(e) = done {
            self.status_line = format!("Could not save that: {e}");
        }
        self.read_rules();
    }

    /// Percent left of the Claude week, None until the limits were read
    pub fn claude_week(&self) -> Option<u64> {
        self.limits.as_array()?.iter().find(|r| r[0] == "claude" && r[1] == "week")?[2].as_u64()
    }

    fn rules_file(&self) -> PathBuf {
        self.data_dir.join("shared").join("ZWAKE.md")
    }

    pub fn read_rules(&mut self) {
        let file = self.rules_file();
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        self.rules = json!({"text": text, "auto": self.auto_models(), "path": file.display().to_string()});
    }

    /// Every Zwake reads this file, so the old one is kept beside it
    pub fn save_rules(&mut self, text: &str) {
        if text.trim().is_empty() {
            self.status_line = "Not saved: the rules would be empty".into();
            return;
        }
        let file = self.rules_file();
        let new = file.with_extension("md.new");
        let done = std::fs::create_dir_all(self.data_dir.join("shared")).and_then(|()| {
            if file.exists() {
                std::fs::copy(&file, file.with_extension("md.bak"))?;
            }
            std::fs::write(&new, text)?;
            std::fs::rename(&new, &file)
        });
        self.status_line = match done {
            Ok(()) => "Rules saved, every AI reads them from its next turn".into(),
            Err(e) => format!("Could not save the rules: {e}"),
        };
        self.read_rules();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn picks_by_the_ask_and_keeps_the_old_rules() {
        assert_eq!(choose("what is a mutex", None, false).0, "haiku");
        assert_eq!(choose("fix the footer alignment", Some(60), false).0, "sonnet");
        assert_eq!(choose("security audit of the login", Some(60), false).0, "opus");
        assert_eq!(choose("security audit of the login", Some(7), false).0, "sonnet");
        assert_eq!(choose("what is a mutex", None, true).0, "sonnet");
        let root = std::env::temp_dir().join(format!("zwake-brain-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut s = MainState::with_paths(root.join("data"), root.join("ws"), None, true, Arc::new(|| {}));
        assert!(s.auto_models());
        s.set_auto_models(false);
        assert!(!s.auto_models());
        s.set_auto_models(true);
        assert!(s.auto_models());
        s.save_rules("one");
        s.save_rules("two");
        s.save_rules("  ");
        assert_eq!(std::fs::read_to_string(root.join("data/shared/ZWAKE.md")).unwrap(), "two");
        assert_eq!(std::fs::read_to_string(root.join("data/shared/ZWAKE.md.bak")).unwrap(), "one");
        let _ = std::fs::remove_dir_all(root);
    }
}
