// What /settings changes. Kept next to the app, so a project folder can never loosen your approvals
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

pub const ROWS: usize = 7;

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
}

impl Default for Options {
    fn default() -> Self {
        // all: Eng.Awni's pick, 3 Dec 2026
        Self { ping: true, sound: true, rings: true, after_go: AfterGo::All, new_model: String::new(), doctor_model: "sonnet".into(), group_turns: 30 }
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
        }
    }

    pub fn to_json(&self) -> Value {
        let after_go = AFTER_GO.iter().find(|(go, ..)| *go == self.after_go).map_or("ask", |(_, id, _)| id);
        json!({"ping": self.ping, "sound": self.sound, "rings": self.rings, "after_go": after_go, "new_model": self.new_model, "doctor_model": self.doctor_model, "group_turns": self.group_turns})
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
            _ => format!("a group pauses after                     {} turns", self.group_turns),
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
            _ => {
                let at = TURNS.iter().position(|t| *t == self.group_turns).unwrap_or(1);
                self.group_turns = TURNS[(at + 1) % TURNS.len()];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_are_saved_and_come_back() {
        let mut options = Options::default();
        (0..ROWS).for_each(|row| options.change(row));
        let back = Options::from_json(&options.to_json());
        assert!(!back.ping && !back.sound && !back.rings && back.after_go == AfterGo::Edits);
        assert_eq!((back.new_model.as_str(), back.doctor_model.as_str()), ("opus", "haiku"));
        assert_eq!(back.group_turns, 60);
    }
}
