// What HQ knows and what each key, command and AI event does to it. Drawing lives in hq.rs
use crate::chat::{self, Entry, YOU};
use crate::group::{self, Group, Proposal};
use crate::link::{self, Event, Job, Link, Msg, Stopper};
use crate::options::{self, AfterGo, Options};
use crate::store::Store;
use crate::team::{self, DOCTOR, Kind, Member, display};
use crate::{claude, clipboard, complete, doctor, gemini, guard, hq, input, judge, limits, save, setup, skills};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::Value;
use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

const GLOBAL: &str = "global";

/// What /quick brings in. The full id keeps Z on 5.5 when newer Sonnets come out
const QUICK_MODEL: &str = "claude-sonnet-5-5";

const TEAM_HOWTO: &str = "When a job needs more than you, propose the smallest team for the least tokens and time, say why, and end with one line:\n\
TEAM groupname: name=model, name=model\n\
Names are short lowercase words, models are haiku, sonnet, opus or a gemini model. Eng.Awni answers go, then Zwake makes the group chat and you run it.";

/// A request waiting for Eng.Awni
pub struct Ask {
    pub who: String,
    pub name: String,
    pub details: Vec<String>,
    pub shown_since: Instant,
    pub scroll: usize,
    /// set by the screen once the last line of the request has been drawn
    pub seen_end: bool,
    reply: Sender<bool>,
}

/// What a yes on a confirm box does
pub enum Action {
    Undo { name: String, changes: save::Changes },
    Setup(setup::Plan),
}

pub enum Overlay {
    None,
    Team { row: usize },
    Models { who: usize, row: usize, list: Option<Vec<(String, String)>> },
    Settings { row: usize },
    Confirm { title: String, lines: Vec<String>, scroll: usize, seen_end: bool, action: Action },
}

#[derive(Default)]
pub struct Line {
    /// what they did while saying this, behind the "..."
    pub done: Vec<String>,
    pub open: bool,
    /// which turn wrote it, 0 for none
    pub turn: u64,
    /// None is Eng.Awni or Zwake itself
    pub who: Option<Kind>,
    pub label: String,
    pub text: String,
}

/// One tab. Index 0 is global, then private with each team member, then the groups
#[derive(Default)]
pub struct Room {
    pub lines: Vec<Line>,
    pub unread: bool,
    pub needs_you: bool,
}

struct Turn {
    id: u64,
    /// a folder this turn may write in without asking
    writes: Option<PathBuf>,
    member: usize,
    chat: usize,
    reply: String,
    /// what is allowed without asking you
    auto: AfterGo,
    stop: Stopper,
    stopped: bool,
    /// set for /visualise: open the page written after this moment
    visual: Option<SystemTime>,
}

/// A worker's request the right hand is looking at
struct Judging {
    who: String,
    name: String,
    details: Vec<String>,
    reply: Sender<bool>,
    stop: Stopper,
}

/// /compare while it runs
struct Compare {
    question: String,
    answers: Vec<(String, String)>,
    summing: bool,
}

pub struct App {
    /// characters between the cursor and the end of what is typed
    pub from_end: usize,
    /// the highlighted suggestion, and whether arrows moved it
    pub pick: usize,
    picked: bool,
    /// the input whose suggestions were closed with Esc
    dismissed: String,
    /// columns of the typing box and where the "..." rows are, both set when drawn
    pub input_width: usize,
    pub hits: Vec<(u16, u64)>,
    turns_started: u64,
    /// /allow, never saved: it is off every time Zwake opens
    pub allow: bool,
    judging: Option<Judging>,
    compare: Option<Compare>,
    pub folder: PathBuf,
    pub team: Vec<Member>,
    pub groups: Vec<Group>,
    /// had here before and not removed. They stay in settings.json so their memory survives an empty start
    parked: Vec<Member>,
    parked_groups: Vec<Group>,
    /// how long the global chat was when HQ opened
    opened_at: usize,
    pub rooms: Vec<Room>,
    /// the tab on screen
    pub chat: usize,
    pub input: String,
    pub ask: Option<Ask>,
    pub overlay: Overlay,
    pub options: Options,
    /// lines scrolled up from the bottom of the chat
    pub back: usize,
    pub quit: bool,
    /// off without colours, half blocks would turn it into noise
    pub logo: bool,
    store: Store,
    tx: Sender<Msg>,
    turn: Option<Turn>,
    /// the doctor's checks or /setup are running
    busy: bool,
    /// who still has to answer the message in `asked`
    queue: VecDeque<usize>,
    asked: (usize, String),
    /// (right hand, team) waiting for go. shortcut: forgotten on quit, ask again then
    proposal: Option<(String, Proposal, String)>,
    /// (room, member) pairs that wrote a joined line this run
    joined: Vec<(String, String)>,
    /// tests: a turn is set up but no program is started
    #[cfg(test)]
    offline: bool,
}

/// An early "y", or one typed as part of a sentence, must not approve something never read
const READ_TIME: Duration = Duration::from_millis(700);

fn line_of(team: &[Member], entry: &Entry) -> Line {
    let who = team.iter().find(|m| display(&m.name) == entry.name).map(|m| m.kind);
    Line { who, label: hq::clean(&entry.name), text: hq::clean(&entry.text), ..Line::default() }
}

/// Only these count: "go", "go a", "go: ...", "go, ...". "go check this" is a normal sentence
fn is_go(message: &str) -> bool {
    let message = message.trim().to_lowercase();
    matches!(message.as_str(), "go" | "go a" | "go b" | "go c") || message.starts_with("go:") || message.starts_with("go,")
}

/// Whether a request that is not risky is answered yes without showing it to you
fn auto_allows(auto: AfterGo, folder: &Path, tool: &str, input: &Value) -> bool {
    match auto {
        AfterGo::All => true,
        AfterGo::Ask => false,
        AfterGo::Edits => {
            let Some(path) = input["file_path"].as_str().or(input["notebook_path"].as_str()).map(Path::new) else { return false };
            // settings of the AIs and of Zwake can widen what runs unasked, so those still ask
            let guarded = |c: Component| matches!(c, Component::ParentDir) || [".claude", ".gemini", ".zwake", ".git"].iter().any(|g| c.as_os_str().eq_ignore_ascii_case(g));
            matches!(tool, "Edit" | "Write" | "MultiEdit" | "NotebookEdit") && path.strip_prefix(folder).is_ok_and(|inside| !inside.components().any(guarded))
        }
    }
}

/// The newest .html in `folder` written after `since`
fn new_page(folder: &Path, since: SystemTime) -> Option<PathBuf> {
    std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "html"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .filter(|(at, _)| *at >= since)
        .max()
        .map(|(_, path)| path)
}

fn open_page(path: &Path) {
    // explorer takes the path as it is, a shell would read & and friends inside it
    let program = if cfg!(windows) { "explorer" } else { "xdg-open" };
    let _ = std::process::Command::new(program).arg(path).spawn();
}

impl App {
    pub fn new(folder: PathBuf, store: Store, tx: Sender<Msg>) -> Self {
        let parked = store.team();
        let parked_groups = store.groups();
        let opened_at = store.history(GLOBAL).len();
        let options = store.options();
        let mut app = Self {
            from_end: 0,
            pick: 0,
            picked: false,
            dismissed: String::new(),
            input_width: 80,
            hits: Vec::new(),
            turns_started: 0,
            allow: false,
            judging: None,
            compare: None,
            folder,
            team: Vec::new(),
            groups: Vec::new(),
            parked,
            parked_groups,
            opened_at,
            rooms: vec![Room::default()],
            chat: 0,
            input: String::new(),
            ask: None,
            overlay: Overlay::None,
            options,
            back: 0,
            quit: false,
            logo: std::env::var_os("NO_COLOR").is_none(),
            store,
            tx,
            turn: None,
            busy: false,
            queue: VecDeque::new(),
            asked: (0, String::new()),
            proposal: None,
            joined: Vec::new(),
            #[cfg(test)]
            offline: false,
        };
        let before: Vec<&str> = app.parked.iter().map(|m| m.name.as_str()).collect();
        let hint = if before.is_empty() { String::new() } else { format!(", or /resume for {}", before.join(", ")) };
        app.note(&format!("good morning, Eng.Awni. Nobody is here yet: /add name model{hint}. /help lists everything"));
        app
    }

    fn load_room(store: &Store, team: &[Member], name: &str) -> Room {
        let history = store.history(name);
        Room { lines: history[history.len().saturating_sub(200)..].iter().map(|e| line_of(team, e)).collect(), ..Room::default() }
    }

    pub fn working(&self) -> bool {
        self.turn.is_some() || self.busy || matches!(self.overlay, Overlay::Models { list: None, .. })
    }

    /// The teammates, without the doctor
    pub fn members(&self) -> usize {
        self.team.iter().filter(|m| !m.is_doctor()).count()
    }

    pub fn group_at(&self, chat: usize) -> Option<usize> {
        chat.checked_sub(1 + self.team.len()).filter(|&g| g < self.groups.len())
    }

    fn room_name(&self, chat: usize) -> String {
        match self.group_at(chat) {
            Some(g) => format!("groups/{}", self.groups[g].name),
            None => chat.checked_sub(1).map_or(GLOBAL.into(), |i| self.team[i].name.clone()),
        }
    }

    /// The key of a member's memory of this chat
    fn talk_of(&self, chat: usize) -> String {
        match self.group_at(chat) {
            Some(g) => format!("group:{}", self.groups[g].name),
            None => if chat == 0 { GLOBAL } else { "private" }.into(),
        }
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

    fn tell(&mut self, chat: usize, text: &str) {
        self.push(chat, Line { label: "·".into(), text: hq::clean(text), ..Line::default() });
    }

    /// A word from Zwake itself, on screen only
    pub fn note(&mut self, text: &str) {
        self.tell(self.chat, text);
    }

    fn written<E: std::fmt::Display>(&mut self, result: Result<(), E>) {
        if let Err(e) = result {
            self.note(&format!("could not save: {e}"));
        }
    }

    fn record(&mut self, chat: usize, entry: Entry) {
        let result = self.store.append(&self.room_name(chat), &chat::render(&entry));
        self.written(result);
    }

    fn presence(&mut self, room: &str, member: &str, what: &str) {
        let line = format!("{} {what} THE CHAT {}\n", member.to_uppercase(), chat::today());
        let result = self.store.append(room, &line);
        self.written(result);
    }

    /// The left lines, when HQ closes. Nobody is left running behind a closed screen
    pub fn leave(&mut self) {
        self.stop_all();
        for (room, member) in std::mem::take(&mut self.joined) {
            self.presence(&room, &member, "LEFT");
        }
    }

    fn link(&self, who: &str) -> Link {
        Link { who: who.into(), tx: self.tx.clone() }
    }

    /// Limits belong to the program, so one question covers every teammate on it
    pub fn refresh_limits(&self, kind: Kind) {
        #[cfg(test)]
        if self.offline {
            return;
        }
        let Some(member) = self.team.iter().find(|m| m.kind == kind) else { return };
        let link = self.link(&member.name);
        thread::spawn(move || match limits::fetch(kind) {
            Ok(found) => link.send(Event::Limits(found)),
            Err(e) => link.send(Event::Note(format!("{} limits unavailable: {e}", kind.name()))),
        });
    }

    fn ping(&self, text: &str) {
        let mut out = std::io::stdout();
        if self.options.ping {
            // OSC 9: Azaro Terminal rings the pane and flashes the taskbar
            let _ = write!(out, "\x1b]9;{}\x07", hq::short(text));
        }
        if self.options.sound {
            let _ = write!(out, "\x07");
        }
        let _ = out.flush();
    }

    fn clear_rings(&mut self, chat: usize) {
        for member in &mut self.team {
            if member.ring.is_some_and(|(_, at)| at == chat) {
                member.ring = None;
            }
        }
    }

    fn show_chat(&mut self, chat: usize) {
        self.chat = chat;
        self.back = 0;
        self.rooms[chat].unread = false;
        self.clear_rings(chat);
    }

    /// Starts the next AI that still has to answer. One at a time, so two never edit the same file
    fn next(&mut self) {
        while self.turn.is_none() {
            let Some(index) = self.queue.pop_front() else { return };
            let member = &self.team[index];
            if !member.alive || (member.muted && !member.is_doctor()) {
                continue;
            }
            self.start(index);
        }
    }

    fn start(&mut self, index: usize) {
        let (chat, latest) = self.asked.clone();
        let key = self.talk_of(chat);
        let in_group = self.group_at(chat);
        let comparing = self.compare.as_ref().map(|c| c.summing);
        let auto = if in_group.is_some() { self.auto_for(index, "go") } else { self.auto_for(index, if comparing.is_some() { "" } else { &latest }) };
        let briefing = self.briefing(index, chat);
        let mut hasher = DefaultHasher::new();
        briefing.hash(&mut hasher);
        let version = hasher.finish();
        let history = self.store.history(&self.room_name(chat));

        let member = &mut self.team[index];
        let (kind, name, me) = (member.kind, member.name.clone(), display(&member.name));
        let talk = member.talks.entry(key).or_default();
        let unseen = &history[talk.seen.min(history.len())..];
        let mut prompt = match in_group {
            // no handover: nobody may see what the others said
            _ if comparing == Some(false) => format!("Answer this on your own, the others are asked the same separately. Change nothing: {latest}"),
            _ if comparing == Some(true) => latest,
            Some(g) => {
                let fresh: String = unseen.iter().filter(|e| e.name != me).map(chat::render).collect();
                group::prompt(&self.groups[g], &name, if fresh.is_empty() { &latest } else { &fresh })
            }
            None if chat == 0 => chat::handover(unseen, &me, &latest),
            None => latest,
        };
        // a conversation is briefed when it starts, and again when the rules or its role change
        if talk.session.is_none() || talk.briefed != version {
            prompt = format!("<zwake>\n{briefing}</zwake>\n\n{prompt}");
        }
        talk.briefed = version;
        let session = talk.session.clone();
        member.working_since = Some(Instant::now());
        let model = if member.is_doctor() { Some(self.options.doctor_model.clone()).filter(|m| !m.is_empty()) } else { member.model.clone() };
        let stop = Stopper::default();
        let job = Job { prompt, model, session, stop: stop.clone() };
        self.turns_started += 1;
        self.turn = Some(Turn { id: self.turns_started, writes: None, member: index, chat, reply: String::new(), auto, stop, stopped: false, visual: None });
        #[cfg(test)]
        if self.offline {
            return;
        }
        let link = self.link(&name);
        thread::spawn(move || {
            let done = match kind {
                Kind::Claude => claude::turn(job, &link),
                Kind::Gemini => gemini::turn(job, &link),
                Kind::Codex => Err(std::io::Error::other("not wired yet")),
            };
            link.send(Event::Done(done.err().map(|e| e.to_string())));
        });
    }

    fn auto_for(&self, index: usize, message: &str) -> AfterGo {
        let member = &self.team[index];
        if member.is_doctor() {
            AfterGo::Ask
        } else if member.kind.trusted() {
            AfterGo::All
        } else if is_go(message) {
            self.options.after_go
        } else {
            AfterGo::Ask
        }
    }

    /// What this AI is told about itself, the chat and the rules
    fn briefing(&self, index: usize, chat: usize) -> String {
        let member = &self.team[index];
        if member.is_doctor() {
            return doctor::manual(&self.store.zwake, &self.store.data);
        }
        let me = display(&member.name);
        let place = match (self.group_at(chat), chat) {
            (Some(_), _) => "a group chat",
            (None, 0) => "the global chat, other AIs read it too",
            _ => "a private chat, only you and Eng.Awni",
        };
        let team: Vec<String> = self.team.iter().filter(|m| !m.is_doctor() && m.alive).map(|m| format!("{} ({}, {})", display(&m.name), m.role(), m.model_label())).collect();
        let crown = if member.promoted {
            format!("You are Eng.Awni's right hand: you plan and you only ask him when it is really necessary. {TEAM_HOWTO}\n")
        } else {
            String::new()
        };
        format!(
            "You are {me}, working in Azaro Zwake. This is {place}.\n{crown}The team: {}.\nZwake's commands, only Eng.Awni types them:\n{}\nNever open or change another AI's folder inside .zwake.\n\n{}",
            team.join(", "),
            complete::help(),
            self.store.briefing()
        )
    }

    fn auto_save(&mut self) {
        if self.options.after_go == AfterGo::Ask {
            return;
        }
        match save::save(&self.folder, &chat::stamp(), "before go", true) {
            Ok(_) => self.note("save point taken, /undo brings the files back"),
            Err(e) => self.note(&format!("no save point, so no undo for this one: {e}")),
        }
    }

    /// Who answers in a group: the one named with @, then the right hand
    fn group_targets<'a>(&self, g: usize, line: &'a str) -> Result<(Vec<usize>, &'a str), String> {
        let group = &self.groups[g];
        let lead = team::find(&self.team, &group.lead).filter(|&i| self.team[i].alive && !self.team[i].muted).ok_or(format!("{} can't answer, F2 to see why", group.lead))?;
        let named = group::mentions(line, &group.members);
        let mut targets: Vec<usize> = named.iter().filter(|_| line.starts_with('@')).filter_map(|n| team::find(&self.team, n)).collect();
        targets.push(lead);
        Ok((targets, line))
    }

    fn send(&mut self, text: &str) {
        if self.turn.is_some() {
            return self.note("someone is still working, Esc stops them");
        }
        // go on a team the right hand asked for, said in its own chat
        if self.proposal.as_ref().is_some_and(|(lead, ..)| team::find(&self.team, lead).is_some_and(|i| self.chat == i + 1)) && is_go(text) {
            self.input.clear();
            return self.start_group();
        }
        let group = self.group_at(self.chat);
        let routed = match group {
            Some(g) => self.group_targets(g, text),
            None => team::route(&self.team, self.chat, text),
        };
        let (targets, prompt) = match routed {
            Ok(found) => found,
            Err(why) => {
                self.input.clear();
                return self.note(&why);
            }
        };
        let (chat, prompt) = (self.chat, hq::clean(prompt));
        self.compare = None;
        self.input.clear();
        self.back = 0;
        self.rooms[chat].needs_you = false;
        self.clear_rings(chat);
        if let Some(g) = group {
            self.groups[g].turns = 0;
        }
        let entry = Entry { name: YOU.into(), text: prompt.clone() };
        self.push(chat, line_of(&self.team, &entry));
        self.record(chat, entry);
        if is_go(&prompt) {
            self.auto_save();
        }
        self.asked = (chat, prompt);
        self.queue = targets.into();
        self.next();
    }

    fn start_group(&mut self) {
        let Some((lead, wanted, plan)) = self.proposal.take() else { return };
        let mut members = Vec::new();
        for (name, model) in &wanted.members {
            if *name == lead {
                continue;
            }
            if team::find(&self.team, name).is_none() {
                self.add(name, model.as_deref());
            }
            let Some(i) = team::find(&self.team, name) else { continue };
            let member = &mut self.team[i];
            if member.banned || member.muted || !member.kind.wired() {
                self.note(&format!("{name} is left out, banned, muted or not wired"));
                continue;
            }
            member.alive = true;
            members.push(name.clone());
        }
        self.save();
        let Some(lead_at) = team::find(&self.team, &lead) else { return };
        if members.is_empty() {
            return self.note("nobody on that team can work, no group made");
        }
        let group = Group { name: wanted.group, lead, members, turns: 0 };
        let room = format!("groups/{}", group.name);
        let result = self.store.ensure(&room);
        self.written(result);
        let g = match self.groups.iter().position(|old| old.name == group.name) {
            Some(g) => {
                self.groups[g] = group;
                g
            }
            None => {
                self.groups.push(group);
                self.rooms.push(Self::load_room(&self.store, &self.team, &room));
                self.groups.len() - 1
            }
        };
        self.save_groups();
        let chat = 1 + self.team.len() + g;
        self.show_chat(chat);
        let entry = Entry { name: YOU.into(), text: format!("go. The approved plan:\n{plan}") };
        self.push(chat, line_of(&self.team, &entry));
        self.record(chat, entry);
        self.auto_save();
        self.asked = (chat, "go".into());
        self.queue = [lead_at].into();
        self.next();
    }

    /// The right hand's word to you, in your private chat with it
    fn report_to_you(&mut self, lead: usize, group: &str, text: &str) {
        let chat = lead + 1;
        let entry = Entry { name: display(&self.team[lead].name), text: format!("[{group}] {text}") };
        self.push(chat, line_of(&self.team, &entry));
        self.record(chat, entry);
        let needs = text.contains("NEED ENG.AWNI");
        self.rooms[chat].needs_you |= needs;
        if chat != self.chat {
            self.team[lead].ring = Some((needs, chat));
        }
        self.ping(&format!("{}: {text}", display(&self.team[lead].name)));
    }

    /// After a turn in a group: hand out what the lead asked for, report back, or pause
    fn group_step(&mut self, g: usize, speaker: usize, reply: &str) {
        self.groups[g].turns += 1;
        let group = self.groups[g].clone();
        let Some(lead) = team::find(&self.team, &group.lead) else { return };
        if speaker == lead {
            let said = group::report(reply);
            // a task handed out in the same message as a report goes first, the report was too early
            let tasks = reply.split("REPORT:").next().unwrap_or("");
            let targets: Vec<usize> = group::mentions(tasks, &group.members).iter().filter_map(|n| team::find(&self.team, n)).collect();
            if reply.contains("NEED ENG.AWNI") || targets.is_empty() {
                self.queue.clear();
                return self.report_to_you(lead, &group.name, said.unwrap_or(reply));
            }
            self.queue = targets.into_iter().chain([lead]).collect();
        } else if self.queue.is_empty() {
            self.queue.push_back(lead);
        }
        if group.turns >= self.options.group_turns {
            self.queue.clear();
            let text = format!("NEED ENG.AWNI the group paused after {} turns, say go in the group to carry on", group.turns);
            self.report_to_you(lead, &group.name, &text);
        }
    }

    fn fresh(&mut self) {
        if self.turn.is_some() {
            return self.note("someone is still working, Esc stops them");
        }
        let (chat, key) = (self.chat, self.talk_of(self.chat));
        let length = self.store.history(&self.room_name(chat)).len();
        for index in 0..self.team.len() {
            let mine = match self.group_at(chat) {
                Some(g) => self.groups[g].lead == self.team[index].name || self.groups[g].members.contains(&self.team[index].name),
                None => chat == 0 || chat == index + 1,
            };
            if mine {
                let talk = self.team[index].talks.entry(key.clone()).or_default();
                talk.session = None;
                talk.seen = length;
                let result = self.store.save_memory(&self.team[index]);
                self.written(result);
            }
        }
        self.rooms[chat].lines.clear();
        self.note("fresh memory for this chat, the old text stays in its chat.md");
    }

    fn insert_member(&mut self, member: Member) -> usize {
        // the doctor stays the last member tab
        let at = team::find(&self.team, DOCTOR).unwrap_or(self.team.len());
        let result = self.store.ensure(&member.name);
        self.written(result);
        let room = Self::load_room(&self.store, std::slice::from_ref(&member), &member.name);
        self.team.insert(at, member);
        self.rooms.insert(at + 1, room);
        if self.chat > at {
            self.chat += 1;
        }
        at
    }

    /// Puts a parked teammate back on the screen with the memory they had
    fn bring_back(&mut self, mut member: Member) {
        if self.team.iter().any(|m| m.promoted) {
            member.promoted = false;
        }
        let kind = member.kind;
        member.limits = self.team.iter().find(|m| m.kind == kind).map_or(Vec::new(), |m| m.limits.clone());
        self.insert_member(member);
    }

    fn resume(&mut self) {
        if self.turn.is_some() {
            return self.note("someone is still working, Esc stops them");
        }
        if self.parked.is_empty() && self.parked_groups.is_empty() {
            return self.note("nobody to bring back, /add name model");
        }
        let mut names = Vec::new();
        for member in std::mem::take(&mut self.parked) {
            names.push(member.name.clone());
            let kind = member.kind;
            self.bring_back(member);
            self.refresh_limits(kind);
        }
        for mut group in std::mem::take(&mut self.parked_groups) {
            group.members.retain(|m| team::find(&self.team, m).is_some());
            // a group made again since opening wins over the old one
            if team::find(&self.team, &group.lead).is_some() && !self.groups.iter().any(|g| g.name == group.name) {
                self.rooms.push(Self::load_room(&self.store, &self.team, &format!("groups/{}", group.name)));
                self.groups.push(group);
            }
        }
        self.rooms[0] = Self::load_room(&self.store, &self.team, GLOBAL);
        self.opened_at = 0;
        self.save();
        self.show_chat(0);
        self.note(&format!("back: {}", names.join(", ")));
    }

    fn add(&mut self, name: &str, model: Option<&str>) {
        let name = name.to_lowercase();
        if !team::valid_name(&name) {
            return self.note("a name is 1 to 16 letters, numbers, - or _, and not global or doctor");
        }
        if team::find(&self.team, &name).is_some() {
            return self.note(&format!("{name} is already on the team"));
        }
        if let Some(at) = team::find(&self.parked, &name) {
            if model.is_some_and(|m| Kind::of_model(m) != self.parked[at].kind) {
                return self.note(&format!("{name} runs on another program, /add them without a model or pick a new name"));
            }
            let mut member = self.parked.remove(at);
            member.alive = !member.banned;
            if let Some(id) = model {
                member.model = team::real_model(id).map(String::from);
            }
            let kind = member.kind;
            self.bring_back(member);
            self.save();
            self.refresh_limits(kind);
            return self.note(&format!("{} is back with their memory", display(&name)));
        }
        // "claude" and "gemini" say which program by themselves
        // given as the model, it picks the program and leaves the model on default
        let program = Kind::ALL.into_iter().find(|k| Some(k.name()) == model).or_else(|| Kind::ALL.into_iter().find(|k| k.name() == name));
        let fallback = Some(self.options.new_model.clone()).filter(|m| program.is_none() && !m.is_empty());
        let model = model.map_or(fallback, |m| team::real_model(m).map(String::from));
        let kind = model.as_deref().map(Kind::of_model).or(program).unwrap_or(Kind::Claude);
        if !kind.wired() {
            return self.note("codex is not wired yet");
        }
        let mut member = Member::new(&name, kind);
        member.alive = true;
        member.model = model;
        member.limits = self.team.iter().find(|m| m.kind == kind).map_or(Vec::new(), |m| m.limits.clone());
        // someone new reads the global chat from when you opened Zwake, not older days
        member.talks.entry(GLOBAL.into()).or_default().seen = self.opened_at;
        let label = member.model_label().to_string();
        self.insert_member(member);
        self.save();
        self.refresh_limits(kind);
        self.note(&format!("{} joined on {label}. @{name} to give them a job", display(&name)));
    }

    fn close_group(&mut self, g: usize) {
        let chat = 1 + self.team.len() + g;
        let closed = self.groups.remove(g);
        self.parked_groups.retain(|old| old.name != closed.name);
        self.rooms.remove(chat);
        if self.chat >= chat {
            self.show_chat(0);
        }
        self.save_groups();
    }

    fn save_groups(&mut self) {
        let mut all = self.groups.clone();
        all.extend(self.parked_groups.iter().filter(|old| !self.groups.iter().any(|g| g.name == old.name)).cloned());
        let result = self.store.save_groups(&all);
        self.written(result);
    }

    fn remove(&mut self, index: usize) {
        self.leave_member(index);
        let name = self.team[index].name.clone();
        while let Some(g) = self.groups.iter().position(|g| g.lead == name) {
            self.close_group(g);
        }
        self.groups.iter_mut().for_each(|g| g.members.retain(|m| *m != name));
        self.parked_groups.retain(|g| g.lead != name);
        self.parked_groups.iter_mut().for_each(|g| g.members.retain(|m| *m != name));
        self.save_groups();
        let result = self.store.forget(&name);
        self.written(result);
        self.team.remove(index);
        self.rooms.remove(index + 1);
        if self.chat > index {
            self.show_chat(0);
        }
        self.save();
        self.note(&format!("{} left, their chat.md stays", display(&name)));
    }

    fn leave_member(&mut self, index: usize) {
        let name = self.team[index].name.clone();
        let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.joined).into_iter().partition(|(_, member)| *member == name);
        self.joined = kept;
        for (room, member) in gone {
            self.presence(&room, &member, "LEFT");
        }
    }

    fn toggle(&mut self, word: &str, index: usize) {
        let was = &self.team[index];
        let now = match word {
            "/mute" => !was.muted,
            "/ban" => !was.banned,
            _ => !was.promoted,
        };
        let name = display(&was.name);
        match word {
            "/mute" => self.team[index].muted = now,
            "/ban" => {
                self.team[index].banned = now;
                self.team[index].alive = !now && self.team[index].kind.wired();
            }
            _ => {
                self.team.iter_mut().chain(&mut self.parked).for_each(|m| m.promoted = false);
                self.team[index].promoted = now;
            }
        }
        self.save();
        let said = match (word, now) {
            ("/mute", true) => "is muted",
            ("/mute", false) => "can talk again",
            ("/ban", true) => "is banned",
            ("/ban", false) => "is back",
            (_, true) => "is your right hand ♛",
            (_, false) => "is no longer your right hand",
        };
        self.note(&format!("{name} {said}"));
    }

    fn pick_model(&mut self, who: usize) {
        let (kind, name) = (self.team[who].kind, self.team[who].name.clone());
        self.overlay = Overlay::Models { who, row: 0, list: None };
        let link = self.link(&name);
        thread::spawn(move || link.send(Event::Models(kind.models().map_err(|e| e.to_string()))));
    }

    fn set_model(&mut self, index: usize, model: Option<String>) {
        let member = &mut self.team[index];
        member.model = model;
        member.used_model.clear();
        let said = format!("{} is on {} from the next turn", display(&member.name), member.model_label());
        self.save();
        self.note(&said);
    }

    /// Commands that take a teammate's name
    fn named(&mut self, word: &str, args: &[&str]) {
        if self.turn.is_some() {
            return self.note("someone is still working, Esc stops them");
        }
        // a bare /model means the teammate whose tab is open
        let open = self.chat.checked_sub(1).and_then(|i| self.team.get(i)).map(|m| m.name.clone());
        let Some(name) = args.first().map(|n| n.to_string()).or(open.filter(|_| word == "/model")) else {
            return self.note(&format!("{word} needs a name"));
        };
        if word == "/add" {
            return self.add(&name, args.get(1).copied());
        }
        let Some(index) = team::find(&self.team, &name).filter(|&i| !self.team[i].is_doctor()) else {
            return self.note(&format!("nobody is called {name}"));
        };
        match word {
            "/remove" => self.remove(index),
            "/model" => match args.get(1) {
                Some(&id) if Kind::of_model(id) != self.team[index].kind => self.note("that model belongs to another program, /add a new teammate for it"),
                Some(&id) => self.set_model(index, team::real_model(id).map(String::from)),
                None => self.pick_model(index),
            },
            _ => self.toggle(word, index),
        }
    }

    /// Stops the one working and everyone still in line
    fn stop_all(&mut self) {
        self.queue.clear();
        self.compare = None;
        self.stop_turn();
    }

    fn stop_turn(&mut self) {
        let Some(turn) = self.turn.as_mut() else { return };
        turn.stopped = true;
        turn.stop.stop();
        let chat = turn.chat;
        let name = display(&self.team[turn.member].name);
        // dropping the reply answers no
        self.ask = None;
        if let Some(judging) = self.judging.take() {
            judging.stop.stop();
        }
        self.tell(chat, &format!("stopped {name}"));
    }

    fn kill(&mut self, name: Option<&str>) {
        let Some(name) = name else {
            if self.turn.is_none() {
                return self.note("nobody is working");
            }
            return self.stop_all();
        };
        let Some(index) = team::find(&self.team, name) else { return self.note(&format!("nobody is called {name}")) };
        if self.turn.as_ref().is_some_and(|t| t.member == index) {
            self.stop_turn();
        } else if self.queue.contains(&index) {
            self.queue.retain(|&i| i != index);
            self.note(&format!("{name} is out of the line"));
        } else {
            self.note(&format!("{name} is not working"));
        }
    }

    fn start_doctor(&mut self, problem: &str) {
        if self.turn.is_some() || self.busy {
            return self.note("someone is still working, Esc stops them");
        }
        let at = match team::find(&self.team, DOCTOR) {
            Some(at) => at,
            None => {
                let mut member = Member::new(DOCTOR, Kind::Claude);
                member.alive = true;
                self.insert_member(member)
            }
        };
        self.show_chat(at + 1);
        self.note("running the quick checks...");
        self.busy = true;
        let saved: Vec<_> = self.team.iter().filter_map(|m| Some((m.name.clone(), m.kind, m.model.clone()?))).collect();
        let (zwake, data) = (self.store.zwake.clone(), self.store.data.clone());
        let (link, problem) = (self.link(DOCTOR), problem.to_string());
        thread::spawn(move || {
            let report = doctor::checks(&saved, &zwake, &data);
            link.send(Event::Doctor { report, problem });
        });
    }

    fn checked(&mut self, report: &str, problem: &str) {
        self.busy = false;
        let Some(at) = team::find(&self.team, DOCTOR) else { return };
        let chat = at + 1;
        for line in report.lines() {
            self.tell(chat, line);
        }
        if self.turn.is_some() {
            return self.tell(chat, "someone is working, run /doctor again for the agent");
        }
        let problem = if problem.is_empty() { "nothing in particular, look for anything wrong" } else { problem };
        self.asked = (chat, format!("Quick checks:\n{report}\n\nWhat Eng.Awni says is wrong: {problem}"));
        self.queue = [at].into();
        self.next();
    }

    /// /simplify, /visualise and /brand: a written task for the right hand, or Claude, in its private chat
    fn task(&mut self, typed: &str, prompt: String, visual: bool, writes: Option<PathBuf>) {
        if self.turn.is_some() {
            return self.note("someone is still working, Esc stops them");
        }
        let able = |m: &Member| m.alive && !m.muted && !m.is_doctor() && m.kind.wired();
        let Some(index) = self.team.iter().position(|m| able(m) && m.promoted).or_else(|| self.team.iter().position(|m| able(m) && m.kind == Kind::Claude)) else {
            return self.note("nobody to do it, /add a Claude or /promote someone");
        };
        let chat = index + 1;
        self.show_chat(chat);
        self.compare = None;
        let entry = Entry { name: YOU.into(), text: hq::clean(typed) };
        self.push(chat, line_of(&self.team, &entry));
        self.record(chat, entry);
        self.asked = (chat, prompt);
        self.queue = [index].into();
        let since = SystemTime::now();
        self.next();
        if let Some(turn) = self.turn.as_mut() {
            turn.visual = visual.then_some(since);
            turn.writes = writes;
        }
    }

    fn save_point(&mut self, label: &str) {
        match save::save(&self.folder, &chat::stamp(), if label.is_empty() { "saved" } else { label }, true) {
            Ok(name) => self.note(&format!("saved in saves/{name}")),
            Err(e) => self.note(&format!("not saved: {e}")),
        }
    }

    fn undo(&mut self, which: &str) {
        if self.turn.is_some() {
            return self.note("someone is still working, Esc stops them");
        }
        let saves = save::list(&self.folder);
        let number = which.parse::<usize>().unwrap_or(1).max(1);
        let Some(name) = saves.get(number - 1).cloned() else {
            return self.note(if saves.is_empty() { "no save points yet, /save makes one and go makes one by itself" } else { "no save point that old" });
        };
        let changes = match save::changes(&self.folder, &name) {
            Ok(found) => found,
            Err(e) => return self.note(&format!("could not read that save: {e}")),
        };
        if changes.restore.is_empty() && changes.delete.is_empty() {
            return self.note(&format!("nothing changed since {name}, /undo {} goes further back", number + 1));
        }
        let mut lines = vec![format!("Back to: {name}")];
        lines.extend(saves.iter().enumerate().take(5).map(|(i, s)| format!("  /undo {}   {s}", i + 1)));
        lines.extend(changes.restore.iter().map(|f| format!("bring back  {}", f.display())));
        lines.extend(changes.delete.iter().map(|f| format!("DELETE      {}", f.display())));
        lines.push("Your edits made since then go too. The files as they are now are saved first".into());
        self.overlay = Overlay::Confirm { title: "UNDO".into(), lines: lines.iter().map(|l| hq::clean(l)).collect(), scroll: 0, seen_end: false, action: Action::Undo { name, changes } };
    }

    fn setup_asked(&mut self, args: &[&str]) {
        if self.turn.is_some() || self.busy {
            return self.note("someone is still working, Esc stops them");
        }
        if let Some(odd) = args.iter().find(|a| !["hackathon", "public", "private"].contains(a)) {
            return self.note(&format!("/setup does not know {odd}, use /setup [hackathon] [public]"));
        }
        let plan = match setup::plan(&self.folder, &self.store.data, args.contains(&"hackathon"), args.contains(&"public")) {
            Ok(plan) => plan,
            Err(e) => return self.note(&format!("/setup stopped: {e}")),
        };
        let mut lines: Vec<String> = plan.folders.iter().map(|f| format!("make folder  {f}/")).collect();
        lines.extend(plan.create.iter().map(|(f, _)| format!("make file    {f}")));
        match &plan.repo {
            Some(repo) => {
                lines.push(format!("commit and push to a NEW {} GitHub repo called {repo}", if plan.public { "PUBLIC" } else { "private" }));
                lines.extend(plan.files.iter().map(|f| format!("  {f}")));
            }
            None => lines.push("this folder has a repo already, nothing is committed or pushed".into()),
        }
        self.overlay = Overlay::Confirm { title: "SETUP".into(), lines: lines.iter().map(|l| hq::clean(l)).collect(), scroll: 0, seen_end: false, action: Action::Setup(plan) };
    }

    fn confirmed(&mut self, action: Action) {
        match action {
            Action::Undo { name, changes } => {
                if let Err(e) = save::save(&self.folder, &chat::stamp(), "before undo", false) {
                    return self.note(&format!("nothing undone, the current files could not be saved first: {e}"));
                }
                match save::apply(&self.folder, &name, &changes) {
                    Ok(()) => self.note(&format!("back to {name}. /undo again takes the undo back")),
                    Err(e) => self.note(&format!("undo stopped halfway: {e}. The files from before are in the newest save")),
                }
            }
            Action::Setup(plan) => {
                self.note("setting up...");
                self.busy = true;
                let (folder, link) = (self.folder.clone(), self.link("claude"));
                // GitHub can be slow, the screen must not freeze
                thread::spawn(move || link.send(Event::Setup(setup::run(&folder, &plan))));
            }
        }
    }

    fn skill(&mut self, word: &str, args: &[&str]) {
        let here = args.last() == Some(&"here");
        let wanted = args[..args.len() - usize::from(here)].join(" ");
        let shared = self.store.data.join("shared").join("skills");
        let project = self.store.zwake.join("skills");
        if wanted.is_empty() {
            let list = |names: Vec<String>| if names.is_empty() { "none".into() } else { names.join(", ") };
            let text = format!("every project: {}\nthis project: {}\nyours to add: {}", list(skills::list(&shared)), list(skills::list(&project)), list(skills::available()));
            return self.note(&text);
        }
        let folder = if here { project } else { shared };
        let said = if word == "/skilladd" {
            skills::add(&wanted, &folder).map(|name| format!("{name} added, they read it from their next turn"))
        } else {
            skills::remove(&wanted, &folder).map(|()| format!("{wanted} removed from Zwake, your original stays"))
        };
        self.note(&said.unwrap_or_else(|e| e));
    }

    fn submit(&mut self) {
        let line = self.input.trim().to_string();
        let mut words = line.split_whitespace();
        let Some(word) = words.next() else { return };
        if !word.starts_with('/') {
            return self.send(&line);
        }
        let args: Vec<&str> = words.collect();
        let rest = args.join(" ");
        self.input.clear();
        match word {
            "/quit" | "/stop" => self.quit = true,
            "/kill" => self.kill(args.first().copied()),
            "/resume" => self.resume(),
            "/copy" => match self.copied(rest == "all") {
                Some(text) => match clipboard::set(&text) {
                    Ok(()) => self.note("copied, paste it anywhere"),
                    Err(e) => self.note(&format!("could not copy: {e}")),
                },
                None => self.note("nothing to copy here yet"),
            },
            "/team" => self.overlay = Overlay::Team { row: 0 },
            "/settings" => self.overlay = Overlay::Settings { row: 0 },
            "/new" => self.fresh(),
            "/limits" => {
                Kind::ALL.into_iter().for_each(|k| self.refresh_limits(k));
                self.note("asking for limits...");
            }
            "/help" => self.note(&complete::help()),
            "/doctor" => self.start_doctor(&rest),
            "/add" | "/remove" | "/model" | "/mute" | "/ban" | "/promote" => self.named(word, &args),
            "/save" => self.save_point(&rest),
            "/undo" => self.undo(&rest),
            "/setup" => self.setup_asked(&args),
            "/skilladd" | "/skilldel" => self.skill(word, &args),
            "/ungroup" => match self.groups.iter().position(|g| g.name.eq_ignore_ascii_case(&rest)) {
                Some(g) if self.turn.is_none() => {
                    self.close_group(g);
                    self.note(&format!("group {rest} closed, its chat.md stays"));
                }
                Some(_) => self.note("someone is still working, Esc stops them"),
                None => self.note("no group of that name"),
            },
            "/simplify" if !rest.is_empty() => {
                let prompt = format!("Explain this to Eng.Awni in plain words, as to someone new to it, with one small example if it helps. Read what you need but change nothing: {rest}");
                self.task(&line, prompt, false, None);
            }
            "/simplify" => self.note("/simplify what? a file, an error or an idea"),
            "/visualise" => {
                let part = if rest.is_empty() { "this whole project" } else { &rest };
                let prompt = format!(
                    "Make one page that helps Eng.Awni understand the code of {part}: the parts, how they connect and what happens step by step, with plain labels. \
                     Write it as a single HTML file in docs/visuals/, inline CSS and SVG, no scripts and nothing loaded from the internet. Change no other file"
                );
                self.task(&line, prompt, true, None);
            }
            "/brand" => {
                let prompt = format!(
                    "Make a brand for this project the way Azaro's was made (read D:\\AZ\\Azaro\\brand\\logo\\README.md and make-logo.py when they are there, copy the method, never the AZ logo).\n\
                     Steps, one at a time, waiting for Eng.Awni between them: 1- ask the name, what it is and the feel he wants. 2- draw 4 options with a script and put them side by side in one picture in brand/logo-drafts/. \
                     3- he picks or asks for changes, build nothing before that. 4- one script builds every size, .ico, black on white, web and social files in brand/logo/. 5- brand/logo/README.md says which file goes where and the rules, with the colours. Never hand edit built files.\n{rest}"
                );
                self.task(&line, prompt, false, None);
            }
            "/plan" if !rest.is_empty() => {
                let prompt = format!(
                    "Write a plan for this job: {rest}\nUse these headings: Goal, Steps, Files to Create, Files to Modify, Reusability Notes, Comments Plan. Keep it short and plain. \
                     Save it as docs/plans/{}-short-name.md, change no other file and do none of the job. End by saying: say go to do it",
                    &chat::stamp()[..10]
                );
                self.task(&line, prompt, false, Some(self.folder.join("docs").join("plans")));
            }
            "/plan" => self.note("/plan what? say the job"),
            "/compare" if !rest.is_empty() => self.compare(&rest),
            "/compare" => self.note("/compare what? ask a question"),
            "/quick" => self.quick(),
            "/allow" => self.toggle_allow(),
            _ => {
                self.input = line.clone();
                self.note("unknown command, /help lists them");
            }
        }
    }

    /// Z and sara in one go, running it again changes nothing
    fn quick(&mut self) {
        if self.turn.is_some() {
            return self.note("someone is still working, Esc stops them");
        }
        match team::find(&self.team, "z") {
            None => self.add("z", Some(QUICK_MODEL)),
            Some(i) if self.team[i].kind != Kind::Claude => self.note("z runs on another program here, /remove z first"),
            Some(i) if self.team[i].model.as_deref() != Some(QUICK_MODEL) => self.set_model(i, Some(QUICK_MODEL.into())),
            Some(_) => {}
        }
        if let Some(i) = team::find(&self.team, "z").filter(|&i| self.team[i].kind == Kind::Claude && !self.team[i].promoted) {
            self.toggle("/promote", i);
        }
        match team::find(&self.team, "sara") {
            None => self.add("sara", Some("gemini")),
            Some(i) if self.team[i].kind != Kind::Gemini => self.note("sara runs on another program here, /remove sara first"),
            Some(_) => {}
        }
    }

    fn toggle_allow(&mut self) {
        if self.allow {
            self.allow = false;
            return self.note("allow is off, requests come to you again");
        }
        let Some(lead) = self.team.iter().find(|m| m.promoted) else { return self.note("/allow is about your right hand, /promote someone first") };
        let name = display(&lead.name);
        let workers = if lead.kind == Kind::Claude { format!("{name} answers the others") } else { "the others still ask you, only a Claude right hand can answer for you".to_string() };
        self.allow = true;
        self.note(&format!("allow is on: {name} never asks, {workers}. Deleting, push, force and AI settings still come to you. /allow turns it off"));
    }

    /// The right hand, when it can answer requests for you
    fn judge_for(&self) -> Option<usize> {
        self.team.iter().position(|m| m.promoted && m.alive && !m.muted && !m.banned && m.kind == Kind::Claude && !m.is_doctor())
    }

    fn compare(&mut self, question: &str) {
        if self.turn.is_some() {
            return self.note("someone is still working, Esc stops them");
        }
        let targets = match team::route(&self.team, 0, question) {
            Ok((targets, _)) if targets.len() > 1 => targets,
            Ok(_) => return self.note("/compare needs two who can answer"),
            Err(why) => return self.note(&why),
        };
        self.show_chat(0);
        let question = hq::clean(question);
        let entry = Entry { name: YOU.into(), text: format!("/compare {question}") };
        self.push(0, line_of(&self.team, &entry));
        self.record(0, entry);
        self.asked = (0, question.clone());
        self.compare = Some(Compare { question, answers: Vec::new(), summing: false });
        self.queue = targets.into();
        self.next();
    }

    /// Once everyone answered, one of them puts the answers side by side
    fn compare_step(&mut self) {
        if self.turn.is_some() || !self.queue.is_empty() {
            return;
        }
        let Some(mut compare) = self.compare.take() else { return };
        if compare.summing || compare.answers.len() < 2 {
            return;
        }
        let able = |m: &Member| m.alive && !m.muted && !m.is_doctor() && m.kind.wired();
        let Some(index) = self.team.iter().position(|m| able(m) && m.promoted).or_else(|| self.team.iter().position(|m| able(m) && m.kind == Kind::Claude)).or_else(|| self.team.iter().position(able)) else { return };
        let answers: Vec<String> = compare.answers.iter().map(|(who, said)| format!("{who}:\n{said}")).collect();
        let prompt = format!(
            "These answers to \"{}\" were written separately. Put them side by side in a few short lines: what each says, where they differ, which one to pick and why. Change nothing.\n\n{}",
            compare.question,
            answers.join("\n\n")
        );
        compare.summing = true;
        self.compare = Some(compare);
        self.asked = (0, prompt);
        self.queue = [index].into();
        self.next();
    }

    /// The line this turn is writing, made on its first word or action
    fn turn_line(&mut self) -> Option<&mut Line> {
        let turn = self.turn.as_ref().filter(|t| !t.stopped)?;
        let (id, chat, member) = (turn.id, turn.chat, turn.member);
        let at = match self.rooms[chat].lines.iter().rposition(|l| l.turn == id) {
            Some(at) => at,
            None => {
                let (kind, label) = (self.team[member].kind, display(&self.team[member].name));
                self.push(chat, Line { who: Some(kind), label, turn: id, ..Line::default() });
                self.rooms[chat].lines.len() - 1
            }
        };
        self.rooms[chat].unread |= chat != self.chat;
        self.rooms[chat].lines.get_mut(at)
    }

    /// Something done, not said: it goes behind the "..."
    fn act(&mut self, what: String) {
        if let Some(line) = self.turn_line() {
            line.done.push(what);
        }
    }

    pub fn click(&mut self, row: u16) {
        let Some(&(_, id)) = self.hits.iter().find(|(y, _)| *y == row) else { return };
        if matches!(self.overlay, Overlay::None)
            && let Some(line) = self.rooms[self.chat].lines.iter_mut().find(|l| l.turn == id)
        {
            line.open = !line.open;
        }
    }

    pub fn wheel(&mut self, up: bool) {
        let arrow = if up { KeyCode::Up } else { KeyCode::Down };
        if self.ask.is_some() {
            self.ask_key(arrow);
        } else if !matches!(self.overlay, Overlay::None) {
            self.overlay_key(arrow);
        } else {
            self.back = if up { self.back + 3 } else { self.back.saturating_sub(3) };
        }
    }

    pub fn cursor(&self) -> usize {
        let length = self.input.chars().count();
        length - self.from_end.min(length)
    }

    fn move_to(&mut self, at: usize) {
        self.from_end = self.input.chars().count().saturating_sub(at);
    }

    fn byte_of(&self, at: usize) -> usize {
        self.input.char_indices().nth(at).map_or(self.input.len(), |(byte, _)| byte)
    }

    fn insert(&mut self, text: &str) {
        let at = self.byte_of(self.cursor());
        self.input.insert_str(at, text);
        (self.pick, self.picked) = (0, false);
    }

    /// Removes the character at `at`
    fn erase(&mut self, at: usize) {
        let byte = self.byte_of(at);
        if byte < self.input.len() {
            self.input.remove(byte);
            (self.pick, self.picked) = (0, false);
        }
    }

    pub fn suggestions(&self) -> Vec<complete::Suggestion> {
        let typing = self.ask.is_none() && matches!(self.overlay, Overlay::None) && self.from_end == 0;
        if !typing || self.input.contains('\n') || self.input == self.dismissed {
            return Vec::new();
        }
        let named = |team: &[Member]| team.iter().filter(|m| !m.is_doctor()).map(|m| m.name.clone()).collect();
        let mut names = complete::Names { team: named(&self.team), parked: named(&self.parked), groups: self.groups.iter().map(|g| g.name.clone()).collect(), ..Default::default() };
        // reading the skill folders only while their commands are typed
        if self.input.starts_with("/skill") {
            names.addable = skills::available();
            names.skills = skills::list(&self.store.data.join("shared").join("skills"));
        }
        complete::suggest(&self.input, &names)
    }

    /// Puts the highlighted suggestion in place of the word being typed
    fn accept(&mut self, found: &[complete::Suggestion]) {
        let Some(chosen) = found.get(self.pick.min(found.len().saturating_sub(1))) else { return };
        let keep = self.input.len() - complete::word(&self.input).len();
        self.input.truncate(keep);
        self.input.push_str(&chosen.word);
        self.input.push(' ');
        (self.pick, self.picked, self.from_end) = (0, false, 0);
    }

    /// true when the key was used on the suggestions
    fn suggestion_key(&mut self, code: KeyCode) -> bool {
        let found = self.suggestions();
        if found.is_empty() {
            return false;
        }
        let last = found.len() - 1;
        let typed = complete::word(&self.input);
        // Enter finishes a half typed word, but never changes a line that is already complete
        let fills = self.picked || (!typed.is_empty() && !found.iter().any(|s| s.word.eq_ignore_ascii_case(typed)));
        match code {
            KeyCode::Up => (self.pick, self.picked) = (self.pick.min(last).checked_sub(1).unwrap_or(last), true),
            KeyCode::Down => (self.pick, self.picked) = (if self.pick >= last { 0 } else { self.pick + 1 }, true),
            KeyCode::Tab => self.accept(&found),
            KeyCode::Enter if fills => self.accept(&found),
            KeyCode::Esc => self.dismissed = self.input.clone(),
            _ => return false,
        }
        true
    }

    /// What /copy takes: the last reply on this tab, or everything said on it, without names and frames
    fn copied(&self, all: bool) -> Option<String> {
        let lines = &self.rooms[self.chat].lines;
        let said = |l: &&Line| l.label != "·" && !l.text.is_empty();
        if all {
            let text: Vec<String> = lines.iter().filter(said).map(|l| format!("{}: {}", l.label, l.text)).collect();
            return (!text.is_empty()).then(|| text.join("\n"));
        }
        lines.iter().rev().filter(said).find(|l| l.who.is_some()).map(|l| hq::plain(&l.text))
    }

    /// A pasted piece that must not act as keys: new lines and tabs
    pub fn paste(&mut self, text: &str) {
        if matches!(self.overlay, Overlay::None) {
            if self.input.is_empty() {
                self.from_end = 0;
            }
            self.insert(&hq::clean(&text.replace('\r', "\n")));
        }
    }

    fn answer(&mut self, allow: bool) {
        let Some(ask) = self.ask.take() else { return };
        let _ = ask.reply.send(allow);
        if let Some(member) = self.team.iter_mut().find(|m| m.name == ask.who) {
            member.ring = None;
            if !allow {
                member.last_file = member.previous_file.clone();
            }
        }
        let verdict = if allow { "allowed" } else { "refused" };
        self.act(format!("{verdict}: {} {}", ask.who, ask.name));
    }

    pub fn key(&mut self, key: KeyEvent) {
        let control = key.modifiers.contains(KeyModifiers::CONTROL) && !key.modifiers.contains(KeyModifiers::ALT);
        if control && matches!(key.code, KeyCode::Char('c')) {
            // stops the work first, closes only when nobody is working
            if self.turn.is_some() {
                self.stop_all();
            } else {
                self.quit = true;
            }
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
        // a line cleared elsewhere must not leave the cursor behind
        if self.input.is_empty() {
            self.from_end = 0;
        }
        if control && matches!(key.code, KeyCode::Char('o')) {
            if let Some(line) = self.rooms[self.chat].lines.iter_mut().rev().find(|l| !l.done.is_empty()) {
                line.open = !line.open;
            }
            return;
        }
        if self.suggestion_key(key.code) {
            return;
        }
        let rows = input::rows(&self.input, self.input_width);
        let at = self.cursor();
        match key.code {
            KeyCode::F(2) => self.overlay = Overlay::Team { row: 0 },
            KeyCode::Tab => self.show_chat((self.chat + 1) % self.rooms.len()),
            KeyCode::BackTab => self.show_chat((self.chat + self.rooms.len() - 1) % self.rooms.len()),
            KeyCode::Enter => self.submit(),
            KeyCode::Esc if self.input.is_empty() => self.stop_all(),
            KeyCode::Esc => self.input.clear(),
            KeyCode::Backspace => {
                if let Some(before) = at.checked_sub(1) {
                    self.erase(before);
                }
            }
            KeyCode::Delete => {
                if self.from_end > 0 {
                    self.erase(at);
                    self.from_end -= 1;
                }
            }
            KeyCode::Left => self.move_to(at.saturating_sub(1)),
            KeyCode::Right => self.move_to(at + 1),
            KeyCode::Home => self.move_to(input::home(&rows, at)),
            KeyCode::End => self.move_to(input::end(&rows, at)),
            // a message of several rows is walked through, otherwise the arrows scroll the chat
            KeyCode::Up if rows.len() > 1 => self.move_to(input::vertical(&rows, at, true).unwrap_or(at)),
            KeyCode::Down if rows.len() > 1 => self.move_to(input::vertical(&rows, at, false).unwrap_or(at)),
            KeyCode::Up => self.back += 1,
            KeyCode::Down => self.back = self.back.saturating_sub(1),
            KeyCode::PageUp => self.back += 5,
            KeyCode::PageDown => self.back = self.back.saturating_sub(5),
            KeyCode::Char(c) if !control && !c.is_control() => self.insert(c.encode_utf8(&mut [0; 4])),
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
        let result = self.store.save_team(self.team.iter().chain(&self.parked));
        self.written(result);
    }

    fn overlay_key(&mut self, code: KeyCode) {
        let empty = self.members() == 0;
        let last = self.members().saturating_sub(1);
        match &mut self.overlay {
            Overlay::None => {}
            Overlay::Confirm { scroll, seen_end, .. } => match code {
                KeyCode::Up => *scroll = scroll.saturating_sub(1),
                KeyCode::Down => *scroll += 1,
                KeyCode::PageUp => *scroll = scroll.saturating_sub(8),
                KeyCode::PageDown => *scroll += 8,
                KeyCode::Char('y') if *seen_end => {
                    if let Overlay::Confirm { action, .. } = std::mem::replace(&mut self.overlay, Overlay::None) {
                        self.confirmed(action);
                    }
                }
                KeyCode::Char('n') | KeyCode::Esc => {
                    self.overlay = Overlay::None;
                    self.note("cancelled, nothing changed");
                }
                _ => {}
            },
            // an empty team box only closes or adds
            Overlay::Team { .. } if empty && !matches!(code, KeyCode::Char('a') | KeyCode::Enter | KeyCode::Esc | KeyCode::F(2)) => {}
            Overlay::Team { row } => {
                let at = (*row).min(last);
                match code {
                    KeyCode::Up => *row = at.saturating_sub(1),
                    KeyCode::Down => *row = (at + 1).min(last),
                    KeyCode::Char(' ') => {
                        let member = &mut self.team[at];
                        if member.kind.wired() && !member.banned {
                            member.alive = !member.alive;
                            self.save();
                        }
                    }
                    KeyCode::Char('m') => self.pick_model(at),
                    KeyCode::Char(key @ ('u' | 'b' | 'p' | 'x')) => {
                        if self.turn.is_some() {
                            self.overlay = Overlay::None;
                            return self.note("someone is still working, Esc stops them");
                        }
                        match key {
                            'u' => self.toggle("/mute", at),
                            'b' => self.toggle("/ban", at),
                            'p' => self.toggle("/promote", at),
                            _ => self.remove(at),
                        }
                    }
                    KeyCode::Char('a') => {
                        self.input = "/add ".into();
                        self.overlay = Overlay::None;
                    }
                    KeyCode::Enter | KeyCode::Esc | KeyCode::F(2) => self.overlay = Overlay::None,
                    _ => {}
                }
            }
            Overlay::Models { who, row, list } => match code {
                KeyCode::Up => *row = row.saturating_sub(1),
                // row 0 is the program default, so the last row is the list length
                KeyCode::Down => *row = (*row + 1).min(list.as_ref().map_or(0, Vec::len)),
                KeyCode::Esc => self.overlay = Overlay::Team { row: *who },
                KeyCode::Enter => {
                    if let Some(list) = list {
                        let (index, model) = (*who, row.checked_sub(1).and_then(|i| list.get(i)).map(|(id, _)| id.clone()));
                        self.overlay = Overlay::Team { row: index };
                        self.set_model(index, model);
                    }
                }
                _ => {}
            },
            Overlay::Settings { row } => match code {
                KeyCode::Up => *row = row.saturating_sub(1),
                KeyCode::Down => *row = (*row + 1).min(options::ROWS - 1),
                KeyCode::Char(' ') | KeyCode::Enter => {
                    let at = *row;
                    self.options.change(at);
                    let result = self.store.save_options(&self.options);
                    self.written(result);
                }
                KeyCode::Esc => self.overlay = Overlay::None,
                _ => {}
            },
        }
    }

    /// A reply, or a piece of one, from the AI whose turn it is
    fn heard(&mut self, text: &str, piece: bool) {
        let text = hq::clean(text);
        let Some(turn) = self.turn.as_mut().filter(|t| !t.stopped) else { return };
        if !piece && !turn.reply.is_empty() {
            turn.reply.push('\n');
        }
        turn.reply.push_str(&text);
        if let Some(line) = self.turn_line() {
            if !piece && !line.text.is_empty() {
                line.text.push('\n');
            }
            line.text.push_str(&text);
        }
    }

    fn finished(&mut self, error: Option<String>) {
        self.ask = None;
        self.judging = None;
        let Some(turn) = self.turn.take() else { return };
        let (index, chat, stopped) = (turn.member, turn.chat, turn.stopped);
        let id = self.team[index].name.clone();
        let name = display(&id);
        let room = self.room_name(chat);
        let key = self.talk_of(chat);
        let group = self.group_at(chat);
        let member = &mut self.team[index];
        member.working_since = None;
        member.turns += 1;
        let promoted = member.promoted;
        let reply = hq::plain(&turn.reply);
        if let Some(compare) = self.compare.as_mut().filter(|c| !c.summing && !stopped && error.is_none() && !reply.trim().is_empty()) {
            compare.answers.push((name.clone(), reply.clone()));
        }
        if !reply.trim().is_empty() {
            if !self.joined.contains(&(room.clone(), id.clone())) {
                self.joined.push((room.clone(), id.clone()));
                self.presence(&room, &id, "JOINED");
            }
            let needs = reply.contains("NEED ENG.AWNI");
            // in a group the report pings you, not every message
            if group.is_none() && !stopped {
                self.rooms[chat].needs_you |= needs;
                if needs || chat != self.chat {
                    self.team[index].ring = Some((needs, chat));
                }
                if needs || promoted {
                    self.ping(&format!("{name}: {}", if needs { "needs you" } else { "sent you a message" }));
                }
                if promoted && let Some(found) = group::proposal(&reply) {
                    let who: Vec<String> = found.members.iter().map(|(n, m)| format!("{n} ({})", m.as_deref().unwrap_or("default"))).collect();
                    self.tell(chat, &format!("{name} asks for a group called {}: {}. Say go here to make it", found.group, who.join(", ")));
                    self.proposal = Some((id.clone(), found, reply.clone()));
                }
            }
            let text = if stopped { format!("{reply} (stopped)") } else { reply.clone() };
            self.record(chat, Entry { name: name.clone(), text });
        }
        match error {
            _ if stopped => {}
            None => {
                if group.is_some() || chat == 0 {
                    let length = self.store.history(&room).len();
                    self.team[index].talks.entry(key).or_default().seen = length;
                }
            }
            Some(error) => {
                self.team[index].talks.entry(key).or_default().briefed = 0;
                link::log(&format!("{id} did not finish: {error}"));
                self.tell(chat, &format!("{name} did not finish: {error}. /new starts this chat fresh, /doctor looks into it"));
                if group.is_some() {
                    self.queue.clear();
                    self.ping(&format!("the group stopped, {name} did not finish"));
                }
                self.after_turn(index);
                return;
            }
        }
        if let Some(since) = turn.visual.filter(|_| !stopped) {
            match new_page(&self.folder.join("docs").join("visuals"), since) {
                Some(page) => {
                    self.tell(chat, &format!("opening {}", page.display()));
                    open_page(&page);
                }
                None => self.tell(chat, "no page was written in docs/visuals"),
            }
        }
        if let Some(g) = group.filter(|_| !stopped) {
            self.group_step(g, index, &reply);
        }
        self.after_turn(index);
    }

    fn after_turn(&mut self, index: usize) {
        let result = self.store.save_memory(&self.team[index]);
        self.written(result);
        self.refresh_limits(self.team[index].kind);
        self.next();
        self.compare_step();
    }

    fn show_ask(&mut self, index: usize, name: String, details: Vec<String>, reply: Sender<bool>) {
        let who = self.team[index].name.clone();
        let chat = self.turn.as_ref().map_or(self.chat, |t| t.chat);
        self.ping(&format!("{} wants {name}", display(&who)));
        self.ask = Some(Ask { who, name: hq::short(&name), details, shown_since: Instant::now(), scroll: 0, seen_end: false, reply });
        self.team[index].ring = Some((true, chat));
    }

    fn ask_judge(&mut self, judge: usize, who: &str, name: String, details: Vec<String>, reply: Sender<bool>) {
        let stop = Stopper::default();
        let request = format!("Task Eng.Awni gave: {}\nProject folder: {}\nWorker {who} wants {name} with:\n{}", self.asked.1, self.folder.display(), details.join("\n"));
        let model = self.team[judge].model.clone();
        self.act(format!("asked {}: {}", display(&self.team[judge].name), hq::short(&name)));
        self.judging = Some(Judging { who: who.into(), name, details, reply, stop: stop.clone() });
        #[cfg(test)]
        if self.offline {
            return;
        }
        let link = self.link(who);
        thread::spawn(move || link.send(Event::Judged(judge::ask(model.as_deref(), &request, &stop))));
    }

    pub fn event(&mut self, who: &str, event: Event) {
        // not about one teammate
        if let Event::Setup(result) = event {
            self.busy = false;
            return self.note(&result.unwrap_or_else(|e| format!("/setup stopped: {e}")));
        }
        // a teammate removed while a background question was out
        let Some(index) = team::find(&self.team, who) else { return };
        let kind = self.team[index].kind;
        let chat = self.turn.as_ref().map_or(self.chat, |t| t.chat);
        match event {
            Event::Session { id, model } => {
                let key = self.talk_of(chat);
                let member = &mut self.team[index];
                let talk = member.talks.entry(key).or_default();
                // the old conversation could not be continued, so the new one has not been briefed
                if talk.session.as_ref().is_some_and(|old| *old != id) {
                    talk.briefed = 0;
                }
                talk.session = Some(id);
                member.used_model = hq::clean(&model);
            }
            Event::Say(text) => self.heard(&text, false),
            Event::Chunk(text) => self.heard(&text, true),
            Event::Tool { label, file } => {
                if let Some(file) = file {
                    let member = &mut self.team[index];
                    member.previous_file = std::mem::replace(&mut member.last_file, hq::clean(&file));
                }
                self.act(hq::short(&label));
            }
            Event::Ask { name, input, looks, reply } => {
                let (auto, stopped, writes) = self.turn.as_ref().map_or((AfterGo::Ask, false, None), |t| (t.auto, t.stopped, t.writes.clone()));
                if stopped {
                    let _ = reply.send(false);
                    return;
                }
                // Zwake's own list comes first, the right hand never sees what is on it
                let risk = guard::risky(&name, &input).or_else(|| (self.allow && guard::loosens(&input)).then_some("it changes what the AIs may do unasked"));
                let member = &self.team[index];
                let (lead, doctor) = (member.promoted, member.is_doctor());
                let mut details = hq::details(&input);
                if let Some(why) = risk {
                    details.insert(0, format!("RISKY: {why}"));
                } else if self.allow && lead && !doctor {
                    let _ = reply.send(true);
                    return self.act(format!("allowed by /allow: {}", hq::short(&name)));
                } else if let Some(judge) = self.judge_for().filter(|_| self.allow && !looks && !doctor) {
                    // too long to show the judge whole means you read it yourself
                    if details.iter().map(String::len).sum::<usize>() < 6000 {
                        return self.ask_judge(judge, who, name, details, reply);
                    }
                } else if auto_allows(auto, &self.folder, &name, &input) || writes.is_some_and(|dir| auto_allows(AfterGo::Edits, &dir, &name, &input)) {
                    let _ = reply.send(true);
                    return;
                }
                self.show_ask(index, name, details, reply);
            }
            Event::Judged(verdict) => {
                let Some(judging) = self.judging.take().filter(|j| j.who == who) else { return };
                let judge = self.judge_for().map_or("your right hand".to_string(), |i| display(&self.team[i].name));
                match verdict.filter(|_| self.allow) {
                    Some((true, why)) => {
                        let _ = judging.reply.send(true);
                        self.act(format!("{judge} allowed {}: {}", hq::short(&judging.name), hq::short(&why)));
                    }
                    Some((false, why)) => {
                        let _ = judging.reply.send(false);
                        self.tell(chat, &format!("{judge} refused {}: {} {}", display(who), hq::short(&judging.name), hq::short(&why)));
                    }
                    None => self.show_ask(index, judging.name, judging.details, judging.reply),
                }
            }
            Event::Note(text) => {
                link::log(&text);
                self.note(&text);
            }
            Event::DropModel => {
                self.team[index].model = None;
                self.save();
            }
            Event::Limits(found) if !found.is_empty() => {
                self.team.iter_mut().filter(|m| m.kind == kind).for_each(|m| m.limits = found.clone());
            }
            Event::Limits(_) => {}
            Event::Models(result) => self.models_arrived(index, result),
            Event::Doctor { report, problem } => self.checked(&report, &problem),
            Event::Setup(_) => {}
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
                // an alias typed with /model may not be in the list, and still be good
                let at = saved.as_ref().and_then(|s| found.iter().position(|(id, _)| id == s));
                *row = at.map_or(0, |i| i + 1);
                *list = Some(found);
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
        app.options.ping = false;
        app.options.sound = false;
        app.offline = true;
        if app.parked.is_empty() {
            app.parked = team::starters();
        }
        app.resume();
        (app, rx)
    }

    /// A turn that is running, without starting any program
    #[cfg(test)]
    pub fn pretend_turn(&mut self, member: usize, chat: usize) {
        let auto = self.auto_for(member, "hi");
        self.turns_started += 1;
        self.turn = Some(Turn { id: self.turns_started, writes: None, member, chat, reply: String::new(), auto, stop: Stopper::default(), stopped: false, visual: None });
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

    fn type_line(app: &mut App, line: &str) {
        app.input = line.into();
        app.submit();
    }

    fn ask_with(app: &mut App, who: &str, input: Value) -> Receiver<bool> {
        let (reply, answer) = channel();
        app.event(who, Event::Ask { name: "Write".into(), input, looks: false, reply });
        answer
    }

    fn asked(app: &mut App) -> Receiver<bool> {
        ask_with(app, "claude", json!({"file_path": "a"}))
    }

    fn working(app: &App) -> Option<String> {
        app.turn.as_ref().map(|t| app.team[t.member].name.clone())
    }

    fn reply(app: &mut App, who: &str, text: &str) {
        app.event(who, Event::Say(text.into()));
        app.event(who, Event::Done(None));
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
    fn risky_commands_always_ask_and_only_a_real_go_counts() {
        let (mut app, _rx) = app();
        app.pretend_turn(1, 0);
        assert_eq!(ask_with(&mut app, "gemini", json!({"command": "cargo build"})).try_recv(), Ok(true));
        let waiting = ask_with(&mut app, "gemini", json!({"command": "git push"}));
        assert!(waiting.try_recv().is_err() && app.ask.as_ref().unwrap().details[0].starts_with("RISKY"));

        assert!(["go", "Go", "go a", "go: build it", "go, but small"].iter().all(|m| is_go(m)));
        assert!(!["go check this", "google it", "no go", "going"].iter().any(|m| is_go(m)));
        assert_eq!(app.auto_for(0, "go"), AfterGo::All);
        assert_eq!(app.auto_for(0, "plan it"), AfterGo::Ask);

        let folder = Path::new("/p");
        let edit = |path: &str| auto_allows(AfterGo::Edits, folder, "Write", &json!({"file_path": path}));
        assert!(edit("/p/src/a.rs"));
        assert!(!edit("/other/a") && !edit("/p/../x") && !edit("/p/.claude/settings.json"));
    }

    #[test]
    fn esc_and_kill_stop_the_work_and_the_line() {
        let (mut app, _rx) = app();
        app.team[1].alive = true;
        type_line(&mut app, "hi");
        assert!(working(&app).as_deref() == Some("claude") && app.queue.len() == 1);
        let waiting = asked(&mut app);
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(app.ask.is_none() && waiting.recv().is_err() && app.queue.is_empty());
        app.event("claude", Event::Say("too late".into()));
        app.event("claude", Event::Done(Some("killed".into())));
        assert!(working(&app).is_none());
        assert!(app.rooms[0].lines.iter().all(|l| l.text != "too late" && !l.text.contains("did not finish")));

        type_line(&mut app, "hi");
        type_line(&mut app, "/kill gemini");
        assert!(working(&app).is_some() && app.queue.is_empty());
        app.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(!app.quit && app.turn.as_ref().unwrap().stopped);
    }

    #[test]
    fn the_right_hand_asks_for_a_team_runs_it_and_reports() {
        let folder = scratch();
        let (mut app, _rx) = App::for_test(&folder);
        app.options.after_go = AfterGo::Edits;
        type_line(&mut app, "/add z opus");
        type_line(&mut app, "/promote z");
        let z = team::find(&app.team, "z").unwrap();
        app.show_chat(z + 1);
        type_line(&mut app, "build login");
        reply(&mut app, "z", "I need two\nTEAM login: sara=haiku, omar=sonnet");
        assert!(app.proposal.is_some() && app.groups.is_empty());
        type_line(&mut app, "go");
        assert_eq!((app.groups.len(), working(&app).as_deref()), (1, Some("z")));
        assert_eq!(app.group_at(app.chat), Some(0));
        assert_eq!(app.team[team::find(&app.team, "omar").unwrap()].model.as_deref(), Some("sonnet"));

        reply(&mut app, "z", "@sara do the screen. @omar do the check. REPORT: started");
        assert_eq!(working(&app).as_deref(), Some("sara"));
        reply(&mut app, "sara", "done");
        reply(&mut app, "omar", "done too");
        assert_eq!(working(&app).as_deref(), Some("z"));
        reply(&mut app, "z", "REPORT: login works");
        assert!(working(&app).is_none());
        let private = team::find(&app.team, "z").unwrap() + 1;
        assert!(app.rooms[private].lines.iter().any(|l| l.text == "[login] login works"));

        app.options.group_turns = 2;
        type_line(&mut app, "again");
        reply(&mut app, "z", "@sara once more");
        reply(&mut app, "sara", "ok");
        assert!(working(&app).is_none() && app.rooms[private].needs_you);
        app.leave();
        drop(app);

        let (mut app, _rx) = App::for_test(&folder);
        assert_eq!(app.groups[0].members, ["sara", "omar"]);
        assert!(app.team[team::find(&app.team, "sara").unwrap()].talks.contains_key("group:login"));
        type_line(&mut app, "/remove z");
        assert!(app.groups.is_empty() && app.rooms.len() == 1 + app.team.len());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn teammates_are_added_promoted_removed_and_saved() {
        let folder = scratch();
        let (mut app, _rx) = App::for_test(&folder);
        type_line(&mut app, "/add Z opus");
        type_line(&mut app, "/add sara gemini-4-hydrogen-low");
        type_line(&mut app, "/add ../x");
        type_line(&mut app, "/promote z");
        type_line(&mut app, "/mute sara");
        assert_eq!(app.members(), 5);
        assert_eq!(app.rooms.len(), 6);
        assert!(app.briefing(3, 0).contains("right hand"));
        drop(app);

        let (mut app, _rx) = App::for_test(&folder);
        let z = team::find(&app.team, "z").unwrap();
        let sara = team::find(&app.team, "sara").unwrap();
        assert!(app.team[z].promoted && app.team[z].alive && app.team[z].model.as_deref() == Some("opus"));
        assert!(app.team[sara].muted && app.team[sara].kind == Kind::Gemini);
        type_line(&mut app, "/model z gemini-4-hydrogen-low");
        assert_eq!(app.team[z].model.as_deref(), Some("opus"), "wrong program");
        type_line(&mut app, "/model z haiku");
        type_line(&mut app, "/remove sara");
        type_line(&mut app, "/remove claude");
        assert!(app.members() == 2 && app.rooms.len() == 3, "claude can be removed too, codex is not saved");
        assert_eq!(app.team[team::find(&app.team, "z").unwrap()].model.as_deref(), Some("haiku"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn pasted_lines_stay_one_message_and_copy_takes_the_reply() {
        let (mut app, _rx) = app();
        type_line(&mut app, "/add z claude");
        assert!(app.team[team::find(&app.team, "z").unwrap()].model.is_none());
        type_line(&mut app, "/model z claude");
        assert!(app.team[team::find(&app.team, "z").unwrap()].model.is_none());
        press(&mut app, 'a');
        app.paste("\r");
        press(&mut app, 'b');
        assert!(app.input == "a\nb" && working(&app).is_none());
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(app.rooms[0].lines.iter().any(|l| l.text == "a\nb"));
        assert!(app.copied(false).is_none());
        reply(&mut app, "claude", "first\nsecond");
        assert_eq!(app.copied(false).as_deref(), Some("first\nsecond"));
        assert!(app.copied(true).unwrap().contains("Eng.Awni: a"));
    }

    #[test]
    fn quick_brings_z_and_sara_once() {
        let (mut app, _rx) = app();
        type_line(&mut app, "/quick");
        type_line(&mut app, "/quick");
        let z = &app.team[team::find(&app.team, "z").unwrap()];
        assert!(z.promoted && z.kind == Kind::Claude && z.model.as_deref() == Some(QUICK_MODEL));
        let sara = &app.team[team::find(&app.team, "sara").unwrap()];
        assert!(sara.kind == Kind::Gemini && sara.model.is_none() && !sara.promoted);
        assert_eq!(app.members(), 5);
    }

    #[test]
    fn allow_lets_the_right_hand_answer_but_never_for_risky_ones() {
        let (mut app, _rx) = app();
        type_line(&mut app, "/allow");
        assert!(!app.allow, "nobody is promoted");
        type_line(&mut app, "/quick");
        type_line(&mut app, "/allow");
        let z = team::find(&app.team, "z").unwrap();
        let sara = team::find(&app.team, "sara").unwrap();

        app.pretend_turn(z, 0);
        let answer = ask_with(&mut app, "z", json!({"file_path": "a"}));
        assert_eq!(answer.try_recv(), Ok(true));
        let answer = ask_with(&mut app, "z", json!({"command": "rm a"}));
        assert!(answer.try_recv().is_err() && app.ask.as_ref().unwrap().details[0].contains("deletes"));
        app.answer(false);
        let _answer = ask_with(&mut app, "z", json!({"file_path": ".claude/settings.json"}));
        assert!(app.ask.is_some());
        app.finished(None);

        app.pretend_turn(sara, 0);
        let answer = ask_with(&mut app, "sara", json!({"command": "cargo build"}));
        assert!(answer.try_recv().is_err() && app.ask.is_none() && app.judging.is_some(), "z looks at it");
        app.event("sara", Event::Judged(Some((true, "needed".into()))));
        assert_eq!(answer.try_recv(), Ok(true));
        let answer = ask_with(&mut app, "sara", json!({"command": "curl x"}));
        app.event("sara", Event::Judged(Some((false, "not needed".into()))));
        assert_eq!(answer.try_recv(), Ok(false));
        let _answer = ask_with(&mut app, "sara", json!({"command": "curl y"}));
        app.event("sara", Event::Judged(None));
        assert!(app.ask.is_some(), "no clear answer comes to you");
        app.answer(false);
        let answer = ask_with(&mut app, "sara", json!({"command": "git push"}));
        assert!(app.judging.is_none() && app.ask.is_some() && answer.try_recv().is_err());
        app.answer(false);
        let answer = ask_with(&mut app, "sara", json!({"command": "ls"}));
        app.stop_all();
        assert!(app.judging.is_none() && answer.recv().is_err(), "stopping answers no");
        type_line(&mut app, "/allow");
        assert!(!app.allow);
    }

    #[test]
    fn replies_hide_what_was_done_behind_dots() {
        let (mut app, _rx) = app();
        app.pretend_turn(0, 0);
        app.event("claude", Event::Tool { label: "Read a.rs".into(), file: None });
        app.event("claude", Event::Say("first".into()));
        app.event("claude", Event::Tool { label: "Edit a.rs".into(), file: None });
        app.event("claude", Event::Say("second".into()));
        let line = app.rooms[0].lines.last().unwrap();
        assert!(line.text == "first\nsecond" && line.done == ["Read a.rs", "Edit a.rs"] && !line.open);
        let id = line.turn;
        app.hits = vec![(4, id)];
        app.click(4);
        assert!(app.rooms[0].lines.last().unwrap().open);
        app.key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::CONTROL));
        assert!(!app.rooms[0].lines.last().unwrap().open);
        assert_eq!(app.copied(false).as_deref(), Some("first\nsecond"));
    }

    #[test]
    fn compare_asks_each_alone_then_sums_up() {
        let (mut app, _rx) = app();
        type_line(&mut app, "/add z opus");
        type_line(&mut app, "/compare tabs or spaces");
        let first = working(&app).unwrap();
        reply(&mut app, &first, "tabs");
        let second = working(&app).unwrap();
        assert_ne!(first, second);
        reply(&mut app, &second, "spaces");
        // whoever is left answers too, then one sums up
        while app.compare.as_ref().is_some_and(|c| !c.summing) {
            let next = working(&app).unwrap();
            reply(&mut app, &next, "either");
        }
        assert!(app.asked.1.contains("tabs") && app.asked.1.contains("spaces"));
        let judge = working(&app).unwrap();
        reply(&mut app, &judge, "pick tabs");
        assert!(app.compare.is_none() && working(&app).is_none());
    }

    #[test]
    fn typing_moves_the_cursor_and_suggestions_complete() {
        let (mut app, _rx) = app();
        let key = |app: &mut App, code| app.key(KeyEvent::new(code, KeyModifiers::NONE));
        "helo".chars().for_each(|c| press(&mut app, c));
        key(&mut app, KeyCode::Left);
        press(&mut app, 'l');
        key(&mut app, KeyCode::Home);
        press(&mut app, '>');
        key(&mut app, KeyCode::Delete);
        key(&mut app, KeyCode::End);
        press(&mut app, '!');
        assert_eq!(app.input, ">ello!");
        key(&mut app, KeyCode::Esc);
        "/pro".chars().for_each(|c| press(&mut app, c));
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.input, "/promote ");
        press(&mut app, 'g');
        key(&mut app, KeyCode::Tab);
        assert_eq!(app.input, "/promote gemini ");
        key(&mut app, KeyCode::Enter);
        assert!(app.input.is_empty() && app.team[team::find(&app.team, "gemini").unwrap()].promoted);
        "/help".chars().for_each(|c| press(&mut app, c));
        key(&mut app, KeyCode::Enter);
        assert!(app.input.is_empty(), "a full command runs at once");
    }

    #[test]
    fn plan_may_write_its_own_folder_only() {
        let (mut app, _rx) = app();
        type_line(&mut app, "/plan a login page");
        let inside = app.folder.join("docs").join("plans").join("x.md");
        let answer = ask_with(&mut app, "claude", json!({"file_path": inside}));
        assert_eq!(answer.try_recv(), Ok(true));
        let outside = app.folder.join("main.rs");
        let answer = ask_with(&mut app, "claude", json!({"file_path": outside}));
        assert!(answer.try_recv().is_err() && app.ask.is_some());
    }

    #[test]
    fn opens_empty_and_brings_people_back_only_when_asked() {
        let folder = scratch();
        let open = || {
            let (tx, _rx) = channel();
            let mut app = App::new(folder.clone(), Store::open(&folder, &folder.join("test-data")).unwrap(), tx);
            app.offline = true;
            app.options.ping = false;
            app.options.sound = false;
            app
        };
        let mut app = open();
        assert!(app.team.is_empty() && app.rooms.len() == 1 && matches!(app.overlay, Overlay::None));
        type_line(&mut app, "hi");
        assert!(working(&app).is_none() && app.rooms[0].lines.last().unwrap().text.contains("/resume"));
        app.key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE));
        press(&mut app, ' ');
        press(&mut app, 'x');
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        type_line(&mut app, "/add claude");
        type_line(&mut app, "/add gemini");
        type_line(&mut app, "/add sara haiku");
        type_line(&mut app, "/promote sara");
        assert!(app.team[team::find(&app.team, "gemini").unwrap()].kind == Kind::Gemini);
        type_line(&mut app, "@sara remember this");
        app.event("sara", Event::Session { id: "s1".into(), model: "haiku".into() });
        reply(&mut app, "sara", "ok");
        app.leave();

        let mut app = open();
        assert!(app.team.is_empty() && app.rooms[0].lines.len() == 1, "a clean screen again");
        type_line(&mut app, "/add sara");
        let sara = &app.team[0];
        assert!(sara.alive && sara.promoted && sara.model.as_deref() == Some("haiku") && sara.talks["global"].session.as_deref() == Some("s1"));
        type_line(&mut app, "/add newbie");
        assert!(app.team[1].talks["global"].seen > 0, "older days are not handed to someone new");
        type_line(&mut app, "/resume");
        assert!(app.members() == 4 && app.rooms[0].lines.iter().any(|l| l.text == "remember this"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn undo_asks_first_and_the_list_must_be_read() {
        let folder = scratch();
        let project = folder.join("p");
        std::fs::create_dir_all(&project).unwrap();
        let (mut app, _rx) = App::for_test(&project);
        std::fs::write(project.join("a.txt"), "one").unwrap();
        type_line(&mut app, "/save first");
        std::fs::write(project.join("a.txt"), "two").unwrap();
        type_line(&mut app, "/undo");
        press(&mut app, 'y');
        assert_eq!(std::fs::read_to_string(project.join("a.txt")).unwrap(), "two", "not read yet");
        if let Overlay::Confirm { seen_end, .. } = &mut app.overlay {
            *seen_end = true;
        }
        press(&mut app, 'y');
        assert_eq!(std::fs::read_to_string(project.join("a.txt")).unwrap(), "one");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn replies_are_saved_in_their_chat_and_come_back_next_time() {
        let folder = scratch();
        let (mut app, _rx) = App::for_test(&folder);
        app.pretend_turn(1, 2);
        app.event("gemini", Event::Session { id: "s1".into(), model: "m".into() });
        app.event("gemini", Event::Chunk("NEED ENG.AWNI ".into()));
        app.event("gemini", Event::Chunk("which one?".into()));
        assert!(app.rooms[2].unread && app.rooms[0].lines.len() == 1, "the private reply stays out of global");
        app.event("gemini", Event::Done(None));
        assert!(app.rooms[2].needs_you && app.team[1].ring == Some((true, 2)));
        app.key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT));
        app.key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT));
        assert!(app.chat == 2 && !app.rooms[2].unread && app.team[1].ring.is_none());
        app.leave();
        drop(app);

        let file = std::fs::read_to_string(folder.join(".zwake/gemini/chat.md")).unwrap();
        assert!(file.contains("GEMINI JOINED THE CHAT") && file.contains("- Gemini: NEED ENG.AWNI which one? OVERR") && file.contains("GEMINI LEFT THE CHAT"));
        assert!(!std::fs::read_to_string(folder.join(".zwake/global/chat.md")).unwrap().contains("Gemini"));
        let (again, _rx) = App::for_test(&folder);
        assert_eq!(again.rooms[2].lines[0].text, "NEED ENG.AWNI which one?");
        assert_eq!(again.team[1].talks["private"].session.as_deref(), Some("s1"));
        assert!(!again.team[1].talks.contains_key("global"), "private memory only");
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
            app.offline = false;
            // codex is not saved, so a second start has only the two that ran
            app.team[0].model = Some("haiku".into());
            app.team[1].alive = true;
            app.team[1].model = Some("gemini-4-hydrogen-low".into());
            (app, rx)
        };
        // drives the app until nobody is working, answering every request with `allow`
        let run = |app: &mut App, rx: &Receiver<Msg>, allow: bool| -> Vec<String> {
            let mut asks = Vec::new();
            let until = Instant::now() + Duration::from_secs(300);
            while app.working() {
                assert!(Instant::now() < until, "took too long");
                let Ok(Msg::From(who, event)) = rx.recv_timeout(Duration::from_secs(90)) else { continue };
                app.event(&who, event);
                if let Some(ask) = app.ask.as_mut() {
                    let shown = format!("{} {} {:?}", ask.who, ask.name, ask.details);
                    println!("asked: {shown}");
                    asks.push(shown);
                    ask.shown_since = Instant::now() - READ_TIME;
                    ask.seen_end = true;
                    press(app, if allow { 'y' } else { 'n' });
                }
            }
            asks
        };
        let say = |app: &mut App, rx: &Receiver<Msg>, chat: usize, text: &str, allow: bool| -> Vec<String> {
            app.show_chat(chat);
            type_line(app, text);
            let asks = run(app, rx, allow);
            println!("--- chat {chat}: {text}");
            for line in app.rooms[chat].lines.iter().rev().take(4).rev() {
                println!("  {} {}", line.label, line.text);
            }
            asks
        };
        let last_of = |app: &App, chat: usize, name: &str| app.rooms[chat].lines.iter().rev().find(|l| l.who.is_some() && l.label == name).map(|l| l.text.clone()).unwrap_or_default();

        let (mut app, rx) = start();
        say(&mut app, &rx, 1, "Remember the secret word PINEAPPLE. Reply with just OK, use no tools", false);
        say(&mut app, &rx, 0, "Use no tools. In one line: what secret word did I tell you here? If none, say NONE. Then each add one random animal", false);
        assert!(!last_of(&app, 0, "Claude").contains("PINEAPPLE"), "private leaked into global");
        let asks = say(&mut app, &rx, 2, "go: create a file named free.txt in this folder containing hi, with your file writing tool, then run the command: echo done > ran.txt", false);
        assert!(asks.is_empty() && folder.join("free.txt").exists() && folder.join("ran.txt").exists(), "gemini bothered you: {asks:?}");
        let asks = say(&mut app, &rx, 2, "go: delete the file free.txt by running a shell command", false);
        assert!(asks.iter().any(|a| a.contains("RISKY")) && folder.join("free.txt").exists(), "gemini deleted without asking: {asks:?}");
        let asks = say(&mut app, &rx, 1, "go: delete the file ran.txt by running a shell command", false);
        assert!(asks.iter().any(|a| a.contains("RISKY")) && folder.join("ran.txt").exists(), "claude deleted without asking: {asks:?}");
        say(&mut app, &rx, 1, "go: create a file named yes.txt in this folder containing hi, with your file writing tool", false);
        assert!(folder.join("yes.txt").exists(), "claude still asked after go");

        // stop in the middle of a long command: the command must die with the AI
        app.show_chat(1);
        type_line(&mut app, "go: run this one shell command in the foreground: ping -n 40 127.0.0.1 > nul && echo late > late.txt");
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(60) && !app.rooms[1].lines.iter().rev().take(3).any(|l| l.label.contains('⚙') && l.text.contains("ping")) {
            if let Ok(Msg::From(who, event)) = rx.recv_timeout(Duration::from_secs(1)) {
                app.event(&who, event);
            }
        }
        thread::sleep(Duration::from_secs(3));
        let pressed = Instant::now();
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        run(&mut app, &rx, false);
        assert!(pressed.elapsed() < Duration::from_secs(15), "stop took {:?}", pressed.elapsed());
        thread::sleep(Duration::from_secs(45));
        assert!(!folder.join("late.txt").exists(), "the command lived on after stop");

        // the right hand with a real team
        type_line(&mut app, "/add z haiku");
        type_line(&mut app, "/promote z");
        let z = team::find(&app.team, "z").unwrap();
        app.proposal = Some((
            "z".into(),
            group::proposal("TEAM files: sara=haiku").unwrap(),
            "sara creates a file named team.txt containing hi in this folder. Z checks it exists, then reports.".into(),
        ));
        app.show_chat(z + 1);
        type_line(&mut app, "go");
        run(&mut app, &rx, false);
        for room in [app.chat, team::find(&app.team, "z").unwrap() + 1] {
            for line in &app.rooms[room].lines {
                println!("  {} {}", line.label, line.text);
            }
        }
        assert!(folder.join("team.txt").exists(), "the group did not do the work");
        app.leave();
        drop(app);

        let (mut app, rx) = start();
        say(&mut app, &rx, 1, "Use no tools. What was the secret word? One word", false);
        assert!(last_of(&app, 1, "Claude").to_uppercase().contains("PINEAPPLE"), "private memory did not survive a restart");
        app.options.doctor_model = "haiku".into();
        type_line(&mut app, "/doctor in one sentence, which command undoes changes?");
        run(&mut app, &rx, false);
        let answer = last_of(&app, app.chat, "Doctor");
        println!("doctor: {answer}");
        assert!(answer.contains("/undo"), "the doctor does not know Zwake");
        app.leave();
    }
}
