// Zwake speaking first: plain code looks at reminders, today's lists and the session cards.
// No model is ever asked, so watching costs nothing. Each thing is said once.
use crate::board::Card;
use azaro_zwake::desk::{Desk, TaskState};
use std::collections::{HashMap, HashSet};

/// A turn shorter than this finishing is not news, he was there for it
const LONG_WORK_SECS: u64 = 120;

#[derive(Default)]
pub struct Watch {
    /// session name to (what it needed, when it started working)
    seen: HashMap<String, (String, Option<u64>)>,
    /// the cards as first found are old news
    primed: bool,
}

impl Watch {
    /// Lines for sessions that newly need him or finished long work
    pub fn sessions(&mut self, cards: &[Card], now: u64) -> Vec<String> {
        let mut lines = Vec::new();
        for card in cards {
            let (needed, since) = self.seen.entry(card.name.clone()).or_default();
            let working = card.state == "running";
            if self.primed && !card.needs_you.is_empty() && *needed != card.needs_you {
                lines.push(format!("{} needs you: {}", card.name, card.needs_you));
            } else if self.primed && card.state == "done" && since.is_some_and(|s| now.saturating_sub(s) >= LONG_WORK_SECS) {
                lines.push(format!("{} finished: {}", card.name, card.task));
            }
            needed.clone_from(&card.needs_you);
            *since = working.then(|| since.unwrap_or(now));
        }
        self.primed = true;
        lines
    }
}

/// `when` is "YYYY-MM-DD HH:MM", a date, or a time of today. Other words never ring by themselves
fn is_due(when: &str, now: &str) -> bool {
    let when = when.trim();
    let full = match when.as_bytes() {
        [_, _, _, _, b'-', ..] => when.to_string(),
        [_, _, b':', _, _] => format!("{} {when}", &now[..10]),
        _ => return false,
    };
    full.as_str() <= now
}

/// Lines due at `now` ("YYYY-MM-DD HH:MM") that are not in `said` yet, with the key that marks each as said
pub fn due(desk: &Desk, now: &str, said: &HashSet<String>) -> Vec<(String, String)> {
    let today = &now[..10];
    let mut lines = Vec::new();
    let plans: Vec<&str> = desk.plans.iter().filter(|p| !p.done && p.date == today).map(|p| p.text.as_str()).collect();
    let open = desk.tasks.iter().filter(|t| matches!(t.state, TaskState::Empty | TaskState::Half)).count();
    let hello = format!("hello {today}");
    if (!plans.is_empty() || open > 0) && !said.contains(&hello) {
        let planned = if plans.is_empty() { String::new() } else { format!(" Planned today: {}.", plans.join(", ")) };
        lines.push((hello, format!("Today: {open} open {}.{planned} What are we working on?", if open == 1 { "task" } else { "tasks" })));
    }
    for r in desk.reminders.iter().filter(|r| !r.done && is_due(&r.when, now)) {
        let key = format!("remind {} {}", r.when, r.text);
        if !said.contains(&key) {
            lines.push((key, format!("Reminder: {}", r.text)));
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use azaro_zwake::desk::ReminderItem;

    fn card(state: &str, needs: &str) -> Card {
        let mut c = Card::parse("uni", "");
        (c.state, c.needs_you, c.task) = (state.into(), needs.into(), "lab".into());
        c
    }

    #[test]
    fn a_reminder_is_said_when_its_time_comes_and_only_once() {
        let mut desk = Desk::default();
        desk.reminders.push(ReminderItem { when: "2026-12-22 10:00".into(), text: "call".into(), done: false });
        desk.reminders.push(ReminderItem { when: "someday".into(), text: "never rings".into(), done: false });
        let mut said = HashSet::new();
        assert!(due(&desk, "2026-12-22 09:59", &said).is_empty());
        let now = due(&desk, "2026-12-22 10:00", &said);
        assert_eq!(now.iter().map(|l| l.1.as_str()).collect::<Vec<_>>(), ["Reminder: call"]);
        said.extend(now.into_iter().map(|l| l.0));
        assert!(due(&desk, "2026-12-22 10:05", &said).is_empty());
        assert!(is_due("09:00", "2026-12-22 09:30") && !is_due("11:00", "2026-12-22 09:30"));
    }

    #[test]
    fn sessions_speak_on_change_not_on_what_was_already_there() {
        let mut watch = Watch::default();
        assert!(watch.sessions(&[card("waiting", "old question")], 0).is_empty(), "found like this at start");
        assert!(watch.sessions(&[card("running", "")], 10).is_empty());
        assert_eq!(watch.sessions(&[card("waiting", "which brief")], 20), ["uni needs you: which brief"]);
        assert!(watch.sessions(&[card("waiting", "which brief")], 30).is_empty(), "once");
        watch.sessions(&[card("running", "")], 100);
        assert!(watch.sessions(&[card("done", "")], 130).is_empty(), "a short turn is not news");
        watch.sessions(&[card("running", "")], 200);
        assert_eq!(watch.sessions(&[card("done", "")], 400), ["uni finished: lab"]);
    }
}
