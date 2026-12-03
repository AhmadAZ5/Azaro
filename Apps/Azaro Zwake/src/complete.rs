// One table of commands feeds /help, the suggestions while typing and the grey hints

/// (command, what it takes, what it does). A line with no command is a note for /help
type Entry = (&'static str, &'static str, &'static str);

const SECTIONS: [(&str, &[Entry]); 8] = [
    (
        "TEAM",
        &[
            ("", "", "Zwake opens empty"),
            ("/add", "name [model]", "new teammate, or one you had here back with their memory"),
            ("/quick", "", "Z on Sonnet 5.5 as right hand ♛ and sara on Gemini"),
            ("/resume", "", "everyone from before, their groups and the old chat"),
            ("/remove", "name", "take one off"),
            ("/model", "[name] [model]", "change a model"),
            ("/mute", "name", "again undoes"),
            ("/ban", "name", "again undoes"),
            ("/promote", "name", "make them your right hand ♛, again undoes"),
            ("/team", "", "the team box, also F2"),
            ("/ungroup", "name", "close a group chat"),
        ],
    ),
    (
        "STOP AND SAFETY",
        &[
            ("", "", "Esc or Ctrl+C stops everyone, mid sentence"),
            ("/kill", "[name]", "stop everyone, or only that one"),
            ("/allow", "", "your right hand allows requests for you, deleting and other risky ones still ask. Again turns it off"),
            ("", "", "go, go a, go: ... lets them work without asking, risky commands still ask"),
        ],
    ),
    (
        "WORK",
        &[
            ("/plan", "job", "a written plan in docs/plans, then waits for go"),
            ("/compare", "question", "each answers alone, then the answers side by side"),
        ],
    ),
    (
        "FILES AND GIT",
        &[
            ("/save", "[label]", "a copy of your files in saves/"),
            ("/undo", "[n]", "back to the newest save point, or the n-th"),
            ("/setup", "[hackathon] [public]", "folders, git and GitHub"),
        ],
    ),
    (
        "UNDERSTANDING",
        &[
            ("/simplify", "something", "explained in plain words"),
            ("/visualise", "[part]", "a diagram page of the code"),
            ("/brand", "[idea]", "a logo and brand, the way Azaro's was made"),
        ],
    ),
    ("SKILLS", &[("/skilladd", "[name or folder] [here]", "alone lists them"), ("/skilldel", "name [here]", "remove one")]),
    (
        "OTHER",
        &[
            ("/copy", "[all]", "the last reply, or the whole chat, to your clipboard"),
            ("/settings", "", "pings, rings, what go allows"),
            ("/doctor", "[problem]", "check what is wrong"),
            ("/limits", "", "ask for the limits again"),
            ("/new", "", "fresh memory for this chat"),
            ("/help", "", "this list"),
            ("/stop", "", "close Zwake"),
        ],
    ),
    (
        "CHATS AND TYPING",
        &[
            ("", "", "tab changes chat. In global everyone alive answers, @name picks one"),
            ("", "", "click ... or Ctrl+O shows what they did"),
            ("", "", "wheel or PgUp PgDn scrolls, Home End jump in the line, Shift+drag selects text"),
        ],
    ),
];

pub fn help() -> String {
    let mut lines = Vec::new();
    for (section, entries) in SECTIONS {
        lines.push(section.to_string());
        for (command, takes, what) in entries {
            lines.push(match (*command, *takes) {
                ("", _) => what.to_string(),
                (_, "") => format!("{command}   {what}"),
                _ => format!("{command} {takes}   {what}"),
            });
        }
    }
    lines.join("\n")
}

fn commands() -> impl Iterator<Item = &'static Entry> {
    SECTIONS.iter().flat_map(|(_, entries)| entries.iter()).filter(|(command, ..)| !command.is_empty())
}

/// What the suggestions are picked from
#[derive(Default)]
pub struct Names {
    pub team: Vec<String>,
    pub parked: Vec<String>,
    pub groups: Vec<String>,
    pub addable: Vec<String>,
    pub skills: Vec<String>,
}

pub struct Suggestion {
    /// the word it puts in place of the one being typed
    pub word: String,
    pub hint: String,
}

/// The word being typed, after the last space
pub fn word(input: &str) -> &str {
    input.rsplit(' ').next().unwrap_or("")
}

pub fn suggest(input: &str, names: &Names) -> Vec<Suggestion> {
    let typed = word(input).to_lowercase();
    let plain = |list: &[String], hint: &str| -> Vec<Suggestion> {
        list.iter().filter(|n| n.to_lowercase().starts_with(&typed)).map(|n| Suggestion { word: n.clone(), hint: hint.into() }).collect()
    };
    if input.starts_with('/') && !input.contains(' ') {
        return commands()
            .filter(|(command, ..)| command.starts_with(&typed))
            .map(|(command, takes, what)| Suggestion { word: command.to_string(), hint: if takes.is_empty() { what.to_string() } else { format!("{takes}   {what}") } })
            .collect();
    }
    if let Some(name) = typed.strip_prefix('@') {
        return names.team.iter().filter(|n| n.starts_with(name)).map(|n| Suggestion { word: format!("@{n}"), hint: "teammate".into() }).collect();
    }
    let words: Vec<&str> = input.split(' ').collect();
    if !input.starts_with('/') || words.len() < 2 {
        return Vec::new();
    }
    let fixed = |list: &[&str], hint: &str| plain(&list.iter().map(|s| s.to_string()).collect::<Vec<_>>(), hint);
    let models = ["haiku", "sonnet", "opus", "claude-sonnet-5-5", "gemini", "default"];
    match (words[0], words.len() - 1) {
        ("/remove" | "/mute" | "/ban" | "/promote" | "/kill" | "/model", 1) => plain(&names.team, "teammate"),
        ("/add", 1) => plain(&names.parked, "had here before"),
        ("/add" | "/model", 2) => fixed(&models, "model"),
        ("/ungroup", 1) => plain(&names.groups, "group"),
        ("/skilladd", 1) => plain(&names.addable, "skill"),
        ("/skilldel", 1) => plain(&names.skills, "skill"),
        ("/skilladd" | "/skilldel", 2) => fixed(&["here"], "only this project"),
        ("/setup", 1 | 2) => fixed(&["hackathon", "public"], "option"),
        ("/copy", 1) => fixed(&["all"], "the whole chat"),
        _ => Vec::new(),
    }
}

/// The grey text after a command that still waits for what it takes
pub fn ghost(input: &str) -> Option<&'static str> {
    let command = input.strip_suffix(' ').unwrap_or(input);
    commands().find(|(c, takes, _)| *c == command && !takes.is_empty()).map(|(_, takes, _)| *takes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_commands_names_and_models() {
        let names = Names { team: vec!["sara".into(), "z".into()], parked: vec!["omar".into()], ..Names::default() };
        let words = |input: &str| suggest(input, &names).into_iter().map(|s| s.word).collect::<Vec<_>>();
        assert_eq!(words("/pro"), ["/promote"]);
        assert_eq!(words("/remove s"), ["sara"]);
        assert_eq!(words("/add "), ["omar"]);
        assert_eq!(words("/add bob op"), ["opus"]);
        assert_eq!(words("hey @s"), ["@sara"]);
        assert!(words("hello there").is_empty() && words("").is_empty());
        assert_eq!((ghost("/add "), ghost("/help")), (Some("name [model]"), None));
        assert!(help().contains("/allow") && help().contains("/compare question"));
    }
}
