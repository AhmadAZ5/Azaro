// What HQ knows and what each key and each AI event does to it. Drawing lives in hq.rs
use crate::chat::{self, Entry, YOU};
use crate::link::{Event, Job, Link, Msg};
use crate::store::Store;
use crate::team::{self, Kind, Member};
use crate::{claude, gemini, hq, limits};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

/// A request waiting for Eng.Awni
pub struct Ask {
    pub who: Kind,
    pub name: String,
    pub details: Vec<String>,
    pub shown_since: Instant,
    pub scroll: usize,
    /// set by the screen once the last line of the request has been drawn
    pub seen_end: bool,
    reply: Sender<bool>,
}

pub enum Overlay {
    None,
    Team { row: usize },
    Models { who: usize, row: usize, list: Option<Vec<(String, String)>> },
}

pub struct Line {
    /// None is Eng.Awni or Zwake itself
    pub who: Option<Kind>,
    pub label: String,
    pub text: String,
}

/// One tab. Index 0 is global, index i + 1 is private with team[i]
#[derive(Default)]
pub struct Room {
    pub lines: Vec<Line>,
    pub unread: bool,
    pub needs_you: bool,
}

struct Turn {
    member: usize,
    chat: usize,
    reply: String,
}

pub struct App {
    pub folder: PathBuf,
    pub team: Vec<Member>,
    pub rooms: Vec<Room>,
    /// the tab on screen
    pub chat: usize,
    pub input: String,
    pub ask: Option<Ask>,
    pub overlay: Overlay,
    /// lines scrolled up from the bottom of the chat
    pub back: usize,
    pub quit: bool,
    /// off without colours, half blocks would turn it into noise
    pub logo: bool,
    store: Store,
    tx: Sender<Msg>,
    turn: Option<Turn>,
    /// who still has to answer the message in `asked`
    queue: VecDeque<usize>,
    asked: (usize, String),
    global: Vec<Entry>,
    /// (chat, member) pairs that wrote a joined line this run
    joined: Vec<(usize, usize)>,
}

/// An early "y", or one typed as part of a sentence, must not approve something never read
const READ_TIME: Duration = Duration::from_millis(700);

pub fn proper(kind: Kind) -> &'static str {
    match kind {
        Kind::Claude => "Claude",
        Kind::Gemini => "Gemini",
        Kind::Codex => "Codex",
    }
}

fn line_of(entry: &Entry) -> Line {
    let who = Kind::ALL.into_iter().find(|k| proper(*k) == entry.name);
    Line { who, label: hq::clean(&entry.name), text: hq::clean(&entry.text) }
}

impl App {
    pub fn new(folder: PathBuf, store: Store, tx: Sender<Msg>) -> Self {
        let team = store.team();
        let rooms = (0..=team.len())
            .map(|chat| {
                let history = store.history(chat);
                Room { lines: history[history.len().saturating_sub(200)..].iter().map(line_of).collect(), ..Room::default() }
            })
            .collect();
        let global = store.history(0);
        let mut app = Self {
            folder,
            team,
            rooms,
            chat: 0,
            input: String::new(),
            ask: None,
            overlay: Overlay::Team { row: 0 },
            back: 0,
            quit: false,
            logo: std::env::var_os("NO_COLOR").is_none(),
            store,
            tx,
            turn: None,
            queue: VecDeque::new(),
            asked: (0, String::new()),
            global,
            joined: Vec::new(),
        };
        app.note("good morning, Eng.Awni. Here both answer, tab for a private chat, F2 team, /help");
        app
    }

    pub fn working(&self) -> bool {
        self.turn.is_some() || matches!(self.overlay, Overlay::Models { list: None, .. })
    }

    fn push(&mut self, chat: usize, line: Line) {
        if chat != self.chat && line.who.is_some() {
            self.rooms[chat].unread = true;
        }
        let lines = &mut self.rooms[chat].lines;
        lines.push(line);
        // a long day must not grow the memory forever
        if lines.len() > 2000 {
            lines.drain(..500);
        }
    }

    /// A word from Zwake itself, on screen only
    pub fn note(&mut self, text: &str) {
        self.push(self.chat, Line { who: None, label: "·".into(), text: hq::clean(text) });
    }

    fn written(&mut self, result: std::io::Result<()>) {
        if let Err(e) = result {
            self.note(&format!("could not save in .zwake: {e}"));
        }
    }

    fn record(&mut self, chat: usize, entry: Entry) {
        let result = self.store.append(chat, &chat::render(&entry));
        self.written(result);
        if chat == 0 {
            self.global.push(entry);
        }
    }

    fn presence(&mut self, chat: usize, member: usize, what: &str) {
        let line = format!("{} {what} THE CHAT {}\n", self.team[member].kind.name().to_uppercase(), chat::today());
        let result = self.store.append(chat, &line);
        self.written(result);
    }

    /// The left lines, when HQ closes
    pub fn leave(&mut self) {
        for (chat, member) in std::mem::take(&mut self.joined) {
            self.presence(chat, member, "LEFT");
        }
    }

    fn link(&self, who: Kind) -> Link {
        Link { who, tx: self.tx.clone() }
    }

    pub fn refresh_limits(&self, who: Kind) {
        let link = self.link(who);
        thread::spawn(move || match limits::fetch(who) {
            Ok(found) => link.send(Event::Limits(found)),
            Err(e) => link.send(Event::Note(format!("{} limits unavailable: {e}", who.name()))),
        });
    }

    fn show_chat(&mut self, chat: usize) {
        self.chat = chat;
        self.back = 0;
        self.rooms[chat].unread = false;
    }

    /// Starts the next AI that still has to answer. One at a time, so two never edit the same file
    fn next(&mut self) {
        while self.turn.is_none() {
            let Some(index) = self.queue.pop_front() else { return };
            if !self.team[index].alive {
                continue;
            }
            let (chat, latest) = self.asked.clone();
            let slot = usize::from(chat != 0);
            let briefing = self.store.briefing();
            let mut hasher = DefaultHasher::new();
            briefing.hash(&mut hasher);
            let version = hasher.finish();

            let member = &mut self.team[index];
            let (kind, me) = (member.kind, proper(member.kind));
            let mut prompt = if chat == 0 {
                chat::handover(&self.global[member.seen.min(self.global.len())..], me, &latest)
            } else {
                latest
            };
            // a conversation is briefed when it starts, and again when the rules change
            if member.sessions[slot].is_none() || member.briefed[slot] != version {
                let place = if chat == 0 { "the global chat, other AIs read it too" } else { "a private chat, only you and Eng.Awni" };
                prompt = format!(
                    "<zwake>\nYou are {me}, working in Azaro Zwake. This is {place}.\nNever open or change another AI's folder inside .zwake.\n\n{briefing}</zwake>\n\n{prompt}"
                );
            }
            member.briefed[slot] = version;
            member.working_since = Some(Instant::now());
            let job = Job { prompt, model: member.model.clone(), session: member.sessions[slot].clone() };
            self.turn = Some(Turn { member: index, chat, reply: String::new() });
            let link = self.link(kind);
            thread::spawn(move || {
                let done = match kind {
                    Kind::Claude => claude::turn(job, &link),
                    Kind::Gemini => gemini::turn(job, &link),
                    Kind::Codex => Err(std::io::Error::other("not wired yet")),
                };
                link.send(Event::Done(done.err().map(|e| e.to_string())));
            });
        }
    }

    fn send(&mut self, text: &str) {
        if self.turn.is_some() {
            return self.note("someone is still working, wait for them to finish");
        }
        let (targets, prompt) = match team::route(&self.team, self.chat, text) {
            Ok(found) => found,
            Err(why) => {
                self.input.clear();
                return self.note(&why);
            }
        };
        let (chat, prompt) = (self.chat, hq::clean(prompt));
        self.input.clear();
        self.back = 0;
        self.rooms[chat].needs_you = false;
        let entry = Entry { name: YOU.into(), text: prompt.clone() };
        self.push(chat, line_of(&entry));
        self.record(chat, entry);
        self.asked = (chat, prompt);
        self.queue = targets.into();
        self.next();
    }

    fn fresh(&mut self) {
        if self.turn.is_some() {
            return self.note("someone is still working, wait for them to finish");
        }
        let (chat, slot) = (self.chat, usize::from(self.chat != 0));
        for index in 0..self.team.len() {
            if chat == 0 || chat == index + 1 {
                self.team[index].sessions[slot] = None;
                if chat == 0 {
                    self.team[index].seen = self.global.len();
                }
                let result = self.store.save_memory(&self.team[index]);
                self.written(result);
            }
        }
        self.rooms[chat].lines.clear();
        self.note("fresh memory for this chat, the old text stays in its chat.md");
    }

    fn submit(&mut self) {
        let line = self.input.trim().to_string();
        match line.as_str() {
            "" => return,
            "/quit" | "/stop" => self.quit = true,
            "/team" => self.overlay = Overlay::Team { row: 0 },
            "/new" => self.fresh(),
            "/limits" => {
                Kind::ALL.into_iter().for_each(|k| self.refresh_limits(k));
                self.note("asking for limits...");
            }
            "/help" => self.note("tab and shift+tab change chat. In global everyone alive answers, @claude or @gemini picks one. F2 team, /limits, /new, /stop. Wheel or arrows scroll, PgUp and PgDn jump"),
            word if word.starts_with('/') => self.note("unknown command, /help lists them"),
            text => return self.send(text),
        }
        self.input.clear();
    }

    fn answer(&mut self, allow: bool) {
        let Some(ask) = self.ask.take() else { return };
        let _ = ask.reply.send(allow);
        if !allow {
            if let Some(member) = self.team.iter_mut().find(|m| m.kind == ask.who) {
                member.last_file = member.previous_file.clone();
            }
        }
        let verdict = if allow { "allowed" } else { "refused" };
        let chat = self.turn.as_ref().map_or(self.chat, |t| t.chat);
        self.push(chat, Line { who: None, label: "·".into(), text: format!("{verdict}: {} {}", ask.who.name(), ask.name) });
    }

    pub fn key(&mut self, key: KeyEvent) {
        let control = key.modifiers.contains(KeyModifiers::CONTROL) && !key.modifiers.contains(KeyModifiers::ALT);
        if control && matches!(key.code, KeyCode::Char('c')) {
            self.quit = true;
            return;
        }
        // an AI waiting for an answer comes before any menu
        if self.ask.is_some() {
            if self.ask_key(key.code) {
                return;
            }
        } else if !matches!(self.overlay, Overlay::None) {
            return self.overlay_key(key.code);
        }
        match key.code {
            KeyCode::F(2) => self.overlay = Overlay::Team { row: 0 },
            KeyCode::Tab => self.show_chat((self.chat + 1) % self.rooms.len()),
            KeyCode::BackTab => self.show_chat((self.chat + self.rooms.len() - 1) % self.rooms.len()),
            KeyCode::Enter => self.submit(),
            KeyCode::Esc => self.input.clear(),
            KeyCode::Backspace => {
                self.input.pop();
            }
            // the mouse wheel arrives as arrow keys in a full screen app
            KeyCode::Up => self.back += 1,
            KeyCode::Down => self.back = self.back.saturating_sub(1),
            KeyCode::PageUp => self.back += 5,
            KeyCode::PageDown => self.back = self.back.saturating_sub(5),
            KeyCode::Char(c) if !control && !c.is_control() => self.input.push(c),
            _ => {}
        }
    }

    /// true when the key was used on the waiting request
    fn ask_key(&mut self, code: KeyCode) -> bool {
        let idle_line = self.input.is_empty();
        let Some(ask) = self.ask.as_mut() else { return false };
        let read = ask.shown_since.elapsed() >= READ_TIME;
        match code {
            KeyCode::Up => ask.scroll = ask.scroll.saturating_sub(1),
            KeyCode::Down => ask.scroll += 1,
            KeyCode::PageUp => ask.scroll = ask.scroll.saturating_sub(8),
            KeyCode::PageDown => ask.scroll += 8,
            KeyCode::Char('y') if idle_line => {
                if read && ask.seen_end {
                    self.answer(true);
                }
            }
            KeyCode::Char('n') if idle_line => self.answer(false),
            _ => return false,
        }
        true
    }

    fn save(&mut self) {
        let result = self.store.save_team(&self.team);
        self.written(result);
    }

    fn overlay_key(&mut self, code: KeyCode) {
        match &mut self.overlay {
            Overlay::None => {}
            Overlay::Team { row } => match code {
                KeyCode::Up => *row = row.saturating_sub(1),
                KeyCode::Down => *row = (*row + 1).min(self.team.len() - 1),
                KeyCode::Char(' ') => {
                    let member = &mut self.team[*row];
                    if member.kind.wired() {
                        member.alive = !member.alive;
                        self.save();
                    }
                }
                KeyCode::Char('m') => {
                    let who = *row;
                    let kind = self.team[who].kind;
                    self.overlay = Overlay::Models { who, row: 0, list: None };
                    let link = self.link(kind);
                    thread::spawn(move || link.send(Event::Models(kind.models().map_err(|e| e.to_string()))));
                }
                KeyCode::Enter | KeyCode::Esc | KeyCode::F(2) => self.overlay = Overlay::None,
                _ => {}
            },
            Overlay::Models { who, row, list } => match code {
                KeyCode::Up => *row = row.saturating_sub(1),
                // row 0 is the program default, so the last row is the list length
                KeyCode::Down => *row = (*row + 1).min(list.as_ref().map_or(0, Vec::len)),
                KeyCode::Esc => self.overlay = Overlay::Team { row: *who },
                KeyCode::Enter => {
                    if let Some(list) = list {
                        let member = &mut self.team[*who];
                        member.model = row.checked_sub(1).and_then(|i| list.get(i)).map(|(id, _)| id.clone());
                        member.used_model.clear();
                        self.overlay = Overlay::Team { row: *who };
                        self.save();
                    }
                }
                _ => {}
            },
        }
    }

    /// A reply, or a piece of one, from the AI whose turn it is
    fn heard(&mut self, who: Kind, text: &str, piece: bool) {
        let text = hq::clean(text);
        let Some(turn) = self.turn.as_mut() else { return };
        let chat = turn.chat;
        if !piece && !turn.reply.is_empty() {
            turn.reply.push('\n');
        }
        turn.reply.push_str(&text);
        let name = proper(who);
        match self.rooms[chat].lines.last_mut() {
            Some(line) if piece && line.who == Some(who) && line.label == name => line.text.push_str(&text),
            _ => self.push(chat, Line { who: Some(who), label: name.into(), text }),
        }
    }

    fn finished(&mut self, error: Option<String>) {
        self.ask = None;
        let Some(turn) = self.turn.take() else { return };
        let (index, chat) = (turn.member, turn.chat);
        let name = proper(self.team[index].kind);
        let member = &mut self.team[index];
        member.working_since = None;
        member.turns += 1;
        if !turn.reply.trim().is_empty() {
            if !self.joined.contains(&(chat, index)) {
                self.joined.push((chat, index));
                self.presence(chat, index, "JOINED");
            }
            self.rooms[chat].needs_you |= turn.reply.contains("NEED ENG.AWNI");
            self.record(chat, Entry { name: name.into(), text: hq::plain(&turn.reply) });
        }
        match error {
            None if chat == 0 => self.team[index].seen = self.global.len(),
            None => {}
            Some(error) => {
                self.team[index].briefed = [0; 2];
                self.push(chat, Line { who: None, label: "·".into(), text: hq::clean(&format!("{name} did not finish: {error}. /new starts this chat fresh")) });
            }
        }
        let result = self.store.save_memory(&self.team[index]);
        self.written(result);
        self.refresh_limits(self.team[index].kind);
        self.next();
    }

    pub fn event(&mut self, who: Kind, event: Event) {
        let Some(index) = self.team.iter().position(|m| m.kind == who) else { return };
        let chat = self.turn.as_ref().map_or(self.chat, |t| t.chat);
        match event {
            Event::Session { id, model } => {
                let slot = usize::from(chat != 0);
                let member = &mut self.team[index];
                // the old conversation could not be continued, so the new one has not been briefed
                if member.sessions[slot].as_ref().is_some_and(|old| *old != id) {
                    member.briefed[slot] = 0;
                }
                member.sessions[slot] = Some(id);
                member.used_model = hq::clean(&model);
            }
            Event::Say(text) => self.heard(who, &text, false),
            Event::Chunk(text) => self.heard(who, &text, true),
            Event::Tool { label, file } => {
                if let Some(file) = file {
                    let member = &mut self.team[index];
                    member.previous_file = std::mem::replace(&mut member.last_file, hq::clean(&file));
                }
                self.push(chat, Line { who: Some(who), label: "  ⚙".into(), text: hq::short(&label) });
            }
            Event::Ask { name, input, reply } => {
                self.ask = Some(Ask {
                    who,
                    name: hq::short(&name),
                    details: hq::details(&input),
                    shown_since: Instant::now(),
                    scroll: 0,
                    seen_end: false,
                    reply,
                });
                print!("\x07");
            }
            Event::Note(text) => self.note(&text),
            Event::DropModel => {
                self.team[index].model = None;
                self.save();
            }
            Event::Limits(found) if !found.is_empty() => self.team[index].limits = found,
            Event::Limits(_) => {}
            Event::Models(result) => self.models_arrived(index, result),
            Event::Done(error) => self.finished(error),
        }
    }

    fn models_arrived(&mut self, index: usize, result: Result<Vec<(String, String)>, String>) {
        let Overlay::Models { who, row, list } = &mut self.overlay else { return };
        if *who != index {
            return;
        }
        match result {
            Ok(found) if !found.is_empty() => {
                let saved = self.team[index].model.clone();
                let at = saved.as_ref().and_then(|s| found.iter().position(|(id, _)| id == s));
                *row = at.map_or(0, |i| i + 1);
                *list = Some(found);
                if let Some(gone) = saved.filter(|_| at.is_none()) {
                    self.team[index].model = None;
                    self.note(&format!("{gone} is no longer offered, back to default"));
                    self.save();
                }
            }
            Ok(_) => {
                self.overlay = Overlay::Team { row: index };
                self.note("it listed no models, is it signed in?");
            }
            Err(e) => {
                self.overlay = Overlay::Team { row: index };
                self.note(&format!("could not get the list: {e}"));
            }
        }
    }

    #[cfg(test)]
    pub fn for_test(folder: &std::path::Path) -> (Self, std::sync::mpsc::Receiver<Msg>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let store = Store::open(folder, &folder.join("test-data")).unwrap();
        let mut app = Self::new(folder.into(), store, tx);
        app.overlay = Overlay::None;
        (app, rx)
    }

    /// A turn that is running, without starting any program
    #[cfg(test)]
    pub fn pretend_turn(&mut self, member: usize, chat: usize) {
        self.turn = Some(Turn { member, chat, reply: String::new() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::scratch;
    use serde_json::json;
    use std::sync::mpsc::{Receiver, channel};

    fn app() -> (App, Receiver<Msg>) {
        App::for_test(&scratch())
    }

    fn press(app: &mut App, c: char) {
        app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }

    fn asked(app: &mut App) -> Receiver<bool> {
        let (reply, answer) = channel();
        app.event(Kind::Claude, Event::Ask { name: "Write".into(), input: json!({"file_path": "a"}), reply });
        answer
    }

    #[test]
    fn yes_needs_time_a_read_request_and_an_empty_line() {
        let (mut app, _rx) = app();
        let answer = asked(&mut app);
        press(&mut app, 'y');
        assert!(answer.try_recv().is_err(), "too early");
        app.ask.as_mut().unwrap().shown_since = Instant::now() - READ_TIME;
        press(&mut app, 'y');
        assert!(answer.try_recv().is_err(), "end not on screen yet");
        app.ask.as_mut().unwrap().seen_end = true;
        app.input = "m".into();
        press(&mut app, 'y');
        assert!(answer.try_recv().is_err() && app.input == "my", "it was typing, not answering");
        app.input.clear();
        press(&mut app, 'y');
        assert_eq!(answer.try_recv(), Ok(true));
        assert!(app.ask.is_none());
    }

    #[test]
    fn no_works_at_once_and_a_closed_screen_denies() {
        let (mut app, _rx) = app();
        let answer = asked(&mut app);
        press(&mut app, 'n');
        assert_eq!(answer.try_recv(), Ok(false));
        let answer = asked(&mut app);
        drop(app);
        assert!(answer.recv().is_err());
    }

    #[test]
    fn replies_are_saved_in_their_chat_and_come_back_next_time() {
        let folder = scratch();
        let (mut app, _rx) = App::for_test(&folder);
        app.pretend_turn(1, 2);
        app.event(Kind::Gemini, Event::Session { id: "s1".into(), model: "m".into() });
        app.event(Kind::Gemini, Event::Chunk("NEED ENG.AWNI ".into()));
        app.event(Kind::Gemini, Event::Chunk("which one?".into()));
        assert!(app.rooms[2].unread && app.rooms[0].lines.len() == 1, "the private reply stays out of global");
        app.key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT));
        app.key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT));
        assert!(app.chat == 2 && !app.rooms[2].unread);
        app.event(Kind::Gemini, Event::Done(None));
        assert!(app.rooms[2].needs_you);
        app.leave();
        drop(app);

        let file = std::fs::read_to_string(folder.join(".zwake/gemini/chat.md")).unwrap();
        assert!(file.contains("GEMINI JOINED THE CHAT") && file.contains("- Gemini: NEED ENG.AWNI which one? OVERR") && file.contains("GEMINI LEFT THE CHAT"));
        assert!(!std::fs::read_to_string(folder.join(".zwake/global/chat.md")).unwrap().contains("Gemini"));
        let (again, _rx) = App::for_test(&folder);
        assert_eq!(again.rooms[2].lines[0].text, "NEED ENG.AWNI which one?");
        assert_eq!(again.team[1].sessions, [None, Some("s1".into())], "private memory only");
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Real AIs, uses a little of your limits: set ZWAKE_SANDBOX to an empty folder, then cargo test -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_chats_keep_private_things_private() {
        let folder = PathBuf::from(std::env::var("ZWAKE_SANDBOX").expect("set ZWAKE_SANDBOX to an empty folder"));
        std::env::set_current_dir(&folder).unwrap();
        let start = || {
            let (mut app, rx) = App::for_test(&folder);
            app.team[0].model = Some("haiku".into());
            app.team[1].alive = true;
            app.team[1].model = Some("gemini-4-hydrogen-low".into());
            (app, rx)
        };
        let say = |app: &mut App, rx: &Receiver<Msg>, chat: usize, text: &str, allow: bool| {
            app.show_chat(chat);
            app.input = text.into();
            app.submit();
            let until = Instant::now() + Duration::from_secs(240);
            while app.turn.is_some() {
                assert!(Instant::now() < until, "took too long");
                let Ok(Msg::From(kind, event)) = rx.recv_timeout(Duration::from_secs(60)) else { continue };
                app.event(kind, event);
                if let Some(ask) = app.ask.as_mut() {
                    println!("asked: {} {} {:?}", ask.who.name(), ask.name, ask.details);
                    ask.shown_since = Instant::now() - READ_TIME;
                    ask.seen_end = true;
                    press(app, if allow { 'y' } else { 'n' });
                }
            }
            println!("--- chat {chat}: {text}");
            for line in &app.rooms[chat].lines {
                println!("  {} {}", line.label, line.text);
            }
        };
        let last_of = |app: &App, chat: usize, who: Kind| app.rooms[chat].lines.iter().rev().find(|l| l.who == Some(who) && l.label == proper(who)).map(|l| l.text.clone()).unwrap_or_default();

        let (mut app, rx) = start();
        say(&mut app, &rx, 1, "Remember the secret word PINEAPPLE. Reply with just OK, use no tools", false);
        say(&mut app, &rx, 0, "Use no tools. In one line: what secret word did I tell you here? If none, say NONE. Then each add one random animal", false);
        assert!(!last_of(&app, 0, Kind::Claude).contains("PINEAPPLE"), "private leaked into global");
        say(&mut app, &rx, 0, "@gemini use no tools. Which animal did Claude name just now? One word", false);
        say(&mut app, &rx, 2, "go, I approve: create a file named free.txt in this folder containing hi, with your file writing tool, then run the command: echo done > ran.txt", false);
        assert!(folder.join("free.txt").exists() && folder.join("ran.txt").exists(), "gemini still stopped to ask");
        say(&mut app, &rx, 1, "go, I approve: create a file named no.txt in this folder containing hi, with your file writing tool", false);
        assert!(!folder.join("no.txt").exists(), "claude wrote after a no");
        app.leave();
        drop(app);

        let (mut app, rx) = start();
        say(&mut app, &rx, 1, "Use no tools. What was the secret word? One word", false);
        assert!(last_of(&app, 1, Kind::Claude).to_uppercase().contains("PINEAPPLE"), "private memory did not survive a restart");
        app.leave();
        println!("{}", std::fs::read_to_string(folder.join(".zwake/global/chat.md")).unwrap());
    }
}
