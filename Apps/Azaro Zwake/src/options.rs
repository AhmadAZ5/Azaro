// What /settings changes. Kept next to the app, so a project folder can never loosen your approvals
use crate::theme;
use serde_json::{Value, json};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum AfterGo {
    All,
    Edits,
    Ask,
}

const AFTER_GO: [(AfterGo, &str, &str); 3] = [
    (AfterGo::All, "all", "run everything without asking"),
    (AfterGo::Edits, "edits", "edit project files, commands ask"),
    (AfterGo::Ask, "ask", "ask for everything"),
];

const MODELS: [&str; 4] = ["", "opus", "sonnet", "haiku"];

pub const ROWS: usize = 9;

/// What the cheaper switch runs instead: opus and the program default become sonnet, the rest stay
pub fn cheaper(model: Option<String>) -> Option<String> {
    match model {
        Some(m) if m != "default" && !m.contains("opus") => Some(m),
        _ => Some("sonnet".into()),
    }
}

const TURNS: [u32; 3] = [10, 30, 60];

pub struct Options {
    pub ping: bool,
    pub sound: bool,
    pub rings: bool,
    /// what Claude may do in the turns answering a message that starts with "go"
    pub after_go: AfterGo,
    /// empty is the program default
    pub new_model: String,
    pub doctor_model: String,
    /// a group pauses after this many turns, so it cannot loop and eat your limits
    pub group_turns: u32,
    /// /fullsecurity: no autopilot, Zwake works the way it did before it
    pub full_security: bool,
    /// /mcp enable|disable: MCPs per provider across all projects. Claude only ever gets Supabase
    pub claude_mcp: bool,
    pub gemini_mcp: bool,
    /// Claude teammates on opus or the program default run on sonnet, their saved model stays
    pub cheaper: bool,
    /// saved colour theme name, empty is the default theme
    pub theme_name: String,
}

impl Default for Options {
    fn default() -> Self {
        // all: Eng.Awni's pick, 3 Dec 2026
        Self { ping: true, sound: true, rings: true, after_go: AfterGo::All, new_model: String::new(), doctor_model: "sonnet".into(), group_turns: 30, full_security: false, claude_mcp: true, gemini_mcp: false, cheaper: false, theme_name: String::new() }
    }
}

fn next(current: &str) -> String {
    let at = MODELS.iter().position(|m| *m == current).unwrap_or(0);
    MODELS[(at + 1) % MODELS.len()].into()
}

impl Options {
    pub fn from_json(saved: &Value) -> Self {
        let base = Self::default();
        let flag = |key: &str| saved[key].as_bool().unwrap_or(true);
        Self {
            ping: flag("ping"),
            sound: flag("sound"),
            rings: flag("rings"),
            after_go: AFTER_GO.iter().find(|(_, id, _)| saved["after_go"] == *id).map_or(base.after_go, |(go, ..)| *go),
            new_model: saved["new_model"].as_str().map_or(base.new_model, String::from),
            doctor_model: saved["doctor_model"].as_str().map_or(base.doctor_model, String::from),
            group_turns: saved["group_turns"].as_u64().and_then(|n| TURNS.into_iter().find(|t| u64::from(*t) == n)).unwrap_or(base.group_turns),
            full_security: saved["full_security"].as_bool().unwrap_or(false),
            claude_mcp: flag("claude_mcp"),
            gemini_mcp: saved["gemini_mcp"].as_bool().unwrap_or(false),
            cheaper: saved["cheaper"].as_bool().unwrap_or(false),
            theme_name: saved["theme_name"].as_str().map_or(String::new(), String::from),
        }
    }

    pub fn to_json(&self) -> Value {
        let after_go = AFTER_GO.iter().find(|(go, ..)| *go == self.after_go).map_or("ask", |(_, id, _)| id);
        json!({"ping": self.ping, "sound": self.sound, "rings": self.rings, "after_go": after_go, "new_model": self.new_model, "doctor_model": self.doctor_model, "group_turns": self.group_turns, "full_security": self.full_security, "claude_mcp": self.claude_mcp, "gemini_mcp": self.gemini_mcp, "cheaper": self.cheaper, "theme_name": self.theme_name})
    }

    /// The line /settings shows for row `row`
    pub fn label(&self, row: usize) -> String {
        let on = |yes: bool| if yes { "on" } else { "off" };
        let model = |m: &str| if m.is_empty() { "program default".to_string() } else { m.to_string() };
        match row {
            0 => format!("ping (ring on the Azaro Terminal pane)   {}", on(self.ping)),
            1 => format!("sound                                    {}", on(self.sound)),
            2 => format!("rings on the desks                       {}", on(self.rings)),
            3 => format!("after go    {}", AFTER_GO.iter().find(|(go, ..)| *go == self.after_go).map_or("", |(.., text)| text)),
            4 => format!("model for new teammates                  {}", model(&self.new_model)),
            5 => format!("doctor model                             {}", model(&self.doctor_model)),
            6 => format!("a group pauses after                     {} turns", self.group_turns),
            7 => format!("colour theme                            {}", theme::resolve(&self.theme_name).name),
            _ => format!("opus and default Claude run on sonnet    {}", on(self.cheaper)),
        }
    }

    pub fn change(&mut self, row: usize) {
        match row {
            0 => self.ping = !self.ping,
            1 => self.sound = !self.sound,
            2 => self.rings = !self.rings,
            3 => {
                let at = AFTER_GO.iter().position(|(go, ..)| *go == self.after_go).unwrap_or(0);
                self.after_go = AFTER_GO[(at + 1) % AFTER_GO.len()].0;
            }
            4 => self.new_model = next(&self.new_model),
            5 => self.doctor_model = next(&self.doctor_model),
            6 => {
                let at = TURNS.iter().position(|t| *t == self.group_turns).unwrap_or(1);
                self.group_turns = TURNS[(at + 1) % TURNS.len()];
            }
            7 => self.theme_name = next_theme(&self.theme_name),
            _ => self.cheaper = !self.cheaper,
        }
    }
}

/// Cycle the theme through the six named themes, falling back to the default on an unknown name
fn next_theme(current: &str) -> String {
    let at = crate::theme::THEMES.iter().position(|t| t.name == current).unwrap_or(0);
    crate::theme::THEMES[(at + 1) % crate::theme::THEMES.len()].name.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_are_saved_and_come_back() {
        let mut options = Options::default();
        assert!(!options.cheaper, "off until he turns it on");
        let run = |m: Option<&str>| cheaper(m.map(String::from));
        for dear in [None, Some("default"), Some("opus"), Some("claude-opus-5-5")] {
            assert_eq!(run(dear).as_deref(), Some("sonnet"));
        }
        assert_eq!(run(Some("haiku")).as_deref(), Some("haiku"));
        (0..9).for_each(|row| options.change(row));
        options.claude_mcp = true;
        options.gemini_mcp = true;
        let back = Options::from_json(&options.to_json());
        assert!(!back.ping && !back.sound && !back.rings && back.after_go == AfterGo::Edits);
        assert_eq!((back.new_model.as_str(), back.doctor_model.as_str()), ("opus", "haiku"));
        assert_eq!(back.group_turns, 60);
        assert!(back.claude_mcp && back.gemini_mcp && back.cheaper);
        assert_eq!(back.theme_name, theme::THEMES[1].name);
        assert!(back.label(7).contains("Midnight") && back.label(8).contains("sonnet"));
        assert!(Options::from_json(&json!({"theme_name": "Neon"})).label(7).contains(theme::THEMES[0].name), "unknown name shows the default");
    }
}
