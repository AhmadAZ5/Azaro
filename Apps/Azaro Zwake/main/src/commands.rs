// The window's / commands that are plain actions: a room's team, save points, limits and the day. None asks a model
use crate::state::{AppMsg, MainState};
use crate::state::List;
use azaro_zwake::desk::{self, RoomItem};
use azaro_zwake::store::Store;
use azaro_zwake::team::{self, Kind, Member};
use azaro_zwake::{chat, limits, save};
use std::path::{Path, PathBuf};

type Said = Result<String, String>;

pub fn known_model(model: &str) -> bool {
    ["default", "sonnet", "opus", "haiku", "gemini"].contains(&model) || ["claude-", "gemini-", "omni:"].iter().any(|p| model.starts_with(p))
}

/// "2026-12-24 10:00", a date, or a time of today, then the words
fn when_and_text(arg: &str, today: &str) -> Option<(String, String, String)> {
    let mut words: Vec<&str> = arg.split_whitespace().collect();
    let is_date = |w: &str| w.len() == 10 && w.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() });
    let is_time = |w: &str| w.len() == 5 && w.bytes().enumerate().all(|(i, b)| if i == 2 { b == b':' } else { b.is_ascii_digit() });
    let date = words.first().copied().filter(|w| is_date(w));
    if date.is_some() {
        words.remove(0);
    }
    let time = words.first().copied().filter(|w| is_time(w));
    if time.is_some() {
        words.remove(0);
    }
    ((date.is_some() || time.is_some()) && !words.is_empty()).then(|| (date.unwrap_or(today).to_string(), time.unwrap_or("").to_string(), words.join(" ")))
}

impl MainState {
    fn room(&self, name: &str) -> Result<&RoomItem, String> {
        self.desk.rooms.iter().find(|r| r.name.eq_ignore_ascii_case(name) && Path::new(&r.path).is_dir()).ok_or_else(|| {
            let names: Vec<&str> = self.desk.rooms.iter().map(|r| r.name.as_str()).collect();
            format!("Say which room: {}", names.join(", "))
        })
    }

    /// Changes one room's saved team, the next run there uses it
    fn team_change(&self, room: &str, change: impl FnOnce(&mut Vec<Member>, &str) -> Said) -> Said {
        let room = self.room(room)?;
        let store = Store::open(Path::new(&room.path), &self.data_dir).map_err(|e| format!("Can't open {}: {e}", room.name))?;
        let mut members = store.team();
        let said = change(&mut members, &room.name)?;
        store.save_team(&team::to_json(&members)).map_err(|e| format!("Could not save: {e}"))?;
        Ok(said)
    }

    fn add_agent(&self, arg: &str) -> Said {
        let words: Vec<&str> = arg.split_whitespace().collect();
        let [room, name, rest @ ..] = words.as_slice() else { return Err("/add <room> <name> [model]".into()) };
        let model = rest.first().copied().unwrap_or("sonnet");
        let name = name.to_ascii_lowercase();
        if !known_model(model) || !name.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err("A plain name, and sonnet, opus, haiku, gemini or a full model name".into());
        }
        self.team_change(room, |members, room| {
            if members.iter().any(|m| m.name == name) {
                return Err(format!("{room} already has {name}, /model changes their model"));
            }
            let mut member = Member::new(&name, if model == "default" { Kind::Claude } else { Kind::of_model(model) });
            member.set_model(team::real_model(model).map(String::from));
            (member.alive, member.last) = (true, true);
            members.push(member);
            Ok(format!("{name} joined {room} on {model}"))
        })
    }

    /// /remove, /mute and /promote: one agent of one room
    fn agent(&self, word: &str, arg: &str) -> Said {
        let words: Vec<&str> = arg.split_whitespace().collect();
        let [room, name] = words.as_slice() else { return Err(format!("/{word} <room> <agent>")) };
        self.team_change(room, |members, room| {
            let at = members.iter().position(|m| m.name.eq_ignore_ascii_case(name)).ok_or_else(|| format!("{room} has no agent called {name}"))?;
            Ok(match word {
                "remove" => format!("{} left {room}", members.remove(at).name),
                "mute" => {
                    members[at].muted ^= true;
                    format!("{name} in {room} {}", if members[at].muted { "is muted" } else { "can answer again" })
                }
                _ => {
                    let was = members[at].promoted;
                    members.iter_mut().for_each(|m| m.promoted = false);
                    members[at].promoted = !was;
                    format!("{name} {} the right hand in {room}", if was { "is no longer" } else { "is now" })
                }
            })
        })
    }

    fn save_point(&self, arg: &str) -> Said {
        let (room, label) = arg.split_once(' ').unwrap_or((arg, ""));
        let room = self.room(room)?;
        let label = if label.trim().is_empty() { "saved" } else { label.trim() };
        let name = save::save(Path::new(&room.path), &chat::stamp(), label, true).map_err(|e| format!("Not saved: {e}"))?;
        Ok(format!("Saved {} as {name}", room.name))
    }

    /// Lists what going back would do first, only "yes" does it
    fn undo_save(&self, arg: &str) -> Said {
        let words: Vec<&str> = arg.split_whitespace().collect();
        let room = self.room(words.first().copied().unwrap_or(""))?;
        let folder = PathBuf::from(&room.path);
        let name = save::list(&folder).into_iter().next().ok_or("No save point yet, /save makes one")?;
        let changes = save::changes(&folder, &name)?;
        if changes.restore.is_empty() && changes.delete.is_empty() {
            return Ok(format!("Nothing changed since {name}"));
        }
        if words.get(1) != Some(&"yes") {
            let back = changes.restore.iter().map(|f| format!("bring back  {}", f.display()));
            let gone = changes.delete.iter().map(|f| format!("DELETE  {}", f.display()));
            let lines: Vec<String> = back.chain(gone).collect();
            let more = if lines.len() > 30 { format!("\nand {} more", lines.len() - 30) } else { String::new() };
            return Ok(format!("Going back to {name} would:\n{}{more}\nTo do it: /undo {} yes", lines[..lines.len().min(30)].join("\n"), room.name));
        }
        save::save(&folder, &chat::stamp(), "before undo", false).map_err(|e| format!("Stopped, today's files could not be saved first: {e}"))?;
        save::apply(&folder, &name, &changes)?;
        Ok(format!("{} is back at {name}", room.name))
    }

    fn limiter(&mut self, arg: &str) -> Said {
        let store = self.store.as_ref().ok_or("The limit file can't be opened")?;
        let mut limiter = store.limiter();
        if !arg.is_empty() {
            if !limiter.set(arg) {
                return Err("/limiter, /limiter 1 to 100, or /limiter off".into());
            }
            store.save_limiter(&limiter).map_err(|e| e.to_string())?;
        }
        Ok(limiter.status())
    }

    fn ask_limits(&self) -> Said {
        if self.offline {
            return Ok("Limits are not asked while offline".into());
        }
        let (tx, wake) = (self.tx.clone(), self.wake_cb.clone());
        std::thread::spawn(move || {
            let mut lines = Vec::new();
            for kind in Kind::ALL {
                match limits::fetch(kind) {
                    Ok(found) => lines.extend(found.iter().map(|l| format!("{} {}: {}% left, resets in {}", kind.name(), l.label, l.left, limits::resets_in(l.resets)))),
                    Err(e) => lines.push(format!("{}: {e}", kind.name())),
                }
            }
            let _ = tx.send(AppMsg::Note(lines.join("\n")));
            wake();
        });
        Ok("Asking for the limits".into())
    }

    /// For the Usage page: [program, window, percent left, resets in] or [program, why not]
    pub fn read_limits(&mut self) {
        if self.offline {
            return;
        }
        let (tx, wake) = (self.tx.clone(), self.wake_cb.clone());
        std::thread::spawn(move || {
            let rows: Vec<serde_json::Value> = Kind::ALL
                .into_iter()
                .flat_map(|kind| match limits::fetch(kind) {
                    Ok(found) if !found.is_empty() => found.iter().map(|l| serde_json::json!([kind.name(), l.label, l.left, limits::resets_in(l.resets)])).collect(),
                    Ok(_) => vec![serde_json::json!([kind.name(), "it gave no figures"])],
                    Err(e) => vec![serde_json::json!([kind.name(), e.to_string()])],
                })
                .collect();
            let _ = tx.send(AppMsg::Limits(rows.into()));
            wake();
        });
    }

    fn day(&mut self, word: &str, arg: &str) -> Said {
        match word {
            "task" if !arg.is_empty() => {
                self.add(List::Task, arg, "", "", "");
                Ok(format!("Task added: {arg}"))
            }
            "remind" => {
                let (date, time, text) = when_and_text(arg, &desk::today_ymd()).ok_or("/remind 2026-12-24 10:00 call the bank, or just a time for today")?;
                self.add(List::Reminder, &text, &date, &time, "");
                Ok(format!("I will remind you {date} {time}: {text}"))
            }
            "room" => {
                let (name, path) = arg.split_once(' ').ok_or("/room <name> <folder>")?;
                let path = path.trim().trim_matches('"');
                if !Path::new(path).is_dir() {
                    return Err(format!("There is no folder {path}"));
                }
                self.add(List::Room, name, "", "", path);
                Ok(format!("{name} is {path}"))
            }
            "open" => {
                let name = self.room(arg)?.name.clone();
                let at = self.desk.rooms.iter().position(|r| r.name == name).ok_or("That room is gone")?;
                self.open_room_in_terminal(at);
                Ok(self.status_line.clone())
            }
            _ => Err("/task <what to do>".into()),
        }
    }

    /// None when the word is not one of these
    pub fn command(&mut self, word: &str, arg: &str) -> Option<Said> {
        Some(match word {
            "add" => self.add_agent(arg),
            "remove" | "mute" | "promote" => self.agent(word, arg),
            "save" => self.save_point(arg),
            "undo" => self.undo_save(arg),
            "limiter" => self.limiter(arg),
            "limits" => self.ask_limits(),
            "night" => self.night_command(arg),
            "doctor" => self.run_doctor(arg),
            "task" | "remind" | "room" | "open" => self.day(word, arg),
            "stop" => {
                self.stop_turn();
                Ok("Stopped".into())
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn team_day_and_undo_commands_do_what_they_say() {
        let root = std::env::temp_dir().join(format!("zwake-cmd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let room = root.join("room");
        std::fs::create_dir_all(&room).unwrap();
        std::fs::write(room.join("a.txt"), "one").unwrap();
        let mut s = MainState::with_paths(root.join("data"), root.join("ws"), None, true, Arc::new(|| {}));
        let mut run = |line: &str| {
            let (word, arg) = line.split_once(' ').unwrap_or((line, ""));
            s.command(word, arg).unwrap()
        };
        run(&format!("room lab {}", room.display())).unwrap();
        run("add lab nour haiku").unwrap();
        assert!(run("add lab nour").is_err(), "no two of one name");
        assert!(run("mute lab nour").unwrap().contains("muted"));
        assert!(run("promote lab nour").unwrap().contains("is now"));
        run("remove lab nour").unwrap();
        assert!(run("mute lab nour").is_err());

        run("save lab").unwrap();
        std::fs::write(room.join("new.txt"), "x").unwrap();
        assert!(run("undo lab").unwrap().contains("DELETE  new.txt"));
        assert!(room.join("new.txt").exists(), "listing changes nothing");
        run("undo lab yes").unwrap();
        assert!(!room.join("new.txt").exists() && room.join("a.txt").exists());

        assert_eq!(when_and_text("10:00 call the bank", "2026-12-23"), Some(("2026-12-23".into(), "10:00".into(), "call the bank".into())));
        assert_eq!(when_and_text("call the bank", "2026-12-23"), None);
        run("task read the brief").unwrap();
        assert_eq!(s.desk.tasks.last().unwrap().text, "read the brief");
        let _ = std::fs::remove_dir_all(root);
    }
}
