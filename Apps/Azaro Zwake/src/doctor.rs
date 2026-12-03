// /doctor: quick checks that cost no model limits, then what the doctor agent is told about Zwake
use crate::limits;
use crate::team::Kind;
use std::path::Path;

/// The app's own README is the manual, so it can't drift from the build it ships in
const MANUAL: &str = include_str!("../README.md");

/// One line per check. `saved` is (teammate, program, chosen model)
pub fn checks(saved: &[(String, Kind, String)], zwake: &Path, data: &Path) -> String {
    let mut lines = Vec::new();
    for kind in Kind::ALL {
        // asking for limits proves the program is there and signed in, without sending a model anything
        match limits::fetch(kind) {
            Ok(found) if !found.is_empty() => lines.push(format!("ok    {} is installed and signed in", kind.name())),
            Ok(_) => lines.push(format!("BAD   {} answered with no limits, sign in inside it", kind.name())),
            Err(e) => lines.push(format!("BAD   {} did not answer ({e}), install it or sign in", kind.name())),
        }
        let chosen: Vec<_> = saved.iter().filter(|(_, k, _)| *k == kind).collect();
        if chosen.is_empty() {
            continue;
        }
        match kind.models() {
            Ok(offered) => {
                for (name, _, model) in chosen {
                    if !offered.iter().any(|(id, _)| id == model) {
                        lines.push(format!("BAD   {name} uses {model}, which is not offered, /model {name}"));
                    }
                }
            }
            Err(e) => lines.push(format!("BAD   {} models could not be listed: {e}", kind.name())),
        }
    }
    let shared = data.join("shared");
    let text = |file: &str| std::fs::read_to_string(shared.join(file)).unwrap_or_default();
    let rules = shared.join("rules.md");
    lines.push(if text("rules.md").trim().is_empty() { format!("BAD   no shared rules in {}", rules.display()) } else { format!("ok    shared rules {}", rules.display()) });
    let vocab = text("vocab.md");
    let vocab = vocab.trim_start_matches('\u{feff}').trim();
    lines.push(match vocab {
        "" => "note  vocab.md is empty".into(),
        path if path.lines().count() == 1 && !Path::new(path).is_file() => format!("BAD   vocab.md points at {path}, which is not there"),
        _ => "ok    vocab".into(),
    });
    let probe = zwake.join("doctor.tmp");
    lines.push(match std::fs::write(&probe, "x").and_then(|()| std::fs::remove_file(&probe)) {
        Ok(()) => "ok    .zwake can be written".into(),
        Err(e) => format!("BAD   .zwake cannot be written: {e}"),
    });
    lines.join("\n")
}

/// What the doctor is told when its conversation starts
pub fn manual(zwake: &Path, data: &Path) -> String {
    format!(
        "You are the doctor of Azaro Zwake, the app you are running inside. You are not on the team.\n\
         Find what is wrong, say it in plain words with the fix. Change nothing until Eng.Awni says yes.\n\
         The project's Zwake files are in {zwake} (settings.json, chats, zwake.log with the programs' errors).\n\
         Shared files are in {data} (rules, vocab, skills, options.json).\n\
         Claude runs as `claude -p` with stream-json, Gemini as `agy acp`, one process per turn. Risky commands are listed in guard.rs.\n\
         The installed app cannot change its own code, say so when the fix needs it.\n\n\
         ## The manual\n{MANUAL}\n",
        zwake = zwake.display(),
        data = data.display()
    )
}
