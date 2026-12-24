// One table of commands feeds /help, the suggestions while typing and the grey hints

/// (command, what it takes, what it does). A line with no command is a note for /help
type Entry = (&'static str, &'static str, &'static str);

const SECTIONS: [(&str, &[Entry]); 8] = [
    (
        "TEAM",
        &[
            ("", "", "Zwake opens empty"),
            ("/add", "name [model]", "new teammate, or one you had here back with their memory"),
            ("/quick", "[sara|z]", "Z on Sonnet 5.5 as right hand ♛ and sara on Gemini; /quick sara or /quick z makes them right hand with /allow on"),
            ("/resume", "[chat]", "the team from last time, or pick Chat N"),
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
            ("/fullsecurity", "", "turns autopilot off so go works the old way, again turns it back on"),
        ],
    ),
    (
        "WORK",
        &[
            ("", "", "autopilot: after go they review the plan, write a rubric, build, test and repair on their own"),
            ("/plan", "job", "a written plan in docs/plans, then waits for go"),
            ("/pick", "[free|haiku|sonnet|opus|team|auto] [task]", "override the task filter for the last or next task"),
            ("/compare", "question", "each answers alone, then the answers side by side"),
        ],
    ),
    (
        "FILES AND GIT",
        &[
            ("/save", "[label]", "a copy of your files in .zwake/saves/"),
            ("/undo", "[n]", "back to the newest save point, or the n-th"),
            ("/setup", "[mode] [public|private]", "a menu of modes that prepares this folder"),
            ("/worktree", "[new|list|use|merge|discard|off]", "give this chat its own safe git copy"),
            ("/par", "teammate worktree task", "a teammate works in its own copy while the others carry on"),
            ("/diff", "[pr]", "review changes, approve, commit or prep a PR"),
        ],
    ),
    (
        "UNDERSTANDING",
        &[
            ("/simplify", "something", "explained in plain words"),
            ("/visualise", "[part]", "a diagram page of the code"),
            ("/study", "[topic or exam date]", "a study plan from the material here, shown as a page"),
            ("/brand", "[idea]", "a logo and brand, the way Azaro's was made"),
        ],
    ),
    ("SKILLS", &[("/skilladd", "[name or folder] [here]", "alone lists them"), ("/skilldel", "name [here]", "remove one")]),
    (
        "OTHER",
        &[
            ("/copy", "[all]", "the last reply, or the whole chat, to your clipboard"),
            ("/settings", "", "pings, rings, what go allows, cheaper models"),
            ("/mcp", "[enable|disable claude|gemini]", "turn MCPs on or off for a provider across all projects, or check status"),
            ("/doctor", "[problem]", "check what is wrong"),
            ("/limits", "", "ask for the limits again"),
            ("/apps", "[off]", "put every Azaro app in the Start Menu so Windows search finds it"),
            ("/omni", "[on|off]", "start or stop your OmniRoute, alone shows if it runs"),
            ("/limiter", "[1-100|off]", "your daily Claude limit, a share of the weekly allowance, alone shows it"),
            ("/compact", "[name]", "shorten a long conversation to a summary"),
            ("/metrics", "", "charts of tokens, time, RAM and builds"),
            ("/new", "", "fresh memory for this chat"),
            ("/main", "", "open or leave the main office desk"),
            ("/drop", "path", "copy a file into DropPoint and use it"),
            ("/task", "add|state|note|del", "manage tasks on the main desk"),
            ("/remind", "toggle|add|done", "show, hide or update reminders"),
            ("/timer", "[mins|pause|reset]", "focus timer on the main desk"),
            ("/cal", "add|sync|list|clear", "read-only Outlook and Google calendar feeds"),
            ("/open", "room", "open a mapped room in Zwake"),
            ("/terminal", "[command]", "open Azaro Terminal here (or default shell if missing)"),
            ("/remote", "[on|lan|off|rotate|status]", "watch and approve from your phone or browser"),
            ("/send", "file", "offer a file to your paired phone"),
            ("/help", "", "this list"),
            ("/stop", "", "close Zwake"),
        ],
    ),
    (
        "CHATS AND TYPING",
        &[
            ("", "", "tab changes chat. In global @name wakes them anywhere in a line, @all wakes everyone (in groups too)"),
            ("", "", "click ... or Ctrl+O shows what they did"),
            ("", "", "wheel or PgUp PgDn scrolls, Home End jump in the line, Shift+drag selects chat text"),
            ("", "", "in your line, drag or double click marks words, Ctrl+C copies them"),
            ("", "", "up and down bring back what you sent, Ctrl+Z undoes, Ctrl+Y redoes, Ctrl+A selects all, Ctrl+X cuts it"),
            ("", "", "Ctrl+left and right jump a word, Ctrl+W or Ctrl+Backspace deletes one"),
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
    /// (id, hint) as the programs list them, empty until they answered
    pub models: Vec<(String, String)>,
    pub allow_all: bool,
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
        let all = (names.allow_all && "all".starts_with(name)).then(|| Suggestion { word: "@all".into(), hint: "everyone".into() });
        return all.into_iter().chain(names.team.iter().filter(|n| n.starts_with(name)).map(|n| Suggestion { word: format!("@{n}"), hint: "teammate".into() })).collect();
    }
    let words: Vec<&str> = input.split(' ').collect();
    if !input.starts_with('/') || words.len() < 2 {
        return Vec::new();
    }
    let fixed = |list: &[&str], hint: &str| plain(&list.iter().map(|s| s.to_string()).collect::<Vec<_>>(), hint);
    let models = || -> Vec<Suggestion> {
        // enough to choose by until the real list is in
        let known = [("haiku", "Claude   cheapest, light work"), ("sonnet", "Claude   most coding"), ("opus", "Claude   hardest work, dearest"), ("gemini", "Gemini   its default model")];
        let listed: Vec<(&str, &str)> = if names.models.is_empty() { known.to_vec() } else { names.models.iter().map(|(id, hint)| (id.as_str(), hint.as_str())).collect() };
        let cheap = [("ollama:", "add a model name, runs on this PC"), ("omni:", "add a model name, through OmniRoute")];
        listed.into_iter().chain(cheap).chain([("default", "the program's own choice")]).filter(|(id, _)| id.to_lowercase().contains(&typed)).map(|(id, hint)| Suggestion { word: id.into(), hint: hint.into() }).collect()
    };
    match (words[0], words.len() - 1) {
        ("/remove" | "/mute" | "/ban" | "/promote" | "/kill" | "/model" | "/compact", 1) => plain(&names.team, "teammate"),
        ("/add", 1) => plain(&names.parked, "had here before"),
        ("/add" | "/model", 2) => models(),
        ("/ungroup", 1) => plain(&names.groups, "group"),
        ("/skilladd", 1) => plain(&names.addable, "skill"),
        ("/skilldel", 1) => plain(&names.skills, "skill"),
        ("/skilladd" | "/skilldel", 2) => fixed(&["here"], "only this project"),
        ("/setup", 1) => fixed(&["research", "game", "studying", "hackathon", "important", "extra", "public", "private"], "mode"),
        ("/setup", 2) => fixed(&["public", "private"], "GitHub repo"),
        ("/copy", 1) => fixed(&["all"], "the whole chat"),
        ("/apps", 1) => fixed(&["off"], "take the shortcuts away"),
        ("/omni", 1) => fixed(&["on", "off"], "OmniRoute"),
        ("/limiter", 1) => fixed(&["off"], "no daily limit"),
        ("/mcp", 1) => fixed(&["enable", "disable", "status"], "MCPs for a provider"),
        ("/mcp", 2) if matches!(words[1].to_ascii_lowercase().as_str(), "enable" | "disable") => fixed(&["claude", "gemini"], "provider"),
        ("/task", 1) => fixed(&["add", "state", "note", "del"], "task action"),
        ("/remind", 1) => fixed(&["toggle", "add", "done"], "reminders"),
        ("/timer", 1) => fixed(&["25", "pause", "reset"], "focus timer"),
        ("/cal", 1) => fixed(&["add", "sync", "list", "clear"], "calendar feeds"),
        ("/worktree", 1) => fixed(&["new", "list", "use", "merge", "discard", "off"], "isolated git copy"),
        ("/diff", 1) => fixed(&["pr"], "prepare a commit or PR"),
        ("/remote", 1) => fixed(&["on", "lan", "off", "rotate", "status"], "phone and browser bridge"),
        ("/quick", 1) => fixed(&["sara", "z"], "right hand ♛ with /allow on"),
        ("/pick", 1) => fixed(&["haiku", "sonnet", "opus", "team", "auto"], "override task filter"),
        _ => Vec::new(),
    }
}

/// The grey text after a command that still waits for what it takes
pub fn ghost(input: &str) -> Option<&'static str> {
    // the name is typed, the model comes next
    if matches!(input.split(' ').collect::<Vec<_>>()[..], ["/add" | "/model", name] if !name.is_empty()) {
        return Some("model");
    }
    let command = input.strip_suffix(' ').unwrap_or(input);
    commands().find(|(c, takes, _)| *c == command && !takes.is_empty()).map(|(_, takes, _)| *takes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_commands_names_and_models() {
        let names = Names { team: vec!["sara".into(), "z".into()], parked: vec!["omar".into()], allow_all: true, ..Names::default() };
        let words = |input: &str| suggest(input, &names).into_iter().map(|s| s.word).collect::<Vec<_>>();
        assert_eq!(words("@"), ["@all", "@sara", "@z"]);
        assert_eq!(words("hey @a"), ["@all"]);
        assert_eq!(words("@"), ["@all", "@sara", "@z"]);
        let private = Names { team: names.team.clone(), ..Names::default() };
        assert_eq!(suggest("@", &private).into_iter().map(|s| s.word).collect::<Vec<_>>(), ["@sara", "@z"]);
        assert_eq!(words("/pro"), ["/promote"]);
        assert_eq!(words("/remove s"), ["sara"]);
        assert_eq!(words("/add "), ["omar"]);
        assert_eq!(words("/add bob op"), ["opus"]);
        assert!(suggest("/add bob ", &names).iter().any(|s| s.word == "gemini" && s.hint.starts_with("Gemini")));
        let live = Names { models: vec![("gemini-x-high".into(), "Gemini   X High".into())], ..Names::default() };
        assert_eq!(suggest("/model bob high", &live)[0].word, "gemini-x-high");
        assert_eq!((ghost("/add bob"), ghost("/add bob ")), (Some("model"), None));
        assert_eq!(words("hey @s"), ["@sara"]);
        assert!(words("hello there").is_empty() && words("").is_empty());
        assert_eq!((ghost("/add "), ghost("/help")), (Some("name [model]"), None));
        assert!(help().contains("/allow") && help().contains("/compare question"));
        assert!(help().contains("/quick sara") && help().contains("/quick z"));
        assert!(suggest("/quick", &names).iter().any(|s| s.word == "/quick" && s.hint.contains("/quick sara") && s.hint.contains("/quick z")));
        assert_eq!(words("/quick "), ["sara", "z"]);
        assert!(words("/worktree ").contains(&"merge".to_string()));
        assert!(words("/remote ").contains(&"lan".to_string()));
        assert_eq!(words("/diff "), ["pr"]);
        assert!(words("/pick ").contains(&"opus".to_string()));
        assert!(help().contains("/pick"));
        assert_eq!((words("/setup stu"), words("/setup game pu"), words("/stu")), (vec!["studying".to_string()], vec!["public".to_string()], vec!["/study".to_string()]));
    }
}
